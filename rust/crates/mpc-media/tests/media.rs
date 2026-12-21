use std::{fs, io, process::Command};

use mpc_core::TimeMs;
use mpc_media::{probe, AudioDecoder, MediaError, StreamKind, VideoDecoder};

#[test]
fn probe_decode_drain_and_seek() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fixture ü.mp4");
    let result = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=98x66:rate=12,format=yuv420p",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "1.5",
            "-c:v",
            "mpeg4",
            "-g",
            "4",
            "-bf",
            "1",
            "-c:a",
            "aac",
            "-ac",
            "2",
        ])
        .arg(&path)
        .output();
    let output = match result {
        Err(err) if err.kind() == io::ErrorKind::NotFound && std::env::var_os("CI").is_none() => {
            eprintln!("skipping media fixture: ffmpeg CLI not found on PATH");
            return;
        }
        result => result.expect("run ffmpeg fixture generator"),
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let info = probe(&path).unwrap();
    assert!(info.format.split(',').any(|name| name == "mp4"));
    assert!((1400..=1600).contains(&info.duration.unwrap().as_ms()));
    assert_eq!(info.streams.len(), 2);
    let video_info = info
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Video)
        .unwrap();
    let audio_info = info
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(video_info.codec, "mpeg4");
    assert_eq!((video_info.width, video_info.height), (Some(98), Some(66)));
    assert!((video_info.fps.unwrap() - 12.0).abs() < 0.01);
    assert_eq!(audio_info.codec, "aac");
    assert_eq!(
        (audio_info.sample_rate, audio_info.channels),
        (Some(48000), Some(2))
    );
    assert!(matches!(
        VideoDecoder::open(&path, audio_info.index),
        Err(MediaError::WrongStreamKind { .. })
    ));
    assert!(matches!(
        AudioDecoder::open(&path, usize::MAX),
        Err(MediaError::StreamNotFound(_))
    ));

    let mut video = VideoDecoder::open(&path, video_info.index).unwrap();
    let mut video_pts = Vec::new();
    while let Some(frame) = video.next_frame().unwrap() {
        assert_eq!((frame.width, frame.height), (98, 66));
        assert_eq!(frame.rgba.len(), 98 * 66 * 4);
        assert!(frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255));
        video_pts.push(frame.pts_ms);
    }
    assert_eq!(video_pts.len(), 18, "includes reordered frames at EOF");
    assert!(video_pts.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(video.next_frame().unwrap().is_none());
    video.seek(TimeMs(750)).unwrap();
    assert!((750..=850).contains(&video.next_frame().unwrap().unwrap().pts_ms));
    video.seek(TimeMs::ZERO).unwrap();
    assert_eq!(video.next_frame().unwrap().unwrap().pts_ms, video_pts[0]);

    let mut audio = AudioDecoder::open(&path, audio_info.index).unwrap();
    let mut last_pts = None;
    let mut nonzero = false;
    let mut sample_frames = 0;
    while let Some(frame) = audio.next_frame().unwrap() {
        assert_eq!((frame.channels, frame.sample_rate), (2, 48000));
        assert!(!frame.samples.is_empty());
        assert_eq!(frame.samples.len() % usize::from(frame.channels), 0);
        assert!(last_pts.is_none_or(|pts| frame.pts_ms > pts));
        assert!(frame.samples.iter().all(|sample| sample.is_finite()));
        nonzero |= frame.samples.iter().any(|sample| sample.abs() > 0.01);
        sample_frames += frame.samples.len() / usize::from(frame.channels);
        last_pts = Some(frame.pts_ms);
    }
    assert!(nonzero);
    assert!((71000..=73500).contains(&sample_frames));
    audio.seek(TimeMs(750)).unwrap();
    assert!((750..=775).contains(&audio.next_frame().unwrap().unwrap().pts_ms));
    audio.seek(TimeMs::ZERO).unwrap();
    assert!((0..=22).contains(&audio.next_frame().unwrap().unwrap().pts_ms));
}

#[test]
fn invalid_and_missing_media_return_errors() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("not-a-movie.txt");
    fs::write(&path, "not a movie").unwrap();
    for path in [path, temp.path().join("missing.mp4")] {
        let error = probe(&path).unwrap_err();
        assert!(matches!(error, MediaError::Ffmpeg(_)));
        assert!(!error.to_string().is_empty());
        assert!(VideoDecoder::open(&path, 0).is_err());
        assert!(AudioDecoder::open(&path, 0).is_err());
    }
    assert!(matches!(
        probe(std::path::Path::new("bad\0path")),
        Err(MediaError::InvalidPath(_))
    ));
}

/// HD footage tagged BT.709 must be converted with the BT.709 matrix, not
/// swscale's BT.601 default, so the colours match FFmpeg's own RGBA conversion.
#[test]
fn hd_bt709_yuv_conversion_matches_ffmpeg_matrix() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("bt709.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=5",
            "-frames:v",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libx264",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-colorspace",
            "bt709",
        ])
        .arg(&path)
        .status();
    if matches!(&generated, Err(err) if err.kind() == io::ErrorKind::NotFound && std::env::var_os("CI").is_none())
    {
        eprintln!("skipping colour fixture: ffmpeg CLI not found on PATH");
        return;
    }
    assert!(generated.unwrap().success());

    // What FFmpeg itself produces for the same frame with its metadata honoured.
    let reference = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(&path)
        .args(["-frames:v", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    assert!(reference.status.success());

    let mut decoder = VideoDecoder::open(&path, 0).unwrap();
    let frame = decoder.next_frame().unwrap().expect("one frame");
    assert_eq!(frame.rgba.len(), reference.stdout.len());
    let max_diff = frame
        .rgba
        .iter()
        .zip(&reference.stdout)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    let mean: f64 = frame
        .rgba
        .iter()
        .zip(&reference.stdout)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / frame.rgba.len() as f64;
    // swscale rounding can differ by a step between runs, but a wrong matrix
    // (BT.601 on BT.709 data) pushes mean error far above this.
    assert!(mean < 1.5, "mean channel error {mean:.2} (max {max_diff})");
}
