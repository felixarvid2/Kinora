//! Reading and writing M3U/M3U8 playlists (plain or extended), so
//! playlists can move between Kinora and other players.
//!
//! A playlist is untrusted input: it may come from a friend, a download or an
//! IPTV service that someone pasted. Reading is therefore capped (see the
//! constants below) and every entry is checked before it is returned.

use std::io::Read;
use std::path::Path;

/// The most of a playlist file that is read. A playlist for a whole library
/// is a few megabytes; a larger file is cut there and the import says so (a
/// scan must not read a 2 GB file because it is named `.m3u`).
pub const MAX_BYTES: usize = 8 << 20;
/// The longest line read. An `#EXTINF` line with a dozen attributes stays
/// below a kilobyte; a longer line is not an entry, so a file with no line
/// break is never held whole in memory as one line.
pub const MAX_LINE: usize = 8 << 10;
/// The most entries returned. A playlist for an evening, or an IPTV list of
/// channels, has a few thousand; a file that repeats entries for ever stops
/// here, so one import cannot grow the database without end, and the result
/// says so.
pub const MAX_ENTRIES: usize = 10_000;

/// Schemes a playlist may point at. Anything else (`javascript:`, `data:`, a
/// scheme made up in the file) is dropped: that entry would not play, and a
/// stranger's scheme is never passed on to the player or the database. The
/// list is the one the "Open URL" box accepts, plus `sftp`, the secure
/// variants and `mms`/`nfs`, which mpv or a saved network location opens.
const SCHEMES: [&str; 13] = [
    "http", "https", "ftp", "ftps", "sftp", "smb", "nfs", "rtsp", "rtsps", "rtmp", "rtmps", "mms",
    "udp",
];

#[derive(Debug, Clone, PartialEq)]
pub struct M3uEntry {
    /// An absolute path or a URL.
    pub location: String,
    pub title: Option<String>,
    pub duration_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Playlist {
    pub entries: Vec<M3uEntry>,
    /// True when only a part of the file was read: it was longer than
    /// [`MAX_BYTES`], held a line longer than [`MAX_LINE`], or named more
    /// than [`MAX_ENTRIES`] entries. The import tells the user.
    pub truncated: bool,
}

/// The scheme of a `scheme://...` location, lower-cased, or `None` when the
/// text is not one.
fn scheme(text: &str) -> Option<String> {
    let (scheme, _) = text.split_once("://")?;
    (scheme.len() > 1
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then(|| scheme.to_ascii_lowercase())
}

/// Remove the characters that cannot be in a title from `text`, and return
/// `None` when nothing is left.
fn clean_title(text: &str) -> Option<String> {
    let title: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Some(title.trim())
        .filter(|t| !t.is_empty())
        .map(String::from)
}

/// Read a playlist file without ever loading more than [`MAX_BYTES`] + 1 of
/// it (the extra byte tells `parse` that there was more). Invalid UTF-8 is
/// read lossily: a playlist written by another player need not be UTF-8.
pub fn read(path: &Path) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The first [`MAX_BYTES`] of `text`, cut after the last complete line, and
/// whether it was cut. A line cut in half is not an entry, so it is dropped
/// rather than read as a wrong location.
fn head(text: &str) -> (&str, bool) {
    if text.len() <= MAX_BYTES {
        return (text, false);
    }
    let mut end = MAX_BYTES;
    // At most three continuation bytes, so the loop always ends.
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = text.get(..end).unwrap_or_default();
    (cut.rfind('\n').map_or("", |i| &cut[..i]), true)
}

/// Join a relative location to the playlist's folder. A `..` that would
/// climb above that folder drops the entry: a playlist from elsewhere must
/// not make Kinora point at files outside the folder it was saved in.
fn resolve_relative(text: &str, base: &Path) -> Option<String> {
    let mut path = base.to_path_buf();
    let mut depth = 0usize;
    for part in text.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if depth == 0 {
                    return None;
                }
                path.pop();
                depth -= 1;
            }
            name => {
                path.push(name);
                depth += 1;
            }
        }
    }
    (depth > 0).then(|| path.display().to_string())
}

/// Turn a line into a location, or `None` when it is not one this player
/// can open.
fn location(text: &str, base: &Path) -> Option<String> {
    // A NUL ends a path in mpv, and control characters are never in a file
    // name; such a line would make the player open something else.
    if text.chars().any(char::is_control) {
        return None;
    }
    if let Some(path) = text.strip_prefix("file://") {
        // `file://host/...` names another computer, which is not a path
        // here; a relative path after `file://` is not one either.
        let path = percent_decode(path);
        return (path.starts_with('/') && !path.chars().any(char::is_control)).then_some(path);
    }
    if let Some(scheme) = scheme(text) {
        return SCHEMES.contains(&scheme.as_str()).then(|| text.to_string());
    }
    if Path::new(text).is_absolute() || text.starts_with(['/', '\\']) {
        return Some(text.to_string());
    }
    resolve_relative(text, base)
}

/// Parse playlist text. Relative paths are resolved against `base` (the
/// playlist's folder); `file://` URLs become paths. Unknown `#` lines are
/// ignored, and so is an `#EXTINF` that no location follows.
///
/// The result is capped: see [`Playlist::truncated`].
pub fn parse(text: &str, base: &Path) -> Playlist {
    let mut out = Playlist::default();
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    let (text, mut truncated) = head(text.trim_start_matches('\u{feff}'));
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > MAX_LINE {
            truncated = true;
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // #EXTINF:<seconds>[ attributes],<title>
            let (head, title) = info.split_once(',').unwrap_or((info, ""));
            let secs = head
                .split_whitespace()
                .next()
                .and_then(|d| d.parse::<f64>().ok())
                .filter(|d| d.is_finite() && *d >= 0.0);
            pending = Some((secs.map(|d| d.round() as i64), clean_title(title)));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some(location) = location(line, base) else {
            continue;
        };
        if out.entries.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
        let (duration_secs, title) = pending.take().unwrap_or((None, None));
        out.entries.push(M3uEntry {
            location,
            title,
            duration_secs,
        });
    }
    out.truncated = truncated;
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
        assert!(!e.truncated);
        let e = e.entries;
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
        let e = parse("Music\\Album\\01 One.flac\n", Path::new("/lists")).entries;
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
        assert_eq!(parse(&text, Path::new("/")).entries, entries);
    }

    #[test]
    fn caps_the_number_of_entries() {
        let small = "a.mkv\n".repeat(MAX_ENTRIES);
        let parsed = parse(&small, Path::new("/"));
        assert_eq!(parsed.entries.len(), MAX_ENTRIES);
        assert!(!parsed.truncated);

        let big = "a.mkv\n".repeat(MAX_ENTRIES + 1);
        let parsed = parse(&big, Path::new("/"));
        assert_eq!(parsed.entries.len(), MAX_ENTRIES);
        assert!(parsed.truncated);
    }

    #[test]
    fn caps_the_size_of_the_file() {
        // 50 MB of entries: a file nothing but the cap keeps out of memory
        // and out of the database.
        let huge = "a.mkv\n".repeat(50 * 1024 * 1024 / 6);
        assert!(huge.len() > MAX_BYTES);
        let parsed = parse(&huge, Path::new("/"));
        assert_eq!(parsed.entries.len(), MAX_ENTRIES);
        assert!(parsed.truncated);
    }

    #[test]
    fn drops_a_line_cut_by_the_size_cap() {
        let mut text = "a.mkv\n".repeat(MAX_BYTES / 6);
        text.push_str("#EXTINF:1,cut");
        let parsed = parse(&text, Path::new("/"));
        assert!(parsed.truncated);
        // The unfinished last line is not read as a location.
        assert!(parsed.entries.iter().all(|e| e.location == "/a.mkv"));
    }

    #[test]
    fn skips_a_line_longer_than_the_line_cap() {
        let mut text = "a".repeat(MAX_LINE + 1);
        text.push_str("\nb.mkv\n");
        let parsed = parse(&text, Path::new("/"));
        assert!(parsed.truncated);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].location, "/b.mkv");
    }

    #[test]
    fn reads_a_huge_file_without_a_line_break() {
        // 50 MB with no newline: the line cap keeps it from being held as
        // one line, and nothing in it is an entry.
        let huge = "x".repeat(50 * 1024 * 1024);
        let parsed = parse(&huge, Path::new("/"));
        assert!(parsed.truncated);
        assert!(parsed.entries.is_empty());
    }

    #[test]
    fn drops_locations_with_nul_bytes_or_control_characters() {
        let text = "bad\0name.flac\nfine\tname.flac\n#EXTINF:60,Title\0bad\nok.flac\n";
        let parsed = parse(text, Path::new("/"));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].location, "/ok.flac");
        // The title keeps its text, with the NUL turned into a space.
        assert_eq!(parsed.entries[0].title.as_deref(), Some("Title bad"));
    }

    #[test]
    fn ignores_extinf_without_an_entry() {
        let parsed = parse(
            "#EXTINF:10,First\n#EXTINF:20,Second\nb.flac\n",
            Path::new("/"),
        );
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].title.as_deref(), Some("Second"));
        assert_eq!(parsed.entries[0].duration_secs, Some(20));

        let parsed = parse("#EXTINF:30,Orphan\n#EXTM3U\n", Path::new("/"));
        assert!(parsed.entries.is_empty());
    }

    #[test]
    fn drops_relative_paths_that_climb_out() {
        let parsed = parse(
            "../outside.flac\nmusic/../../outside.flac\nmusic/../Other.flac\n./Here.flac\n",
            Path::new("/lists"),
        );
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].location, "/lists/Other.flac");
        assert_eq!(parsed.entries[1].location, "/lists/Here.flac");

        // The folder itself is not a file.
        assert!(
            parse(".\nmusic/..\n", Path::new("/lists"))
                .entries
                .is_empty()
        );
    }

    #[test]
    fn accepts_only_known_url_schemes() {
        let text = "https://example.org/a\nsmb://nas/share/b.mkv\nHTTPS://Example.org/c\nrtsp://cam/s\njavascript://alert\nmade-up://x\ndata://text/plain,y\nkinora://item/1\n";
        let parsed = parse(text, Path::new("/lists"));
        assert_eq!(
            parsed
                .entries
                .iter()
                .map(|e| e.location.as_str())
                .collect::<Vec<_>>(),
            [
                "https://example.org/a",
                "smb://nas/share/b.mkv",
                "HTTPS://Example.org/c",
                "rtsp://cam/s"
            ]
        );
    }

    #[test]
    fn accepts_only_absolute_file_urls() {
        let text = "file:///a/My%20Film.mkv\nfile://relative/file.mkv\nfile://host/share/f.mkv\nfile:///a/%00b.mkv\n";
        let parsed = parse(text, Path::new("/lists"));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].location, "/a/My Film.mkv");
    }

    #[test]
    fn reads_lossy_utf8_and_skips_garbage_without_panicking() {
        let text = String::from_utf8_lossy(b"#EXTM3U\n\x80a.mkv\n#EXTINF:notanumber,x\ny.mkv\n");
        let parsed = parse(&text, Path::new("/lists"));
        // The invalid byte becomes U+FFFD in the file name, which is still a
        // path (no panic, no entry lost).
        assert_eq!(parsed.entries.len(), 2);
        assert!(parsed.entries[0].location.ends_with("a.mkv"));
        assert_eq!(parsed.entries[1].duration_secs, None);
    }

    #[test]
    fn read_caps_the_file_it_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.m3u");
        std::fs::write(&path, "a.mkv\n".repeat(MAX_BYTES / 6 + 1)).unwrap();
        let text = read(&path).unwrap();
        assert_eq!(text.len(), MAX_BYTES + 1);
        let parsed = parse(&text, Path::new("/lists"));
        assert_eq!(parsed.entries.len(), MAX_ENTRIES);
        assert!(parsed.truncated);
    }

    #[test]
    fn read_reports_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(&dir.path().join("nope.m3u")).is_err());
        assert!(parse("", Path::new("/lists")).entries.is_empty());
    }
}
