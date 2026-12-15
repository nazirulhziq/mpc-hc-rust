//! Subtitle model + parsers for the MPC-HC Rust rewrite.
//!
//! Text subtitle parsers: SRT/SubRip, WebVTT, and ASS/SSA dialogue.
//! Bitmap formats (PGS/VobSub) need the renderer and come later.
//!
//! Parsers are pure functions over `&str` so they can be unit tested without a
//! player instance and reused for file and stream input alike.

use std::fmt;

mod ass;
mod vtt;
pub use ass::parse_ass;
pub use vtt::parse_vtt;

/// One subtitle cue, in presentation order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    /// Start of the cue, milliseconds from stream start.
    pub start_ms: i64,
    /// End of the cue, milliseconds from stream start.
    pub end_ms: i64,
    /// Raw text payload (line breaks preserved as `\n`).
    pub text: String,
}

impl Cue {
    pub fn covers(&self, ms: i64) -> bool {
        ms >= self.start_ms && ms < self.end_ms
    }
}

/// Failure while parsing a subtitle file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// A WebVTT document did not start with a valid `WEBVTT` signature.
    MissingVttHeader,
    /// An ASS/SSA event format lacked a unique Start, End, or Text field.
    BadAssFormat { line: usize },
    /// An ASS/SSA dialogue line had no event format or too few fields.
    BadAssDialogue { line: usize },
    /// A timing line was expected but the block had none.
    MissingTiming { block: usize },
    /// Two timestamps were not separated by `-->`.
    BadTimingLine { block: usize, line: String },
    /// A timestamp could not be parsed in the document's format.
    BadTimestamp { text: String },
    /// The end timestamp came before the start timestamp.
    ReversedCue {
        block: usize,
        start_ms: i64,
        end_ms: i64,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::MissingVttHeader => write!(f, "missing WEBVTT header"),
            ParseError::BadAssFormat { line } => write!(f, "line {line}: bad ASS/SSA event format"),
            ParseError::BadAssDialogue { line } => write!(f, "line {line}: bad ASS/SSA dialogue"),
            ParseError::MissingTiming { block } => {
                write!(f, "block {block}: no timing line")
            }
            ParseError::BadTimingLine { block, line } => {
                write!(f, "block {block}: bad timing line `{line}`")
            }
            ParseError::BadTimestamp { text } => write!(f, "bad timestamp `{text}`"),
            ParseError::ReversedCue {
                block,
                start_ms,
                end_ms,
            } => write!(
                f,
                "block {block}: cue ends ({end_ms}) before it starts ({start_ms})"
            ),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parse a SubRip (`.srt`) document.
///
/// Tolerates what real-world SRT files carry: a UTF-8 BOM, CRLF/CR/LF line ends,
/// missing or out-of-order cue numbers, blank lines inside the text of a cue is
/// *not* tolerated (the format uses them as the separator), and trailing cue
/// settings on the timing line (`00:00:01,000 --> 00:00:02,000 X1:0 Y1:0`).
pub fn parse_srt(input: &str) -> Result<Vec<Cue>, ParseError> {
    let normalized = normalize(input);

    let mut cues = Vec::new();
    let mut block_index = 0usize;

    for raw_block in normalized.split("\n\n") {
        let block = raw_block.trim_matches('\n');
        if block.trim().is_empty() {
            continue;
        }
        block_index += 1;

        let mut lines: Vec<&str> = block.split('\n').collect();

        // An optional numeric counter on its own line (SRT) precedes the timing.
        // WebVTT-style blocks have no counter, so only skip a purely numeric line.
        if let Some(first) = lines.first() {
            let trimmed = first.trim();
            if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                lines.remove(0);
            }
        }

        let timing_line = lines
            .first()
            .map(|l| l.trim())
            .ok_or(ParseError::MissingTiming { block: block_index })?;

        let (start_ms, end_ms) = parse_timing_line(timing_line, block_index)?;
        if end_ms < start_ms {
            return Err(ParseError::ReversedCue {
                block: block_index,
                start_ms,
                end_ms,
            });
        }

        let text = lines
            .get(1..)
            .map(|rest| rest.join("\n"))
            .unwrap_or_default()
            .trim_end_matches('\n')
            .to_string();

        cues.push(Cue {
            start_ms,
            end_ms,
            text,
        });
    }

    Ok(cues)
}

/// Parse `HH:MM:SS,mmm --> HH:MM:SS,mmm` (with optional trailing settings).
pub fn parse_timing_line(line: &str, block: usize) -> Result<(i64, i64), ParseError> {
    let (start, end) = timing_tokens(line, block)?;
    Ok((parse_timestamp(start)?, parse_timestamp(end)?))
}

fn timing_tokens(line: &str, block: usize) -> Result<(&str, &str), ParseError> {
    let mut parts = line.split("-->");
    let start_text = parts.next().map(|s| s.trim()).unwrap_or("");
    let rest = parts.next().ok_or_else(|| ParseError::BadTimingLine {
        block,
        line: line.to_string(),
    })?;
    if parts.next().is_some() {
        return Err(ParseError::BadTimingLine {
            block,
            line: line.to_string(),
        });
    }
    let end_text = rest.split_whitespace().next().unwrap_or("");

    Ok((start_text, end_text))
}

fn normalize(input: &str) -> String {
    input
        .strip_prefix('\u{feff}')
        .unwrap_or(input)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Parse `HH:MM:SS,mmm` (comma or dot before milliseconds) to milliseconds.
pub fn parse_timestamp(text: &str) -> Result<i64, ParseError> {
    let text = text.trim();
    let (hms, frac) = text
        .split_once(',')
        .or_else(|| text.split_once('.'))
        .ok_or_else(|| ParseError::BadTimestamp {
            text: text.to_string(),
        })?;

    let mut it = hms.split(':');
    let (h, m, s) = match (it.next(), it.next(), it.next(), it.next()) {
        (Some(h), Some(m), Some(s), None) => (h, m, s),
        _ => {
            return Err(ParseError::BadTimestamp {
                text: text.to_string(),
            })
        }
    };

    let h: i64 = parse_digits(h, text)?;
    let m: i64 = parse_digits(m, text)?;
    let s: i64 = parse_digits(s, text)?;

    // "1" -> 100 ms, "12" -> 120 ms, "123" -> 123 ms, "1234" -> rejected.
    if frac.is_empty() || frac.len() > 3 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return Err(ParseError::BadTimestamp {
            text: text.to_string(),
        });
    }
    let mut frac_ms = frac_chars_to_ms(frac);

    // SRT spec says 3 digits; some writers emit 2 (centiseconds).
    if frac.len() == 2 {
        frac_ms *= 10;
    } else if frac.len() == 1 {
        frac_ms *= 100;
    }

    timestamp_ms(h, m, s, frac_ms, text)
}

fn timestamp_ms(h: i64, m: i64, s: i64, frac_ms: i64, text: &str) -> Result<i64, ParseError> {
    if m < 60 && s < 60 {
        // Minutes, seconds and fractional milliseconds are bounded by the parser.
        if let Some(ms) = h
            .checked_mul(3_600_000)
            .and_then(|ms| ms.checked_add(m * 60_000 + s * 1_000 + frac_ms))
        {
            return Ok(ms);
        }
    }
    Err(ParseError::BadTimestamp { text: text.into() })
}

fn frac_chars_to_ms(frac: &str) -> i64 {
    let mut v: i64 = 0;
    for c in frac.chars() {
        v = v * 10 + (c as i64 - '0' as i64);
    }
    v
}

fn parse_digits(s: &str, whole: &str) -> Result<i64, ParseError> {
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
        return Err(ParseError::BadTimestamp {
            text: whole.to_string(),
        });
    }
    s.parse::<i64>().map_err(|_| ParseError::BadTimestamp {
        text: whole.to_string(),
    })
}

/// Active cues at a given playback position, in file order.
pub fn cues_at(cues: &[Cue], ms: i64) -> impl Iterator<Item = &Cue> {
    cues.iter().filter(move |c| c.covers(ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASIC: &str = "1\n00:00:01,000 --> 00:00:04,000\nHello world\n\n2\n00:00:05,500 --> 00:00:07,250\nTwo\nlines\n";

    #[test]
    fn parses_basic_srt() {
        let cues = parse_srt(BASIC).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1_000);
        assert_eq!(cues[0].end_ms, 4_000);
        assert_eq!(cues[0].text, "Hello world");
        assert_eq!(cues[1].start_ms, 5_500);
        assert_eq!(cues[1].end_ms, 7_250);
        assert_eq!(cues[1].text, "Two\nlines");
    }

    #[test]
    fn tolerates_bom_crlf_and_missing_numbers() {
        let input =
            "\u{feff}\r\n00:00:00,000 --> 00:00:01,500\r\nA\r\n\r\n00:00:02,000 --> 00:00:03,000\r\nB\r\n";
        let cues = parse_srt(input).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].text, "A");
        assert_eq!(cues[1].start_ms, 2_000);
    }

    #[test]
    fn accepts_dot_and_short_fractions_and_settings() {
        assert_eq!(parse_timestamp("00:01:02.5").unwrap(), 62_500);
        assert_eq!(parse_timestamp("00:01:02,05").unwrap(), 62_050);
        assert_eq!(parse_timestamp("01:02:03,456").unwrap(), 3_723_456);
        let cues = parse_srt("1\n00:00:01,000 --> 00:00:02,000 X1:0 Y1:0\nHi\n").unwrap();
        assert_eq!(cues[0].end_ms, 2_000);
    }

    #[test]
    fn rejects_bad_timestamps() {
        assert!(parse_timestamp("999999999999999999:00:00,000").is_err());
        assert!(matches!(
            parse_srt("1\nnope\nHi\n"),
            Err(ParseError::BadTimingLine { .. })
        ));
        assert!(matches!(
            parse_srt("1\n00:00:01,000 --> 00:00:0x,000\nHi\n"),
            Err(ParseError::BadTimestamp { .. })
        ));
        assert!(matches!(
            parse_srt("1\n00:00:05,000 --> 00:00:01,000\nHi\n"),
            Err(ParseError::ReversedCue { .. })
        ));
        // leading blank lines are skipped, not an error
        assert!(parse_srt("\n\n1\n00:00:01,000 --> 00:00:02,000\nHi\n").is_ok());
    }

    #[test]
    fn finds_active_cues() {
        let cues = parse_srt(BASIC).unwrap();
        assert!(cues_at(&cues, 0).next().is_none());
        let active: Vec<_> = cues_at(&cues, 2_000).collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].text, "Hello world");
        // Boundary: end is exclusive.
        assert!(cues_at(&cues, 4_000).next().is_none());
    }
}
