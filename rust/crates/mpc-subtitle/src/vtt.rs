use crate::{normalize, parse_digits, timestamp_ms, timing_tokens, Cue, ParseError};

/// Parse a WebVTT document in file order. Cue identifiers, settings and
/// NOTE/STYLE/REGION blocks are discarded; inline cue markup is kept verbatim.
/// Timestamps require exactly three millisecond digits. `NOTE` always starts
/// a comment; `STYLE` and `REGION` can be cue IDs if followed by a timing line.
pub fn parse_vtt(input: &str) -> Result<Vec<Cue>, ParseError> {
    let normalized = normalize(input);
    let mut lines = normalized.lines();
    let header = lines.next().unwrap_or_default();
    if !starts_with_keyword(header, "WEBVTT") || header.contains("-->") {
        return Err(ParseError::MissingVttHeader);
    }
    if lines
        .by_ref()
        .take_while(|line| !is_blank(line))
        .any(|line| line.contains("-->"))
    {
        return Err(ParseError::MissingVttHeader);
    }

    let mut cues = Vec::new();
    let mut block = 0;
    while let Some(first) = lines.find(|line| !is_blank(line)) {
        block += 1;
        let mut rest = lines.by_ref().take_while(|line| !is_blank(line)).peekable();
        if starts_with_keyword(first, "NOTE")
            || (matches!(first.trim_end(), "STYLE" | "REGION")
                && !rest.peek().is_some_and(|line| line.contains("-->")))
        {
            rest.for_each(drop);
            continue;
        }
        let timing = if first.contains("-->") {
            first
        } else {
            rest.next().ok_or(ParseError::MissingTiming { block })?
        };
        let (start, end) = timing_tokens(timing, block)?;
        let start_ms = parse_vtt_timestamp(start)?;
        let end_ms = parse_vtt_timestamp(end)?;
        if end_ms < start_ms {
            return Err(ParseError::ReversedCue {
                block,
                start_ms,
                end_ms,
            });
        }
        cues.push(Cue {
            start_ms,
            end_ms,
            text: rest.collect::<Vec<_>>().join("\n"),
        });
    }
    Ok(cues)
}

fn starts_with_keyword(line: &str, keyword: &str) -> bool {
    line.strip_prefix(keyword)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

fn is_blank(line: &str) -> bool {
    line.trim_matches([' ', '\t']).is_empty()
}

fn parse_vtt_timestamp(text: &str) -> Result<i64, ParseError> {
    let bad = || ParseError::BadTimestamp { text: text.into() };
    let (time, frac) = text.split_once('.').ok_or_else(bad)?;
    let (hm, seconds) = time.rsplit_once(':').ok_or_else(bad)?;
    let (hours, minutes) = hm.split_once(':').unwrap_or(("00", hm));
    if hours.len() < 2 || minutes.len() != 2 || seconds.len() != 2 || frac.len() != 3 {
        return Err(bad());
    }
    timestamp_ms(
        parse_digits(hours, text)?,
        parse_digits(minutes, text)?,
        parse_digits(seconds, text)?,
        parse_digits(frac, text)?,
        text,
    )
}

#[cfg(test)]
mod tests {
    use crate::{parse_vtt, Cue, ParseError};

    #[test]
    fn parses_named_and_unnamed_cues_with_settings_and_tags() {
        let input = "\u{feff}WEBVTT captions\r\nKind: captions\r\n\r\nintro\r\n00:01.023 --> 00:03.456 align:start position:10% line:0\r\n<v Name><i>Hello</i>\r\n<b>world</b>\r\n\r\n01:02:03.004 --> 01:02:04.005\r\nBye";
        assert_eq!(
            parse_vtt(input).unwrap(),
            [
                Cue {
                    start_ms: 1_023,
                    end_ms: 3_456,
                    text: "<v Name><i>Hello</i>\n<b>world</b>".into(),
                },
                Cue {
                    start_ms: 3_723_004,
                    end_ms: 3_724_005,
                    text: "Bye".into(),
                },
            ]
        );
    }

    #[test]
    fn skips_non_cue_blocks() {
        let input = "WEBVTT\r\rNOTE a comment\r00:00.000 --> 00:01.000\r\rSTYLE\r::cue { color: lime; }\r\rREGION\rid:main\r\r1\r00:02.000 --> 00:03.000\rCaption\r\rNOTE\rTrailing comment";
        let cues = parse_vtt(input).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Caption");
    }

    #[test]
    fn requires_a_header_and_accepts_header_only() {
        assert_eq!(parse_vtt("WEBVTT\n").unwrap(), []);
        assert_eq!(parse_vtt("WEBVTT\n\n").unwrap(), []);
        for invalid in ["", "WEBVTTwrong\n\n", "00:01.000 --> 00:02.000\nHi"] {
            assert!(matches!(
                parse_vtt(invalid),
                Err(ParseError::MissingVttHeader)
            ));
        }
    }

    #[test]
    fn accepts_large_hours_and_empty_text_and_distinguishes_block_names() {
        let input = "WEBVTT\n\nSTYLE\n100:00:00.000 --> 100:00:01.000\n\nNOTE\n100:00:02.000 --> 100:00:03.000";
        assert_eq!(
            parse_vtt(input).unwrap(),
            [Cue {
                start_ms: 360_000_000,
                end_ms: 360_001_000,
                text: String::new(),
            }]
        );
    }

    #[test]
    fn rejects_malformed_or_overflowing_timestamps() {
        for invalid in [
            "00:00,000",
            "00:00.00",
            "00:60.000",
            "999999999999999999:00:00.000",
        ] {
            let input = format!("WEBVTT\n\n{invalid} --> 00:02.000\nHi");
            assert_eq!(
                parse_vtt(&input),
                Err(ParseError::BadTimestamp {
                    text: invalid.into()
                })
            );
        }
    }

    #[test]
    fn rejects_invalid_cue_blocks() {
        assert!(matches!(
            parse_vtt("WEBVTT\n\nidentifier"),
            Err(ParseError::MissingTiming { block: 1 })
        ));
        assert!(matches!(
            parse_vtt("WEBVTT\n\n00:02.000 --> 00:01.000\nHi"),
            Err(ParseError::ReversedCue { block: 1, .. })
        ));
    }
}
