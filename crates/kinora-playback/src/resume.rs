//! Deciding whether a stored time can safely be reused in another cut.
use serde::Serialize;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeReview {
    pub id: u32,
    pub saved: f64,
    pub previous_duration: f64,
    pub duration: f64,
    pub suggested: f64,
    pub edition_changed: bool,
    pub chapters_changed: bool,
    #[serde(skip)]
    pub(crate) keep_paused: bool,
}

impl ResumeReview {
    pub(crate) fn compare(
        saved: f64,
        previous_duration: f64,
        duration: f64,
        keep_paused: bool,
        edition_changed: bool,
        chapters_changed: bool,
    ) -> Option<Self> {
        if ![saved, previous_duration, duration]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
        {
            return None;
        }
        // Ignore small differences in muxer timestamps. A position past the
        // new end is never safe, even if the lengths differ by only a second.
        if !edition_changed
            && !chapters_changed
            && (previous_duration - duration).abs() < 30.
            && saved < duration
        {
            return None;
        }
        static NEXT: AtomicU32 = AtomicU32::new(1);
        // Relative progress is only an estimate. Never seek there without
        // confirmation, and leave room for a visible frame before EOF.
        let suggested = ((saved / previous_duration) * duration)
            .round()
            .min((duration - 2.).floor().max(0.));
        Some(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            saved,
            previous_duration,
            duration,
            suggested,
            edition_changed,
            chapters_changed,
            keep_paused,
        })
    }
}

// Missing chapter metadata alone doesn't identify a different edit.
pub(crate) fn chapters_changed(old: &[f64], new: &[crate::Chapter]) -> bool {
    !old.is_empty()
        && !new.is_empty()
        && (old.len() != new.len()
            || old
                .iter()
                .zip(new)
                .any(|(before, after)| (before - after.time).abs() > 5.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reviews_new_editions_and_shifted_chapters_even_at_the_same_length() {
        let chapters = [0., 604.].map(|time| crate::Chapter { title: None, time });
        assert!(!chapters_changed(&[0., 600.], &chapters));
        assert!(!chapters_changed(&[0., 600.], &[]));
        assert!(chapters_changed(&[0., 500.], &chapters));
        assert!(chapters_changed(&[0., 300., 604.], &chapters));
        for edition in [true, false] {
            let r = ResumeReview::compare(720., 1800., 1800., false, edition, !edition).unwrap();
            assert_eq!(r.suggested, 720.);
            assert_eq!(r.edition_changed, edition);
        }
    }

    #[test]
    fn only_prompt_for_a_meaningful_change_or_an_invalid_position() {
        for d in [3600., 3570.01, 3629., 0., f64::NAN, f64::INFINITY] {
            assert!(ResumeReview::compare(1740., 3600., d, false, false, false).is_none());
        }
        assert!(ResumeReview::compare(0., 3600., 4200., false, false, false).is_none());
        let shorter = ResumeReview::compare(1740., 3600., 3000., false, false, false).unwrap();
        assert_eq!(shorter.suggested, 1450.);
        let longer = ResumeReview::compare(720., 1800., 2100., true, false, false).unwrap();
        assert_eq!(longer.suggested, 840.);
        assert!(longer.keep_paused);
        assert_ne!(shorter.id, longer.id);
        let past = ResumeReview::compare(3599., 3600., 3598., false, false, false).unwrap();
        assert!(past.suggested <= 3596.);
    }
}
