use std::path::{Path, PathBuf};

use crate::chrome::Rect;
use crate::icons::{self, Icon};
use crate::text::{self, Canvas};

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Next,
    Previous,
}

#[derive(Default)]
pub(crate) struct Playlist {
    paths: Vec<PathBuf>,
    current: usize,
    pub(crate) visible: bool,
}

impl Playlist {
    pub(crate) fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            ..Self::default()
        }
    }

    pub(crate) fn path(&self, index: usize) -> &Path {
        &self.paths[index]
    }

    pub(crate) fn select(&mut self, index: usize) {
        self.current = index;
    }

    pub(crate) fn candidates(&self, direction: Direction) -> impl Iterator<Item = usize> + use<> {
        let len = self.paths.len();
        let current = self.current;
        let end = if len == 0 { 1 } else { len.max(2) };
        (1..end).map(move |step| match direction {
            Direction::Next => (current + step) % len,
            Direction::Previous => (current + len - step) % len,
        })
    }

    pub(crate) fn draw(&self, canvas: &mut Canvas<'_>, area: Rect) {
        if !self.visible {
            return;
        }
        const PAD: usize = 10;
        const ROW: usize = 26;
        const HEADER: usize = 22;
        const TITLE_ICON: usize = 16;
        let size = text::SIZE_PLAYLIST;
        let width = area.w.saturating_sub(PAD * 2).min(480);
        let count = area.h.saturating_sub(PAD * 2 + HEADER + PAD) / ROW;
        let count = count.min(self.paths.len());
        if width <= PAD * 2 || count == 0 {
            return;
        }
        let first = (self.current + 1).saturating_sub(count);
        let base_x = area.x + PAD;
        let base_y = area.y + PAD;
        canvas.shade(base_x, base_y, width, PAD * 2 + HEADER + count * ROW);
        icons::draw(
            canvas,
            Icon::Playlist,
            base_x + PAD,
            base_y + PAD,
            TITLE_ICON,
            0xb9c0cc,
        );
        let text_x = base_x + PAD + TITLE_ICON + 8;
        let text_w = width.saturating_sub((text_x - base_x) + PAD);
        let text_y = base_y + PAD + TITLE_ICON.saturating_sub(text::line_height(size)) / 2;
        text::draw_clipped(
            canvas,
            text_x,
            text_y,
            size,
            0xb9c0cc,
            &format!("Playlist ({})", self.paths.len()),
            text_w,
        );
        for i in first..first + count {
            let y = base_y + PAD + HEADER + (i - first) * ROW;
            let path = self.path(i);
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let label = text::fit(&name, width.saturating_sub(PAD * 2), size);
            let color = if i == self.current {
                canvas.fill(base_x, y, width, ROW, 0x245578);
                0xffffff
            } else {
                0xd8d8d8
            };
            let ty = text::center_y(y, ROW, size);
            text::draw_clipped(
                canvas,
                base_x + PAD,
                ty,
                size,
                color,
                &label,
                width.saturating_sub(PAD * 2),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_next_and_previous_wrap() {
        let mut list = Playlist::new(["a.mp4", "b.mp4", "c.mp4"].map(PathBuf::from).to_vec());
        assert_eq!(
            list.candidates(Direction::Previous).collect::<Vec<_>>(),
            [2, 1]
        );
        list.select(2);
        assert_eq!(list.candidates(Direction::Next).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(list.path(2), Path::new("c.mp4"));
    }

    #[test]
    fn single_item_loops() {
        let list = Playlist::new(vec!["a.mp4".into()]);
        assert_eq!(list.candidates(Direction::Next).collect::<Vec<_>>(), [0]);
        assert_eq!(
            list.candidates(Direction::Previous).collect::<Vec<_>>(),
            [0]
        );
    }

    #[test]
    fn empty_playlist_has_no_next_or_previous_track() {
        let list = Playlist::new(Vec::new());
        assert_eq!(list.candidates(Direction::Next).count(), 0);
        assert_eq!(list.candidates(Direction::Previous).count(), 0);
    }
}
