//! The `Range` header of a direct-play request.

use axum::http::HeaderValue;

/// One range of bytes, as RFC 9110 defines it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    /// `bytes=FROM-` or `bytes=FROM-TO` (inclusive).
    From(u64, Option<u64>),
    /// `bytes=-N`: the last N bytes.
    Last(u64),
}

impl ByteRange {
    /// Read a header. `None` means the whole file: a header that is not a
    /// valid byte range is ignored, and so is one with several ranges (a
    /// server may answer those with the whole file, and no player asks for
    /// them). A number too large to hold is still a number: past the end.
    pub fn parse(header: &str) -> Option<Self> {
        let (unit, spec) = header.trim().split_once('=')?;
        if !unit.trim().eq_ignore_ascii_case("bytes") {
            return None;
        }
        let (from, to) = spec.trim().split_once('-')?;
        let number = |s: &str| -> Option<u64> {
            let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| s.parse().unwrap_or(u64::MAX))
        };
        match (from.trim(), to.trim()) {
            ("", n) => Some(Self::Last(number(n)?)),
            (from, "") => Some(Self::From(number(from)?, None)),
            (from, to) => {
                let (from, to) = (number(from)?, number(to)?);
                (from <= to).then_some(Self::From(from, Some(to)))
            }
        }
    }

    /// The part of a file of `size` bytes it means; `None` when there is
    /// nothing there (answered with 416).
    pub fn within(self, size: u64) -> Option<Self> {
        let last = size.checked_sub(1)?;
        match self {
            Self::Last(0) => None,
            Self::Last(n) => Some(Self::From(size.saturating_sub(n), Some(last))),
            Self::From(from, _) if from > last => None,
            Self::From(from, to) => Some(Self::From(from, Some(to.map_or(last, |t| t.min(last))))),
        }
    }

    pub fn header(self) -> HeaderValue {
        let text = match self {
            Self::Last(n) => format!("bytes=-{n}"),
            Self::From(from, None) => format!("bytes={from}-"),
            Self::From(from, Some(to)) => format!("bytes={from}-{to}"),
        };
        HeaderValue::from_str(&text).expect("digits and dashes are a valid header")
    }
}
