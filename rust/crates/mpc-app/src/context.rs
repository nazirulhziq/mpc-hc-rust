//! Right-click context menu over the video, modelled on classic MPC-HC.
//!
//! Pure state + geometry (no window types) so the whole menu — item tree,
//! clamping, hover/hit-testing, submenu placement and dismissal rules — is
//! unit-tested without an event loop. `controls.rs` maps pointer events onto
//! this state and `chrome.rs` draws it last so it overlays the chrome.

use crate::chrome::{Rect, ACCENT, BORDER, DROPDOWN_BG, DROPDOWN_BORDER, TEXT, WHITE};
use crate::menu::Action;
use crate::text::{self, Canvas};

const ITEM_HEIGHT: usize = 22;
const SEPARATOR_HEIGHT: usize = 7;
const ITEM_PAD: usize = 10;
const CHECK_W: usize = 12;
const ARROW_W: usize = 12;
const MIN_W: usize = 150;
const DISABLED_TEXT: u32 = 0x8a8a8a;

/// Playback speed ladder in hundredths of a rate (`SetRate` units).
pub(crate) const SPEED_STEPS: [(u16, &str); 8] = [
    (25, "0.25x"),
    (50, "0.50x"),
    (75, "0.75x"),
    (100, "1.00x"),
    (125, "1.25x"),
    (150, "1.50x"),
    (200, "2.00x"),
    (400, "4.00x"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ItemKind {
    Action(Action),
    Sub(Vec<Item>),
    Separator,
    Checked(Action, bool),
    /// Visible but greyed out: clicks do nothing (used for video sizes the
    /// app cannot actually apply yet).
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub label: String,
    pub kind: ItemKind,
}

impl Item {
    fn action(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            kind: ItemKind::Action(action),
        }
    }

    fn checked(label: impl Into<String>, action: Action, checked: bool) -> Self {
        Self {
            label: label.into(),
            kind: ItemKind::Checked(action, checked),
        }
    }

    fn sub(label: impl Into<String>, items: Vec<Item>) -> Self {
        Self {
            label: label.into(),
            kind: ItemKind::Sub(items),
        }
    }

    fn separator() -> Self {
        Self {
            label: String::new(),
            kind: ItemKind::Separator,
        }
    }

    fn disabled(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            kind: ItemKind::Disabled,
        }
    }
}

/// Current player state the menu labels and check marks are derived from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ContextState {
    pub playing: bool,
    pub speed: f64,
    pub fill: bool,
    pub subtitles: bool,
    pub muted: bool,
    pub playlist: bool,
    pub always_on_top: bool,
    pub fullscreen: bool,
}

/// Item tree in classic right-click order (top to bottom).
pub(crate) fn build_items(state: &ContextState) -> Vec<Item> {
    let speed = (state.speed * 100.0).round() as u16;
    let speed_items = SPEED_STEPS
        .iter()
        .map(|&(cents, label)| Item::checked(label, Action::SetRate(cents), cents == speed))
        .collect();
    let size_items = vec![
        Item::checked("Auto-fit to window", Action::VideoAutoFit, !state.fill),
        Item::checked("Fill", Action::VideoFill, state.fill),
        Item::disabled("50 %"),
        Item::disabled("100 %"),
        Item::disabled("200 %"),
    ];
    let subtitle_items = vec![
        Item::checked(
            "Show subtitles [V]",
            Action::SubtitleToggle,
            state.subtitles,
        ),
        Item::action("Next subtitle [C]", Action::SubtitleCycle),
        Item::action("Load subtitle...", Action::SubtitleLoad),
    ];
    let audio_items = vec![
        Item::action("Volume up", Action::VolumeUp),
        Item::action("Volume down", Action::VolumeDown),
        Item::checked("Mute", Action::ToggleMute, state.muted),
    ];
    let view_items = vec![
        Item::checked("Playlist [L]", Action::TogglePlaylist, state.playlist),
        Item::checked("Always on top", Action::ToggleOnTop, state.always_on_top),
        Item::checked("Fullscreen [F]", Action::ToggleFullscreen, state.fullscreen),
    ];

    let play = if state.playing {
        Item::action("Pause", Action::Pause)
    } else {
        Item::action("Play", Action::Play)
    };
    vec![
        play,
        Item::action("Stop", Action::Stop),
        Item::action("|< Previous", Action::PreviousTrack),
        Item::action("Next >|", Action::NextTrack),
        Item::separator(),
        Item::sub("Playback Speed", speed_items),
        Item::sub("Video Size / Aspect", size_items),
        Item::sub("Subtitles", subtitle_items),
        Item::sub("Audio", audio_items),
        Item::sub("View", view_items),
        Item::action("Options...", Action::OpenSettings),
        Item::action("Properties", Action::OpenProperties),
        Item::action("About", Action::OpenAbout),
    ]
}

/// The mapped action of an item, or `None` for separators, disabled rows and
/// submenu parents.
pub(crate) fn item_action(kind: &ItemKind) -> Option<Action> {
    match kind {
        ItemKind::Action(action) | ItemKind::Checked(action, _) => Some(*action),
        ItemKind::Sub(_) | ItemKind::Separator | ItemKind::Disabled => None,
    }
}

fn hoverable(kind: &ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Action(_) | ItemKind::Sub(_) | ItemKind::Checked(_, _)
    )
}

fn item_height(kind: &ItemKind) -> usize {
    if matches!(kind, ItemKind::Separator) {
        SEPARATOR_HEIGHT
    } else {
        ITEM_HEIGHT
    }
}

fn menu_width(items: &[Item]) -> usize {
    let has_sub = items.iter().any(|i| matches!(i.kind, ItemKind::Sub(_)));
    let label = items
        .iter()
        .map(|i| text::width(text::SIZE_MENU, &i.label))
        .max()
        .unwrap_or(0);
    let extra = if has_sub { ARROW_W } else { 0 };
    (CHECK_W + label + ITEM_PAD * 2 + extra).max(MIN_W)
}

fn menu_height(items: &[Item]) -> usize {
    items.iter().map(|i| item_height(&i.kind)).sum::<usize>() + 2
}

fn layout_items(items: &[Item], frame: Rect) -> Vec<Rect> {
    let mut y = frame.y + 1;
    items
        .iter()
        .map(|item| {
            let h = item_height(&item.kind);
            let rect = if y >= frame.bottom() {
                Rect::default()
            } else {
                let clipped = h.min(frame.bottom() - y);
                Rect::new(frame.x, y, frame.w, clipped)
            };
            y = (y + h).min(frame.bottom());
            rect
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ContextMenu {
    pub open: bool,
    pub pos: (usize, usize),
    pub items: Vec<Item>,
    pub open_sub: Option<usize>,
}

impl ContextMenu {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.open_sub = None;
    }

    /// Open at `pos` (cursor position) with items built from `state`.
    pub(crate) fn open_at(&mut self, pos: (usize, usize), state: &ContextState) {
        self.items = build_items(state);
        self.pos = pos;
        self.open = true;
        self.open_sub = None;
    }

    /// Right click: opens at `pos` when closed, dismisses when already open.
    pub(crate) fn right_click(&mut self, pos: (usize, usize), state: &ContextState) {
        if self.open {
            self.close();
        } else {
            self.open_at(pos, state);
        }
    }

    /// Menu frame clamped so it stays inside the window.
    pub(crate) fn rect(&self, width: usize, height: usize) -> Option<Rect> {
        if !self.open || width == 0 || height == 0 || self.items.is_empty() {
            return None;
        }
        let w = menu_width(&self.items).min(width);
        let h = menu_height(&self.items).min(height);
        if w == 0 || h == 0 {
            return None;
        }
        let x = self.pos.0.min(width.saturating_sub(w));
        let y = self.pos.1.min(height.saturating_sub(h));
        Some(Rect::new(x, y, w, h))
    }

    pub(crate) fn item_rects(&self, width: usize, height: usize) -> Vec<Rect> {
        let Some(frame) = self.rect(width, height) else {
            return Vec::new();
        };
        layout_items(&self.items, frame)
    }

    fn sub_items(&self, index: usize) -> Option<&[Item]> {
        match &self.items.get(index)?.kind {
            ItemKind::Sub(items) => Some(items),
            _ => None,
        }
    }

    /// Open submenu frame and its parent index. Opens to the right of the
    /// parent row and flips to the left when there is no room.
    pub(crate) fn sub_rect(&self, width: usize, height: usize) -> Option<(usize, Rect)> {
        let index = self.open_sub?;
        let items = self.sub_items(index)?;
        if items.is_empty() || width == 0 || height == 0 {
            return None;
        }
        let parent = *self.item_rects(width, height).get(index)?;
        if parent.h == 0 {
            return None;
        }
        let w = menu_width(items).min(width);
        let h = menu_height(items).min(height);
        if w == 0 || h == 0 {
            return None;
        }
        let x = if parent.right() + w <= width {
            parent.right()
        } else if parent.x >= w {
            parent.x - w
        } else {
            width.saturating_sub(w)
        };
        let y = parent.y.min(height.saturating_sub(h));
        Some((index, Rect::new(x, y, w, h)))
    }

    pub(crate) fn sub_item_rects(&self, width: usize, height: usize) -> Vec<Rect> {
        let Some((index, frame)) = self.sub_rect(width, height) else {
            return Vec::new();
        };
        let Some(items) = self.sub_items(index) else {
            return Vec::new();
        };
        layout_items(items, frame)
    }

    /// Hovered top-level item index (skips separators and disabled rows).
    pub(crate) fn hover_index(&self, width: usize, height: usize, x: f64, y: f64) -> Option<usize> {
        self.items
            .iter()
            .zip(self.item_rects(width, height))
            .position(|(item, rect)| hoverable(&item.kind) && rect.h > 0 && rect.contains(x, y))
    }

    /// Hovered submenu item index, when a submenu is open.
    pub(crate) fn sub_hover_index(
        &self,
        width: usize,
        height: usize,
        x: f64,
        y: f64,
    ) -> Option<usize> {
        let (index, _) = self.sub_rect(width, height)?;
        let items = self.sub_items(index)?;
        items
            .iter()
            .zip(self.sub_item_rects(width, height))
            .position(|(item, rect)| hoverable(&item.kind) && rect.h > 0 && rect.contains(x, y))
    }

    /// Hover while open: with a submenu showing, moving over another submenu
    /// parent switches to it and moving over anything else closes it.
    pub(crate) fn hover(&mut self, width: usize, height: usize, x: f64, y: f64) {
        if !self.open || self.open_sub.is_none() {
            return;
        }
        if let Some((_, frame)) = self.sub_rect(width, height) {
            if frame.contains(x, y) {
                return;
            }
        }
        self.open_sub = self
            .hover_index(width, height, x, y)
            .filter(|&index| self.sub_items(index).is_some());
    }

    /// Left click at `(x, y)`. Runs an item (returning its action and closing
    /// everything), opens a submenu parent, keeps the menu on separators and
    /// disabled rows, and dismisses on a click outside.
    pub(crate) fn press(&mut self, width: usize, height: usize, x: f64, y: f64) -> Option<Action> {
        if !self.open {
            return None;
        }
        // The submenu is drawn over the main menu, so it is hit-tested first.
        if let Some((sub_index, frame)) = self.sub_rect(width, height) {
            if frame.contains(x, y) {
                let items = self.sub_items(sub_index)?;
                let rects = self.sub_item_rects(width, height);
                for (item, rect) in items.iter().zip(rects) {
                    if rect.h > 0 && rect.contains(x, y) {
                        if let Some(action) = item_action(&item.kind) {
                            self.close();
                            return Some(action);
                        }
                        return None;
                    }
                }
                return None;
            }
        }
        for (index, (item, rect)) in self
            .items
            .iter()
            .zip(self.item_rects(width, height))
            .enumerate()
        {
            if rect.h == 0 || !rect.contains(x, y) {
                continue;
            }
            match &item.kind {
                ItemKind::Action(action) | ItemKind::Checked(action, _) => {
                    let action = *action;
                    self.close();
                    return Some(action);
                }
                ItemKind::Sub(_) => {
                    self.open_sub = Some(index);
                    return None;
                }
                ItemKind::Separator | ItemKind::Disabled => return None,
            }
        }
        self.close();
        None
    }

    /// Esc: dismisses everything; returns true when the menu was open.
    pub(crate) fn escape(&mut self) -> bool {
        let was_open = self.open;
        self.close();
        was_open
    }
}

fn draw_frame(canvas: &mut Canvas<'_>, frame: Rect) {
    if frame.w == 0 || frame.h == 0 {
        return;
    }
    canvas.fill(frame.x, frame.y, frame.w, frame.h, DROPDOWN_BG());
    canvas.fill(frame.x, frame.y, frame.w, 1, DROPDOWN_BORDER());
    canvas.fill(frame.x, frame.bottom() - 1, frame.w, 1, DROPDOWN_BORDER());
    canvas.fill(frame.x, frame.y, 1, frame.h, DROPDOWN_BORDER());
    canvas.fill(frame.right() - 1, frame.y, 1, frame.h, DROPDOWN_BORDER());
}

fn draw_check(canvas: &mut Canvas<'_>, x: usize, y: usize, color: u32) {
    // Check mark: short down stroke meeting a longer up stroke.
    canvas.fill(x, y + 2, 2, 2, color);
    canvas.fill(x + 2, y + 3, 2, 2, color);
    canvas.fill(x + 4, y + 4, 2, 2, color);
    canvas.fill(x + 4, y + 2, 2, 2, color);
    canvas.fill(x + 6, y + 1, 2, 2, color);
    canvas.fill(x + 8, y, 2, 2, color);
}

fn draw_arrow(canvas: &mut Canvas<'_>, x: usize, y: usize, color: u32) {
    // Right-pointing triangle, one pixel of padding inside its 12 px column.
    for (dy, w) in [1usize, 2, 3, 4, 3, 2, 1].into_iter().enumerate() {
        canvas.fill(x + 2, y + dy, w, 1, color);
    }
}

fn draw_row(canvas: &mut Canvas<'_>, item: &Item, rect: Rect, highlighted: bool) {
    if rect.h == 0 || rect.w == 0 {
        return;
    }
    if matches!(item.kind, ItemKind::Separator) {
        let y = rect.y + rect.h / 2;
        canvas.fill(rect.x + 6, y, rect.w.saturating_sub(12), 1, BORDER());
        return;
    }
    let disabled = matches!(item.kind, ItemKind::Disabled);
    let color = if highlighted {
        WHITE()
    } else if disabled {
        DISABLED_TEXT
    } else {
        TEXT()
    };
    if highlighted {
        canvas.fill(
            rect.x + 1,
            rect.y,
            rect.w.saturating_sub(2),
            rect.h,
            ACCENT(),
        );
    }
    let size = text::SIZE_MENU;
    let ty = text::center_y(rect.y, rect.h, size);
    let mark_y = rect.y + rect.h.saturating_sub(8) / 2;
    if let ItemKind::Checked(_, true) = item.kind {
        draw_check(canvas, rect.x + 4, mark_y, color);
    }
    let arrow = matches!(item.kind, ItemKind::Sub(_));
    let text_x = rect.x + CHECK_W + ITEM_PAD / 2;
    let right_pad = ITEM_PAD / 2 + if arrow { ARROW_W } else { 0 };
    let max_px = (rect.right().saturating_sub(text_x)).saturating_sub(right_pad);
    let label = text::fit(&item.label, max_px, size);
    text::draw(canvas, text_x, ty, size, color, &label);
    if arrow {
        draw_arrow(
            canvas,
            rect.right().saturating_sub(ARROW_W + 2),
            mark_y,
            color,
        );
    }
}

/// Draw the open context menu (main frame then submenu) over `canvas`.
pub(crate) fn draw(canvas: &mut Canvas<'_>, menu: &ContextMenu, cursor: Option<(f64, f64)>) {
    if !menu.open {
        return;
    }
    let (width, height) = (canvas.width, canvas.height);
    let Some(frame) = menu.rect(width, height) else {
        return;
    };
    draw_frame(canvas, frame);
    let hover = cursor.and_then(|(x, y)| menu.hover_index(width, height, x, y));
    for (index, (item, rect)) in menu
        .items
        .iter()
        .zip(menu.item_rects(width, height))
        .enumerate()
    {
        let highlighted = hover == Some(index) || menu.open_sub == Some(index);
        draw_row(
            canvas,
            item,
            rect,
            highlighted && !matches!(item.kind, ItemKind::Disabled),
        );
    }
    if let Some((sub_index, sub_frame)) = menu.sub_rect(width, height) {
        draw_frame(canvas, sub_frame);
        let Some(items) = menu.sub_items(sub_index) else {
            return;
        };
        let sub_hover = cursor.and_then(|(x, y)| menu.sub_hover_index(width, height, x, y));
        for (index, (item, rect)) in items
            .iter()
            .zip(menu.sub_item_rects(width, height))
            .enumerate()
        {
            let highlighted = sub_hover == Some(index);
            draw_row(
                canvas,
                item,
                rect,
                highlighted && !matches!(item.kind, ItemKind::Disabled),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> ContextState {
        ContextState {
            playing: false,
            speed: 1.0,
            fill: false,
            subtitles: true,
            muted: false,
            playlist: false,
            always_on_top: false,
            fullscreen: false,
        }
    }

    fn center(rect: Rect) -> (f64, f64) {
        (
            rect.x as f64 + rect.w as f64 / 2.0,
            rect.y as f64 + rect.h as f64 / 2.0,
        )
    }

    fn opened(pos: (usize, usize), state: &ContextState) -> ContextMenu {
        let mut menu = ContextMenu::default();
        menu.open_at(pos, state);
        menu
    }

    fn sub_of(menu: &ContextMenu, top: usize) -> &[Item] {
        match &menu.items[top].kind {
            ItemKind::Sub(items) => items,
            other => panic!("item {top} is not a submenu: {other:?}"),
        }
    }

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn opens_at_cursor_and_closes() {
        let mut menu = ContextMenu::default();
        assert!(!menu.is_open());
        assert_eq!(menu.rect(800, 600), None);
        assert!(menu.item_rects(800, 600).is_empty());

        menu.open_at((100, 80), &state());
        assert!(menu.is_open());
        assert_eq!(menu.pos, (100, 80));
        assert_eq!(menu.open_sub, None);
        assert_eq!(menu.items.len(), 13);
        let frame = menu.rect(800, 600).unwrap();
        assert_eq!((frame.x, frame.y), (100, 80));

        menu.close();
        assert!(!menu.is_open());
        assert_eq!(menu.open_sub, None);
        assert_eq!(menu.rect(800, 600), None);
    }

    #[test]
    fn top_level_items_are_in_classic_order() {
        let menu = opened((40, 40), &state());
        assert_eq!(
            labels(&menu.items),
            [
                "Play",
                "Stop",
                "|< Previous",
                "Next >|",
                "",
                "Playback Speed",
                "Video Size / Aspect",
                "Subtitles",
                "Audio",
                "View",
                "Options...",
                "Properties",
                "About",
            ]
        );
        assert_eq!(menu.items[4].kind, ItemKind::Separator);
        for (index, item) in menu.items.iter().enumerate().take(10).skip(5) {
            assert!(
                matches!(item.kind, ItemKind::Sub(_)),
                "item {index} must be a submenu"
            );
        }
        assert_eq!(menu.items[0].kind, ItemKind::Action(Action::Play));
        assert_eq!(menu.items[1].kind, ItemKind::Action(Action::Stop));
        assert_eq!(menu.items[2].kind, ItemKind::Action(Action::PreviousTrack));
        assert_eq!(menu.items[3].kind, ItemKind::Action(Action::NextTrack));
        assert_eq!(menu.items[10].kind, ItemKind::Action(Action::OpenSettings));
        assert_eq!(
            menu.items[11].kind,
            ItemKind::Action(Action::OpenProperties)
        );
        assert_eq!(menu.items[12].kind, ItemKind::Action(Action::OpenAbout));
    }

    #[test]
    fn play_pause_label_flips_with_state() {
        let paused = opened((0, 0), &state());
        assert_eq!(paused.items[0].label, "Play");
        assert_eq!(paused.items[0].kind, ItemKind::Action(Action::Play));

        let mut playing_state = state();
        playing_state.playing = true;
        let playing = opened((0, 0), &playing_state);
        assert_eq!(playing.items[0].label, "Pause");
        assert_eq!(playing.items[0].kind, ItemKind::Action(Action::Pause));
    }

    #[test]
    fn speed_submenu_lists_ladder_with_one_check() {
        let menu = opened((0, 0), &state());
        let speed = sub_of(&menu, 5);
        assert_eq!(
            labels(speed),
            ["0.25x", "0.50x", "0.75x", "1.00x", "1.25x", "1.50x", "2.00x", "4.00x"]
        );
        let checked: Vec<_> = speed
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::Checked(_, true)))
            .collect();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].label, "1.00x");
        for (item, (cents, _)) in speed.iter().zip(SPEED_STEPS) {
            assert_eq!(
                item.kind,
                ItemKind::Checked(Action::SetRate(cents), cents == 100)
            );
        }

        let mut fast = state();
        fast.speed = 2.0;
        let menu = opened((0, 0), &fast);
        let speed = sub_of(&menu, 5);
        let checked: Vec<_> = speed
            .iter()
            .filter(|i| matches!(i.kind, ItemKind::Checked(_, true)))
            .map(|i| i.label.as_str())
            .collect();
        assert_eq!(checked, ["2.00x"]);
    }

    #[test]
    fn video_size_submenu_marks_working_modes_and_disables_the_rest() {
        let menu = opened((0, 0), &state());
        let size = sub_of(&menu, 6);
        assert_eq!(
            labels(size),
            ["Auto-fit to window", "Fill", "50 %", "100 %", "200 %"]
        );
        assert_eq!(size[0].kind, ItemKind::Checked(Action::VideoAutoFit, true));
        assert_eq!(size[1].kind, ItemKind::Checked(Action::VideoFill, false));
        for item in &size[2..] {
            assert_eq!(item.kind, ItemKind::Disabled);
            assert_eq!(item_action(&item.kind), None);
        }

        let mut fill = state();
        fill.fill = true;
        let menu = opened((0, 0), &fill);
        let size = sub_of(&menu, 6);
        assert_eq!(size[0].kind, ItemKind::Checked(Action::VideoAutoFit, false));
        assert_eq!(size[1].kind, ItemKind::Checked(Action::VideoFill, true));
    }

    #[test]
    fn subtitles_audio_and_view_submenus_map_and_check_state() {
        let menu = opened((0, 0), &state());
        let subs = sub_of(&menu, 7);
        assert_eq!(
            labels(subs),
            [
                "Show subtitles [V]",
                "Next subtitle [C]",
                "Load subtitle..."
            ]
        );
        assert_eq!(
            subs[0].kind,
            ItemKind::Checked(Action::SubtitleToggle, true)
        );
        assert_eq!(subs[1].kind, ItemKind::Action(Action::SubtitleCycle));
        assert_eq!(subs[2].kind, ItemKind::Action(Action::SubtitleLoad));

        let audio = sub_of(&menu, 8);
        assert_eq!(labels(audio), ["Volume up", "Volume down", "Mute"]);
        assert_eq!(audio[0].kind, ItemKind::Action(Action::VolumeUp));
        assert_eq!(audio[1].kind, ItemKind::Action(Action::VolumeDown));
        assert_eq!(audio[2].kind, ItemKind::Checked(Action::ToggleMute, false));

        let view = sub_of(&menu, 9);
        assert_eq!(
            labels(view),
            ["Playlist [L]", "Always on top", "Fullscreen [F]"]
        );
        assert_eq!(
            view[0].kind,
            ItemKind::Checked(Action::TogglePlaylist, false)
        );
        assert_eq!(view[1].kind, ItemKind::Checked(Action::ToggleOnTop, false));
        assert_eq!(
            view[2].kind,
            ItemKind::Checked(Action::ToggleFullscreen, false)
        );

        let toggled = ContextState {
            subtitles: false,
            muted: true,
            playlist: true,
            always_on_top: true,
            fullscreen: true,
            ..state()
        };
        let menu = opened((0, 0), &toggled);
        assert_eq!(
            sub_of(&menu, 7)[0].kind,
            ItemKind::Checked(Action::SubtitleToggle, false)
        );
        assert_eq!(
            sub_of(&menu, 8)[2].kind,
            ItemKind::Checked(Action::ToggleMute, true)
        );
        assert_eq!(
            sub_of(&menu, 9)[0].kind,
            ItemKind::Checked(Action::TogglePlaylist, true)
        );
        assert_eq!(
            sub_of(&menu, 9)[1].kind,
            ItemKind::Checked(Action::ToggleOnTop, true)
        );
        assert_eq!(
            sub_of(&menu, 9)[2].kind,
            ItemKind::Checked(Action::ToggleFullscreen, true)
        );
    }

    #[test]
    fn every_non_disabled_item_maps_to_a_known_action() {
        let menu = opened((0, 0), &state());
        // Top-level: actions, separator/submenu parents map to None.
        assert_eq!(
            menu.items
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::Play),
                Some(Action::Stop),
                Some(Action::PreviousTrack),
                Some(Action::NextTrack),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(Action::OpenSettings),
                Some(Action::OpenProperties),
                Some(Action::OpenAbout),
            ]
        );
        assert_eq!(
            sub_of(&menu, 5)
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::SetRate(25)),
                Some(Action::SetRate(50)),
                Some(Action::SetRate(75)),
                Some(Action::SetRate(100)),
                Some(Action::SetRate(125)),
                Some(Action::SetRate(150)),
                Some(Action::SetRate(200)),
                Some(Action::SetRate(400)),
            ]
        );
        assert_eq!(
            sub_of(&menu, 6)
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::VideoAutoFit),
                Some(Action::VideoFill),
                None,
                None,
                None,
            ]
        );
        assert_eq!(
            sub_of(&menu, 7)
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::SubtitleToggle),
                Some(Action::SubtitleCycle),
                Some(Action::SubtitleLoad),
            ]
        );
        assert_eq!(
            sub_of(&menu, 8)
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::VolumeUp),
                Some(Action::VolumeDown),
                Some(Action::ToggleMute),
            ]
        );
        assert_eq!(
            sub_of(&menu, 9)
                .iter()
                .map(|i| item_action(&i.kind))
                .collect::<Vec<_>>(),
            [
                Some(Action::TogglePlaylist),
                Some(Action::ToggleOnTop),
                Some(Action::ToggleFullscreen),
            ]
        );
        // Nothing non-disabled is action-less except separators and parents.
        for item in &menu.items {
            let inert = matches!(
                item.kind,
                ItemKind::Separator | ItemKind::Disabled | ItemKind::Sub(_)
            );
            assert_eq!(item_action(&item.kind).is_none(), inert, "{}", item.label);
        }
        for top in 5..=9 {
            for item in sub_of(&menu, top) {
                if matches!(item.kind, ItemKind::Disabled) {
                    assert!(item_action(&item.kind).is_none());
                } else {
                    assert!(
                        item_action(&item.kind).is_some(),
                        "submenu item {} has no action",
                        item.label
                    );
                }
            }
        }
    }

    #[test]
    fn hover_index_skips_separators_and_disabled_rows() {
        let menu = opened((50, 50), &state());
        let (w, h) = (1000, 800);
        assert_eq!(hover_index_of(&menu, w, h, 1.0, 1.0), None);
        let rects = menu.item_rects(w, h);
        assert_eq!(rects.len(), menu.items.len());
        for (index, rect) in rects.iter().enumerate() {
            let (x, y) = center(*rect);
            let expected = if index == 4 { None } else { Some(index) };
            assert_eq!(
                menu.hover_index(w, h, x, y),
                expected,
                "item {index} ({:?})",
                menu.items[index].label
            );
            let _ = (x, y);
        }
        // Hovering the separator row itself never highlights an item.
        let sep = rects[4];
        assert_eq!(
            menu.hover_index(w, h, sep.x as f64 + 4.0, center(sep).1),
            None
        );
        // Just below the last item is outside.
        let bottom = menu.rect(w, h).unwrap().bottom();
        assert_eq!(menu.hover_index(w, h, 60.0, bottom as f64 + 5.0), None);
    }

    fn hover_index_of(menu: &ContextMenu, w: usize, h: usize, x: f64, y: f64) -> Option<usize> {
        menu.hover_index(w, h, x, y)
    }

    #[test]
    fn clicking_a_submenu_parent_opens_it_to_the_right() {
        let mut menu = opened((100, 80), &state());
        let (w, h) = (900, 700);
        let rects = menu.item_rects(w, h);
        let parent = rects[5];
        let (x, y) = center(parent);
        assert_eq!(menu.press(w, h, x, y), None);
        assert_eq!(menu.open_sub, Some(5));
        assert!(menu.is_open());
        let (index, sub) = menu.sub_rect(w, h).unwrap();
        assert_eq!(index, 5);
        assert_eq!(
            sub.x,
            parent.right(),
            "submenu opens to the right of parent"
        );
        assert_eq!(sub.y, parent.y.min(h.saturating_sub(sub.h)));
        // Submenu item rects are inside its frame and aligned with its items.
        let sub_rects = menu.sub_item_rects(w, h);
        assert_eq!(sub_rects.len(), 8);
        for r in &sub_rects {
            assert!(r.x >= sub.x && r.right() <= sub.right());
            assert!(r.y >= sub.y && r.bottom() <= sub.bottom());
        }
    }

    #[test]
    fn submenu_flips_left_when_there_is_no_room_on_the_right() {
        let (w, h) = (320, 200);
        let mut menu = opened((200, 10), &state());
        let rects = menu.item_rects(w, h);
        let parent = rects[5];
        let (x, y) = center(parent);
        menu.press(w, h, x, y);
        assert_eq!(menu.open_sub, Some(5));
        let (_, sub) = menu.sub_rect(w, h).unwrap();
        assert!(
            sub.x < parent.x,
            "submenu should flip left: sub={sub:?} parent={parent:?}"
        );
        assert!(sub.right() <= w && sub.bottom() <= h);
        assert_eq!(sub.right(), parent.x);
    }

    #[test]
    fn menu_and_submenu_stay_inside_a_small_window() {
        let (w, h) = (320, 200);
        for pos in [(0, 0), (10, 10), (100, 50), (315, 195), (900, 900)] {
            let mut menu = opened(pos, &state());
            let frame = menu.rect(w, h).unwrap();
            assert!(frame.x + frame.w <= w, "{pos:?}: frame overflow");
            assert!(frame.y + frame.h <= h, "{pos:?}: frame overflow");
            for rect in menu.item_rects(w, h) {
                assert!(
                    rect.right() <= w && rect.bottom() <= h,
                    "{pos:?}: item overflow"
                );
            }
            for top in 5..=9 {
                let rects = menu.item_rects(w, h);
                if rects[top].h == 0 {
                    continue;
                }
                // A clamped submenu can overlay other main-menu rows, so
                // close the previous one before clicking the next parent.
                menu.open_sub = None;
                let (x, y) = center(rects[top]);
                menu.press(w, h, x, y);
                assert_eq!(menu.open_sub, Some(top), "{pos:?} parent {top}");
                let (_, sub) = menu.sub_rect(w, h).unwrap();
                assert!(sub.x + sub.w <= w, "{pos:?}: submenu overflow");
                assert!(sub.y + sub.h <= h, "{pos:?}: submenu overflow");
                for rect in menu.sub_item_rects(w, h) {
                    assert!(rect.right() <= w && rect.bottom() <= h);
                }
            }
        }
    }

    #[test]
    fn running_an_item_returns_its_action_and_closes_everything() {
        let mut menu = opened((60, 40), &state());
        let (w, h) = (900, 700);
        let rects = menu.item_rects(w, h);
        let (x, y) = center(rects[1]);
        assert_eq!(menu.press(w, h, x, y), Some(Action::Stop));
        assert!(!menu.is_open());
        assert_eq!(menu.open_sub, None);

        // Top-level Options/Properties/About map through as well.
        for (index, expected) in [
            (10, Action::OpenSettings),
            (11, Action::OpenProperties),
            (12, Action::OpenAbout),
        ] {
            menu.open_at((60, 40), &state());
            let (x, y) = center(rects[index]);
            assert_eq!(menu.press(w, h, x, y), Some(expected));
            assert!(!menu.is_open());
        }

        // Submenu item: Speed -> 0.50x.
        menu.open_at((60, 40), &state());
        let (x, y) = center(rects[5]);
        menu.press(w, h, x, y);
        let sub_rects = menu.sub_item_rects(w, h);
        let (x, y) = center(sub_rects[1]);
        assert_eq!(menu.press(w, h, x, y), Some(Action::SetRate(50)));
        assert!(!menu.is_open());
        assert_eq!(menu.open_sub, None);

        // Submenu item: Audio -> Mute.
        menu.open_at((60, 40), &state());
        menu.press(w, h, center(rects[8]).0, center(rects[8]).1);
        let sub_rects = menu.sub_item_rects(w, h);
        let (x, y) = center(sub_rects[2]);
        assert_eq!(menu.press(w, h, x, y), Some(Action::ToggleMute));
        assert!(!menu.is_open());
    }

    #[test]
    fn click_outside_escape_and_right_click_dismiss() {
        let (w, h) = (900, 700);
        let st = state();
        let mut menu = ContextMenu::default();

        // Right click opens, second right click dismisses.
        menu.right_click((60, 40), &st);
        assert!(menu.is_open());
        menu.right_click((400, 300), &st);
        assert!(!menu.is_open());

        // Click outside closes and consumes the click.
        menu.open_at((60, 40), &st);
        assert_eq!(menu.press(w, h, 850.0, 650.0), None);
        assert!(!menu.is_open());

        // A click on the submenu parent then outside also closes the submenu.
        menu.open_at((60, 40), &st);
        let rects = menu.item_rects(w, h);
        let (x, y) = center(rects[5]);
        menu.press(w, h, x, y);
        assert_eq!(menu.open_sub, Some(5));
        assert_eq!(menu.press(w, h, 850.0, 650.0), None);
        assert!(!menu.is_open());
        assert_eq!(menu.open_sub, None);

        // Esc closes; a second Esc reports nothing was open.
        menu.open_at((60, 40), &st);
        assert!(menu.escape());
        assert!(!menu.is_open());
        assert!(!menu.escape());

        // Press on a closed menu does nothing.
        assert_eq!(menu.press(w, h, 80.0, 50.0), None);
    }

    #[test]
    fn separators_and_disabled_rows_keep_the_menu_open() {
        let (w, h) = (900, 700);
        let mut menu = opened((60, 40), &state());
        let rects = menu.item_rects(w, h);
        let sep = rects[4];
        assert_eq!(menu.press(w, h, sep.x as f64 + 10.0, center(sep).1), None);
        assert!(menu.is_open(), "clicking a separator keeps the menu open");

        // Disabled row inside Video Size submenu: stays open, no action.
        let (x, y) = center(rects[6]);
        menu.press(w, h, x, y);
        assert_eq!(menu.open_sub, Some(6));
        let sub_rects = menu.sub_item_rects(w, h);
        for rect in sub_rects.iter().take(5).skip(2) {
            let (x, y) = center(*rect);
            assert_eq!(menu.press(w, h, x, y), None);
            assert!(menu.is_open(), "disabled row must keep the menu open");
            assert_eq!(menu.open_sub, Some(6));
        }
        assert_eq!(
            menu.sub_hover_index(w, h, center(sub_rects[2]).0, center(sub_rects[2]).1),
            None,
            "disabled rows are not hoverable"
        );
    }

    #[test]
    fn hover_switches_or_closes_the_open_submenu() {
        let (w, h) = (900, 700);
        let mut menu = opened((60, 40), &state());
        let rects = menu.item_rects(w, h);
        let speed = center(rects[5]);
        let audio = center(rects[8]);
        let stop = center(rects[1]);

        // Hover alone never opens a submenu.
        menu.hover(w, h, speed.0, speed.1);
        assert_eq!(menu.open_sub, None);

        menu.press(w, h, speed.0, speed.1);
        assert_eq!(menu.open_sub, Some(5));
        // Hovering inside the submenu keeps it open.
        let sub_rects = menu.sub_item_rects(w, h);
        let item = center(sub_rects[4]);
        menu.hover(w, h, item.0, item.1);
        assert_eq!(menu.open_sub, Some(5));
        assert_eq!(menu.sub_hover_index(w, h, item.0, item.1), Some(4));
        // Hovering another submenu parent switches to it.
        menu.hover(w, h, audio.0, audio.1);
        assert_eq!(menu.open_sub, Some(8));
        // Hovering a plain action closes the submenu.
        menu.hover(w, h, stop.0, stop.1);
        assert_eq!(menu.open_sub, None);
        assert!(menu.is_open());
    }

    #[test]
    fn draw_paints_the_menu_within_the_window() {
        let mut pixels = vec![0u32; 320 * 200];
        let menu = opened((10, 10), &state());
        let mut canvas = Canvas::new(&mut pixels, 320, 200);
        draw(&mut canvas, &menu, Some((20.0, 20.0)));
        assert!(pixels.iter().any(|&p| p != 0), "menu drew nothing");
        // Closing clears the drawn state so a redraw paints nothing.
        let mut blank = vec![0u32; 320 * 200];
        let closed = ContextMenu::default();
        let mut canvas = Canvas::new(&mut blank, 320, 200);
        draw(&mut canvas, &closed, None);
        assert!(blank.iter().all(|&p| p == 0));
    }
}
