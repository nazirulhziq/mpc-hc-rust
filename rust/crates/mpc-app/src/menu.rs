//! Menu bar: menu definitions, item -> `Action` mapping, dropdown geometry and
//! the pure open/switch/close state machine.
//!
//! Menus are built per frame from the current favourites list (`menus`), so
//! the Favourites dropdown shows the saved entries in the same classic order:
//! File · View · Play · Navigate · Favourites · Subtitle · Options · Help.

use crate::chrome::{
    Rect, ACCENT, BORDER, DROPDOWN_BG, DROPDOWN_BORDER, HOVER, MENU_BG, MENU_H, TEXT, WHITE,
};
use crate::favourites::Favourite;
use crate::text::{self, Canvas};

pub(crate) const ITEM_HEIGHT: usize = 26;
const SEPARATOR_HEIGHT: usize = 8;
const ITEM_PAD: usize = 12;
const TITLE_PAD_WIDE: usize = 10;
const TITLE_PAD_NARROW: usize = 5;
const DROPDOWN_MIN_W: usize = 120;
const FAVOURITE_CHARS: usize = 42;
const DISABLED_TEXT: u32 = 0x8a8a8a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    OpenFile,
    OpenFolder,
    CloseFile,
    Exit,
    TogglePlaylist,
    ToggleFullscreen,
    ToggleOnTop,
    ToggleAutoFit,
    Play,
    TogglePlay,
    Pause,
    Stop,
    StepFrame,
    SpeedUp,
    SpeedDown,
    SpeedReset,
    SeekRelative(i64),
    FavouriteAdd,
    OpenFavourite(usize),
    FavouritesClear,
    SubtitleToggle,
    SubtitleCycle,
    SubtitleLoad,
    OpenSettings,
    OpenAbout,
    ToggleMute,
    PreviousTrack,
    NextTrack,
    /// Set playback speed to an absolute rate in hundredths (`100` = 1.00x).
    SetRate(u16),
    /// Volume up/down by one step (context-menu Audio submenu).
    VolumeUp,
    VolumeDown,
    /// Video sizing: auto-fit preserving aspect, or stretch to fill.
    VideoAutoFit,
    VideoFill,
    /// Media info panel (context-menu Properties).
    OpenProperties,
    /// Show / hide the status bar (`View → Status bar`).
    ToggleStatusBar,
    /// Pick a colour theme by index into `theme::Theme::ALL`.
    SetTheme(u8),
    /// Check GitHub for a newer release right now.
    CheckUpdate,
    /// Resize the window to a percentage of the video's native size.
    Zoom(u16),
}

pub(crate) struct MenuItem {
    pub label: String,
    pub action: Option<Action>,
    /// A disabled row: full item height, drawn dimmed, clicks do nothing.
    /// Separators are `action: None` with `disabled: false`.
    pub disabled: bool,
}

impl MenuItem {
    fn item(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            action: Some(action),
            disabled: false,
        }
    }

    fn disabled(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: None,
            disabled: true,
        }
    }

    fn sep() -> Self {
        Self {
            label: String::new(),
            action: None,
            disabled: false,
        }
    }

    fn is_separator(&self) -> bool {
        self.action.is_none() && !self.disabled
    }
}

pub(crate) struct Menu {
    pub title: &'static str,
    /// Compressed title used when the full row does not fit the window width.
    pub short: &'static str,
    pub items: Vec<MenuItem>,
}

fn favourite_label(name: &str) -> String {
    let count = name.chars().count();
    if count <= FAVOURITE_CHARS {
        return name.to_string();
    }
    let mut out: String = name.chars().take(FAVOURITE_CHARS - 2).collect();
    out.push_str("..");
    out
}

/// Build every menu of the bar from the current favourites list.
pub(crate) fn menus(favourites: &[Favourite]) -> Vec<Menu> {
    let mut fav_items = vec![
        MenuItem::item("Add current file", Action::FavouriteAdd),
        MenuItem::sep(),
    ];
    if favourites.is_empty() {
        fav_items.push(MenuItem::disabled("No favourites"));
    } else {
        for (index, fav) in favourites.iter().enumerate() {
            fav_items.push(MenuItem::item(
                favourite_label(&fav.name),
                Action::OpenFavourite(index),
            ));
        }
    }
    fav_items.push(MenuItem::sep());
    fav_items.push(MenuItem::item("Remove all...", Action::FavouritesClear));

    vec![
        Menu {
            title: "File",
            short: "File",
            items: vec![
                MenuItem::item("Open file...", Action::OpenFile),
                MenuItem::item("Open folder...", Action::OpenFolder),
                MenuItem::sep(),
                MenuItem::item("Properties", Action::OpenProperties),
                MenuItem::item("Close", Action::CloseFile),
                MenuItem::item("Exit", Action::Exit),
            ],
        },
        Menu {
            title: "View",
            short: "View",
            items: vec![
                MenuItem::item("Status bar", Action::ToggleStatusBar),
                MenuItem::item("Playlist", Action::TogglePlaylist),
                MenuItem::sep(),
                MenuItem::item("Fullscreen", Action::ToggleFullscreen),
                MenuItem::item("Always on top", Action::ToggleOnTop),
                MenuItem::sep(),
                MenuItem::item("Auto-fit window to video", Action::ToggleAutoFit),
                MenuItem::item("Stretch to window", Action::VideoFill),
                MenuItem::sep(),
                MenuItem::item("Half size", Action::Zoom(50)),
                MenuItem::item("Normal size", Action::Zoom(100)),
                MenuItem::item("Double size", Action::Zoom(200)),
            ],
        },
        Menu {
            title: "Play",
            short: "Play",
            items: vec![
                MenuItem::item("Play", Action::Play),
                MenuItem::item("Pause", Action::Pause),
                MenuItem::item("Play / Pause", Action::TogglePlay),
                MenuItem::item("Stop", Action::Stop),
                MenuItem::item("Step frame", Action::StepFrame),
                MenuItem::sep(),
                MenuItem::item("Speed up", Action::SpeedUp),
                MenuItem::item("Speed down", Action::SpeedDown),
                MenuItem::item("Speed reset", Action::SpeedReset),
                MenuItem::sep(),
                MenuItem::item("Volume up", Action::VolumeUp),
                MenuItem::item("Volume down", Action::VolumeDown),
                MenuItem::item("Mute", Action::ToggleMute),
            ],
        },
        Menu {
            title: "Navigate",
            short: "Nav",
            items: vec![
                MenuItem::item("Back 5 s", Action::SeekRelative(-5_000)),
                MenuItem::item("Forward 5 s", Action::SeekRelative(5_000)),
                MenuItem::sep(),
                MenuItem::item("Back 10 s", Action::SeekRelative(-10_000)),
                MenuItem::item("Forward 10 s", Action::SeekRelative(10_000)),
                MenuItem::item("Back 30 s", Action::SeekRelative(-30_000)),
                MenuItem::item("Forward 30 s", Action::SeekRelative(30_000)),
                MenuItem::sep(),
                MenuItem::item("Previous file", Action::PreviousTrack),
                MenuItem::item("Next file", Action::NextTrack),
            ],
        },
        Menu {
            title: "Favourites",
            short: "Fav",
            items: fav_items,
        },
        Menu {
            title: "Subtitle",
            short: "Sub",
            items: vec![
                MenuItem::item("Toggle (V)", Action::SubtitleToggle),
                MenuItem::item("Cycle (C)", Action::SubtitleCycle),
                MenuItem::sep(),
                MenuItem::item("Load subtitle file...", Action::SubtitleLoad),
            ],
        },
        Menu {
            title: "Options",
            short: "Opt",
            items: vec![
                MenuItem::item("Settings...", Action::OpenSettings),
                MenuItem::item("Properties...", Action::OpenProperties),
                MenuItem::sep(),
                MenuItem::disabled("Theme"),
                MenuItem::item("Dark", Action::SetTheme(0)),
                MenuItem::item("Midnight", Action::SetTheme(1)),
                MenuItem::item("Light", Action::SetTheme(2)),
                MenuItem::item("Classic", Action::SetTheme(3)),
            ],
        },
        Menu {
            title: "Help",
            short: "Help",
            items: vec![
                MenuItem::item("About", Action::OpenAbout),
                MenuItem::item("Check for updates", Action::CheckUpdate),
            ],
        },
    ]
}

fn title_pad(menus: &[Menu], width: usize) -> usize {
    let text: usize = menus
        .iter()
        .map(|menu| text::width_semibold(text::SIZE_MENU, menu.title))
        .sum::<usize>();
    if text + menus.len() * TITLE_PAD_WIDE * 2 <= width {
        TITLE_PAD_WIDE
    } else {
        TITLE_PAD_NARROW
    }
}

/// Rectangle of every menu title in the top bar, in order.
/// True when the full menu titles do not fit `width` and the compact row is
/// used instead (File · View · Play · Nav · Fav · Sub · Opt · Help).
pub(crate) fn compact_titles(menus: &[Menu], width: usize) -> bool {
    let pad = title_pad(menus, width);
    let total: usize = menus
        .iter()
        .map(|m| text::width_semibold(text::SIZE_MENU, m.title) + pad * 2)
        .sum();
    total > width
}

fn menu_label(menu: &Menu, compact: bool) -> &'static str {
    if compact {
        menu.short
    } else {
        menu.title
    }
}

pub(crate) fn title_rects(menus: &[Menu], width: usize) -> Vec<Rect> {
    let compact = compact_titles(menus, width);
    let pad = title_pad(menus, width)
        .min(if compact { 7 } else { 12 })
        .max(2);
    let mut x = 0usize;
    menus
        .iter()
        .map(|menu| {
            let w = text::width_semibold(text::SIZE_MENU, menu_label(menu, compact)) + pad * 2;
            let visible = w.min(width.saturating_sub(x));
            let rect = Rect::new(x, 0, visible, MENU_H);
            x = (x + w).min(width);
            rect
        })
        .collect()
}

pub(crate) fn title_at(menus: &[Menu], width: usize, x: f64, y: f64) -> Option<usize> {
    if y < 0.0 || y >= MENU_H as f64 {
        return None;
    }
    title_rects(menus, width)
        .iter()
        .position(|rect| rect.contains(x, y))
}

pub(crate) fn dropdown_width(menus: &[Menu], index: usize) -> usize {
    let Some(menu) = menus.get(index) else {
        return 0;
    };
    menu.items
        .iter()
        .filter(|item| item.disabled || item.action.is_some())
        .map(|item| text::width(text::SIZE_PANEL, &item.label) + ITEM_PAD * 2)
        .max()
        .unwrap_or(0)
        .max(DROPDOWN_MIN_W)
}

fn item_height(item: &MenuItem) -> usize {
    if item.is_separator() {
        SEPARATOR_HEIGHT
    } else {
        ITEM_HEIGHT
    }
}

fn dropdown_full_height(menu: &Menu) -> usize {
    let body: usize = menu.items.iter().map(item_height).sum();
    body + 2
}

/// Dropdown rectangle for menu `index`, clipped to the window.
pub(crate) fn dropdown_rect(
    menus: &[Menu],
    index: usize,
    width: usize,
    height: usize,
) -> Option<Rect> {
    if index >= menus.len() || width == 0 || height <= MENU_H {
        return None;
    }
    let widths = title_rects(menus, width);
    let anchor_x = widths.get(index).map_or(0, |r| r.x);
    let mut w = dropdown_width(menus, index);
    if w > width {
        w = width;
    }
    let mut x = anchor_x;
    if x + w > width {
        x = width.saturating_sub(w);
    }
    let h = dropdown_full_height(&menus[index]).min(height - MENU_H);
    (w >= 40 && h > 0).then(|| Rect::new(x, MENU_H, w, h))
}

/// Rectangles for every item of menu `index` (separators included). Items
/// clipped out by the window bottom come back as empty rectangles.
pub(crate) fn item_rects(menus: &[Menu], index: usize, width: usize, height: usize) -> Vec<Rect> {
    let Some(drop) = dropdown_rect(menus, index, width, height) else {
        return Vec::new();
    };
    let Some(menu) = menus.get(index) else {
        return Vec::new();
    };
    let mut y = drop.y + 1;
    menu.items
        .iter()
        .map(|item| {
            let h = item_height(item);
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
    pub(crate) fn click_title(&mut self, menus: &[Menu], index: usize) {
        if index >= menus.len() {
            return;
        }
        self.open = if self.open == Some(index) {
            None
        } else {
            Some(index)
        };
    }

    /// Hovering another title while a menu is open switches the dropdown.
    pub(crate) fn hover(&mut self, menus: &[Menu], width: usize, x: f64, y: f64) {
        if self.open.is_none() {
            return;
        }
        if let Some(index) = title_at(menus, width, x, y) {
            self.open = Some(index);
        }
    }

    /// Press at `(x, y)`: toggles/switches on the title bar, runs an item of
    /// the open dropdown, or closes the menu on a click elsewhere.
    pub(crate) fn press(
        &mut self,
        menus: &[Menu],
        width: usize,
        height: usize,
        x: f64,
        y: f64,
    ) -> Option<Action> {
        if let Some(index) = title_at(menus, width, x, y) {
            self.click_title(menus, index);
            return None;
        }
        let index = self.open?;
        let rects = item_rects(menus, index, width, height);
        for (item, rect) in menus[index].items.iter().zip(rects) {
            if rect.h > 0 && rect.contains(x, y) {
                if let Some(action) = item.action {
                    self.open = None;
                    return Some(action);
                }
                // Clicking a separator or disabled row keeps the menu open.
                return None;
            }
        }
        self.open = None;
        None
    }

    /// Whether `(x, y)` is inside the open dropdown.
    #[cfg(test)]
    pub(crate) fn contains(
        &self,
        menus: &[Menu],
        width: usize,
        height: usize,
        x: f64,
        y: f64,
    ) -> bool {
        self.open
            .and_then(|index| dropdown_rect(menus, index, width, height))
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

pub(crate) fn draw_bar(
    canvas: &mut Canvas<'_>,
    menus: &[Menu],
    state: &MenuState,
    cursor: Option<(f64, f64)>,
) {
    let width = canvas.width;
    if width == 0 || canvas.height < MENU_H {
        return;
    }
    canvas.fill(0, 0, width, MENU_H, MENU_BG());
    canvas.fill(0, MENU_H - 1, width, 1, BORDER());
    let rects = title_rects(menus, width);
    let compact = compact_titles(menus, width);
    for (index, menu) in menus.iter().enumerate() {
        let Some(rect) = rects.get(index).copied() else {
            continue;
        };
        if rect.w == 0 {
            continue;
        }
        let active = state.open == Some(index);
        let hovered = cursor.is_some_and(|(x, y)| !state.is_open() && rect.contains(x, y));
        if active {
            canvas.fill(rect.x, rect.y, rect.w, rect.h - 1, ACCENT());
        } else if hovered {
            canvas.fill(rect.x, rect.y, rect.w, rect.h - 1, HOVER());
        }
        let label = menu_label(menu, compact);
        let tw = text::width_semibold(text::SIZE_MENU, label);
        let tx = rect.x + rect.w.saturating_sub(tw) / 2;
        let ty = text::center_y(0, MENU_H - 1, text::SIZE_MENU);
        text::draw_semibold(
            canvas,
            tx,
            ty,
            text::SIZE_MENU,
            if active { WHITE() } else { TEXT() },
            label,
        );
    }
}

pub(crate) fn draw_dropdown(
    canvas: &mut Canvas<'_>,
    menus: &[Menu],
    state: &MenuState,
    cursor: Option<(f64, f64)>,
) {
    let Some(index) = state.open else {
        return;
    };
    let Some(drop) = dropdown_rect(menus, index, canvas.width, canvas.height) else {
        return;
    };
    canvas.fill(drop.x, drop.y, drop.w, drop.h, DROPDOWN_BG());
    canvas.fill(drop.x, drop.y, drop.w, 1, DROPDOWN_BORDER());
    canvas.fill(drop.x, drop.bottom() - 1, drop.w, 1, DROPDOWN_BORDER());
    canvas.fill(drop.x, drop.y, 1, drop.h, DROPDOWN_BORDER());
    canvas.fill(drop.right() - 1, drop.y, 1, drop.h, DROPDOWN_BORDER());
    let rects = item_rects(menus, index, canvas.width, canvas.height);
    for (item, rect) in menus[index].items.iter().zip(rects) {
        if rect.h == 0 || rect.w == 0 {
            continue;
        }
        if item.is_separator() {
            let y = separator_y(rect);
            canvas.fill(rect.x + 6, y, rect.w.saturating_sub(12), 1, BORDER());
            continue;
        }
        let hovered = !item.disabled && cursor.is_some_and(|(x, y)| rect.contains(x, y));
        if hovered {
            canvas.fill(
                rect.x + 1,
                rect.y,
                rect.w.saturating_sub(2),
                rect.h,
                ACCENT(),
            );
        }
        let ty = text::center_y(rect.y, ITEM_HEIGHT, text::SIZE_PANEL);
        let color = if hovered {
            WHITE()
        } else if item.disabled {
            DISABLED_TEXT
        } else {
            TEXT()
        };
        text::draw_clipped(
            canvas,
            rect.x + ITEM_PAD,
            ty,
            text::SIZE_PANEL,
            color,
            &item.label,
            rect.w.saturating_sub(ITEM_PAD * 2),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fav(name: &str, path: &str) -> Favourite {
        Favourite {
            path: PathBuf::from(path),
            name: name.into(),
        }
    }

    fn titles(menus: &[Menu]) -> Vec<&'static str> {
        menus.iter().map(|m| m.title).collect()
    }

    fn actions(menu: &Menu) -> Vec<Option<Action>> {
        menu.items.iter().map(|i| i.action).collect()
    }

    #[test]
    fn menus_have_expected_titles_in_order() {
        let menus = menus(&[]);
        assert_eq!(
            titles(&menus),
            [
                "File",
                "View",
                "Play",
                "Navigate",
                "Favourites",
                "Subtitle",
                "Options",
                "Help"
            ]
        );
    }

    #[test]
    fn menu_items_map_to_actions() {
        let menus = menus(&[]);
        assert_eq!(
            actions(&menus[0]),
            [
                Some(Action::OpenFile),
                Some(Action::OpenFolder),
                None,
                Some(Action::OpenProperties),
                Some(Action::CloseFile),
                Some(Action::Exit)
            ]
        );
        assert_eq!(
            actions(&menus[1]),
            [
                Some(Action::ToggleStatusBar),
                Some(Action::TogglePlaylist),
                None,
                Some(Action::ToggleFullscreen),
                Some(Action::ToggleOnTop),
                None,
                Some(Action::ToggleAutoFit),
                Some(Action::VideoFill),
                None,
                Some(Action::Zoom(50)),
                Some(Action::Zoom(100)),
                Some(Action::Zoom(200))
            ]
        );
        assert_eq!(
            actions(&menus[2]),
            [
                Some(Action::Play),
                Some(Action::Pause),
                Some(Action::TogglePlay),
                Some(Action::Stop),
                Some(Action::StepFrame),
                None,
                Some(Action::SpeedUp),
                Some(Action::SpeedDown),
                Some(Action::SpeedReset),
                None,
                Some(Action::VolumeUp),
                Some(Action::VolumeDown),
                Some(Action::ToggleMute)
            ]
        );
        assert_eq!(
            actions(&menus[3]),
            [
                Some(Action::SeekRelative(-5_000)),
                Some(Action::SeekRelative(5_000)),
                None,
                Some(Action::SeekRelative(-10_000)),
                Some(Action::SeekRelative(10_000)),
                Some(Action::SeekRelative(-30_000)),
                Some(Action::SeekRelative(30_000)),
                None,
                Some(Action::PreviousTrack),
                Some(Action::NextTrack)
            ]
        );
        assert_eq!(
            actions(&menus[5]),
            [
                Some(Action::SubtitleToggle),
                Some(Action::SubtitleCycle),
                None,
                Some(Action::SubtitleLoad)
            ]
        );
        assert_eq!(menus[6].items[0].action, Some(Action::OpenSettings));
        assert_eq!(menus[7].items[0].action, Some(Action::OpenAbout));
    }

    #[test]
    fn favourites_menu_without_entries_shows_disabled_placeholder() {
        let menus = menus(&[]);
        let favs = &menus[4];
        assert_eq!(favs.title, "Favourites");
        assert_eq!(
            actions(favs),
            [
                Some(Action::FavouriteAdd),
                None,
                None,
                None,
                Some(Action::FavouritesClear)
            ]
        );
        assert!(favs.items[2].disabled, "empty state must be a disabled row");
        assert_eq!(favs.items[2].label, "No favourites");
        assert!(favs.items[1].is_separator());
        assert!(favs.items[3].is_separator());
    }

    #[test]
    fn favourites_menu_lists_saved_entries_in_order() {
        let items = vec![
            fav("First movie.mkv", "/media/First movie.mkv"),
            fav("second.mp4", "/media/second.mp4"),
        ];
        let menus = menus(&items);
        let favs = &menus[4];
        assert_eq!(
            actions(favs),
            [
                Some(Action::FavouriteAdd),
                None,
                Some(Action::OpenFavourite(0)),
                Some(Action::OpenFavourite(1)),
                None,
                Some(Action::FavouritesClear)
            ]
        );
        assert_eq!(favs.items[2].label, "First movie.mkv");
        assert_eq!(favs.items[3].label, "second.mp4");
        assert!(favs.items.iter().all(|i| !i.disabled));
    }

    #[test]
    fn long_favourite_names_are_shortened() {
        let long = "a".repeat(80);
        let menus = menus(&[fav(&long, "/x")]);
        let label = &menus[4].items[2].label;
        assert_eq!(label.chars().count(), FAVOURITE_CHARS);
        assert!(label.ends_with(".."));
    }

    #[test]
    fn menu_opens_switches_and_closes() {
        let menus = menus(&[]);
        let mut menu = MenuState::default();
        let (w, h) = (1280, 720);
        let rects = title_rects(&menus, w);
        // Click "File" opens it.
        let file = rects[0];
        assert_eq!(menu.press(&menus, w, h, file.x as f64 + 2.0, 10.0), None);
        assert_eq!(menu.open_index(), Some(0));
        // Clicking "File" again closes it.
        menu.press(&menus, w, h, file.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), None);
        // Reopen, hover "Play" (2) switches.
        menu.press(&menus, w, h, file.x as f64 + 2.0, 10.0);
        let play = rects[2];
        menu.hover(&menus, w, play.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), Some(2));
        // Clicking a title while open switches to it.
        let help = rects[menus.len() - 1];
        menu.press(&menus, w, h, help.x as f64 + 2.0, 10.0);
        assert_eq!(menu.open_index(), Some(menus.len() - 1));
        // Escape closes.
        assert!(menu.escape());
        assert!(!menu.escape());
        assert_eq!(menu.open_index(), None);
    }

    #[test]
    fn clicking_dropdown_item_returns_action_and_closes() {
        let menus = menus(&[]);
        let mut menu = MenuState::default();
        let (w, h) = (1280, 720);
        menu.click_title(&menus, 0);
        let rects = item_rects(&menus, 0, w, h);
        let open_folder = rects[1];
        let x = open_folder.x as f64 + 4.0;
        let y = open_folder.y as f64 + 4.0;
        assert_eq!(menu.press(&menus, w, h, x, y), Some(Action::OpenFolder));
        assert_eq!(menu.open_index(), None);
        // Separator click keeps the menu open and yields nothing.
        menu.click_title(&menus, 0);
        let sep = rects[2];
        let y = sep.y as f64 + (sep.h as f64) / 2.0;
        assert_eq!(menu.press(&menus, w, h, sep.x as f64 + 4.0, y), None);
        assert_eq!(menu.open_index(), Some(0));
        // Clicking elsewhere closes.
        assert_eq!(menu.press(&menus, w, h, 600.0, 400.0), None);
        assert_eq!(menu.open_index(), None);
    }

    #[test]
    fn clicking_a_saved_favourite_maps_to_its_index_and_clears_closes() {
        let items = vec![fav("a.mp4", "/a.mp4"), fav("b.mp4", "/b.mp4")];
        let menus = menus(&items);
        let (w, h) = (1280, 720);
        let mut menu = MenuState::default();

        menu.click_title(&menus, 4);
        let rects = item_rects(&menus, 4, w, h);
        let entry = rects[3];
        assert_eq!(
            menu.press(&menus, w, h, entry.x as f64 + 4.0, entry.y as f64 + 4.0),
            Some(Action::OpenFavourite(1))
        );
        assert_eq!(menu.open_index(), None);

        menu.click_title(&menus, 4);
        let clear = *rects.last().unwrap();
        assert_eq!(
            menu.press(&menus, w, h, clear.x as f64 + 4.0, clear.y as f64 + 4.0),
            Some(Action::FavouritesClear)
        );

        menu.click_title(&menus, 4);
        let add = rects[0];
        assert_eq!(
            menu.press(&menus, w, h, add.x as f64 + 4.0, add.y as f64 + 4.0),
            Some(Action::FavouriteAdd)
        );
    }

    #[test]
    fn disabled_no_favourites_row_is_not_clickable() {
        let menus = menus(&[]);
        let (w, h) = (1280, 720);
        let mut menu = MenuState::default();
        menu.click_title(&menus, 4);
        let rects = item_rects(&menus, 4, w, h);
        let row = rects[2];
        assert_eq!(
            menu.press(&menus, w, h, row.x as f64 + 4.0, row.y as f64 + 4.0),
            None
        );
        assert_eq!(menu.open_index(), Some(4), "disabled row keeps menu open");
    }

    #[test]
    fn dropdown_is_clamped_inside_small_windows() {
        let items = vec![
            fav(
                "A very long movie file name that keeps going for a while.mkv",
                "/x",
            ),
            fav("two.mp4", "/two.mp4"),
        ];
        let menus = menus(&items);
        for (w, h) in [(1280, 720), (640, 360), (320, 200), (280, 120)] {
            for index in 0..menus.len() {
                let rects = title_rects(&menus, w);
                assert!(
                    rects.iter().all(|r| r.right() <= w),
                    "{w}x{h} title overflow"
                );
                let Some(drop) = dropdown_rect(&menus, index, w, h) else {
                    continue;
                };
                assert!(drop.x + drop.w <= w, "{w}x{h} dropdown overflow");
                assert!(drop.bottom() <= h, "{w}x{h} dropdown too tall");
                assert!(drop.y >= MENU_H);
                for r in item_rects(&menus, index, w, h) {
                    assert!(r.right() <= w);
                    assert!(r.bottom() <= h);
                }
            }
        }
    }

    #[test]
    fn dropdown_stays_on_screen_for_rightmost_menu() {
        let menus = menus(&[]);
        let (w, h) = (320, 200);
        let rects = title_rects(&menus, w);
        let last = menus.len() - 1;
        let help = rects[last];
        let drop = dropdown_rect(&menus, last, w, h).unwrap();
        assert!(drop.x <= help.x);
        assert!(drop.x + drop.w <= w);
    }

    #[test]
    fn menu_state_contains_dropdown_only_when_open() {
        let menus = menus(&[]);
        let mut menu = MenuState::default();
        let (w, h) = (640, 360);
        let rects = item_rects(&menus, 0, w, h);
        let y = rects[0].y as f64 + 4.0;
        let x = rects[0].x as f64 + 4.0;
        assert!(!menu.contains(&menus, w, h, x, y));
        menu.click_title(&menus, 0);
        assert!(menu.contains(&menus, w, h, x, y));
    }

    #[test]
    fn title_rects_are_disjoint_and_ordered() {
        let menus = menus(&[]);
        let rects = title_rects(&menus, 1280);
        for pair in rects.windows(2) {
            assert!(pair[0].right() <= pair[1].x);
            assert!(!pair[0].contains(pair[1].x as f64 + 1.0, 1.0));
        }
        assert!(text::width(text::SIZE_MENU, "File") > 0);
    }

    #[test]
    fn all_eight_titles_fit_with_room_at_default_width() {
        let menus = menus(&[]);
        let rects = title_rects(&menus, 896);
        let last = rects.last().unwrap();
        assert!(last.right() <= 896, "titles overflow default window");
        assert!(last.w > 0, "Help title must be visible at 896 px");
    }
}
