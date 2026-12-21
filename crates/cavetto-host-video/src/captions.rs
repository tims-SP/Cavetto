//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md
//! Timed, inert subtitle text shared by desktop and browser video surfaces.
//! The caller supplies the media clock. Pausing and seeking need no cursor.
use std::str::SplitWhitespace;

pub const CAPTION_LIMIT: u64 = 512 * 1024;
const MAX_CUES: usize = 4096;
const MAX_OVERLAP: usize = 8;
const MAX_TEXT: usize = 4096;
const MAX_LINES: usize = 16;
const INVALID: &str = "Use UTF-8 SRT or WebVTT subtitles with valid timed text.";
const SIZE: &str = "Use text subtitles up to 512 KiB.";

/// Validate a local or remote document. Retain the original UTF-8 for storage.
///
/// # Errors
/// Rejects invalid encoding, timing, controls and resource limits.
pub fn captions(data: Vec<u8>) -> Result<String, String> {
    if data.len() > CAPTION_LIMIT as usize {
        return Err(SIZE.into());
    }
    let text = String::from_utf8(data).map_err(|_| INVALID)?;
    TimedCaptions::parse(&text)?;
    Ok(text)
}

struct Cue {
    start: i64,
    end: i64,
    order: usize,
    text: String,
}

/// Non-overlapping runs allow random seeks by binary search. Each cue owns
/// its text once even when another cue starts or stops during its interval.
pub struct TimedCaptions {
    runs: Vec<Vec<Cue>>,
}

impl TimedCaptions {
    /// Parse a complete document. An invalid cue invalidates the selection.
    ///
    /// # Errors
    /// Accepts up to 4096 cues, eight simultaneous cues and 16 lines or
    /// 4096 UTF-8 bytes of visible text per cue. Times are within one day.
    pub fn parse(input: &str) -> Result<Self, String> {
        if input.len() > CAPTION_LIMIT as usize {
            return Err(SIZE.into());
        }
        if input
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        {
            return Err(INVALID.into());
        }
        let normalized = input
            .strip_prefix('\u{feff}')
            .unwrap_or(input)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut lines = normalized.trim().lines().peekable();
        let vtt = lines.peek().is_some_and(|line| keyword(line, "WEBVTT"));
        if vtt {
            for line in lines.by_ref().take_while(|line| !line.trim().is_empty()) {
                if line.contains("-->") {
                    return Err(INVALID.into());
                }
            }
        }
        let mut cues = Vec::new();
        while let Some(first) = lines.next() {
            let first = first.trim();
            if first.is_empty() {
                continue;
            }
            let mut block = lines.by_ref().take_while(|line| !line.trim().is_empty());
            if vtt && (keyword(first, "NOTE") || matches!(first, "STYLE" | "REGION")) {
                block.for_each(drop);
                continue;
            }
            if cues.len() == MAX_CUES {
                return Err("Choose a subtitle file with up to 4096 cues.".into());
            }
            let timing = if first.contains("-->") {
                first
            } else if vtt || first.bytes().all(|b| b.is_ascii_digit()) {
                block.next().ok_or(INVALID)?
            } else {
                return Err(INVALID.into());
            };
            let (start, end) = interval(timing.split_whitespace(), vtt).ok_or(INVALID)?;
            let mut text = String::new();
            for line in block {
                if line.contains("-->") {
                    return Err(INVALID.into());
                }
                if !text.is_empty() {
                    text.push('\n');
                }
                append_plain(&mut text, line.trim());
                if text.len() > MAX_TEXT {
                    return Err("Use at most 4096 UTF-8 bytes per subtitle.".into());
                }
            }
            let text = text.trim();
            if text.is_empty() || text.lines().count() > MAX_LINES {
                return Err(INVALID.into());
            }
            cues.push(Cue {
                start,
                end,
                order: cues.len(),
                text: text.to_owned(),
            });
        }
        if cues.is_empty() {
            return Err(INVALID.into());
        }
        cues.sort_unstable_by_key(|cue| (cue.start, cue.order));
        let mut runs: Vec<Vec<Cue>> = Vec::new();
        for cue in cues {
            if let Some(run) = runs
                .iter_mut()
                .find(|run| run.last().is_some_and(|last| last.end <= cue.start))
            {
                run.push(cue);
            } else if runs.len() < MAX_OVERLAP {
                runs.push(vec![cue]);
            } else {
                return Err("Use at most eight simultaneous subtitles.".into());
            }
        }
        Ok(Self { runs })
    }

    /// Plain text for [start, end), in start time and document order.
    /// Never interpret this string as HTML or as an external resource.
    #[must_use]
    pub fn text_at(&self, position_us: i64) -> Option<String> {
        let mut active = Vec::new();
        for run in &self.runs {
            let next = run.partition_point(|cue| cue.start <= position_us);
            if next != 0 && position_us < run[next - 1].end {
                active.push(&run[next - 1]);
            }
        }
        if active.is_empty() {
            return None;
        }
        active.sort_unstable_by_key(|cue| (cue.start, cue.order));
        let mut text = String::new();
        for cue in active {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&cue.text);
        }
        Some(text)
    }
}

fn keyword(line: &str, word: &str) -> bool {
    line.strip_prefix(word)
        .is_some_and(|tail| tail.is_empty() || tail.starts_with([' ', '\t']))
}

fn interval(mut pieces: SplitWhitespace<'_>, vtt: bool) -> Option<(i64, i64)> {
    let start = timestamp(pieces.next()?, vtt)?;
    if pieces.next()? != "-->" {
        return None;
    }
    let end = timestamp(pieces.next()?, vtt)?;
    // Ignore positioning metadata, including WebVTT line and alignment.
    // Do not treat a second time range or arbitrary trailing text as settings.
    for setting in pieces {
        let (name, value) = setting.split_once(':')?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.is_empty()
            || setting.contains("-->")
        {
            return None;
        }
    }
    (start < end).then_some((start, end))
}

fn timestamp(s: &str, vtt: bool) -> Option<i64> {
    fn number(value: &str, digits: usize) -> Option<i64> {
        (value.len() == digits && value.bytes().all(|b| b.is_ascii_digit()))
            .then(|| value.parse().ok())
            .flatten()
    }
    let (clock, fraction) =
        s.split_once('.')
            .or_else(|| if vtt { None } else { s.split_once(',') })?;
    let mut parts = clock.rsplit(':');
    let seconds = number(parts.next()?, 2)?;
    let minutes = number(parts.next()?, 2)?;
    let hours = match parts.next() {
        Some(value) => number(value, 2)?,
        None if vtt => 0,
        _ => return None,
    };
    if parts.next().is_some() || seconds >= 60 || minutes >= 60 {
        return None;
    }
    let ms = (hours * 3600 + minutes * 60 + seconds) * 1000 + number(fraction, 3)?;
    (ms <= 86_400_000).then_some(ms * 1000)
}

// Consume formatting as inert text, never handing URLs, styles or executable
// markup to a document loader. Decoded entities get no second parsing pass.
fn append_plain(out: &mut String, mut line: &str) {
    while let Some(index) = line.find(['<', '&']) {
        out.push_str(&line[..index]);
        line = &line[index..];
        if let Some(tail) = line.strip_prefix('<') {
            if tail.starts_with(|ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '!')) {
                let Some((tag, rest)) = tail.split_once('>') else {
                    break;
                };
                if tag.starts_with(|ch: char| ch.is_ascii_digit()) && timestamp(tag, true).is_none()
                {
                    out.push('<');
                    out.push_str(tag);
                    out.push('>');
                } else if matches!(tag, "br" | "br/" | "br /" | "BR") {
                    out.push('\n');
                }
                line = rest;
            } else {
                out.push('<');
                line = tail;
            }
        } else if let Some((entity, decoded)) = [
            ("&amp;", '&'),
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&nbsp;", '\u{a0}'),
            ("&quot;", '"'),
            ("&apos;", '\''),
            ("&lrm;", '\u{200e}'),
            ("&rlm;", '\u{200f}'),
        ]
        .into_iter()
        .find(|(entity, _)| line.starts_with(entity))
        {
            out.push(decoded);
            line = &line[entity.len()..];
        } else {
            out.push('&');
            line = &line[1..];
        }
    }
    out.push_str(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMED: &str = "1\n00:00:00,001 --> 00:00:02,000\n";

    #[test]
    fn ordinary_srt_preserves_private_bytes_and_follows_the_media_clock() {
        let srt = "\u{feff}1\r\n00:00:00,001 --> 00:00:02,000\r\n早上好\r\n第二行\r\n\r\n2\r\n00:00:02,000 --> 00:00:04,150\r\nGood morning\r\n";
        assert_eq!(captions(srt.as_bytes().to_vec()).unwrap(), srt);
        let track = TimedCaptions::parse(srt).unwrap();
        for (clock, expected) in [
            (i64::MIN, None),
            (999, None),
            (1_000, Some("早上好\n第二行")),
            (1_999_999, Some("早上好\n第二行")),
            (2_000_000, Some("Good morning")),
            (2_000_000, Some("Good morning")),
            (4_150_000, None),
            (1_000, Some("早上好\n第二行")),
            (i64::MAX, None),
        ] {
            assert_eq!(track.text_at(clock).as_deref(), expected);
        }
    }

    #[test]
    fn webvtt_metadata_styles_and_entities_are_inert() {
        let vtt = concat!(
            "WEBVTT local track\nKind: captions\n\n",
            "NOTE Private comment\nignore me\n\n",
            "STYLE\n::cue { background: url(https://invalid.example/image); }\n\n",
            "REGION\nid:side\n\n",
            "chapter one\n00:01.000 --> 01:00:00.000 line:0 align:start\n",
            "<v Ann><b>你好</b><00:02.000> &amp; <i>hello</i></v><br>",
            "1 < 2 &lt;img&gt; &amp;lt; <img src=\"https://invalid.example/icon\">done\n\n",
            "23:59:59.999 --> 24:00:00.000\nEnd"
        );
        let track = TimedCaptions::parse(vtt).unwrap();
        assert_eq!(
            track.text_at(1_000_000).as_deref(),
            Some("你好 & hello\n1 < 2 <img> &lt; done")
        );
        assert_eq!(track.text_at(3_600_000_000), None);
        assert_eq!(track.text_at(86_399_999_999).as_deref(), Some("End"));
        assert_eq!(track.text_at(86_400_000_000), None);
    }

    #[test]
    fn overlapping_and_unsorted_cues_keep_start_then_input_order_after_random_seeks() {
        let track = TimedCaptions::parse(concat!(
            "WEBVTT\n\n",
            "00:02.000 --> 00:03.000\nC\n\n",
            "00:01.000 --> 00:04.000\nB\n\n",
            "00:00.000 --> 00:02.000\nA\n\n",
            "00:02.000 --> 00:04.000\nD"
        ))
        .unwrap();
        for (clock, expected) in [
            (2_000_000, Some("B\nC\nD")),
            (3_000_000, Some("B\nD")),
            (1_999_999, Some("A\nB")),
            (0, Some("A")),
            (4_000_000, None),
        ] {
            assert_eq!(track.text_at(clock).as_deref(), expected);
        }
    }

    #[test]
    fn random_seeks_match_a_linear_scan_across_overlaps_and_gaps() {
        fn timestamp(ms: i64) -> String {
            let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
            format!("{hour:02}:{minute:02}:{second:02},{:03}", ms % 1000)
        }

        // The permutation covers the final 60 start slots twice, in document
        // order unrelated to time. At most four pairs can be active together.
        const BASE_MS: i64 = 86_337_000;
        let mut srt = String::new();
        let mut cues = Vec::new();
        for i in 0..120 {
            let slot = i * 37 % 60;
            let start = BASE_MS + slot * 1000;
            let end = start
                + if slot % 10 < 4 {
                    4000
                } else {
                    1000 - (i % 7) * 31
                };
            let text = format!("字幕 {i}");
            let range = format!("{} --> {}", timestamp(start), timestamp(end));
            srt.push_str(&format!("{}\n{range}\n{text}\n\n", i + 1));
            cues.push((start * 1000, end * 1000, text));
        }
        let vtt = format!("WEBVTT\n\n{}", srt.replace(',', "."));
        let vtt = TimedCaptions::parse(&vtt).unwrap();
        let srt = TimedCaptions::parse(&srt).unwrap();
        // Stable sorting preserves source order for cues with the same start.
        cues.sort_by_key(|cue| cue.0);
        let check = |us| {
            let active: Vec<_> = cues
                .iter()
                .filter(|(start, end, _)| *start <= us && us < *end)
                .map(|cue| cue.2.as_str())
                .collect();
            let expected = (!active.is_empty()).then(|| active.join("\n"));
            assert_eq!(srt.text_at(us), expected, "SRT at {us} µs");
            assert_eq!(vtt.text_at(us), expected, "WebVTT at {us} µs");
        };
        for &(start, end, _) in &cues {
            for edge in [start, end] {
                check(edge - 1);
                check(edge);
                check(edge + 1);
            }
        }
        // Exercise non-sequential seeks in both directions with a fixed seed.
        let mut seed = 5211_u32;
        for _ in 0..3000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            check((BASE_MS - 1000) * 1000 + i64::from(seed % 64_000_000));
        }
        check(86_400_000_000);
        check(0);
        check(BASE_MS * 1000);
    }

    #[test]
    fn invalid_timing_or_text_rejects_the_whole_track_without_echoing_it() {
        for range in [
            "00:00:01,000 --> 00:00:01,000",
            "00:00:02,000 --> 00:00:01,000",
            "00:00:00,000 --> 00:00:60,000",
            "00:60:00,000 --> 01:00:01,000",
            "00:00:00,001 --> 24:00:00,001",
            "00:00:00,001 --> 99999999999999999999:00:00,000",
            "00:00:00,000 --> 00:00:01,0",
            "00:00:00,000 --> 00:00:01,000 trailing",
            "hello --> world",
        ] {
            let data = format!("{TIMED}valid\n\n2\n{range}\nprivate subtitle");
            let err = captions(data.into_bytes()).unwrap_err();
            assert!(!err.contains("private subtitle"));
        }
        for bad in ["", "WEBVTT", "WEBVTT\n\nNOTE only a comment", TIMED] {
            assert!(TimedCaptions::parse(bad).is_err());
        }
        for body in [
            "bad\0text",
            "\u{1b}[32m",
            "<i></i>",
            "text\n00:00:03,000 --> 00:00:04,000\nmore",
        ] {
            assert!(TimedCaptions::parse(&format!("{TIMED}{body}")).is_err());
        }
        assert!(captions(vec![0xFF, 0xFE]).is_err());
    }

    #[test]
    fn document_cue_and_overlap_limits_are_independent() {
        let one = format!("{TIMED}hi\n\n");
        let mut document = one.clone();
        document.push_str(&" ".repeat(CAPTION_LIMIT as usize - one.len()));
        assert!(TimedCaptions::parse(&document).is_ok());
        document.push(' ');
        assert!(TimedCaptions::parse(&document).is_err());
        assert!(TimedCaptions::parse(&one.repeat(MAX_OVERLAP)).is_ok());
        assert!(TimedCaptions::parse(&one.repeat(MAX_OVERLAP + 1)).is_err());
        assert!(TimedCaptions::parse(&format!("{TIMED}{}", "x".repeat(MAX_TEXT))).is_ok());
        assert!(TimedCaptions::parse(&format!("{TIMED}{}", "x".repeat(MAX_TEXT + 1))).is_err());
        assert!(TimedCaptions::parse(&format!("{TIMED}{}", "x\n".repeat(MAX_LINES + 1))).is_err());
        let mut dense = "WEBVTT\n\n".to_owned();
        for ms in 0..MAX_CUES {
            let start = ms / 1000;
            let end = (ms + 1) / 1000;
            dense.push_str(&format!(
                "00:{start:02}.{:03} --> 00:{end:02}.{:03}\n{ms}\n\n",
                ms % 1000,
                (ms + 1) % 1000
            ));
        }
        let track = TimedCaptions::parse(&dense).unwrap();
        assert_eq!(track.text_at(4_095_999).as_deref(), Some("4095"));
        dense.push_str("00:05.000 --> 00:06.000\nextra");
        assert!(TimedCaptions::parse(&dense).is_err());
    }
}
