//! Reading and writing M3U/M3U8 playlists (plain or extended), so
//! playlists can move between Kinora and other players.

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct M3uEntry {
    /// An absolute path or a URL.
    pub location: String,
    pub title: Option<String>,
    pub duration_secs: Option<i64>,
}

fn is_url(s: &str) -> bool {
    s.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// Parse playlist text. Relative paths are resolved against `base` (the
/// playlist's folder); `file://` URLs become paths. Unknown `#` lines are
/// ignored.
pub fn parse(text: &str, base: &Path) -> Vec<M3uEntry> {
    let mut out = Vec::new();
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // #EXTINF:<seconds>[ attributes],<title>
            let (head, title) = info.split_once(',').unwrap_or((info, ""));
            let secs = head
                .split_whitespace()
                .next()
                .and_then(|d| d.parse::<f64>().ok())
                .filter(|d| *d >= 0.0);
            let title = Some(title.trim())
                .filter(|t| !t.is_empty())
                .map(String::from);
            pending = Some((secs.map(|d| d.round() as i64), title));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let location = if let Some(path) = line.strip_prefix("file://") {
            percent_decode(path)
        } else if is_url(line) {
            line.to_string()
        } else {
            let p = Path::new(line);
            if p.is_absolute() || line.starts_with(['/', '\\']) {
                line.to_string()
            } else {
                // Either separator, so playlists made on Windows work
                // elsewhere and the result uses this system's separator.
                line.split(['/', '\\'])
                    .filter(|c| !c.is_empty())
                    .fold(base.to_path_buf(), |acc, c| acc.join(c))
                    .display()
                    .to_string()
            }
        };
        let (duration_secs, title) = pending.take().unwrap_or((None, None));
        out.push(M3uEntry {
            location,
            title,
            duration_secs,
        });
    }
    out
}

/// Write an extended M3U playlist (UTF-8, so `.m3u8` is the natural name).
pub fn write(entries: &[M3uEntry]) -> String {
    let mut s = String::from("#EXTM3U\n");
    for e in entries {
        if e.title.is_some() || e.duration_secs.is_some() {
            let title = e.title.as_deref().unwrap_or("").replace(['\n', '\r'], " ");
            s.push_str(&format!(
                "#EXTINF:{},{}\n",
                e.duration_secs.unwrap_or(-1),
                title
            ));
        }
        s.push_str(&e.location);
        s.push('\n');
    }
    s
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_extended_playlists() {
        let text = "\u{feff}#EXTM3U\n#EXTINF:215 tvg-id=\"x\",The Lanterns - Two\nmusic/Two.flac\n\n#EXTINF:-1,Live\nhttps://example.org/live.m3u8\n/abs/Film.mkv\nfile:///home/me/My%20Film.mkv\n#EXTVLCOPT:foo\n";
        let e = parse(text, Path::new("/lists"));
        assert_eq!(e.len(), 4);
        assert_eq!(
            e[0],
            M3uEntry {
                location: Path::new("/lists")
                    .join("music")
                    .join("Two.flac")
                    .display()
                    .to_string(),
                title: Some("The Lanterns - Two".into()),
                duration_secs: Some(215)
            }
        );
        assert_eq!(
            (e[1].location.as_str(), e[1].duration_secs),
            ("https://example.org/live.m3u8", None)
        );
        assert_eq!(
            (e[2].location.as_str(), &e[2].title),
            ("/abs/Film.mkv", &None)
        );
        assert_eq!(e[3].location, "/home/me/My Film.mkv");
    }

    #[test]
    fn reads_windows_style_relative_paths() {
        let e = parse("Music\\Album\\01 One.flac\n", Path::new("/lists"));
        let want = Path::new("/lists")
            .join("Music")
            .join("Album")
            .join("01 One.flac");
        assert_eq!(e[0].location, want.display().to_string());
    }

    #[test]
    fn round_trips() {
        let entries = vec![
            M3uEntry {
                location: "/m/a.mkv".into(),
                title: Some("A, with comma".into()),
                duration_secs: Some(60),
            },
            M3uEntry {
                location: "https://example.org/s".into(),
                title: None,
                duration_secs: None,
            },
        ];
        let text = write(&entries);
        assert!(text.starts_with("#EXTM3U\n#EXTINF:60,A, with comma\n/m/a.mkv\n"));
        assert_eq!(parse(&text, Path::new("/")), entries);
    }
}
