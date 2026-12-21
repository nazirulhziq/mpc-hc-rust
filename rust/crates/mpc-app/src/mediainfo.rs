//! Human-readable media summary for the Properties panel: container, file
//! size, length, creation time, and one line each for the first video and
//! audio stream (codec, resolution, fps, sample rate, channels).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use mpc_media::StreamKind;

/// Build `(label, value)` rows for `path`. Streams that cannot be probed still
/// yield the file facts; missing values read `—`.
pub(crate) fn describe(path: &Path) -> Vec<(String, String)> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let mut rows = vec![("File".to_string(), name)];

    if let Ok(info) = mpc_media::probe(path) {
        rows.push(("Type".to_string(), container(&info.format, path)));
        if let Some(duration) = info.duration {
            rows.push((
                "Media length".to_string(),
                clock(duration.as_ms().max(0) as u64),
            ));
        }
        if let Ok(meta) = std::fs::metadata(path) {
            rows.push((
                "Size".to_string(),
                match meta.len() {
                    0 => "empty".to_string(),
                    n => format!("{} ({} bytes)", human_size(n), group(n)),
                },
            ));
        }
        if let Ok(meta) = std::fs::metadata(path) {
            if let Ok(time) = meta.created().or_else(|_| meta.modified()) {
                rows.push(("Created".to_string(), timestamp(time)));
            }
        }
        let video = info.streams.iter().find(|s| s.kind == StreamKind::Video);
        let audio = info.streams.iter().find(|s| s.kind == StreamKind::Audio);
        rows.push((
            "Video".to_string(),
            video.map(video_line).unwrap_or_else(|| "—".to_string()),
        ));
        rows.push((
            "Audio".to_string(),
            audio.map(audio_line).unwrap_or_else(|| "—".to_string()),
        ));
        let subs = info
            .streams
            .iter()
            .filter(|s| s.kind == StreamKind::Subtitle)
            .count();
        rows.push((
            "Streams".to_string(),
            format!(
                "{} video, {} audio, {subs} subtitle",
                usize::from(video.is_some()),
                usize::from(audio.is_some()),
            ),
        ));
    } else if let Ok(meta) = std::fs::metadata(path) {
        rows.push((
            "Size".to_string(),
            format!("{} ({} bytes)", human_size(meta.len()), group(meta.len())),
        ));
    }
    rows
}

/// Container label: uppercased extension when there is one, else the first
/// FFmpeg format name (which is a comma-separated alias list).
fn container(format: &str, path: &Path) -> String {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if !ext.is_empty() && ext.len() <= 5 {
            return ext.to_ascii_uppercase();
        }
    }
    let first = format.split(',').next().unwrap_or("unknown").trim();
    first.to_ascii_uppercase()
}

fn video_line(stream: &mpc_media::StreamInfo) -> String {
    let mut parts = vec![codec_name(&stream.codec, true)];
    if let (Some(w), Some(h)) = (stream.width, stream.height) {
        parts.push(format!("{w}×{h}"));
    }
    if let Some(fps) = stream.fps {
        if fps > 0.0 {
            parts.push(format!("{} fps", trim_float(fps)));
        }
    }
    parts.join(" · ")
}

fn audio_line(stream: &mpc_media::StreamInfo) -> String {
    let mut parts = vec![codec_name(&stream.codec, false)];
    if let Some(rate) = stream.sample_rate {
        parts.push(format!("{rate} Hz"));
    }
    if let Some(channels) = stream.channels {
        parts.push(channels_name(channels));
    }
    parts.join(" · ")
}

/// Map FFmpeg's short codec names to the labels people expect.
pub(crate) fn codec_name(codec: &str, video: bool) -> String {
    let lower = codec.to_ascii_lowercase();
    let named = match lower.as_str() {
        "h264" | "avc1" => "H.264",
        "hevc" | "h265" => "HEVC",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg4" => "MPEG-4",
        "mpeg2video" => "MPEG-2",
        "aac" => "AAC",
        "mp3" => "MP3",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "flac" => "FLAC",
        "ac3" => "AC-3",
        "eac3" => "E-AC-3",
        "alac" => "ALAC",
        "dts" => "DTS",
        _ if lower.starts_with("pcm_") => "PCM",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    if video && lower.is_empty() {
        return "—".to_string();
    }
    let mut chars = codec.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "—".to_string(),
    }
}

/// Channel layout label from a channel count.
pub(crate) fn channels_name(channels: u16) -> String {
    match channels {
        1 => "mono".to_string(),
        2 => "stereo".to_string(),
        3 => "2.1".to_string(),
        4 => "quad".to_string(),
        6 => "5.1".to_string(),
        7 => "6.1".to_string(),
        8 => "7.1".to_string(),
        n => format!("{n} ch"),
    }
}

/// Decimal size without trailing zeros: `19.7 MB`, `512 B`, `1.4 GB`.
pub(crate) fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{} {}", trim_float(value), UNITS[unit])
}

fn trim_float(value: f64) -> String {
    let rounded = format!("{value:.2}");
    let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

/// `20742434` -> `20,742,434`.
fn group(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// `hh:mm:ss` from a millisecond position/duration.
pub(crate) fn clock(ms: u64) -> String {
    let total = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total / 60) % 60,
        total % 60
    )
}

/// `YYYY-MM-DD HH:MM:SS` in UTC (no timezone database needed).
pub(crate) fn timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    (y, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn formats_sizes_and_counts() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1 KB");
        assert_eq!(human_size(20_742_434), "19.78 MB");
        assert_eq!(group(20_742_434), "20,742,434");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
    }

    #[test]
    fn names_codecs_and_channels() {
        assert_eq!(codec_name("h264", true), "H.264");
        assert_eq!(codec_name("aac", false), "AAC");
        assert_eq!(codec_name("vp9", true), "VP9");
        assert_eq!(codec_name("pcm_s16le", false), "PCM");
        assert_eq!(channels_name(1), "mono");
        assert_eq!(channels_name(2), "stereo");
        assert_eq!(channels_name(6), "5.1");
        assert_eq!(channels_name(5), "5 ch");
    }

    #[test]
    fn clock_format() {
        assert_eq!(clock(0), "00:00:00");
        assert_eq!(clock(61_000), "00:01:01");
        assert_eq!(clock(3_723_000), "01:02:03");
    }

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01 00:00:00 UTC");
        // 2026-06-02 19:45:40 UTC
        let t = UNIX_EPOCH + Duration::from_secs(1_780_429_540);
        assert_eq!(timestamp(t), "2026-06-02 19:45:40 UTC");
    }

    #[test]
    fn container_prefers_extension() {
        assert_eq!(
            container("mov,mp4,m4a,3gp,3g2,mj2", Path::new("a.MP4")),
            "MP4"
        );
        assert_eq!(container("matroska,webm", Path::new("a.mkv")), "MKV");
        assert_eq!(container("matroska,webm", Path::new("noext")), "MATROSKA");
    }
}
