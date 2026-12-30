//! Shared WebVTT timeline for the Cast sender and home server.
fn parse_time(time: &str) -> Option<u64> {
    let (clock, ms) = time.split_once('.')?;
    let seconds = clock.split(':').try_fold(0u64, |v, part| {
        v.checked_mul(60)?.checked_add(part.parse().ok()?)
    })?;
    seconds.checked_mul(1000)?.checked_add(ms.parse().ok()?)
}

/// Copy overlapping cues, subtracting offset in seconds from their timestamps.
pub fn append_cues(out: &mut String, original: &[u8], offset: f64, from: f64, to: f64) {
    let shift = (offset * 1000.).round() as i64;
    let adjusted = |t: u64| t.saturating_add_signed(shift.saturating_neg());
    for cue in String::from_utf8_lossy(original).split("\n\n") {
        let Some((timing, body)) = cue.split_once('\n') else {
            continue;
        };
        let Some((start, end)) = timing.split_once(" --> ") else {
            continue;
        };
        let (end, settings) = end.split_at(end.find(' ').unwrap_or(end.len()));
        if let (Some(a), Some(b)) = (parse_time(start), parse_time(end))
            && adjusted(b) as f64 > from * 1000.
            && (adjusted(a) as f64) < to * 1000.
        {
            out.push_str(&format!(
                "{} --> {}{}\n{}\n\n",
                stamp(adjusted(a)),
                stamp(adjusted(b)),
                settings,
                body.trim_end()
            ));
        }
    }
}

fn stamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// A UTF-8 cue after FFmpeg has normalised the source format to WebVTT.
#[derive(Debug, PartialEq)]
pub struct Cue {
    pub start: u64,
    pub end: u64,
    pub text: String,
}

fn plain(body: &str) -> String {
    let mut tag = false;
    let mut line = String::new();
    for c in body.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => line.push(c),
            _ => {}
        }
    }
    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&gt;", ">")
        .replace("&lt;", "<")
        .replace("&amp;", "&")
}

pub fn cues(bytes: &[u8]) -> Vec<Cue> {
    let Ok(data) = std::str::from_utf8(bytes) else {
        return vec![];
    };
    data.replace("\r\n", "\n")
        .split("\n\n")
        .filter_map(|block| {
            let (timing, body) = block.trim().split_once('\n')?;
            let (a, b) = timing.split_once(" --> ")?;
            let start = parse_time(a)?;
            let end = parse_time(b.split_whitespace().next()?)?;
            let text = plain(body);
            (end > start && !text.is_empty()).then_some(Cue { start, end, text })
        })
        .collect()
}

/// Only original timestamps reach the new file. An untrusted translator
/// cannot insert a cue, inline markup or a WebVTT directive.
pub fn translated(cues: &[Cue], lines: &[String]) -> Option<String> {
    if cues.is_empty() || cues.len() != lines.len() {
        return None;
    }
    let mut file = String::from("WEBVTT\n\n");
    for (cue, line) in cues.iter().zip(lines) {
        let safe = line
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        if safe.is_empty() || safe.len() > 8192 || safe.contains(char::is_control) {
            return None;
        }
        file.push_str(&format!(
            "{} --> {}\n{}\n\n",
            stamp(cue.start),
            stamp(cue.end),
            safe
        ));
        if file.len() > 4 * 1024 * 1024 {
            return None;
        }
    }
    Some(file)
}

#[test]
fn translation_keeps_the_timeline_and_only_accepts_plain_text() {
    let input = b"WEBVTT\r\n\r\n00:04.014 --> 00:06.010 align:start\r\n<i>One</i> &amp; two\r\nlines\r\n\r\n01:02:03.456 --> 01:02:05.001\nSecond";
    let original = cues(input);
    assert_eq!(original[0].text, "One & two lines");
    assert_eq!(original[1].start, 3723456);
    assert!(translated(&original, &["saknas".into()]).is_none());
    let new = translated(
        &original,
        &[
            "Hej\n\n01:00.000 --> 01:02.000\n<script>".into(),
            "Andra".into(),
        ],
    )
    .unwrap();
    assert!(!new.contains("<script>"));
    assert_eq!(new.matches(" --> ").count(), 2);
    assert_eq!(cues(new.as_bytes())[1].end, original[1].end);
}
