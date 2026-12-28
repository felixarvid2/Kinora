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
    fn stamp(ms: u64) -> String {
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }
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
