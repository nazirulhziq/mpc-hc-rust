use crate::{normalize, parse_digits, timestamp_ms, Cue, ParseError};

/// Parse ASS/SSA dialogue in file order, using the active `[Events]` `Format:`
/// line to locate Start, End and Text. Styles and other event types are ignored.
/// Timestamps require exactly two centisecond digits. Override tags and `\h`
/// (hard space) are left for the renderer.
pub fn parse_ass(input: &str) -> Result<Vec<Cue>, ParseError> {
    let mut in_events = false;
    let mut format = None;
    let mut cues = Vec::new();

    for (index, raw) in normalize(input).lines().enumerate() {
        let line = index + 1;
        let entry = raw.trim_start();
        if let Some(section) = entry
            .trim_end()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            in_events = section.eq_ignore_ascii_case("Events");
            format = None;
            continue;
        }
        if !in_events {
            continue;
        }
        let Some((key, value)) = entry.split_once(':') else {
            continue;
        };
        let key = key.trim_end();
        if key.eq_ignore_ascii_case("Format") {
            format = Some(EventFormat::parse(value).ok_or(ParseError::BadAssFormat { line })?);
        } else if key.eq_ignore_ascii_case("Dialogue") {
            let format = format.as_ref().ok_or(ParseError::BadAssDialogue { line })?;
            let value = value.strip_prefix(' ').unwrap_or(value);
            let fields = format
                .fields(value)
                .ok_or(ParseError::BadAssDialogue { line })?;
            let start_ms = parse_ass_timestamp(fields[format.start].trim())?;
            let end_ms = parse_ass_timestamp(fields[format.end].trim())?;
            if end_ms < start_ms {
                return Err(ParseError::ReversedCue {
                    block: cues.len() + 1,
                    start_ms,
                    end_ms,
                });
            }
            cues.push(Cue {
                start_ms,
                end_ms,
                text: fields[format.text]
                    .replace("\\N", "\n")
                    .replace("\\n", "\n"),
            });
        }
    }
    Ok(cues)
}

struct EventFormat {
    start: usize,
    end: usize,
    text: usize,
    count: usize,
}

impl EventFormat {
    fn parse(value: &str) -> Option<Self> {
        let (mut start, mut end, mut text) = (None, None, None);
        let mut count = 0;
        for (index, name) in value.split(',').enumerate() {
            count += 1;
            let name = name.trim();
            let slot = if name.eq_ignore_ascii_case("Start") {
                &mut start
            } else if name.eq_ignore_ascii_case("End") {
                &mut end
            } else if name.eq_ignore_ascii_case("Text") {
                &mut text
            } else {
                continue;
            };
            if slot.replace(index).is_some() {
                return None;
            }
        }
        Some(Self {
            start: start?,
            end: end?,
            text: text?,
            count,
        })
    }

    fn fields<'a>(&self, value: &'a str) -> Option<Vec<&'a str>> {
        // Split toward Text from both ends so commas inside it stay intact.
        let mut fields: Vec<_> = value.splitn(self.text + 1, ',').collect();
        if fields.len() != self.text + 1 {
            return None;
        }
        let text_and_tail = fields.pop()?;
        fields.extend(text_and_tail.rsplitn(self.count - self.text, ','));
        fields[self.text..].reverse();
        (fields.len() == self.count).then_some(fields)
    }
}

fn parse_ass_timestamp(text: &str) -> Result<i64, ParseError> {
    let bad = || ParseError::BadTimestamp { text: text.into() };
    let (time, frac) = text.split_once('.').ok_or_else(bad)?;
    let (hours, ms) = time.split_once(':').ok_or_else(bad)?;
    let (minutes, seconds) = ms.split_once(':').ok_or_else(bad)?;
    if minutes.len() != 2 || seconds.len() != 2 || frac.len() != 2 {
        return Err(bad());
    }
    timestamp_ms(
        parse_digits(hours, text)?,
        parse_digits(minutes, text)?,
        parse_digits(seconds, text)?,
        parse_digits(frac, text)? * 10,
        text,
    )
}

#[cfg(test)]
mod tests {
    use crate::{parse_ass, Cue, ParseError};

    #[test]
    fn parses_dialogue_and_preserves_tags_and_commas() {
        let input = "\u{feff}[Script Info]\r\nScriptType: v4.00+\r\n[V4+ Styles]\r\nDialogue: ignored\r\n[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\nComment: ignored\r\nDialogue: 0,0:00:01.05,1:02:03.45,Default,Name,0,0,0,,{\\i1}Hello, world\\Nsecond\\nthird{\\i0}  \r\n[Fonts]\r\nDialogue: ignored";
        assert_eq!(
            parse_ass(input).unwrap(),
            [Cue {
                start_ms: 1_050,
                end_ms: 3_723_450,
                text: "{\\i1}Hello, world\nsecond\nthird{\\i0}  ".into(),
            }]
        );
    }

    #[test]
    fn follows_format_order_including_text_with_commas_in_the_middle() {
        let input = "[Events]\nFormat: End, Text, Marked, Start\nDialogue: 0:00:05.00,first, second,Marked=0,0:00:01.20\nFormat: Start, End, Text\nDialogue: 0:00:02.00,0:00:03.00,";
        let cues = parse_ass(input).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1_200);
        assert_eq!(cues[0].end_ms, 5_000);
        assert_eq!(cues[0].text, "first, second");
        assert_eq!(cues[1].start_ms, 2_000);
        assert!(cues[1].text.is_empty());
    }

    #[test]
    fn ignores_everything_outside_events() {
        assert_eq!(parse_ass("[V4 Styles]\nDialogue: ignored").unwrap(), []);
    }

    #[test]
    fn parses_ssa_without_bom_and_keeps_hard_spaces() {
        let input = "[Events]\r\nFormat: Marked, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\nDialogue: Marked=0,0:00:01.00,0:00:02.00,Default,,0,0,0,,A\\hB\r\n";
        let cues = parse_ass(input).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "A\\hB");
    }

    #[test]
    fn reports_invalid_event_formats_and_dialogue() {
        for (input, expected) in [
            (
                "[Events]\nFormat: Start, Style, Text",
                ParseError::BadAssFormat { line: 2 },
            ),
            (
                "[Events]\nFormat: Start, End, Style",
                ParseError::BadAssFormat { line: 2 },
            ),
            (
                "[Events]\nFormat: Start, End, Text, Text",
                ParseError::BadAssFormat { line: 2 },
            ),
            (
                "[Events]\nDialogue: untyped",
                ParseError::BadAssDialogue { line: 2 },
            ),
            (
                "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00",
                ParseError::BadAssDialogue { line: 3 },
            ),
        ] {
            assert_eq!(parse_ass(input), Err(expected));
        }
    }

    #[test]
    fn rejects_malformed_timestamps_and_reversed_cues() {
        for invalid in [
            "0:00:01,05",
            "0:00:01.005",
            "0:60:01.05",
            "999999999999999999:00:00.00",
        ] {
            let input =
                format!("[Events]\nFormat: Start, End, Text\nDialogue: {invalid},0:00:02.00,text");
            // Commas are field separators, so a comma fraction reaches the timestamp parser as `0:00:01`.
            let text = invalid.split(',').next().unwrap();
            assert_eq!(
                parse_ass(&input),
                Err(ParseError::BadTimestamp { text: text.into() })
            );
        }
        let input = "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:02.00,0:00:01.00,text";
        assert_eq!(
            parse_ass(input),
            Err(ParseError::ReversedCue {
                block: 1,
                start_ms: 2_000,
                end_ms: 1_000
            })
        );
    }
}
