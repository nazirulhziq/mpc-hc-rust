use std::path::{Path, PathBuf};

use crate::chrome::Rect;
use crate::font::{Canvas, GLYPH_WIDTH};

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
        const SCALE: usize = 2;
        const PAD: usize = 8;
        const ROW: usize = 22;
        let width = area.w.saturating_sub(PAD * 2).min(480);
        let count = (area.h / 2).saturating_sub(PAD * 3) / ROW;
        let count = count.min(self.paths.len());
        if width <= PAD * 2 || count == 0 {
            return;
        }
        let first = (self.current + 1).saturating_sub(count);
        let max_chars = (width - PAD * 2) / (GLYPH_WIDTH * SCALE);
        let base_x = area.x + PAD;
        let base_y = area.y + PAD;
        canvas.shade(base_x, base_y, width, PAD * 2 + count * ROW);
        for i in first..first + count {
            let y = base_y + PAD + (i - first) * ROW;
            let path = self.path(i);
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let label: String = name.chars().take(max_chars).collect();
            let color = if i == self.current {
                canvas.fill(base_x, y, width, ROW, 0x245578);
                0xffffff
            } else {
                0xd8d8d8
            };
            canvas.text(base_x + PAD, y + 4, &label, SCALE, color);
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
