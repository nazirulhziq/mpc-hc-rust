use std::fs;
use std::path::{Path, PathBuf};

use mpc_subtitle::{cues_at, parse_ass, parse_srt, parse_vtt, Cue};

#[derive(Default)]
pub(crate) struct Sidecars {
    files: Vec<PathBuf>,
    selected: usize,
    enabled: bool,
    cues: Option<Vec<Cue>>,
    text: String,
    next_text: String,
}

impl Sidecars {
    pub(crate) fn new(media: &Path) -> Self {
        let files = ["ass", "ssa", "srt", "vtt"]
            .into_iter()
            .map(|ext| media.with_extension(ext))
            .filter(|path| path.is_file())
            .collect();
        let mut tracks = Self {
            files,
            enabled: true,
            ..Self::default()
        };
        tracks.reload();
        tracks
    }

    pub(crate) fn cycle(&mut self) {
        if !self.files.is_empty() {
            self.selected = (self.selected + 1) % self.files.len();
            self.reload();
        }
    }

    pub(crate) fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Add an externally picked subtitle file and make it the active track.
    pub(crate) fn add_file(&mut self, path: PathBuf) -> bool {
        if !path.is_file() {
            return false;
        }
        self.files.push(path);
        self.selected = self.files.len() - 1;
        self.enabled = true;
        self.reload();
        true
    }

    pub(crate) fn update(&mut self, position_ms: i64) -> bool {
        self.next_text.clear();
        if let (true, Some(cues)) = (self.enabled, &self.cues) {
            for cue in cues_at(cues, position_ms).filter(|cue| !cue.text.is_empty()) {
                if !self.next_text.is_empty() {
                    self.next_text.push('\n');
                }
                self.next_text.push_str(&cue.text);
            }
        }
        if self.next_text == self.text {
            return false;
        }
        std::mem::swap(&mut self.next_text, &mut self.text);
        true
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    #[allow(dead_code)]
    pub(crate) fn title_suffix(&self) -> String {
        self.file()
            .and_then(Path::file_name)
            .map_or_else(String::new, |name| {
                let state = match (self.cues.is_some(), self.enabled) {
                    (false, _) => " (unavailable)",
                    (true, false) => " (off)",
                    (true, true) => "",
                };
                format!(" | Subs: {}{state}", name.to_string_lossy())
            })
    }

    fn file(&self) -> Option<&Path> {
        self.files.get(self.selected).map(PathBuf::as_path)
    }

    fn reload(&mut self) {
        self.cues = self.file().and_then(|path| match read_cues(path) {
            Ok(cues) => Some(cues),
            Err(err) => {
                crate::diagnostics::write(format_args!(
                    "mpc-app: could not load subtitle {}: {err}",
                    path.display()
                ));
                None
            }
        });
    }
}

fn read_cues(path: &Path) -> Result<Vec<Cue>, Box<dyn std::error::Error>> {
    let input = fs::read_to_string(path)?;
    Ok(match path.extension().and_then(|ext| ext.to_str()) {
        Some("ass" | "ssa") => {
            let mut cues = parse_ass(&input)?;
            for cue in &mut cues {
                cue.text = strip_markup(&cue.text, '{', '}', |tag| tag.starts_with('\\'))
                    .replace("\\h", " ");
            }
            cues
        }
        Some("srt") => parse_srt(&input)?,
        Some("vtt") => {
            let mut cues = parse_vtt(&input)?;
            for cue in &mut cues {
                cue.text = strip_markup(&cue.text, '<', '>', is_vtt_tag)
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&nbsp;", " ")
                    .replace("&lrm;", "")
                    .replace("&rlm;", "")
                    .replace("&amp;", "&");
            }
            cues
        }
        _ => unreachable!("only supported sidecar extensions are discovered"),
    })
}

fn strip_markup(text: &str, open: char, close: char, is_tag: impl Fn(&str) -> bool) -> String {
    let mut parts = text.split(open);
    let mut plain = String::from(parts.next().unwrap_or_default());
    for part in parts {
        if let Some((_, after)) = part.split_once(close).filter(|(tag, _)| is_tag(tag)) {
            plain.push_str(after);
        } else {
            plain.push(open);
            plain.push_str(part);
        }
    }
    plain
}

fn is_vtt_tag(tag: &str) -> bool {
    let name = tag.trim_start_matches('/').split(['.', ' ', '\t']).next();
    matches!(
        name,
        Some("c" | "i" | "b" | "u" | "ruby" | "rt" | "v" | "lang")
    ) || (tag.contains(':')
        && tag
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b':'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_playback_clock_in_both_directions_and_combines_overlaps() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("clip.mp4");
        fs::write(
            media.with_extension("srt"),
            concat!(
                "1\n00:00:01,000 --> 00:00:02,000\nFirst\nline\n\n",
                "2\n00:00:01,500 --> 00:00:02,000\nSecond\n\n",
                "3\n00:00:03,000 --> 00:00:04,000\nThird\n"
            ),
        )
        .unwrap();
        let mut tracks = Sidecars::new(&media);

        for (time, changed, text) in [
            (999, false, ""),
            (1000, true, "First\nline"),
            (1200, false, "First\nline"),
            (1500, true, "First\nline\nSecond"),
            (2000, true, ""),
            (3000, true, "Third"),
            (4000, true, ""),
            (1500, true, "First\nline\nSecond"),
        ] {
            assert_eq!(tracks.update(time), changed, "at {time} ms");
            assert_eq!(tracks.text(), text, "at {time} ms");
        }
        tracks.toggle();
        assert!(tracks.update(1500));
        assert_eq!(tracks.text(), "");
        tracks.toggle();
        assert!(tracks.update(1500));
        assert_eq!(tracks.text(), "First\nline\nSecond");
    }

    #[test]
    fn cycles_in_preference_order_and_reloads_file_on_return() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("film ü.cut.mkv");
        let ass_header = "[Events]\nFormat: Start, End, Text\n";
        let write_ass = |ext, text| {
            fs::write(
                media.with_extension(ext),
                format!("{ass_header}Dialogue: 0:00:00.00,0:00:01.00,{text}\n"),
            )
            .unwrap();
        };
        fs::write(
            media.with_extension("vtt"),
            "WEBVTT\n\n00:00.000 --> 00:01.000\nVTT\n",
        )
        .unwrap();
        fs::write(
            media.with_extension("srt"),
            "1\n00:00:00,000 --> 00:00:01,000\nSRT\n",
        )
        .unwrap();
        write_ass("ssa", "SSA");
        write_ass("ass", "ASS");
        let mut tracks = Sidecars::new(&media);
        for (ext, text) in [
            ("ass", "ASS"),
            ("ssa", "SSA"),
            ("srt", "SRT"),
            ("vtt", "VTT"),
            ("ass", "Updated"),
        ] {
            assert_eq!(tracks.file(), Some(media.with_extension(ext).as_path()));
            assert!(tracks.update(500));
            assert_eq!(tracks.text(), text);
            if ext == "ass" {
                write_ass("ass", "Updated");
            }
            tracks.cycle();
        }
    }

    #[test]
    fn renders_dialogue_without_ass_overrides_or_vtt_markup() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("subs.mp4");
        fs::write(media.with_extension("ass"), "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:00.00,0:00:01.00,{\\i1}One{\\i0}\\hTwo\\NThree\n").unwrap();
        fs::write(media.with_extension("vtt"), "WEBVTT\n\n00:00.000 --> 00:01.000\n<v Alice><i>One</i> &amp; Two\nThird &lt; 4 <00:00.500>words\n").unwrap();
        let mut tracks = Sidecars::new(&media);
        tracks.update(500);
        assert_eq!(tracks.text(), "One Two\nThree");
        tracks.cycle();
        tracks.update(500);
        assert_eq!(tracks.text(), "One & Two\nThird < 4 words");
    }

    #[test]
    fn failed_preferred_file_is_reported_and_does_not_mask_cycle() {
        let dir = tempfile::tempdir().unwrap();
        let media = dir.path().join("clip.mp4");
        fs::write(media.with_extension("ass"), [0xff]).unwrap();
        fs::write(
            media.with_extension("srt"),
            "1\n00:00:00,000 --> 00:00:01,000\nOK\n",
        )
        .unwrap();
        let mut tracks = Sidecars::new(&media);
        assert_eq!(tracks.title_suffix(), " | Subs: clip.ass (unavailable)");
        assert!(!tracks.update(500));
        tracks.cycle();
        assert_eq!(tracks.title_suffix(), " | Subs: clip.srt");
        assert!(tracks.update(500));
        assert_eq!(tracks.text(), "OK");
    }
}
