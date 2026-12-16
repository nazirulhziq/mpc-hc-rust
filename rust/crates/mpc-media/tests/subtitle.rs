use std::{fs, io, path::Path, process::Command};

use mpc_core::TimeMs;
use mpc_media::{normalize_text, probe, MediaError, StreamKind, SubtitleDecoder, SubtitleEvent};

const SRT: &str = "1\n00:00:00,200 --> 00:00:01,000\nHello world\n\n2\n00:00:01,500 --> 00:00:02,000\nSecond cue\n";

const ASS: &str = r"[Script Info]
ScriptType: v4.00+
PlayResX: 384
PlayResY: 288

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,DejaVu Sans,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.20,0:00:01.00,Default,,0,0,0,,{\an8}Styled {\i1}first{\i0}\Nsecond\hline
Dialogue: 0,0:00:01.20,0:00:01.40,Default,,0,0,0,,{\an8}
Dialogue: 0,0:00:01.50,0:00:02.00,Default,,0,0,0,,Plain cue
Dialogue: 0,0:00:01.50,0:00:02.00,Default,,0,0,0,,Plain cue
";

/// Run ffmpeg, or return `None` when the CLI is missing outside CI.
fn ffmpeg(args: &[&str], output_dir: &Path) -> Option<bool> {
    let result = Command::new("ffmpeg")
        .current_dir(output_dir)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output();
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if std::env::var_os("CI").is_some() {
                panic!("ffmpeg CLI not found on PATH (required in CI)");
            }
            eprintln!("skipping embedded subtitle fixture: ffmpeg CLI not found on PATH");
            Some(false)
        }
        Err(error) => panic!("run ffmpeg fixture generator: {error}"),
        Ok(output) => {
            assert!(
                output.status.success(),
                "ffmpeg {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
            Some(true)
        }
    }
}

fn video_args() -> [&'static str; 4] {
    ["-f", "lavfi", "-i", "color=c=black:s=64x48:r=10:d=2"]
}

fn mux(
    temp: &Path,
    name: &str,
    subtitle: &str,
    codec: &str,
    container: &str,
) -> Option<std::path::PathBuf> {
    fs::write(temp.join("subs.src"), subtitle).unwrap();
    let out = temp.join(name);
    let mut args: Vec<String> = video_args().iter().map(|s| s.to_string()).collect();
    args.extend(
        [
            "-i", "subs.src", "-map", "0:v", "-map", "1:0", "-t", "2", "-c:v", "mpeg4", "-c:s",
            codec, "-f", container,
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    args.push(out.to_string_lossy().into_owned());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    ffmpeg(&refs, temp)?.then_some(out)
}

fn events(path: &Path, index: usize) -> Vec<SubtitleEvent> {
    let mut decoder = SubtitleDecoder::open(path, index).unwrap();
    let mut out = Vec::new();
    while let Some(event) = decoder.next_event().unwrap() {
        out.push(event);
    }
    assert!(decoder.next_event().unwrap().is_none(), "stays at EOF");
    out
}

fn check_cues(events: &[SubtitleEvent], expected: &[(i64, i64, &str)]) {
    assert_eq!(events.len(), expected.len(), "events: {events:?}");
    for (event, &(start, end, text)) in events.iter().zip(expected) {
        assert_eq!(event.start_ms, start, "event: {event:?}");
        assert_eq!(event.end_ms, Some(end), "event: {event:?}");
        assert_eq!(event.text, text, "event: {event:?}");
    }
}

#[test]
fn mkv_and_mp4_embedded_subtitles_decode_and_seek() {
    let temp = tempfile::tempdir().unwrap();
    let mkv = mux(temp.path(), "fixture.mkv", SRT, "srt", "matroska");
    let Some(mkv) = mkv else { return };
    let mp4 = mux(temp.path(), "fixture.mp4", SRT, "mov_text", "mp4").unwrap();

    for (path, codec) in [(&mkv, "subrip"), (&mp4, "mov_text")] {
        let info = probe(path).unwrap();
        let subtitle_info = info
            .streams
            .iter()
            .find(|stream| stream.kind == StreamKind::Subtitle)
            .unwrap_or_else(|| panic!("no subtitle stream in {}", path.display()));
        assert_eq!(subtitle_info.codec, codec, "path: {}", path.display());
        assert!(info.streams.iter().any(|s| s.kind == StreamKind::Video));

        let decoded = events(path, subtitle_info.index);
        check_cues(
            &decoded,
            &[(200, 1000, "Hello world"), (1500, 2000, "Second cue")],
        );

        let mut decoder = SubtitleDecoder::open(path, subtitle_info.index).unwrap();
        decoder.seek(TimeMs(1500)).unwrap();
        let after_seek = decoder.next_event().unwrap().unwrap();
        assert_eq!(
            after_seek,
            SubtitleEvent {
                start_ms: 1500,
                end_ms: Some(2000),
                text: "Second cue".into(),
            }
        );
        assert!(decoder.next_event().unwrap().is_none());

        decoder.seek(TimeMs::ZERO).unwrap();
        assert_eq!(decoder.next_event().unwrap().unwrap(), decoded[0]);
    }
}

#[test]
fn ass_overrides_and_escapes_are_normalised() {
    let temp = tempfile::tempdir().unwrap();
    let mkv = mux(temp.path(), "ass.mkv", ASS, "ass", "matroska");
    let Some(mkv) = mkv else { return };

    let info = probe(&mkv).unwrap();
    let subtitle_info = info
        .streams
        .iter()
        .find(|stream| stream.kind == StreamKind::Subtitle)
        .unwrap();
    assert_eq!(subtitle_info.codec, "ass");

    let decoded = events(&mkv, subtitle_info.index);
    check_cues(
        &decoded,
        &[
            (200, 1000, "Styled first\nsecond line"),
            (1500, 2000, "Plain cue"),
        ],
    );

    let mut decoder = SubtitleDecoder::open(&mkv, subtitle_info.index).unwrap();
    decoder.seek(TimeMs(1500)).unwrap();
    assert_eq!(decoder.next_event().unwrap().unwrap().text, "Plain cue");
}

#[test]
fn bogus_file_and_non_subtitle_streams_error() {
    let temp = tempfile::tempdir().unwrap();
    let bogus = temp.path().join("bogus.mkv");
    fs::write(&bogus, "not a video").unwrap();
    for path in [bogus, temp.path().join("missing.mkv")] {
        assert!(SubtitleDecoder::open(&path, 0).is_err());
    }

    let mkv = mux(temp.path(), "fixture.mkv", SRT, "srt", "matroska");
    let Some(mkv) = mkv else { return };
    let info = probe(&mkv).unwrap();
    let subtitle_index = info
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Subtitle)
        .unwrap()
        .index;
    let video_index = info
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .unwrap()
        .index;
    assert!(matches!(
        SubtitleDecoder::open(&mkv, video_index),
        Err(MediaError::WrongStreamKind {
            expected: StreamKind::Subtitle,
            actual: StreamKind::Video,
            ..
        })
    ));
    assert!(matches!(
        SubtitleDecoder::open(&mkv, usize::MAX),
        Err(MediaError::StreamNotFound(_))
    ));
    assert!(SubtitleDecoder::open(&mkv, subtitle_index).is_ok());
}

#[test]
fn normalize_text_strips_overrides_and_escapes() {
    assert_eq!(
        normalize_text(r"{\an8}{\i1}Hello{\i0}\Nworld\hline"),
        "Hello\nworld line"
    );
    assert_eq!(normalize_text("  \n {\\an8} \n "), "");
    assert_eq!(normalize_text(r"a\nb"), "a\nb");
    assert_eq!(normalize_text(r"trailing\N"), "trailing");
}
