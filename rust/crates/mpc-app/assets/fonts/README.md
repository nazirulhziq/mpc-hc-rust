# UI font: Inter (static Regular + SemiBold)

The window chrome (menu bar, toolbar/time, status bar, dropdowns, panels,
playlist, idle hint) is drawn with **Inter 4.001** static TTFs, embedded with
`include_bytes!` and rasterized at runtime by `ab_glyph` (see `src/text.rs`).
The old 5x7 bitmap font was 6-7 px tall and unreadable on a 1080p screen.

| File | Purpose |
| --- | --- |
| `Inter-Regular.ttf` | Body text: menus items, status bar, dropdown/panel rows, playlist, idle hint |
| `Inter-SemiBold.ttf` | Menu titles, panel headings, text buttons |
| `OFL.txt` | SIL Open Font License 1.1 for both files |

## Why Inter

- Designed for user interfaces: large x-height, open apertures, tabular-ish
  digits that keep the `01:05 / 1:00:05` time label from jittering.
- Static Regular + SemiBold TTFs are small (≈410 KB each) and have no variable
  font axes, so `ab_glyph` loads them straight from memory on Windows and Linux
  without fontconfig or system fonts.
- SIL OFL 1.1, compatible with the project's GPL-2.0-or-later licence
  (the licence text ships next to the fonts in `OFL.txt`).
- Full Latin, Latin Extended and punctuation coverage (Malay/Indonesian,
  `—`, `½`, `é`, …); CJK falls back to the font's `.notdef` box instead of
  panicking.

The files are the upstream release binaries (Inter 4.001, `git-9221beed3`)
from <https://github.com/rsms/inter/releases>, unmodified. A copy also lives in
the system font directory as `Inter-Regular.ttf` / `Inter-SemiBold.ttf` on
Zorin OS.

## Rasterizer

`ab_glyph` 0.2 (Apache-2.0) is the only added dependency. It was already in
the workspace's dependency graph through `winit` → `sctk-adwaita`, so vendoring
Inter is the only new third-party code. `fontdue` (MIT) was the alternative;
`ab_glyph` was chosen because it is cached in CI and exposes glyph outlines
with per-pixel coverage directly.

## Sizes

Sizes are constants in `src/text.rs` (`SIZE_MENU`, `SIZE_TOOLBAR`,
`SIZE_STATUS`, `SIZE_PANEL`, `SIZE_PLAYLIST`, `SIZE_TITLE`, `SIZE_HINT`):

| Surface | Size |
| --- | --- |
| Menu bar titles | 13 px SemiBold |
| Toolbar time label | 13 px |
| Status bar | 12 px |
| Dropdown / panel rows | 13 px |
| Playlist | 13 px |
| Panel headings | 16 px SemiBold |
| Idle hint | 14 px |

Bar heights that pair with those sizes live in the chrome metrics block in
`src/chrome.rs`: `MENU_H = 30`, `TOOLBAR_H = 44`, `STATUS_H = 28`.
