//! Compact 5x7 bitmap font and clipped drawing into a softbuffer frame.

pub(crate) const GLYPH_WIDTH: usize = 6; // Includes one column of spacing.
const GLYPHS: &[(char, [u8; 7])] = &[
    (' ', [0; 7]),
    ('0', [14, 17, 19, 21, 25, 17, 14]),
    ('1', [4, 12, 4, 4, 4, 4, 14]),
    ('2', [14, 17, 1, 2, 4, 8, 31]),
    ('3', [30, 1, 1, 14, 1, 1, 30]),
    ('4', [2, 6, 10, 18, 31, 2, 2]),
    ('5', [31, 16, 16, 30, 1, 1, 30]),
    ('6', [14, 16, 16, 30, 17, 17, 14]),
    ('7', [31, 1, 2, 4, 8, 8, 8]),
    ('8', [14, 17, 17, 14, 17, 17, 14]),
    ('9', [14, 17, 17, 15, 1, 1, 14]),
    (':', [0, 4, 4, 0, 4, 4, 0]),
    ('/', [1, 1, 2, 4, 8, 16, 16]),
    ('-', [0, 0, 0, 31, 0, 0, 0]),
    ('—', [0, 0, 0, 63, 0, 0, 0]),
    ('_', [0, 0, 0, 0, 0, 0, 31]),
    ('.', [0, 0, 0, 0, 0, 12, 12]),
    ('(', [2, 4, 8, 8, 8, 4, 2]),
    (')', [8, 4, 2, 2, 2, 4, 8]),
    ('[', [14, 8, 8, 8, 8, 8, 14]),
    (']', [14, 2, 2, 2, 2, 2, 14]),
    ('+', [0, 4, 4, 31, 4, 4, 0]),
    ('&', [12, 18, 20, 8, 21, 18, 13]),
    ('A', [14, 17, 17, 31, 17, 17, 17]),
    ('B', [30, 17, 17, 30, 17, 17, 30]),
    ('C', [14, 17, 16, 16, 16, 17, 14]),
    ('D', [30, 17, 17, 17, 17, 17, 30]),
    ('E', [31, 16, 16, 30, 16, 16, 31]),
    ('F', [31, 16, 16, 30, 16, 16, 16]),
    ('G', [14, 17, 16, 23, 17, 17, 15]),
    ('H', [17, 17, 17, 31, 17, 17, 17]),
    ('I', [14, 4, 4, 4, 4, 4, 14]),
    ('J', [7, 2, 2, 2, 18, 18, 12]),
    ('K', [17, 18, 20, 24, 20, 18, 17]),
    ('L', [16, 16, 16, 16, 16, 16, 31]),
    ('M', [17, 27, 21, 21, 17, 17, 17]),
    ('N', [17, 25, 21, 19, 17, 17, 17]),
    ('O', [14, 17, 17, 17, 17, 17, 14]),
    ('P', [30, 17, 17, 30, 16, 16, 16]),
    ('Q', [14, 17, 17, 17, 21, 18, 13]),
    ('R', [30, 17, 17, 30, 20, 18, 17]),
    ('S', [15, 16, 16, 14, 1, 1, 30]),
    ('T', [31, 4, 4, 4, 4, 4, 4]),
    ('U', [17, 17, 17, 17, 17, 17, 14]),
    ('V', [17, 17, 17, 17, 17, 10, 4]),
    ('W', [17, 17, 17, 21, 21, 21, 10]),
    ('X', [17, 17, 10, 4, 10, 17, 17]),
    ('Y', [17, 17, 10, 4, 4, 4, 4]),
    ('Z', [31, 1, 2, 4, 8, 16, 31]),
    ('a', [0, 0, 14, 1, 15, 17, 15]),
    ('b', [16, 16, 22, 25, 17, 17, 30]),
    ('c', [0, 0, 14, 17, 16, 17, 14]),
    ('d', [1, 1, 13, 19, 17, 17, 15]),
    ('e', [0, 0, 14, 17, 31, 16, 14]),
    ('f', [6, 9, 8, 28, 8, 8, 8]),
    ('g', [0, 0, 15, 17, 15, 1, 14]),
    ('h', [16, 16, 22, 25, 17, 17, 17]),
    ('i', [4, 0, 12, 4, 4, 4, 14]),
    ('j', [2, 0, 6, 2, 2, 18, 12]),
    ('k', [16, 16, 18, 20, 24, 20, 18]),
    ('l', [12, 4, 4, 4, 4, 4, 14]),
    ('m', [0, 0, 26, 21, 21, 17, 17]),
    ('n', [0, 0, 22, 25, 17, 17, 17]),
    ('o', [0, 0, 14, 17, 17, 17, 14]),
    ('p', [0, 0, 30, 17, 30, 16, 16]),
    ('q', [0, 0, 15, 17, 15, 1, 1]),
    ('r', [0, 0, 22, 25, 16, 16, 16]),
    ('s', [0, 0, 15, 16, 14, 1, 30]),
    ('t', [8, 8, 28, 8, 8, 9, 6]),
    ('u', [0, 0, 17, 17, 17, 19, 13]),
    ('v', [0, 0, 17, 17, 17, 10, 4]),
    ('w', [0, 0, 17, 17, 21, 21, 10]),
    ('x', [0, 0, 17, 10, 4, 10, 17]),
    ('y', [0, 0, 17, 17, 15, 1, 14]),
    ('z', [0, 0, 31, 2, 4, 8, 31]),
    ('<', [2, 4, 8, 16, 8, 4, 2]),
    ('>', [8, 4, 2, 1, 2, 4, 8]),
    ('|', [4, 4, 4, 4, 4, 4, 4]),
    ('▶', [16, 24, 28, 30, 28, 24, 16]),
    ('⏸', [27, 27, 27, 27, 27, 27, 27]),
    ('⏹', [0, 31, 31, 31, 31, 31, 0]),
    ('▭', [0, 31, 17, 17, 17, 17, 31]),
];
const UNKNOWN: [u8; 7] = [14, 17, 1, 2, 4, 0, 4];

/// Width in pixels of `text` at `scale`.
pub(crate) fn text_width(text: &str, scale: usize) -> usize {
    text.chars().count() * GLYPH_WIDTH * scale
}

/// Shorten `text` (appending "..") so it fits within `max_px` at `scale`.
pub(crate) fn fit_text(text: &str, max_px: usize, scale: usize) -> String {
    let char_px = GLYPH_WIDTH * scale.max(1);
    let max_chars = max_px / char_px;
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    if max_chars <= 2 {
        return text.chars().take(max_chars).collect();
    }
    let mut out: String = text.chars().take(max_chars - 2).collect();
    out.push_str("..");
    out
}

pub(crate) struct Canvas<'a> {
    pixels: &'a mut [u32],
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width,
            height,
        }
    }

    fn rows(&mut self, x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = &mut [u32]> {
        let left = x.min(self.width);
        let right = x.saturating_add(w).min(self.width);
        self.pixels
            .chunks_exact_mut(self.width.max(1))
            .take(self.height)
            .skip(y)
            .take(h)
            .map(move |row| &mut row[left..right])
    }

    pub(crate) fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        for row in self.rows(x, y, w, h) {
            row.fill(color);
        }
    }

    pub(crate) fn shade(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for pixel in self.rows(x, y, w, h).flatten() {
            *pixel = (*pixel & 0xfefefe) >> 1; // Half black, half existing RGB.
        }
    }

    pub(crate) fn text(&mut self, mut x: usize, y: usize, text: &str, scale: usize, color: u32) {
        if y >= self.height {
            return;
        }
        for ch in text.chars() {
            if x >= self.width {
                break;
            }
            let rows = GLYPHS
                .iter()
                .find(|(c, _)| *c == ch)
                .map_or(UNKNOWN, |(_, rows)| *rows);
            for (dy, bits) in rows.into_iter().enumerate() {
                // Bit 5 extends a glyph into its usual spacing column.
                for (dx, mask) in [16, 8, 4, 2, 1, 32].into_iter().enumerate() {
                    if bits & mask != 0 {
                        self.fill(x + dx * scale, y + dy * scale, scale, scale, color);
                    }
                }
            }
            x += GLYPH_WIDTH * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_clips_at_right_and_bottom_without_wrapping() {
        let mut pixels = [0; 18];
        Canvas::new(&mut pixels, 6, 3).text(4, 1, "1", 1, 0xffffff);
        assert_eq!(
            pixels,
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xffffff]
        );
    }

    #[test]
    fn translucent_panel_preserves_background() {
        let mut pixels = [0xff8040; 4];
        Canvas::new(&mut pixels, 2, 2).shade(1, 0, 2, 1);
        assert_eq!(pixels, [0xff8040, 0x7f4020, 0xff8040, 0xff8040]);
    }
}
