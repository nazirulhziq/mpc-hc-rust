# MPC-HC (C++) → MPC-HC Rust — parity audit

Status: **M6 audit** · branch `rust/m6-audit` · baseline commit `5f3ef4f` (origin/develop, merge of M5)
Audited: 2026-12-21

Question this document answers, in the user's words: *"make comparison the system before
rust and after rust … make sure all the feature need to be migrated to the new one …
make sure it same like before but in rust"*.

It is the reference for the M7 backlog and the "same like before, but in Rust" acceptance
gate. Every "before" claim points at the legacy file that implements it; every "after"
claim points at the Rust module/function that implements it (or is marked missing).

---

## 0. Method and ground truth

- **"Before" = the legacy C++ tree in this repository** (`src/mpc-hc/`, `src/filters/`,
  `include/`, `docs/`, `distrib/`, `src/mpc-hc/mpcresources/`). Menus come from the real
  `.rc` dialogs (`src/mpc-hc/mpc-hc.rc`), hotkeys from the real accelerator table
  (`default_wmcmds` in `src/mpc-hc/AppSettings.cpp:427`), CLI from the real parser
  (`CAppSettings::ParseCommandLine`, `src/mpc-hc/AppSettings.cpp:2040`).
- **"After" = the Rust workspace** `rust/crates/*` at the same commit:
  `mpc-core`, `mpc-subtitle`, `mpc-clock`, `mpc-media`, `mpc-audio`, `mpc-player`, `mpc-app`.
- **Tests actually run for this audit** (Linux, 2026-12-21, `rust/`):

  ```
  FFMPEG_DIR=/home/aoi/.local/ffmpeg-sdk
  cargo test --workspace
  ```

  Result: **157 passed, 0 failed, 0 ignored** (exit 0):

  | crate / target | tests passed |
  |---|---|
  | `mpc-app` (unit) | 76 |
  | `mpc-audio` (unit) | 18 |
  | `mpc-clock` (unit) | 19 |
  | `mpc-core` (unit) | 2 |
  | `mpc-media` `tests/media.rs` | 2 |
  | `mpc-media` `tests/subtitle.rs` | 4 |
  | `mpc-media` (unit) | 0 |
  | `mpc-player` (unit) | 19 |
  | `mpc-subtitle` (unit) | 17 |
  | doc-tests | 0 |
  | **total** | **157** |

  (This Linux host has no `pkg-config` binary and no `libasound.so` dev symlink, so the
  run needed a local `pkg-config` shim answering `alsa` + a `libasound.so → libasound.so.2`
  symlink, plus `BINDGEN_EXTRA_CLANG_ARGS="-I/usr/lib/gcc/x86_64-linux-gnu/13/include
  -I/usr/include/x86_64-linux-gnu"` for `ffmpeg-sys-next`'s bindgen. CI installs
  `pkg-config`/`libasound2-dev` and needs none of that. No Rust source file was modified.)

- **No claim in the "Rust status" column is made without a module/function reference.**
  Where a module exists but is not wired into the app, it is marked **partial** and says so.

---

## 1. Legacy reference map ("before")

| Subsystem | Where it really lives |
|---|---|
| Main menu bar (6 top-level menus, 149 items incl. submenus) | `src/mpc-hc/mpc-hc.rc:1429` `IDR_MAINFRAME MENU` — File, View, Play, Navigate, Favorites, Help |
| Video-area right-click context menu (2 variants) | `src/mpc-hc/mpc-hc.rc:1677` `IDR_POPUP`, `:1916` `IDR_POPUPMAIN`; shown from `MainFrm.cpp:1066` and `MainFrm.cpp:3081` (`TrackPopupMenu`) |
| Default key bindings (184 commands) | `src/mpc-hc/AppSettings.cpp:427` `default_wmcmds[]`; customisable via `PPageAccelTbl` (`src/mpc-hc/PPageAccelTbl.cpp`) |
| OSD text messages | `src/mpc-hc/VMROSD.h:49` `class CVMROSD`, `DisplayMessage(pos, msg, duration, fontsize, font)`; positions `OSD_TOPLEFT` / `OSD_TOPRIGHT` (`MainFrm.cpp:2614`) |
| Options dialog | `src/mpc-hc/PPageSheet.cpp:42-66` — 22 pages (`PPagePlayer`, `PPageFormats`, `PPageAccelTbl`, `PPageLogo`, `PPageWebServer`, `PPagePlayback`, `PPageDVD`, `PPageOutput`, `PPageShaders`, `PPageFullscreen`, `PPageSync`, `PPageTuner`, `PPageInternalFilters`, `PPageAudioSwitcher`, `PPageAudioRenderer`, `PPageExternalFilters`, `PPageSubtitles`, `PPageSubStyle`, `PPageSubMisc`, `PPageTweaks`, `PPageMisc`, `PPageAdvanced`) |
| Settings persistence | `CAppSettings::SaveSettings` `AppSettings.cpp:744`, `LoadSettings` `:1298` — `mpc-hc.ini` (or registry), read at `mplayerc.cpp:1552-1744` |
| "Remember" behaviours | `AppSettings.h:447-454` (`fRememberDVDPos`, `fRememberFilePos`, `iRememberPosForLongerThan`, `bRememberPosForAudioFiles`, `bRememberPlaylistItems`, `fRememberWindowPos`, `rcLastWindowPos`, `fRememberWindowSize`), `:683` `nLastWindowType`, `:681` `strLastOpenDir`; resume logic `MainFrm.cpp:11919` |
| Playlist | `PlayerPlaylistBar.cpp` (load/save `:875` `SavePlaylist`, filters `:1615` mpcpl/pls/m3u/asx, context menu, shuffle `AppSettings.h:679` `bShufflePlaylistItems`), `Playlist.cpp` |
| Subtitles | `PPageSubtitles.cpp`, `PPageSubStyle.cpp`, `PPageSubMisc.cpp`, `PlayerSubresyncBar.cpp` (SubResync), `src/Subtitles/*` (text sub engine), `src/filters/renderer/VideoRenderers/`; keys `ID_SUB_DELAY_DOWN`/`ID_SUB_DELAY_UP` `AppSettings.cpp:598-599`, `ID_STREAM_SUB_ONOFF 'W'` `:572`, `ID_STREAM_SUB_NEXT 'S'` `:570`, `ID_GOTO_PREV_SUB 'Y' / ID_GOTO_NEXT_SUB 'U'` `:587-588` |
| Video / EVR / DXVA | `src/filters/renderer/VideoRenderers/EVRAllocatorPresenter.cpp` (DXVA2/D3D), `SyncRenderer.cpp`, `src/filters/transform/…` decoder; renderer/zoom/aspect items `mpc-hc.rc:1460-1600`; pan&scan + rotate keys `AppSettings.cpp:509-530` |
| Screenshot / Save Image | `MainFrm.cpp:4539` `SaveImage`, `:4891` `OnFileSaveImage` (`SaveImageDialog`, `s.strSnapshotPath/strSnapshotExt` `AppSettings.h:669`), `ID_FILE_SAVE_IMAGE` Alt+I `AppSettings.cpp:436`, `ID_FILE_SAVE_IMAGE_AUTO` F5 `:437` |
| Chapters | `MainFrm.cpp:1994-2015` (`GetNumberOfChapters`, `m_lCurrentChapter`), `SetupChapters` `MainFrm.cpp:2421`, `ID_NAVIGATE_CHAPTERMENU` / `ID_NAVIGATE_TITLEMENU` |
| Audio | `PPageAudioSwitcher.cpp:43` `m_fAudioNormalize` (+ `m_fAudioNormalizeRecover`), `PPageAudioRenderer.cpp`, `ID_VOLUME_BOOST_*`, `ID_CUSTOM_CHANNEL_MAPPING` `AppSettings.cpp:534-540`, audio delay keys Numpad+/− `:457-458` |
| Status bar / seek bar | `PlayerStatusBar.cpp` (timer, raw/remaining toggle, right-click timer menu `:523-530`), `PlayerSeekBar.cpp`; as control bars created in `MainFrm.cpp:867-878`; toggles Ctrl+1..Ctrl+9 `AppSettings.cpp:477-486` |
| Favourites | `ID_FAVORITES` (`mpc-hc.rc`), `FavoriteAddDlg.cpp`, `FavoriteOrganizeDlg.cpp`, `bFavRememberPos` `AppSettings.h:666`, quick-add Shift+Q `AppSettings.cpp:476` |
| CLI arguments | `CAppSettings::ParseCommandLine` `AppSettings.cpp:2040` — `/open /play /fullscreen /minimized /new /add /randomize /close /start /startpos /volume /sub /dub /dubdelay /filter /dvd /cd /device /dvdpos /nofocus /fixedsize /monitor /regvid /regaud /regpl /regall /unregall /iconsassoc /help` etc. |
| Single instance & IPC | `mplayerc.cpp:1564` `FindWindow(MPC_WND_CLASS_NAME)` → `SendCommandLine` `:1291` (`WM_COPYDATA`) → `MainFrm.cpp:238` `ON_WM_COPYDATA`; `/new` (`CLSW_NEW`) bypasses it |
| File types & icons | `MediaFormats.cpp`, `FileAssoc.cpp`, `IDR_MAINFRAME` icon + `src/mpc-hc/mpciconlib/`; `/regvid` `/regaud` `/regall` |
| Languages | `src/mpc-hc/mpcresources/PO/` — 172 `.po` files (≈57 locales × menus/strings/dialogs) |

---

## 2. Rust status map ("after")

| Crate / module | What it really does today |
|---|---|
| `mpc-core/src/lib.rs` | `TimeMs`, `REFERENCE_TIME` conversion |
| `mpc-subtitle` (`lib.rs`, `ass.rs`, `vtt.rs`) | SRT, WebVTT, ASS/SSA dialogue parsers; `cues_at`, `Cue` model |
| `mpc-clock/src/lib.rs` | playback clock, rate, pause, seek, end-of-media |
| `mpc-media` (`lib.rs`, `decode.rs`, `video.rs`, `audio.rs`, `subtitle.rs`) | `probe()` (format, duration, per-stream codec/w/h/fps/rate/channels), software `VideoDecoder`/`AudioDecoder` (FFmpeg, **local files only — `protocol_whitelist=file`**), `SubtitleDecoder` for embedded mkv/mp4/mov text subs (**not used by the app yet**) |
| `mpc-audio` (`lib.rs`, `cpal_sink.rs`) | `SampleRing`, `apply_volume`, `Converter` (rates/channels), `choose_output_config`, `CpalSink` on the **default** output device (WASAPI / ALSA), `NullSink` |
| `mpc-player/src/lib.rs` | `Player<S: MediaSource>` state machine: Empty/Playing/Paused/Stopped/Ended, `open/play/pause/toggle/stop/seek/set_rate/tick/position_at/volume/mute` |
| `mpc-app/src/main.rs` | winit window + softbuffer present, `fit_rect` letterbox/pillarbox, first video + first audio stream only, dropped files, 16 hard-coded keys, `--help` |
| `mpc-app/src/chrome.rs` | menu bar / toolbar (11 buttons, seek slider, time, volume) / status bar geometry + drawing; scrub state machine |
| `mpc-app/src/menu.rs` | 8 menus built from the favourites list; `Action` enum; open/switch/close state |
| `mpc-app/src/controls.rs` | action dispatch, pickers (rfd), rate ladder, `media_files_in`, pointer routing |
| `mpc-app/src/osd.rs` | **fullscreen overlay auto-hide + click/double-click logic** (not text OSD) |
| `mpc-app/src/panel.rs` | in-window Settings panel (volume ±, fullscreen on start, subtitles visible) + About panel; `Settings::persist()` **only logs** |
| `mpc-app/src/playlist.rs` | path list, next/prev wrap, shaded overlay list drawing |
| `mpc-app/src/sidecars.rs` | auto-load `ass/ssa/srt/vtt` next to the media, cycle/toggle, add file, cue lookup |
| `mpc-app/src/favourites.rs` | `favourites.txt` (`%APPDATA%\mpc-app`), add/clear/load/save |
| `mpc-app/src/audio.rs` | clock-paced audio decode (`AudioPacer`), lossless ring→sink pump |
| `mpc-app/src/idle.rs` | idle screen logo, hints, window icon |
| `mpc-app/src/subtitle_render.rs` + `font.rs` | 5×7 bitmap font; subtitles drawn into the video frame bottom-centre, scale ≈ height/16, ≤3 lines, black outline |
| `rust/packaging/windows/mpc-app.wxs` | MSI: ProgIds `MPC-HCRust.Video/Audio`, OpenWith, capability, context verb (M5) |

---

## 3. Feature matrix (classic MPC-HC vs Rust)

Legend: **done** = works end-to-end in the running app · **partial** = some of it works,
or the code exists but is not wired · **missing** = nothing in the Rust app.
"Ref" = file:line at baseline `5f3ef4f` (`src/mpc-hc/...` legacy, `rust/crates/...` Rust).

### 3.1 File

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Open file | `Ctrl+O`, File ▸ Open File… (`mpc-hc.rc:1435`, `AppSettings.cpp:429`) | **done** — File ▸ Open file…, key **O**, toolbar `O`, rfd multi-pick (`menu.rs:130`, `controls.rs:306`, `main.rs:748`) | `Ctrl+O` alias in M7 key table |
| Open folder | File ▸ Open Directory… (`mpc-hc.rc:1438`) | **done** — File ▸ Open folder…, sorted media list (`controls.rs:59` `media_files_in`, `controls.rs:331` `pick_folder`) | Recursive option; not classic either |
| Open URL / network stream | Open dialog accepts `http://`, `rtsp://`, `mms://`; recent-URL list (`AppSettings.h:394` `CRecentFileAndURLList`) | **missing** — `mpc-media/src/lib.rs` `open_input` sets `protocol_whitelist=file`; `open_track` rejects non-`is_file()` (`main.rs:217`) | Allow `http/https/rtsp` in `open_input`; `S` |
| Open DVD/BD / device / disc | `ID_FILE_OPENDVDBD/OPENDEVICE/OPENDISC` (`mpc-hc.rc:1436-1439`) | **missing** | Deferred: `rust/README.md` lists DVD/BD as the M6 "formats & inputs" milestone; still unbuilt |
| Recent files (MRU) | `ID_RECENT_FILES`, `iRecentFilesNumber`, `MRU` (`AppSettings.h:394-443`) | **missing** | Add persisted MRU (shares store with Settings), File ▸ Recent files submenu; `S` |
| Close file | `ID_FILE_CLOSE_AND_RESTORE` `Ctrl+C` (`AppSettings.cpp:444`) | **done** — File ▸ Close → `close_track()` returns to idle (`controls.rs:220`, `menu.rs:133`) | Classic keeps the playlist; Rust clears it (`controls.rs:236`) |
| Exit | `ID_FILE_EXIT` `Alt+X` (`AppSettings.cpp:446`) | **done** — File ▸ Exit, **Q**, **Esc** (`menu.rs:134`, `main.rs:736`, `controls.rs:393`) | `Alt+X` alias |
| Drag & drop | `DropTarget.cpp` / `OnDropFiles` (multi-file) | **done** — `WindowEvent::DroppedFile` batched in `about_to_wait` (`main.rs:713`, `main.rs:775`, `main.rs:276`) | — |
| Save a copy / thumbnails | `ID_FILE_SAVE_COPY`, `ID_FILE_SAVE_THUMBNAILS` (`mpc-hc.rc:1443,1445`) | **missing** | Low priority; `M` |
| Playlist files from Explorer | `.mpcpl/.m3u/.m3u8/.pls` recognised (`MediaFormats.cpp`) | **missing** — opening a `.m3u` fails as "no audio or video stream" (`main.rs:222`) | Route playlist extensions to the playlist loader (backlog #9) |
| File associations | `/regvid /regaud /regpl /regall`, in-app File formats page (`FileAssoc.cpp`, `MediaFormats.cpp`) | **partial** — MSI registers `MPC-HCRust.Video/Audio` ProgIds, OpenWith, capability list, `*` context verb (`rust/packaging/windows/mpc-app.wxs:62-125`); in-app registration/`/regall` and a formats page are missing (the MSI also lists 22 extensions in `SupportedTypes`, `mpc-app.wxs:120-144`) | Add `/regall`-style flags to respect user choice; `S` |

### 3.2 Playback

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Play / Pause | `ID_PLAY_PLAYPAUSE` **Space**, media keys (`AppSettings.cpp:447`) | **done** — Space, toolbar ▶/⏸, Play ▸ Play/Pause, single click on video (`main.rs:737`, `controls.rs:87`, `osd.rs:73`) | — |
| Play (resume) / Pause (dedicated) | `ID_PLAY_PLAY`, `ID_PLAY_PAUSE` (`AppSettings.cpp:448-449`) | **done** — Play ▸ Play / Pause (`controls.rs:128`, `controls.rs:150`) | — |
| Stop | `ID_PLAY_STOP` **`.`** (`AppSettings.cpp:450`) | **done** — Play ▸ Stop, toolbar ⏹, **S** (`controls.rs:109`) | Classic key is `.`, Rust uses `S`; fix in key table |
| Frame step forward | `ID_PLAY_FRAMESTEP` **Ctrl+Right** (`AppSettings.cpp:451`) | **partial** — Play ▸ Step frame / toolbar step-frame button: pauses then seeks **+40 ms** (`controls.rs:163`, `FRAME_STEP_MS` `controls.rs:22`) — not "next decoded frame" | Advance `VideoDecoder::next_frame()` while paused and freeze on it; `S` |
| Frame step back | `ID_PLAY_FRAMESTEPCANCEL` **Ctrl+Left** (`AppSettings.cpp:452`) | **missing** | Needs frame cache / reverse seek to previous keyframe; `M` |
| Speed change | `ID_PLAY_INCRATE/DECRATE/RESETRATE` Ctrl+Up / Ctrl+Down / Ctrl+R (`AppSettings.cpp:454-456`) | **partial** — Play ▸ Speed up/down/reset, ladder 0.25×–4× (`controls.rs:20,29,38`), `Player::set_rate` (`mpc-player/src/lib.rs:210`); no hotkeys; **only the clock changes rate** — audio is re-paced, not time-stretched, so it pitches | Add `Ctrl+Up/Down/R` and audio time-stretch or resample-with-pitch-correction; `M` |
| Seek medium ± | **Left / Right** (`AppSettings.cpp:461-462`) | **done** — ±5 s (`main.rs:738`, `SEEK_STEP_MS` `main.rs:60`), toolbar `<<`/`>>` ±10 s (`chrome.rs:354`), Navigate menu 5/10/30 s (`menu.rs:162-168`) | Classic defaults are 5 s / 10 s / 30 s on 3 tiers; Rust exposes all three in the menu |
| Seek small / large | `ID_PLAY_SEEKFORWARDSMALL/LARGE` (unbound by default, `AppSettings.cpp:459-464`) | **missing** | Part of key table; `S` |
| Jump to time | `ID_NAVIGATE_GOTO` `Ctrl+G` → `GoToDlg` | **missing** | `S` |
| Seek set (mark position) | `ID_PLAY_SEEKSET` **Home**, `ID_PLAY_SEEKSET2` (`AppSettings.cpp:467`) | **missing** | `S` |
| Repeat (forever / file / playlist) | `ID_PLAY_REPEAT_FOREVER/ONEFILE/WHOLEPLAYLIST` (`mpc-hc.rc:1613-1621`) | **missing** — at End the app always jumps to the next playlist entry (`main.rs:793`) | Loop mode enum in `Player` + Play ▸ Repeat submenu; `S` |
| Shuffle / randomize | `bShufflePlaylistItems` (`AppSettings.h:679`), `/randomize` | **missing** | With playlist work; `S` |
| After-playback action | `ID_AFTERPLAYBACK_*` (do nothing, play next in folder, monitor off, exit, standby, hibernate, shutdown, log off, lock) | **missing** — fixed "next in playlist" behaviour | Default in classic is *Do nothing*; add policy + menu; `M` |
| Boss key | `ID_BOSS` **B** (`AppSettings.cpp:563`) | **missing** | Low priority; `S` |

### 3.3 Navigation & timeline

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Seek bar placement | `CPlayerSeekBar` is its own control bar **below the video, above the status bar** (`MainFrm.cpp:878`, toggle `Ctrl+1` `AppSettings.cpp:478`) | **partial** — exists, but as a slider inside the top toolbar above the video (`chrome.rs:641` `draw_toolbar`, hit test `controls.rs:511`) | Duplicate/move to a bottom seek bar row above the status bar; keep toolbar for transport; `S` |
| Scrubbing | drag seeks with live preview | **done** — `Chrome::begin_seek/drag_seek/end_seek`, 150 ms throttle (`chrome.rs:440-540`, `controls.rs:511,570`) | — |
| Time display | status-bar timer (`PlayerStatusBar.cpp`), click toggles elapsed/remaining, right-click timer menu (`PlayerStatusBar.cpp:523-530`) | **partial** — `mm:ss / hh:mm:ss` next to the seek slider (`chrome.rs:649`, `time_label` `chrome.rs:398`) and in the status text (`chrome.rs:414`); no remaining-time toggle | Add click-to-toggle elapsed/remaining; `S` |
| Prev / Next track | **PgUp / PgDn** (`AppSettings.cpp:471-472`), menu Navigate ▸ Previous/Next | **done** — **N / P**, toolbar prev/next, Navigate ▸ Previous/Next file, wraps (`playlist.rs:35`, `main.rs:745`) | Classic keys PgUp/PgDn missing from key table |
| Chapters | `SetupChapters` `MainFrm.cpp:2421`, CD/DVD chapter menu, chapter names from `IChapterInfo` | **missing** — `probe()` returns no chapter list (`mpc-media/src/lib.rs:129`) | Read `AVChapter` in `probe()`; chapter list UI; `M` |
| DVD title/chapter/angle menus | `ID_NAVIGATE_TITLEMENU/ROOTMENU/ANGLEMENU/CHAPTERMENU` | **missing** | Deferred with DVD |

### 3.4 Audio

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Volume up / down | **Up / Down** (`AppSettings.cpp:531-532`); wheel; slider | **done** — Up/Down ±5, mouse wheel, toolbar slider, Settings panel ± (`main.rs:740`, `controls.rs:265`, `controls.rs:615`) | — |
| Mute | `ID_VOLUME_MUTE` **Ctrl+M** (`AppSettings.cpp:533`) | **done** — **M**, toolbar `M` (`main.rs:749`, `controls.rs:275`) | Key differs from classic `Ctrl+M` |
| Volume boost (>100 %) | `ID_VOLUME_BOOST_INC/DEC/MIN/MAX` (`AppSettings.cpp:534-537`) | **missing** — volume clamped 0..=100 (`mpc-player/src/lib.rs:240`) | Allow 0..=200 with gain in `apply_volume` (`mpc-audio/src/lib.rs:263`); `S` |
| Audio track select | `ID_STREAM_AUDIO_NEXT` **A** / PREV Shift+A; Play ▸ Audio Track | **missing** — first audio stream only (`main.rs:145-149`) | Stream picking in `Source::open` + menu list; `M` (backlog #4) |
| Audio delay ± | Numpad **+ / −** (`AppSettings.cpp:457-458`) | **missing** | Timestamp offset in `AudioDecoder`/pacer; `S` |
| Normalization / regain volume | `PPageAudioSwitcher.cpp:43` `m_fAudioNormalize`, `ID_NORMALIZE`, `ID_REGAIN_VOLUME` | **missing** | Peak/RMS normaliser before `apply_volume`; `M` |
| Audio renderer / device | `PPageAudioRenderer.cpp` — pick WASAPI/Sanear device, exclusive mode, format | **partial** — `CpalSink::open` uses `default_host().default_output_device()` only, picks closest f32/i16/u16 config (`mpc-audio/src/cpal_sink.rs:33-57`) | Device enumeration + picker persisted in settings; `M` |
| Channel mapping / downmix | `ID_CUSTOM_CHANNEL_MAPPING` (`AppSettings.cpp:538`) | **partial** — `remap_channels` + `Converter` resample to device layout (`mpc-audio/src/lib.rs:131,160`) | No user mapping UI; low priority |
| Sample-exact pacing / crackle fix | (DirectShow graph) | **done** — `AudioPacer` clock-paced decode, lossless `pump_ring_into_sink` (`mpc-app/src/audio.rs`, 8 tests) | — |

### 3.5 Video

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Aspect-ratio preserving fit | View ▸ Video Frame ▸ Default/inside (`mpc-hc.rc:1563-1569`) | **done** — `fit_rect` letterbox/pillarbox (`main.rs:608`, 4 tests `main.rs:841`) | — |
| Aspect ratio override (4:3, 16:9, 2.35, SAR) | `ID_ASPECTRATIO_*` (`mpc-hc.rc:1571-1577`) | **missing** — always DAR fit | `aspect_override` in layout; `S` |
| Stretch / Zoom 1 / Zoom 2 / Touch-from-outside | `ID_VIEW_VF_STRETCH/ZOOM1/ZOOM2/FROMOUTSIDE` (`mpc-hc.rc:1564-1570`) | **missing** | Video transform stage; `M` |
| Zoom 50/100/200 %, Auto fit | `ID_VIEW_ZOOM_50/100/200/AUTOFIT` Alt+1..Alt+5 (`AppSettings.cpp:493-497`) | **partial** — auto-fit only | With the transform stage; `S` |
| Pan & scan size/width/height + move + reset | Numpad keys (`AppSettings.cpp:509-524`), View ▸ Pan & Scan | **missing** | Transform stage; `M` |
| Rotate X/Y/Z | Alt+Numpad (`AppSettings.cpp:525-530`) | **missing** | Transform stage; `M` |
| Fullscreen | **Alt+Enter** / double-click / **F11** (`AppSettings.cpp:491-492`), borderless + fullscreen window | **done** — **F**, double-click video, View ▸ Fullscreen (`main.rs:744`, `controls.rs:241`, `osd.rs:73`) | Add Alt+Enter and F11 |
| Fullscreen auto-hide chrome | Fullscreen controls auto-hide; `PPageFullscreen` | **done** — chrome shown 2.5 s after input, hides when idle (`osd.rs:5`, `main.rs:523`) | — |
| Always on top | `ID_ONTOP_ALWAYS` **Ctrl+A**, plus "While playing / While playing video" (`mpc-hc.rc:1599-1604`) | **partial** — View ▸ Always on top toggle (`controls.rs:254`, `menu.rs:142`) | Add the 4 on-top modes; `S` |
| Screenshot / Save Image | `Alt+I` `ID_FILE_SAVE_IMAGE`, `F5` auto-save (`AppSettings.cpp:436-437`), `SaveImage` `MainFrm.cpp:4539`, PNG/JPG/BMP + snapshot dir (`AppSettings.h:669`) | **missing** — no save path in `main.rs` | Encode `self.current` via FFmpeg image2/PNG; `S` (backlog #8) |
| Hardware decode (DXVA2 / D3D11VA) | `EVRAllocatorPresenter.cpp`, internal decoder DXVA2 | **missing** — FFmpeg software decode only (`mpc-media/src/video.rs`) | `hwaccel` context + upload path; `L` |
| Video renderer | EVR custom / Sync / VMR9 / D3D fullscreen, 10-bit, colour management, VSync | **missing** — CPU `softbuffer` 32-bit blit (`main.rs:509-562`) | D3D11 swapchain + shaders (M2 target in `rust/README.md`); `L` |
| Deinterlace / shaders / brightness-contrast-hue | `Shaders.cpp`, `PPageShaders`, `ID_COLOR_*` | **missing** | M5 target; `L` |
| Video track select | `ID_VIDEO_STREAMS` | **missing** — first video stream only (`main.rs:140-144`) | With audio track select; `S` |
| Multi-monitor / fullscreen on monitor N | `Monitors.cpp`, `MultiMonitor.cpp`, `/monitor` | **missing** | `S` |
| Window resize keeps aspect | — | **done** — `fit_rect` recomputed per frame (`main.rs:548`) | — |

### 3.6 Subtitles

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Auto-load sidecar | `PPageSubtitles` "auto-load subtitles"; sidecar search in `MainFrm::OpenMedia` | **partial** — looks for `ass/ssa/srt/vtt` with the same stem only (`sidecars.rs:17-22`); loads every match | Add `.sub/.smi`, `movie.en.srt` language suffixes, preference order; `S` |
| Embedded container subtitles | Matroska/MP4 subtitle pin + internal renderer | **partial** — `SubtitleDecoder` for mkv/mp4/mov text tracks exists and is tested (`mpc-media/src/subtitle.rs`, `tests/subtitle.rs`) but `mpc-app` never calls it | Wire decoder into `Source::open` and the track list; `M` (backlog #4) |
| Load subtitle file | `Ctrl+L` `ID_FILE_SUBTITLES_LOAD` (`AppSettings.cpp:440`) | **done** — Subtitle ▸ Load subtitle file… (`controls.rs:359`) | `Ctrl+L` alias |
| Show/hide subtitles | `ID_STREAM_SUB_ONOFF` **W** (`AppSettings.cpp:572`) | **done** — **V**, Subtitle ▸ Toggle (`main.rs:742`, `controls.rs:415`) | Key differs (classic uses `W`) |
| Select subtitle track | `ID_STREAM_SUB_NEXT` **S** / PREV Shift+S (`AppSettings.cpp:570-571`) | **done** (sidecars only) — **C**, Subtitle ▸ Cycle (`controls.rs:419`, `sidecars.rs:32`) | No track-list menu, no embedded tracks |
| Subtitle delay ± | `ID_SUB_DELAY_DOWN/UP` **F1 / F2** (`AppSettings.cpp:598-599`), SubResync bar | **missing** | `delay_ms` offset in `Sidecars::update(pos)`; `S` (backlog #12) |
| Jump to prev/next subtitle | `ID_GOTO_PREV_SUB` **Y**, `ID_GOTO_NEXT_SUB` **U** (`AppSettings.cpp:587-588`) | **missing** | Cue iteration in `Sidecars`; `S` |
| Font / size / position / colour / outline | `PPageSubStyle.cpp` (font, size, position, colours, shadow) | **partial** — fixed 5×7 bitmap font, scale ≈ frame height/16, bottom-centre, white with black outline, ≤3 lines (`subtitle_render.rs:15-31`, `font.rs`) | Configurable size/position + real font rasteriser; `M` |
| ASS styles / positioning | `PPageSubStyle`, libass-style renderer in `src/Subtitles` | **partial** — ASS dialogue + style subset parsed (`mpc-subtitle/src/ass.rs`), markup stripped (`sidecars.rs:144`), styles ignored | Wire style fields into the renderer; `L` |
| Save / download / upload subtitles | `ID_FILE_SUBTITLES_SAVE` Ctrl+S, `_DOWNLOAD`, `_UPLOAD` (`mpc-hc.rc:1450-1453`) | **missing** | Save current cues to `.srt`; `S` |
| Subtitle OSD (seek, track change) | `CVMROSD::DisplayMessage` | **missing** | With OSD text (backlog #6) |

### 3.7 Playlist

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Build playlist from open | `Playlist.cpp`; folder open appends | **done** — all opened files become the playlist (`main.rs:282`) | — |
| Show / hide playlist panel | View ▸ Playlist **Ctrl+7** (`AppSettings.cpp:484`) | **partial** — **L** / View ▸ Playlist toggles a non-interactive shaded overlay listing entries around the current one (`playlist.rs:45`, `main.rs:573`) | Clickable rows, full list; `M` |
| Load m3u / pls / mpcpl / asx | `PlayerPlaylistBar.cpp:1615` | **missing** | Parse m3u/m3u8/pls; `S` (backlog #9) |
| Save playlist | `PlayerPlaylistBar.cpp:875` | **missing** | Writer for m3u/m3u8/pls; `S` |
| Reorder / remove / clear / shuffle | Playlist context menu, drag rows | **missing** — `Playlist` has only `new/select/candidates/draw` | Model ops + menu; `M` |
| Next / previous wrap | ✓ | **done** — `Playlist::candidates` (`playlist.rs:35`, 3 tests) | — |

### 3.8 Menus & hotkeys

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Main menu bar | 6 menus: **File, View, Play, Navigate, Favorites, Help** (`mpc-hc.rc:1429`), with submenus (Play ▸ Repeat / Volume / Audio Track / Subtitle Track / After Playback; View ▸ Zoom, Pan & Scan, On Top, Video Frame, Renderer Settings; File ▸ Subtitles) | **partial** — 8 menus: **File, View, Play, Navigate, Favourites, Subtitle, Options, Help** (`menu.rs:108-196`), each with 1–12 flat items, no submenus | Match classic structure (Options under View (`mpc-hc.rc:1606`), drop the extra top-level menus or keep them only as aliases), add submenus; `M` (backlog #5) |
| Right-click context menu | `IDR_POPUP` / `IDR_POPUPMAIN` at cursor (`MainFrm.cpp:1066`, `:3081`, `mpc-hc.rc:1677,1916`) | **missing** — right mouse button is ignored (`controls.rs:614` `MouseInput { .. } => {}`) | Popup at cursor with File▸/Play▸/Repeat/Fullscreen/Zoom/On Top/Audio Track/Subtitle Track/Volume/After Playback; `M` (backlog #2) |
| Keyboard shortcuts (defaults) | `default_wmcmds[]` `AppSettings.cpp:427` — ~190 commands, e.g. Space, `.` stop, Ctrl+O, Alt+I, F1/F2 sub delay, W sub on/off, A audio next, PgUp/PgDn, Ctrl+1..9 bars, Alt+Enter fullscreen | **partial** — 16 hard-coded keys in `main.rs:727-752` (Esc, Q, Space, ←/→, ↑/↓, V, C, F, N, P, L, O, M, S); several **collide with different classic meanings** (classic `S` = next subtitle, `V` = VSync, `M` alone = nothing) | Replace with a key-binding table mirroring `default_wmcmds`; `M` (backlog #3) |
| Customisable keys (accelerator table) | Options ▸ Player ▸ Keys (`PPageAccelTbl.cpp`), `wmcmds` list persisted | **missing** | Key-map editor page; `M` |
| Access keys (Alt+F …) | Win32 menu mnemonics | **missing** — in-window bitmap menu has no mnemonics | `S` |
| Menu state / checked items | Check marks for fullscreen, on-top, repeat, tracks; greyed commands | **partial** — disabled rows exist (`menu.rs:71`), no check marks or dynamic state | With classic menus; `S` |

### 3.9 Options / preferences & persistence

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Options dialog | 22 property pages (`PPageSheet.cpp:42-66`), Options ▸ Options… `O` | **missing** — an in-window "Settings" panel with 3 controls (volume ±, fullscreen on start, subtitles visible) (`panel.rs:186-236`) | Multi-page dialog; start with Playback, Subtitles, Keys, Video, Playlist (backlog #10); `L` |
| About dialog | `AboutDlg.cpp` via Help ▸ About | **done** — Help ▸ About panel, version + logo (`panel.rs:238-263`, `controls.rs:426`) | — |
| Persistence of settings | `mpc-hc.ini` via `SaveSettings`/`LoadSettings` (`AppSettings.cpp:744`, `:1298`) | **missing** — `Settings::persist()` only writes a log line (`panel.rs:41-48`); nothing is loaded at start (`Chrome::default()` `main.rs:208`) | Real store loaded before the window opens and saved on change/exit; `S` (backlog #1) |
| Remember window position & size | `fRememberWindowPos`, `fRememberWindowSize`, `rcLastWindowPos` (`AppSettings.h:452-454`) | **missing** — fixed 896×504 start (`main.rs:665`) | With #1; `S` |
| Remember volume / mute | saved in `AppSettings` | **missing** — volume resets to 100 every launch (`main.rs:200`) | With #1; `S` |
| Remember last open directory | `strLastOpenDir` (`AppSettings.h:681`) | **missing** | With #1; `S` |
| Remember file playback position | `MainFrm.cpp:11919`, `fRememberFilePos`, `iRememberPosForLongerThan` | **missing** | History store + resume prompt; `M` |
| Remember playlist | `bRememberPlaylistItems` (`AppSettings.h:451`) | **missing** | With #1/#9; `S` |
| Remember zoom / pan&scan / subtitle style | `fRememberZoomLevel` (`AppSettings.h:502`), `PPageSubStyle` | **missing** | With #1 |

### 3.10 Favourites, status bar, OSD, info

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| Favourites menu | Play ▸ Favorites (`ID_FAVORITES`), add/organize dialogs (`FavoriteAddDlg.cpp`, `FavoriteOrganizeDlg.cpp`), quick add **Shift+Q** | **done** — top-level Favourites menu: Add current file, saved entries, Remove all…, persisted to `favourites.txt` (`menu.rs:108-125`, `favourites.rs`, `controls.rs:185-217`) | Add Shift+Q quick-add, rename/organize, remember position per favourite; `S` |
| Status bar | `PlayerStatusBar.cpp`: elapsed/remaining timer (click toggles), file size, video/audio info, right-click timer menu | **partial** — single text line `state, time, vol, rate, size, name` (`chrome.rs:414-438`, `:663`); clicks swallowed (`controls.rs:530`) | Click-to-toggle remaining, right-click menu, more fields; `S` |
| OSD text messages | `CVMROSD` (`VMROSD.h:49`) — volume, speed, seek target, paused, track change, "No more media", renderer stats; positions top-left / top-right; "Display current time" Ctrl+I, "Show file name" N (`AppSettings.cpp:582-583`) | **missing** — `osd.rs` only handles fullscreen overlay auto-hide and click logic, it draws no text | Text OSD renderer + messages on every chrome action; `S` (backlog #6) |
| Media info / Properties | File ▸ Properties `Shift+F10` — `PPageFileInfoClip/Details/MediaInfo` (`PPageFileInfoSheet.cpp`), MediaInfo view | **missing** in UI — `mpc_media::probe()` already returns format, duration, per-stream codec/width/height/fps/sample-rate/channels (`mpc-media/src/lib.rs:129-175`) | Properties panel rendered by `panel.rs`; `S` (backlog #17) |

### 3.11 Command line, single instance, shell integration, languages

| Area | Classic MPC-HC behaviour (legacy ref) | Rust status (ref) | Gap + next step |
|---|---|---|---|
| CLI: open files | positional paths, autoplay | **done** — positional paths become the playlist and the first playable opens (`main.rs:813-824`, `main.rs:276`) | — |
| CLI: switches | `/play /open /fullscreen /start N /startpos hh:mm:ss /volume N /sub file /dub file /dubdelay /minimized /new /add /close /nofocus /monitor /fixedsize /help` (`AppSettings.cpp:2040-2160`) | **partial** — only `--help` prints `usage: mpc-app [media-file ...]` (`main.rs:816`) | Implement the common switches (`/play /fullscreen /start /volume /sub /new /add /close /help`); `S` (backlog #14) |
| CLI: register/unregister types | `/regvid /regaud /regpl /regall /unregall /iconsassoc` | **missing** | With #18; `S` |
| Single instance | `FindWindow(MPC_WND_CLASS_NAME)` → `WM_COPYDATA` to the running window; `/new` forces a second instance (`mplayerc.cpp:1564`, `:1291`, `MainFrm.cpp:238`) | **missing** — every launch is a separate process; no named pipe/mutex in `rust/crates` | Named mutex + IPC (WM_COPYDATA on Windows, socket on Linux) so "Open with" reuses the window; `M` (backlog #15) |
| File types & icons | 14 video + 8 audio + playlist types (`MediaFormats.cpp`), icons in `mpciconlib` | **partial** — MSI registers `MPC-HCRust.Video` / `MPC-HCRust.Audio` ProgIds, OpenWith, capability + context verb and a 22-extension `SupportedTypes` list (`mpc-app.wxs:62-144`); exe icon embedded (`build.rs`, `idle.rs:17`); no playlist ProgId, no per-type icons, no in-app formats page | Add playlist ProgId + icons; `S` |
| Languages | 172 `.po` files ≈ 57 locales (`src/mpc-hc/mpcresources/PO/`) | **missing** — English only, strings inline in `menu.rs` / `chrome.rs` / `panel.rs` | String table + language setting; `L` |
| Crash reporting / logs | `CrashReporter.cpp`, `Logger.h` | **partial** — diagnostics log to `%LOCALAPPDATA%\mpc-app\mpc-app.log` and a message box on fatal start (`diagnostics.rs`) | No crash reporter; `M` |

---

### 3.12 Hotkey parity (classic default table vs Rust today)

Classic defaults from `default_wmcmds[]` (`src/mpc-hc/AppSettings.cpp:427-616`);
Rust keys from `main.rs:727-752`.

| Action | Classic MPC-HC key | Rust today | Verdict |
|---|---|---|---|
| Play / Pause | Space | Space | same |
| Stop | `.` (OEM_PERIOD) | S | **differs** (S = "next subtitle" in classic) |
| Open file | Ctrl+O | O | **differs** (O = Options in classic) |
| Open quick | Ctrl+Q | — | missing |
| Close | Ctrl+C | — (menu only) | missing |
| Exit | Alt+X | Q, Esc | **differs** |
| Frame step | Ctrl+Right (cancel Ctrl+Left) | — (menu only, +40 ms) | missing key |
| Increase / decrease / reset rate | Ctrl+Up / Ctrl+Down / Ctrl+R | — (menu only) | missing keys |
| Seek medium back / forward | Left / Right | Left / Right (±5 s) | same key, classic ±5 s |
| Seek small / large | unbound by default | — | n/a |
| Jump to | Ctrl+G | — | missing |
| Next / previous file | PgDn / PgUp | N / P | **differs** |
| Next / previous subtitle | S / Shift+S | C (cycle) | **differs** |
| Subtitle on / off | W | V | **differs** (V = VSync in classic) |
| Subtitle delay − / + | F1 / F2 | — | missing |
| Prev / next subtitle cue | Y / U | — | missing |
| Next / previous audio track | A / Shift+A | — | missing |
| Volume up / down | Up / Down | Up / Down | same |
| Mute | Ctrl+M | M | **differs** |
| Audio delay − / + | Numpad − / + | — | missing |
| Fullscreen | Alt+Enter, double-click, F11 | F, double-click | partial (F is new, F11 missing) |
| Always on top | Ctrl+A | — (menu only) | missing key |
| Zoom 50/100/200/auto/auto-larger | Alt+1..5 | — | missing |
| Pan & scan / rotate | Numpad, Alt+Numpad | — | missing |
| Load subtitles | Ctrl+L | — (menu only) | missing key |
| Save image / auto-save | Alt+I / F5 | — | missing |
| OSD current time / file name | Ctrl+I / N | — | missing |
| Toggle seek bar / controls / info / stats / status / playlist … | Ctrl+1..Ctrl+9 | L toggles playlist only | mostly missing |
| Quick add favourite | Shift+Q | — (menu only) | missing |
| Options | O | — (menu only) | missing key |
| Boss key | B | — | missing |
| Media keys (play/pause/next/prev/stop) | AppCommand | — | missing |

Rule for M7: the Rust key table must be **data**, defaulting to the classic table above, and
remappable from Options ▸ Keys. Until then the "same like before" gate cannot pass.

---

### 3.13 Main menu parity (classic vs Rust today)

| Classic menu (`mpc-hc.rc:1429`) | Rust menu today (`menu.rs:108`) | Missing in Rust (examples) |
|---|---|---|
| **File** — Quick Open, Open File, Open DVD/BD, Open Device, Open Directory, Open Disc, Recent Files, Close, Save a Copy, Save Image, Save Thumbnails, Subtitles ▸ (Load/Save/Download/Upload), Properties, Exit | File — Open file, Open folder, Close, Exit | Quick open, DVD/device/disc, Recent files, Save copy/image/thumbnails, Subtitles submenu, Properties |
| **View** — Caption&Menu, Seek Bar, Controls, Information, Statistics, Status, Subresync, Playlist, Capture, Navigation, Debug shaders, Presets ▸, Full Screen, Zoom ▸, Renderer Settings ▸, Video Frame ▸, Pan & Scan ▸, On Top ▸, **Options…** | View — Playlist, Fullscreen, Always on top | Every control-bar toggle, Zoom, Video Frame, Pan & Scan, On Top modes, Renderer Settings, Options (moved to its own menu) |
| **Play** — Play/Pause, Stop, Frame Step, Repeat ▸, Decrease/Increase/Reset Rate, Filters, Shaders, Audio Track, Subtitle Track, Video Track, Volume ▸, After Playback ▸ | Play — Play, Pause, Play/Pause, Stop, Step frame, Speed up/down/reset | Repeat, Filters, Shaders, Audio/Subtitle/Video track menus, Volume submenu, After Playback |
| **Navigate** — Previous, Next, Go To…, Title/Root/Subtitle/Audio/Angle/Chapter menu | Navigate — Back/Forward 5/10/30 s, Previous file, Next file | Go To…, DVD menus, chapters |
| **Favorites** — saved favourites, add/organize | Favourites — Add current file, entries, Remove all… | Organize/rename, quick add |
| **Help** — Home Page, Check for updates, Command Line Switches, Download Toolbar Images, Donate, About… | Help — About | Command Line Switches, updates, links |
| *(no separate Subtitle menu; lives under Play and File)* | Subtitle — Toggle, Cycle, Load subtitle file | — |
| *(no separate Options menu)* | Options — Settings… | — |

---

## 4. Prioritised M7 backlog

Ranking rule: **a normal viewer opening a video must feel it is MPC-HC.** That means the
window chrome, the right-click menu, the keys they already know, their audio/subtitle
tracks, their settings surviving a restart, and the small actions (OSD, screenshot) they
reach for within the first five minutes. Codec/format breadth that already works (FFmpeg
software decode) is not re-ranked.

Size: **S** ≤ 1 day, **M** 2–3 days, **L** 1–2 weeks (one profile, including tests).

### The 5 that must be done first

| # | Item | Why it is first | Where it lives | Size | Depends on |
|---|---|---|---|---|---|
| 1 | **Persistent settings store** — write/read a real config (volume, mute, window pos/size, fullscreen-on-start, subtitles visible, last dir); replace the log-only `Settings::persist()` | Nothing else "remembers" anything today; every other item (volume, keys, subtitle size, window pos, snapshot dir) needs somewhere to persist. Without it, closing the app erases the user's setup — the single strongest "this is not MPC-HC" signal | new `mpc-app/src/settings.rs`; `panel.rs:41` (`persist`), `main.rs:200` (volume), `main.rs:661-665` (window attrs), `controls.rs:269` (`set_volume`) | S | — |
| 2 | **Right-click context menu over the video, at the cursor** (classic `IDR_POPUP` subset: Play/Pause, Stop, Repeat, Fullscreen, Zoom, On top, Audio Track, Subtitle Track, Volume, Properties) | The first thing any MPC-HC user does with a mouse on the picture; also the discovery surface for every feature that has no room in the menu bar | `controls.rs:614` (`MouseInput` right button currently ignored), `menu.rs` (`Action`, `MenuState`, drawing), `controls.rs:472` (`click_action`) | M | — (shares `Action` with #3) |
| 3 | **Classic hotkey table + remappable keys** — default to `default_wmcmds` (Space, `.` stop, Ctrl+O, Ctrl+M mute, W subs, S next sub, F1/F2 sub delay, PgUp/PgDn, Alt+Enter/F11 fullscreen, Ctrl+1..9 bars, Alt+I screenshot, Ctrl+A on-top …) | Users' muscle memory is MPC-HC's; today 16 hard-coded keys actively conflict (Rust `S` = stop but classic `S` = next subtitle; Rust `V` = subtitles but classic `V` = VSync; Rust `O` = open but classic `O` = Options) | new `mpc-app/src/keys.rs`; replace `main.rs:727-752`; `menu.rs` `Action` | M | #1 (persist map) |
| 4 | **Track selection: audio tracks, embedded subtitle tracks, video tracks** — menu lists from `probe()` and `mpc_media::SubtitleDecoder`; A/Shift+A, S/Shift+S | Most real-world MKVs have 2+ audio tracks and embedded subs; today only the first audio stream plays and embedded subtitles are invisible (decoder exists, unused) | `main.rs:138-175` (`Source::open` hard-codes first stream), `mpc-media/src/subtitle.rs` (wire `SubtitleDecoder`), `menu.rs` (Play ▸ Audio Track / Subtitle Track) | M | #2/#3 menu plumbing |
| 5 | **Classic chrome layout** — a seek-bar row directly above the status bar (as in `MainFrm.cpp:867-878`), main menu shaped like `mpc-hc.rc:1429` (File, View, Play, Navigate, Favorites, Help; Options under View; Play ▸ Repeat/Volume/After Playback submenus) | "Same like before" is judged on the window first: seek bar position and menu layout are the two things a screenshot comparison catches | `chrome.rs:244-298` (`Layout::compute`), `chrome.rs:641` (`draw_toolbar` seek), `menu.rs:108-196` | S–M | #3 (shared actions) |

### Remaining M7 items, by user impact

| # | Item | Why it matters | Where it lives | Size | Depends on |
|---|---|---|---|---|---|
| 6 | **OSD text messages** — "Volume 45 %", "Speed 1.25x", "Seek to 01:23", "Paused", track name, file name on open; top-left, ~2 s, non-blocking | Replaces the only feedback channel for keyboard actions; classic `CVMROSD` (`VMROSD.h:49`) | new text OSD in `chrome.rs`/`font.rs` (draw) + `osd.rs` (timing/visibility); call from `controls.rs` `dispatch` | S | #3 |
| 7 | **Recent files (MRU) + last open directory** — File ▸ Recent files submenu, dedupe, cap ~20; last dir pre-selected in the pickers | Everyday file workflow; classic `CRecentFileAndURLList` (`AppSettings.h:394`) | `settings.rs` (#1); `menu.rs` File; `controls.rs:306/331` (`rfd` `set_directory`) | S | #1 |
| 8 | **Screenshot / Save image** — Alt+I saves current frame (PNG default, JPG option) to snapshot dir or next to media, F5 auto-save; no OSD needed but ideal | Users grab frames constantly; the composited subtitle frame is already in `self.current` | new `mpc-app/src/screenshot.rs` (FFmpeg image encode via `mpc-media`), `main.rs:530-562` (`present` has the frame), `menu.rs` File ▸ Save image | S | #1 (snapshot dir), #3 (keys) |
| 9 | **Playlist files & panel** — load/save `.m3u/.m3u8/.pls/.mpcpl`, clickable playlist panel with remove/reorder/clear, shuffle, `.m3u` passed on the command line / dropped opens as playlist | Playlists are how people watch series; today `L` shows a non-interactive overlay and `.m3u` fails to open | `playlist.rs` (model ops), `controls.rs:276` (`open_files` routing), `main.rs:573` (panel draw), `menu.rs` View ▸ Playlist | M | #5 (panel space), #1 |
| 10 | **Options dialog (multi-page)** — Playback, Subtitles, Keys, Video, Playlist pages first; wires real settings from #1, #3, #12 | The Settings panel has 3 toggles today; classic has 22 pages (`PPageSheet.cpp:42-66`). Not all pages are needed for "same like before", but the pages behind the above features are | `panel.rs:186-236` (`draw_settings`, rows, hits), `panel.rs:23` (`Settings` struct) | L | #1, #3, #11, #12 |
| 11 | **Video transform: aspect override, zoom, pan & scan, rotate** — `ID_ASPECTRATIO_*`, zoom 50/100/200/auto, stretch, pan&scan nudge, rotate X/Y/Z | Letterbox-only is correct but inflexible; users with 4:3 content or odd DARs need the override, and pan&scan keys are classic | `main.rs:608` (`fit_rect`) + `main.rs:548` (blit loop) → add transform params; `menu.rs` View ▸ Zoom / Video Frame / Pan & Scan; `chrome.rs` layout | M | #1 (persist), #5 (menus) |
| 12 | **Subtitle quality of life** — delay ±50 ms with F1/F2 (classic table, shown in OSD), cue jump Y/U, better sidecar search (`.sub`, `movie.en.srt`), font size + position settings, persist subtitle style | Subtitle sync and search are the top complaint after "no embedded subs"; classic has full SubStyle page + SubResync | `sidecars.rs` (`update` offset, cue iteration, search order), `subtitle_render.rs:15-31` (scale/position from settings), `menu.rs` Subtitle | M | #3 (keys), #1 (style), #6 (OSD feedback) |
| 13 | **Repeat + after-playback policy + shuffle** — Play ▸ Repeat ▸ Forever / File / Playlist; After Playback ▸ Do nothing / Play next / Exit; shuffle toggle | Today the app *always* jumps to the next file at end — classic default is "do nothing" and users notice immediately with single files in a shared folder | `mpc-player/src/lib.rs` (`tick` end transition), `main.rs:791-795` (`switch_track(Next)`), `menu.rs` Play | S | #5 (menus), #9 (shuffle) |
| 14 | **Command-line switches** — `/play /fullscreen /minimized /start N /startpos hh:mm:ss /volume N /sub file /add /new /close /help` (accept `-` and `/`) | Non-negotiable for launchers/file managers ("Open with" + custom args); parser is a small pure function | `main.rs:813-824` (`main`), new `mpc-app/src/cli.rs` (tested), `controls.rs` | S | — |
| 15 | **Single instance + IPC** — second launch hands its paths/flags to the running window (focus + enqueue), `/new` forces a new instance | Double-clicking three files today opens three windows; classic reuses one (`mplayerc.cpp:1564`, `:1291`) | `main.rs:813` (`main`), new `mpc-app/src/ipc.rs` (Windows `WM_COPYDATA` via `windows-sys`; Linux Unix socket), `controls.rs:276` | M | #14 (arg parsing shares the payload) |
| 16 | **Properties / Media info panel** — container, duration, per-stream codec, resolution, fps, sample rate, channels; Shift+F10 / File ▸ Properties | `probe()` already returns all of it (`mpc-media/src/lib.rs:129`); classic `PPageFileInfo*` sheet; also gives testers ground truth | `panel.rs` (new `PanelKind::Properties` reading `MediaInfo`), `menu.rs` File ▸ Properties, `main.rs:138` keeps `MediaInfo` in `Source` | S | #5 (panel) |
| 17 | **Audio extras** — device picker (enumerate cpal devices), audio delay (Numpad −/+), normalisation/regain volume, volume boost up to 200 % | Headphone/speaker switching and out-of-sync audio tracks; classic `PPageAudioRenderer`, `PPageAudioSwitcher`, `ID_VOLUME_BOOST_*` | `mpc-audio/src/cpal_sink.rs:33` (device param), `mpc-audio/src/lib.rs:263` (`apply_volume` gain), `mpc-app/src/audio.rs` (`AudioPacer` offset), `controls.rs:269` | M–L | #1, #10 |
| 18 | **D3D11 renderer + hardware decode (DXVA2/D3D11VA)** — GPU present path, hwaccel decode with software fallback, renderer settings | 4K H.264/HEVC on a laptop throttles in software on the CPU blit (`main.rs:509` softbuffer); classic EVR/DXVA is the expected Windows path. Largest item — schedule last in M7 | `main.rs:509-562` (`present`), `mpc-media/src/video.rs` (hwaccel), new `mpc-app/src/render/` | L | #11 (transform params feed the GPU path), #10 (renderer settings page) |

Not ranked above because they are format/feature breadth outside "normal viewer":
DVD/BD/disc (`ID_FILE_OPENDVDBD`), TV tuner/capture, subtitle download/upload,
web interface, edit-list editor, 57-language UI, 14 video + 8 audio file-type icons.

---

## 5. Acceptance checklist — "same like before, but in Rust"

Each line is one testable statement, traceable to the classic menu item or default key
(`src/mpc-hc/mpc-hc.rc`, `src/mpc-hc/AppSettings.cpp:427`). **Now** is the state of the
app at baseline `5f3ef4f`: ✓ passes today, ~ partial, ✗ fails today (= M7 work, see the
backlog item in brackets).

| # | Acceptance statement | Traceable to | Now |
|---|---|---|---|
| 1 | Launching with no file shows the idle window with the clapperboard logo and an open-files hint; File▸Close returns to it; Q, Esc or Alt+X / File▸Exit quit with exit code 0 | `idle.rs`, ID_FILE_CLOSE_AND_RESTORE, ID_FILE_EXIT | ✓ (Alt+X key missing) |
| 2 | A 1920×1080 video is letterboxed to 16:9 and a 1080×1920 video is pillarboxed and centred in the 896×504 window, never stretched; resizing keeps the aspect | View▸Video Frame▸Default (DAR) | ✓ |
| 3 | Opening a video for the first time sizes the window to the video's aspect instead of leaving the 896×504 default | View▸Video Frame; `MainFrm.cpp` open path | ✗ [#5] |
| 4 | Space toggles play/pause, and the status bar/OSD shows Playing/Paused | Play▸Play/Pause, **Space** | ✓ |
| 5 | `.` stops playback and rewinds to 00:00 with the picture held on the first frame | Play▸Stop, **`.`** | ✗ [#3] (works as `S`) |
| 6 | Left / Right seek back / forward 5 s and the time label updates immediately | ID_PLAY_SEEKBACKWARDMED/FORWARD **← →** | ✓ |
| 7 | Ctrl+Right advances exactly one decoded frame while paused (Ctrl+Left steps back) | Play▸Frame Step, **Ctrl+→ / Ctrl+←** | ✗ [#3] (seek +40 ms, no keys) |
| 8 | Ctrl+Up / Ctrl+Down walk the rate ladder 0.25×→4× and Ctrl+R returns to 1.00×; the status bar shows the rate | Play▸Increase/Decrease/Reset Rate, **Ctrl+↑/↓/R** | ~ [#3] (menu only; no audio stretch) |
| 9 | Ctrl+G opens a time entry and seeks to the typed hh:mm:ss | Navigate▸Go To…, **Ctrl+G** | ✗ [#3] |
| 10 | PgDn / PgUp move to the next / previous playlist entry and wrap at the ends | Navigate▸Next/Previous, **PgDn / PgUp** | ~ [#3] (works as N/P) |
| 11 | At end of file the player follows Play▸After Playback (default Do nothing); Play▸Repeat▸File loops the current file and Repeat▸Forever loops the playlist | ID_AFTERPLAYBACK_*, ID_PLAY_REPEAT_ONEFILE / FOREVER | ✗ [#13] |
| 12 | The menu bar reads File, View, Play, Navigate, Favorites, Help; clicking a title opens its dropdown, hovering another title switches, Esc and clicking outside close it | `mpc-hc.rc:1429` | ~ [#5] (8 menus, 2 extras) |
| 13 | Options… is under View (and Play ▸ Repeat / Volume / Audio Track / Subtitle Track / After Playback submenus exist) | `mpc-hc.rc:1606`, `:1611-1650` | ✗ [#5] |
| 14 | Right-clicking over the video opens the context menu at the cursor with Play/Pause, Stop, Fullscreen, Zoom, On Top, Audio Track, Subtitle Track, Volume, Properties | `IDR_POPUP` / `IDR_POPUPMAIN`, `MainFrm.cpp:3081` | ✗ [#2] |
| 15 | The seek bar sits on its own row directly above the status bar (below the video), with the transport toolbar above the video | `MainFrm.cpp:867-878` (PlayerSeekBar) | ✗ [#5] (slider is in the top toolbar) |
| 16 | Every toolbar button (open, play, pause, stop, prev, `<<`, `>>`, next, step, mute, fullscreen) highlights on hover and performs its named action; `<<`/`>>` seek 10 s | `PlayerToolBar.cpp` | ✓ |
| 17 | The status bar shows state, elapsed/total time, volume, rate, video resolution and file name; clicking the timer switches elapsed ↔ remaining | `PlayerStatusBar.cpp:523-530` | ~ [#6/#5] (no remaining toggle) |
| 18 | Single click on the video toggles play/pause; double-click toggles fullscreen | `ID_VIEW_FULLSCREEN` LDBLCLK, `wmcmd::LUP` | ✓ |
| 19 | In fullscreen the chrome overlays the picture, hides 2.5 s after the last input, and returns on any mouse move or key | `FullscreenWnd.cpp`, `PPageFullscreen` | ✓ |
| 20 | Alt+Enter and F11 toggle fullscreen (double-click still works) | **Alt+Enter**, **F11** | ~ [#3] (works as `F`) |
| 21 | View▸On Top▸Always (Ctrl+A) keeps the window above others, and the choice survives restart | ID_ONTOP_ALWAYS **Ctrl+A**, `iOnTop` | ~ [#3/#1] (menu only, not persisted) |
| 22 | Play▸Audio Track lists every audio stream of the file; A / Shift+A select next / previous and the chosen track is what you hear | ID_STREAM_AUDIO_NEXT **A**, Shift+A | ✗ [#4] (first stream only) |
| 23 | Embedded mkv/mp4 subtitle tracks appear in Subtitle Track and render on the picture | `src/Subtitles`, parser pin | ✗ [#4] (decoder exists, unused) |
| 24 | W toggles subtitles on/off; S / Shift+S select next / previous subtitle track; a sidecar `.srt/.ass/.vtt` loads by itself with the same file name | ID_STREAM_SUB_ONOFF **W**, NEXT **S** | ~ [#3/#12] (works as V / C) |
| 25 | F1 / F2 shift subtitle timing by 50 ms per press and the OSD shows the accumulated offset; Y / U jump to the previous / next cue | ID_SUB_DELAY_DOWN/UP **F1/F2**, ID_GOTO_PREV_SUB/NEXT_SUB **Y/U** | ✗ [#12] |
| 26 | Alt+I saves the current frame (including the subtitle burned in) as PNG/JPG and the OSD confirms the saved path; F5 saves without a dialog | ID_FILE_SAVE_IMAGE **Alt+I**, AUTO **F5**, `MainFrm.cpp:4539` | ✗ [#8] |
| 27 | View▸Video Frame▸Aspect Ratio▸4:3 / 16:9 / Default re-lays out the picture accordingly | ID_ASPECTRATIO_* | ✗ [#11] |
| 28 | File▸Open File (Ctrl+O) and Open Directory pick media; dropped files become the playlist and the first playable starts | ID_FILE_OPENMEDIA **Ctrl+O**, DropTarget | ~ [#3] (keys O, folder picker and drop work) |
| 29 | File▸Recent Files lists the last opened files (and URLs), newest first, across restarts | ID_RECENT_FILES, `MRU` | ✗ [#7] |
| 30 | Opening or passing an `.m3u`/`.pls`/`.mpcpl` file loads the playlist and plays its first entry; Playlist can save `.m3u` | `PlayerPlaylistBar.cpp:1615`, `:875` | ✗ [#9] |
| 31 | L (Ctrl+7) shows a playlist panel with every entry; entries can be clicked, removed and reordered | View▸Playlist **Ctrl+7** | ✗ [#9] (non-interactive overlay) |
| 32 | Volume, mute, window position/size, last open directory, subtitle size and the key map are restored on the next launch | `AppSettings.cpp:744,1298`, `AppSettings.h:447-454` | ✗ [#1] (`persist()` only logs) |
| 33 | Options dialog opens with Playback, Subtitles, Keys, Video and Playlist pages, and each control changes playback and persists | `PPageSheet.cpp:42-66` | ✗ [#10] (3-toggle Settings panel) |
| 34 | Favourites: Shift+Q adds the current file, the entry opens from the Favorites menu, entries survive restart, Remove all empties the list | ID_FAVORITES, `FavoriteAddDlg`, **Shift+Q** | ~ [menu/add/clear/load/save ✓, Shift+Q ✗] |
| 35 | File▸Properties (Shift+F10) shows container, duration, video codec/resolution/fps and audio codec/rate/channels | ID_FILE_PROPERTIES **Shift+F10**, `PPageFileInfoSheet.cpp` | ✗ [#16] |
| 36 | `mpc-app /play /fullscreen /start 60 /volume 50 movie.mkv` opens fullscreen playing from 01:00 at 50 % volume; `/close` closes the running instance; `/new` forces a new instance | `ParseCommandLine` `AppSettings.cpp:2040` | ✗ [#14] (`--help` + paths only) |
| 37 | Launching with a file while an instance is running hands the file to that window and focuses it | `mplayerc.cpp:1564`, `:1291` | ✗ [#15] |
| 38 | OSD shows "Volume 45 %", "Speed 1.25×", "Seek to 01:23", the track name and the file name on open, top-left, for ~2 s, without stealing keyboard focus | `CVMROSD` `VMROSD.h:49`, Ctrl+I / N | ✗ [#6] |
| 39 | After the MSI is installed, Explorer's "Open with" lists MPC-HC Rust and `.mp4/.mkv/.mp3` open the player | MSI `mpc-app.wxs:62-125`, `/regvid` | ~ [#18] (MSI registers Video/Audio ProgIds; no per-type icons/playlist ProgId) |
| 40 | A 4K HEVC file decodes with GPU assistance and plays without frame drops on a Windows GPU | EVR/DXVA `EVRAllocatorPresenter.cpp` | ✗ [#18] (software decode + CPU blit) |

The checklist covers every area named in the brief — File, Playback, Navigation/timeline,
Audio, Video, Subtitles, Playlist, Menus, Options/persistence, Favourites, Status bar,
OSD, Media info, CLI, single instance, file types; UI languages follow once strings are
externalised (#14/#36).

---

## 6. How to verify

### 6.1 Automated gates (must stay green on every PR)

```
cd rust
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # 157 passed at baseline 5f3ef4f
```

- Linux smoke (`.github/workflows/linux-smoke.yml` → `rust/scripts/linux-smoke.sh`):
  Xvfb + `xdotool` + ImageMagick; asserts the idle window renders non-blank and logs `window ready`, a generated
  clip opens (window title contains `clip.mp4`), ALSA absence degrades to silence, no
  panic/decode failure in the log, and SIGTERM exits 143 (the log also prints
  `first video frame presented`).
- Windows smoke: `.github/workflows/windows-smoke.yml` with
  `rust/packaging/windows/smoke-launch.ps1` (launch, wait, kill) and `test-msi.ps1`
  (install MSI, check registry associations, uninstall).
- Any change in the 157 total must be stated in the PR body (new tests added/renamed),
  never silently absorbed.

### 6.2 Windows manual pass (the checklist in §5)

Install the MSI on Windows, then run through §5 with this sample set:

| Sample | Purpose |
|---|---|
| `landscape.mp4` 1920×1080, H.264 + AAC, 30 s | letterbox, seek, status text, screenshot |
| `vertical.mp4` 1080×1920, 15 s | pillarbox (#2), window resize |
| `multi.mkv` 2 audio tracks + 2 embedded text subs + sidecar `multi.en.srt` | tracks (#24/#25), subtitle toggle/cycle (#26) |
| `clip25.mp4` 25 fps, 10 s | frame step / step back (#8) |
| `list.m3u` with 3 entries | playlist load, next/prev wrap, repeat (#11/#12/#30) |
| `4k_hevc.mkv` | hardware decode (#40) |

Per item record pass/fail plus the item number. Capture at least these screenshots
(one PNG each, named by the item number):

| Screenshot | What it must show |
|---|---|
| `idle.png` (#1) | Dark window, MPC-HC clapperboard logo, open-files hint, no video |
| `windowed.png` (#2, #5, #19) | 896×504 window: menu bar 24 px, toolbar 36 px (transport, seek slider, time, volume), picture, status bar 22 px with the status line |
| `menu.png` (#14, #15) | A dropdown open directly under its menu title, hover highlight on the active title |
| `context.png` (#16, after M7) | Right-click menu drawn at the mouse position over the picture |
| `fullscreen.png` (#21) | Picture edge-to-edge, no bars, chrome hidden after 2.5 s idle |
| `osd.png` (#38, after M7) | "Volume 45 %" / "Speed 1.25×" at the top-left over the picture |
| `tracks.png` (#24, #25, after M7) | Play ▸ Audio Track / Subtitle Track lists showing both streams of `multi.mkv` |

Also keep `%LOCALAPPDATA%\mpc-app\mpc-app.log` for the session — it records the audio sink
format, `window ready`, `first video frame presented`, and any decode error.

### 6.3 Sign-off rule for "same like before, but in Rust"

- Every §5 row must be **✓**, or **~** with a written equivalence (same outcome, different
  key/placement) accepted by the reviewer, or **✗** with an explicit backlog number.
- Items deliberately out of scope for M7 — DVD/BD/disc, TV capture, subtitle
  download/upload, web interface, edit-list editor, 57-language UI — are listed in §4's
  closing note and must stay out of the "same like before" claim unless scheduled.
- The parity audit is re-run (this document updated in place) after each milestone; the
  "Now" column is the delta log.

### 6.4 Deliberate differences already visible (not bugs)

- **Close clears the playlist** (`controls.rs:236`); classic keeps it.
- **End of file always advances** to the next playlist entry (`main.rs:793`); classic's
  default is "Do nothing" — fixed by backlog #13.
- **Keys** differ (table in §3.12) until backlog #3 lands.
- **Rate only moves the clock**; audio is re-paced, not time-stretched (backlog #3 note / #17).
- **Settings do not persist** yet — `Settings::persist()` writes a log line only
  (backlog #1).
