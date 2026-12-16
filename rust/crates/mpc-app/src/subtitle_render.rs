use mpc_media::VideoFrame;

mod font;

pub(crate) fn draw_subtitle(frame: &mut VideoFrame, text: &str) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    if text.is_empty()
        || width.checked_mul(height).and_then(|n| n.checked_mul(4)) != Some(frame.rgba.len())
        || width < 13
        || height < 10
    {
        return;
    }

    // Capitals are seven bitmap rows; aim for one sixteenth of the frame height.
    let max_width = (width as u64 * 4 / 5) as usize;
    let scale = ((height + 56) / 112).clamp(1, (max_width - 2) / 8);
    let cell = 8 * scale;
    let step = 9 * scale;
    let outline = if scale >= 3 && cell + 4 <= max_width {
        2
    } else {
        1
    };
    let bottom = height - (height / 32).max(outline);
    let max_lines = ((bottom - outline + scale) / step).min(3);
    let lines = wrap_lines(text, (max_width - 2 * outline) / cell, max_lines);
    if lines.is_empty() {
        return;
    }
    let top = bottom - (lines.len() * step - scale);

    let (pixels, _) = frame.rgba.as_chunks_mut::<4>();
    // Outline all glyphs first, so overlapping outlines cannot erase a fill.
    for (padding, color) in [(outline, [0, 0, 0, 255]), (0, [255; 4])] {
        for (line_no, line) in lines.iter().enumerate() {
            let left = (width - line.chars().count() * cell) / 2;
            for (column, c) in line.chars().enumerate() {
                let ascii = if (' '..='~').contains(&c) {
                    c as u8
                } else {
                    b'?'
                };
                let glyph = &font::ASCII[(ascii - b' ') as usize];
                for (row, bits) in glyph.iter().enumerate() {
                    for bit in 0..8 {
                        if bits & (1 << bit) == 0 {
                            continue;
                        }
                        let x = left + column * cell + bit * scale;
                        let y = top + line_no * step + row * scale;
                        for scanline in y - padding..y + scale + padding {
                            let start = scanline * width + x - padding;
                            pixels[start..start + scale + 2 * padding].fill(color);
                        }
                    }
                }
            }
        }
    }
}

fn wrap_lines(text: &str, columns: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if columns == 0 || max_lines == 0 {
        return lines;
    }
    for hard_line in text.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for mut word in hard_line.split_ascii_whitespace() {
            if used > 0 && word.chars().nth(columns.saturating_sub(used + 1)).is_some() {
                lines.push(std::mem::take(&mut line));
                if lines.len() == max_lines {
                    return lines;
                }
                used = 0;
            }
            while let Some((split, _)) = word.char_indices().nth(columns) {
                let (chunk, rest) = word.split_at(split);
                lines.push(chunk.to_owned());
                if lines.len() == max_lines {
                    return lines;
                }
                word = rest;
            }
            if used > 0 {
                line.push(' ');
                used += 1;
            }
            line.push_str(word);
            used += word.chars().count();
        }
        lines.push(line);
        if lines.len() == max_lines {
            break;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACKGROUND: [u8; 4] = [85, 105, 130, 255];

    fn frame(width: u32, height: u32) -> VideoFrame {
        VideoFrame {
            pts_ms: 0,
            width,
            height,
            rgba: BACKGROUND.repeat((width * height) as usize),
        }
    }

    #[test]
    fn wraps_words_preserves_line_breaks_and_caps_at_three_lines() {
        assert_eq!(
            wrap_lines("abc de fgh\nijklmn extra", 6, 3),
            ["abc de", "fgh", "ijklmn"]
        );
        assert_eq!(wrap_lines("a\n\nb", 6, 3), ["a", "", "b"]);
        assert_eq!(wrap_lines("ab無cd", 3, 3), ["ab無", "cd"]);
    }

    #[test]
    fn blits_white_and_black_only_in_expected_bottom_center_box() {
        let mut video = frame(96, 112);
        draw_subtitle(&mut video, "A");
        let mut white = 0;
        let mut black = 0;
        for (i, pixel) in video.rgba.as_chunks::<4>().0.iter().enumerate() {
            if *pixel != BACKGROUND {
                assert!((43..=50).contains(&(i % 96)) && (100..=108).contains(&(i / 96)));
                match pixel {
                    [255, 255, 255, 255] => white += 1,
                    [0, 0, 0, 255] => black += 1,
                    _ => panic!("unexpected pixel: {pixel:?}"),
                }
            }
        }
        assert!(white > 0 && black > 0);
    }

    #[test]
    fn unknown_glyph_matches_question_mark_and_empty_is_unchanged() {
        let mut video = frame(96, 112);
        let original = video.rgba.clone();
        draw_subtitle(&mut video, "");
        assert_eq!(video.rgba, original);
        let mut expected = video.clone();
        draw_subtitle(&mut expected, "?");
        draw_subtitle(&mut video, "無");
        assert!(video.rgba != original, "fallback glyph should draw pixels");
        assert_eq!(video.rgba, expected.rgba);
    }

    #[test]
    fn clips_to_exact_small_buffer_without_spilling_into_other_rows() {
        let mut video = frame(24, 10);
        let mut expected = video.clone();
        draw_subtitle(&mut expected, "AA");
        draw_subtitle(&mut video, "AAAAAAAAAAAAAAAAAAAA\nBBBB\nCCCC\nDDDD");
        assert_eq!(video.rgba.len(), 24 * 10 * 4);
        assert_eq!(video.rgba, expected.rgba);
        assert!(
            video.rgba != frame(24, 10).rgba,
            "small frame should show text"
        );
        for (i, pixel) in video.rgba.as_chunks::<4>().0.iter().enumerate() {
            if !(3..21).contains(&(i % 24)) {
                assert_eq!(*pixel, BACKGROUND);
            }
        }
        draw_subtitle(&mut frame(1, 1), "A");
        video.rgba.truncate(1);
        draw_subtitle(&mut video, "A");
        assert_eq!(video.rgba, [85]);
    }
}
