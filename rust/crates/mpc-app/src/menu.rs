//! Menu bar: menu definitions, item -> `Action` mapping, dropdown geometry and
//! the pure open/switch/close state machine.

use crate::chrome::{
    Rect, ACCENT, BORDER, DROPDOWN_BG, DROPDOWN_BORDER, HOVER, MENU_BG, MENU_H, TEXT, WHITE,
};
use crate::font::{text_width, Canvas};

pub(crate) const ITEM_HEIGHT: usize = 22;
const SEPARATOR_HEIGHT: usize = 7;
const ITEM_PAD: usize = 10;
const TITLE_PAD_WIDE: usize = 8;
const TITLE_PAD_NARROW: usize = 4;
const DROPDOWN_MIN_W: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    OpenFile,
    OpenFolder,
    CloseFile,
    Exit,
    TogglePlaylist,
    ToggleFullscreen,
    ToggleOnTop,
    TogglePlay,
    Stop,
    SpeedUp,
    SpeedDown,
    SpeedReset,
    SeekRelative(i64),
    SubtitleToggle,
    SubtitleCycle,
    SubtitleLoad,
    OpenSettings,
    OpenAbout,
    ToggleMute,
    PreviousTrack,
    NextTrack,
}

pub(crate) struct MenuItem {
    pub label: &'static str,
    pub action: Option<Action>,
}

impl MenuItem {
    const fn item(label: &'static str, action: Action) -> Self {
        Self {
            label,
            action: Some(action),
        }
    }

    const fn sep() -> Self {
        Self {
            label: "",
            action: None,
        }
    }
}

pub(crate) struct Menu {
    pub title: &'static str,
    pub items: &'static [MenuItem],
}

pub(crate) const MENUS: &[Menu] = &[
    Menu {
        title: "File",
        items: &[
            MenuItem::item("Open file...", Action::OpenFile),
            MenuItem::item("Open folder...", Action::OpenFolder),
            MenuItem::sep(),
            MenuItem::item("Close", Action::CloseFile),
            MenuItem::item("Exit", Action::Exit),
        ],
    },
    Menu {
        title: "View",
        items: &[
            MenuItem::item("Playlist", Action::TogglePlaylist),
            MenuItem::item("Fullscreen", Action::ToggleFullscreen),
            MenuItem::item("Always on top", Action::ToggleOnTop),
        ],
    },
    Menu {
        title: "Play",
        items: &[
            MenuItem::item("Play / Pause", Action::TogglePlay),
            MenuItem::item("Stop", Action::Stop),
            MenuItem::sep(),
            MenuItem::item("Speed up", Action::SpeedUp),
            MenuItem::item("Speed down", Action::SpeedDown),
            MenuItem::item("Speed reset", Action::SpeedReset),
        ],
    },
    Menu {
        title: "Navigate",
        items: &[
            MenuItem::item("Back 5 s", Action::SeekRelative(-5_000)),
            MenuItem::item("Forward 5 s", Action::SeekRelative(5_000)),
            MenuItem::sep(),
            MenuItem::item("Back 30 s", Action::SeekRelative(-30_000)),
            MenuItem::item("Forward 30 s", Action::SeekRelative(30_000)),
        ],
    },
    Menu {
        title: "Subtitle",
        items: &[
            MenuItem::item("Toggle (V)", Action::SubtitleToggle),
            MenuItem::item("Cycle (C)", Action::SubtitleCycle),
            MenuItem::sep(),
            MenuItem::item("Load subtitle file...", Action::SubtitleLoad),
        ],
    },
    Menu {
        title: "Options",
        items: &[MenuItem::item("Settings...", Action::OpenSettings)],
    },
    Menu {
        title: "Help",
        items: &[MenuItem::item("About", Action::OpenAbout)],
    },
];

fn title_pad(width: usize) -> usize {
    let text: usize = MENUS
        .iter()
        .map(|menu| text_width(menu.title, 1))
        .sum::<usize>();
    if text + MENUS.len() * TITLE_PAD_WIDE * 2 <= width {
        TITLE_PAD_WIDE
    } else {
        TITLE_PAD_NARROW
    }
}

/// Rectangle of every menu title in the top bar, in order.
pub(crate) fn title_rects(width: usize) -> Vec<Rect> {
    let pad = title_pad(width);
    let mut x = 0usize;
    MENUS
        .iter()
        .map(|menu| {
            let w = text_width(menu.title, 1) + pad * 2;
            let visible = w.min(width.saturating_sub(x));
            let rect = Rect::new(x, 0, visible, MENU_H);
            x = (x + w).min(width);
            rect
        })
        .collect()
}

pub(crate) fn title_at(width: usize, x: f64, y: f64) -> Option<usize> {
    if y < 0.0 || y >= MENU_H as f64 {
        return None;
    }
    title_rects(width)
        .iter()
        .position(|rect| rect.contains(x, y))
}

pub(crate) fn dropdown_width(index: usize) -> usize {
    let Some(menu) = MENUS.get(index) else {
        return 0;
    };
    menu.items
        .iter()
        .filter(|item| item.action.is_some())
        .map(|item| text_width(item.label, 1) + ITEM_PAD * 2)
        .max()
        .unwrap_or(0)
        .max(DROPDOWN_MIN_W)
}

fn dropdown_full_height(index: usize) -> usize {
    let body: usize = MENUS[index]
        .items
        .iter()
        .map(|item| {
            if item.action.is_some() {
                ITEM_HEIGHT
            } else {
                SEPARATOR_HEIGHT
            }
        })
        .sum();
    body + 2
}

/// Dropdown rectangle for menu `index`, clipped to the window.
pub(crate) fn dropdown_rect(index: usize, width: usize, height: usize) -> Option<Rect> {
    if index >= MENUS.len() || width == 0 || height <= MENU_H {
        return None;
    }
    let widths = title_rects(width);
    let anchor_x = widths.get(index).map_or(0, |r| r.x);
    let mut w = dropdown_width(index);
    if w > width {
        w = width;
    }
    let mut x = anchor_x;
    if x + w > width {
        x = width.saturating_sub(w);
    }
    let h = dropdown_full_height(index).min(height - MENU_H);
    (w >= 40 && h > 0).then(|| Rect::new(x, MENU_H, w, h))
}

/// Rectangles for every item of menu `index` (separators included). Items
/// clipped out by the window bottom come back as empty rectangles.
pub(crate) fn item_rects(index: usize, width: usize, height: usize) -> Vec<Rect> {
    let Some(drop) = dropdown_rect(index, width, height) else {
        return Vec::new();
    };
    if index >= MENUS.len() {
        return Vec::new();
    }
    let mut y = drop.y + 1;
    MENUS[index]
        .items
        .iter()
        .map(|item| {
            let h = if item.action.is_some() {
                ITEM_HEIGHT
            } else {
                SEPARATOR_HEIGHT
            };
            let rect = if y >= drop.bottom() {
                Rect::default()
            } else {
                let h = h.min(drop.bottom() - y);
                Rect::new(drop.x, y, drop.w, h)
            };
            y = (y + h).min(drop.bottom());
            rect
        })
        .collect()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MenuState {
    open: Option<usize>,
}

impl MenuState {
    #[cfg(test)]
    pub(crate) fn open_index(&self) -> Option<usize> {
        self.open
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(crate) fn close(&mut self) {
        self.open = None;
    }

    /// Clicking a title toggles its dropdown; clicking another title while
    /// open switches to it.
    pub(crate) fn click_title(&mut self, index: usize) {
        if index >= MENUS.len() {
            return;
        }
        self.open = if self.open == Some(index) {
            None
        } else {
            Some(index)
        };
    }

    /// Hovering another title while a menu is open switches the dropdown.
    pub(crate) fn hover(&mut self, width: usize, x: f64, y: f64) {
        if self.open.is_none() {
            return;
        }
        if let Some(index) = title_at(width, x, y) {
            self.open = Some(index);
        }
    }

    /// Press at `(x, y)`: toggles/switches on the title bar, runs an item of
    /// the open dropdown, or closes the menu on a click elsewhere.
    pub(crate) fn press(&mut self, width: usize, height: usize, x: f64, y: f64) -> Option<Action> {
        if let Some(index) = title_at(width, x, y) {
            self.click_title(index);
            return None;
        }
        let index = self.open?;
        let rects = item_rects(index, width, height);
        for (item, rect) in MENUS[index].items.iter().zip(rects) {
            if rect.h > 0 && rect.contains(x, y) {
                if let Some(action) = item.action {
                    self.open = None;
                    return Some(action);
                }
                // Clicking a separator keeps the menu open.
                return None;
            }
        }
        self.open = None;
        None
    }

    /// Whether `(x, y)` is inside the open dropdown.
    pub(crate) fn contains(&self, width: usize, height: usize, x: f64, y: f64) -> bool {
        self.open
            .and_then(|index| dropdown_rect(index, width, height))
            .is_some_and(|rect| rect.contains(x, y))
    }

    /// Process a key press; returns true when the menu consumed it (closed).
    pub(crate) fn escape(&mut self) -> bool {
        let was_open = self.open.is_some();
        self.open = None;
        was_open
    }
}

fn separator_y(rect: Rect) -> usize {
    rect.y + rect.h / 2
}

pub(crate) fn draw_bar(canvas: &mut Canvas<'_>, state: &MenuState, cursor: Option<(f64, f64)>) {
    let width = canvas.width;
    if width == 0 || canvas.height < MENU_H {
        return;
    }
    canvas.fill(0, 0, width, MENU_H, MENU_BG);
    canvas.fill(0, MENU_H - 1, width, 1, BORDER);
    let rects = title_rects(width);
    for (index, menu) in MENUS.iter().enumerate() {
        let Some(rect) = rects.get(index).copied() else {
            continue;
        };
        if rect.w == 0 {
            continue;
        }
        let active = state.open == Some(index);
        let hovered = cursor.is_some_and(|(x, y)| !state.is_open() && rect.contains(x, y));
        if active {
            canvas.fill(rect.x, rect.y, rect.w, rect.h - 1, ACCENT);
        } else if hovered {
            canvas.fill(rect.x, rect.y, rect.w, rect.h - 1, HOVER);
        }
        let tw = text_width(menu.title, 1);
        let tx = rect.x + rect.w.saturating_sub(tw) / 2;
        let ty = (MENU_H - 7) / 2;
        canvas.text(tx, ty, menu.title, 1, if active { WHITE } else { TEXT });
    }
}

pub(crate) fn draw_dropdown(
    canvas: &mut Canvas<'_>,
    state: &MenuState,
    cursor: Option<(f64, f64)>,
) {
    let Some(index) = state.open else {
        return;
    };
    let Some(drop) = dropdown_rect(index, canvas.width, canvas.height) else {
        return;
    };
    canvas.fill(drop.x, drop.y, drop.w, drop.h, DROPDOWN_BG);
    canvas.fill(drop.x, drop.y, drop.w, 1, DROPDOWN_BORDER);
    canvas.fill(drop.x, drop.bottom() - 1, drop.w, 1, DROPDOWN_BORDER);
    canvas.fill(drop.x, drop.y, 1, drop.h, DROPDOWN_BORDER);
    canvas.fill(drop.right() - 1, drop.y, 1, drop.h, DROPDOWN_BORDER);
    let rects = item_rects(index, canvas.width, canvas.height);
    for (item, rect) in MENUS[index].items.iter().zip(rects) {
        if rect.h == 0 || rect.w == 0 {
            continue;
        }
        if item.action.is_none() {
            let y = separator_y(rect);
            canvas.fill(rect.x + 6, y, rect.w.saturating_sub(12), 1, BORDER);
            continue;
        }
        let hovered = cursor.is_some_and(|(x, y)| rect.contains(x, y));
        if hovered {
            canvas.fill(rect.x + 1, rect.y, rect.w.saturating_sub(2), rect.h, ACCENT);
        }
        let ty = rect.y + (ITEM_HEIGHT - 7) / 2;
        canvas.text(
            rect.x + ITEM_PAD,
            ty,
            item.label,
            1,
            if hovered { WHITE } else { TEXT },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_have_expected_titles_in_order() {
        let titles: Vec<&str> = MENUS.iter().map(|m| m.title).collect();
        assert_eq!(
            titles,
            ["File", "View", "Play", "Navigate", "Subtitle", "Options", "Help"]
        );
    }

    #[test]
    fn menu_items_map_to_actions() {
        let file: Vec<Option<Action>> = MENUS[0].items.iter().map(|i| i.action).collect();
        assert_eq!(
            file,
            [
                Some(Action::OpenFile),
                Some(Action::OpenFolder),
                None,
                Some(Action::CloseFile),
                Some(Action::Exit)
            ]
        );
        let view: Vec<Option<Action>> = MENUS[1].items.iter().map(|i| i.action).collect();
        assert_eq!(
            view,
            [
                Some(Action::TogglePlaylist),
                Some(Action::ToggleFullscreen),
                Some(Action::ToggleOnTop)
            ]
        );
        let play: Vec<Option<Action>> = MENUS[2].items.iter().map(|i| i.action).collect();
        assert_eq!(
            play,
            [
                Some(Action::TogglePlay),
                Some(Action::Stop),
                None,
                Some(Action::SpeedUp),
                Some(Action::SpeedDown),
                Some(Action::SpeedReset)
            ]
        );
        let nav: Vec<Option<Action>> = MENUS[3].items.iter().map(|i| i.action).collect();
        assert_eq!(
            nav,
            [
                Some(Action::SeekRelative(-5_000)),
                Some(Action::SeekRelative(5_000)),
                None,
                Some(Action::SeekRelative(-30_000)),
                Some(Action::SeekRelative(30_000))
            ]
        );
        let subs: Vec<Option<Action>> = MENUS[4].items.iter().map(|i| i.action).collect();
        assert_eq!(
            subs,
            [
                Some(Action::SubtitleToggle),
                Some(Action::SubtitleCycle),
                None,
                Some(Action::SubtitleLoad)
            ]
        );
        assert_eq!(MENUS[5].items[0].action, Some(Action::OpenSettings));
        assert_eq!(MENUS[6].items[0].action, Some(Action::OpenAbout));
    }

    #[test]
    fn menu_opens_switches_and_closes() {
        let mut menu = MenuState::default();
        let (w, h) = (1280, 720);
        let rects = title_rects(w);
        // Click "File" opens it.
        let file = rects[0];
        assert_eq!(menu.press(w, h, file.x as f64 + 2.0, 10.0), None);
        assert_eq!(menu.open_index(), Some(0));
        // Clicking "File" again closes it.
        menu.press(w, h, file.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), None);
        // Reopen, hover "Play" (2) switches.
        menu.press(w, h, file.x as f64 + 2.0, 10.0);
        let play = rects[2];
        menu.hover(w, play.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), Some(2));
        // Clicking a title while open switches to it.
        let help = rects[6];
        menu.press(w, h, help.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), Some(6));
        // Escape closes.
        assert!(menu.escape());
        assert!(!menu.escape());
        assert_eq!(menu.open_index(), None);
    }

    #[test]
    fn clicking_dropdown_item_returns_action_and_closes() {
        let mut menu = MenuState::default();
        let (w, h) = (1280, 720);
        menu.click_title(0);
        let rects = item_rects(0, w, h);
        let open_folder = rects[1];
        let x = open_folder.x as f64 + 4.0;
        let y = open_folder.y as f64 + 4.0;
        assert_eq!(menu.press(w, h, x, y), Some(Action::OpenFolder));
        assert_eq!(menu.open_index(), None);
        // Separator click keeps the menu open and yields nothing.
        menu.click_title(0);
        let sep = rects[2];
        let y = sep.y as f64 + (sep.h as f64) / 2.0;
        assert_eq!(menu.press(w, h, sep.x as f64 + 4.0, y), None);
        assert_eq!(menu.open_index(), Some(0));
        // Clicking elsewhere closes.
        assert_eq!(menu.press(w, h, 600.0, 400.0), None);
        assert_eq!(menu.open_index(), None);
    }

    #[test]
    fn dropdown_is_clamped_inside_small_windows() {
        for (w, h) in [(1280, 720), (640, 360), (320, 200), (280, 120)] {
            for index in 0..MENUS.len() {
                let rects = title_rects(w);
                assert!(
                    rects.iter().all(|r| r.right() <= w),
                    "{w}x{h} title overflow"
                );
                let Some(drop) = dropdown_rect(index, w, h) else {
                    continue;
                };
                assert!(drop.x + drop.w <= w, "{w}x{h} dropdown overflow");
                assert!(drop.bottom() <= h, "{w}x{h} dropdown too tall");
                assert!(drop.y >= MENU_H);
                for r in item_rects(index, w, h) {
                    assert!(r.right() <= w);
                    assert!(r.bottom() <= h);
                }
            }
        }
    }

    #[test]
    fn dropdown_stays_on_screen_for_rightmost_menu() {
        let (w, h) = (320, 200);
        let rects = title_rects(w);
        let help = rects[MENUS.len() - 1];
        let drop = dropdown_rect(MENUS.len() - 1, w, h).unwrap();
        assert!(drop.x <= help.x);
        assert!(drop.x + drop.w <= w);
    }

    #[test]
    fn menu_state_contains_dropdown_only_when_open() {
        let mut menu = MenuState::default();
        let (w, h) = (640, 360);
        let rects = item_rects(0, w, h);
        let y = rects[0].y as f64 + 4.0;
        let x = rects[0].x as f64 + 4.0;
        assert!(!menu.contains(w, h, x, y));
        menu.click_title(0);
        assert!(menu.contains(w, h, x, y));
    }

    #[test]
    fn title_rects_are_disjoint_and_ordered() {
        let rects = title_rects(1280);
        for pair in rects.windows(2) {
            assert!(pair[0].right() <= pair[1].x);
            assert!(!pair[0].contains(pair[1].x as f64 + 1.0, 1.0));
        }
        assert!(text_width("File", 1) > 0);
    }
}
