//! Reading and writing M3U/M3U8 playlists (plain or extended), so
//! playlists can move between Kinora and other players.
//!
//! A playlist is untrusted input: it may come from a friend, a download
//! or an IPTV service. Reading is therefore capped (see [`MAX_BYTES`],
//! [`MAX_LINE`] and [`MAX_ENTRIES`]) and only locations the player can
//! open are kept (see [`parse`]); nothing here panics.

use std::io::Read;
use std::path::Path;

/// The most bytes of a playlist file that are read, by [`read`] and of
/// the text passed to [`parse`].
pub const MAX_BYTES: usize = 8 << 20;

/// The longest line (in bytes) a location is read from. M3U has no line
/// cap of its own, so one endless line would otherwise grow with the
/// file.
const MAX_LINE: usize = 8 << 10;

/// The most entries one file adds, so an import cannot grow the
/// database without bound.
const MAX_ENTRIES: usize = 10_000;

/// The URL schemes the player can open. Every other scheme is dropped,
/// so a `javascript:`, `data:` or made-up URL never reaches the player.
const SCHEMES: &[&str] = &[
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

/// What one playlist file holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playlist {
    pub entries: Vec<M3uEntry>,
    /// True when only a part of the file was read: its end, a line that
    /// was too long, or the entries past [`MAX_ENTRIES`].
    pub truncated: bool,
}

/// The scheme of a URL and what follows its colon (`scheme:…` or
/// `scheme://…`), if `s` starts with one. A single letter is a drive
/// (`C:`), not a scheme.
fn url_scheme(s: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = s.split_once(':')?;
    let valid = scheme.len() > 1
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some((scheme, rest))
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// The first [`MAX_BYTES`] of `text`, cut after its last complete line
/// (a location cut in half is never read), and whether text was cut.
fn head(text: &str) -> (&str, bool) {
    if text.len() <= MAX_BYTES {
        return (text, false);
    }
    let cut = &text[..text.floor_char_boundary(MAX_BYTES)];
    match cut.rfind('\n') {
        // `i` is the index of a `\n`, so `..=i` is a character boundary.
        Some(i) => (&cut[..=i], true),
        None => ("", true),
    }
}

/// Resolve a relative location against the playlist's folder, or None
/// when it climbs above that folder.
fn resolve(base: &Path, line: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in line.split(['/', '\\']).filter(|c| !c.is_empty()) {
        match part {
            "." => {}
            ".." => {
                // A `..` above the playlist's folder names a file the
                // playlist has no business with.
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        // The line names the folder itself, not a file.
        return None;
    }
    // Either separator, so playlists made on Windows work elsewhere and
    // the result uses this system's separator.
    Some(
        parts
            .into_iter()
            .fold(base.to_path_buf(), |acc, c| acc.join(c))
            .display()
            .to_string(),
    )
}

/// The location of one entry, or None when the player must not open it.
fn entry_location(base: &Path, line: &str) -> Option<String> {
    if has_control(line) {
        return None;
    }
    let Some((scheme, rest)) = url_scheme(line) else {
        // Not a URL: an absolute path is taken as it is, a relative one
        // is resolved against the playlist's folder.
        if Path::new(line).is_absolute() || line.starts_with(['/', '\\']) {
            return Some(line.to_string());
        }
        return resolve(base, line);
    };
    if scheme.eq_ignore_ascii_case("file") {
        // `file://` URLs become paths; `file://host/share` names
        // another computer, not a path, so it is dropped.
        let path = percent_decode(rest.strip_prefix("//").unwrap_or(rest));
        if has_control(&path) || !Path::new(&path).is_absolute() {
            return None;
        }
        return Some(path);
    }
    SCHEMES
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
        .then(|| line.to_string())
}

/// Parse playlist text. Relative paths are resolved against `base` (the
/// playlist's folder); `file://` URLs become paths. Unknown `#` lines are
/// ignored.
///
/// Never fails: a location the player cannot open is dropped, and input
/// past the caps above is ignored.
pub fn parse(text: &str, base: &Path) -> Playlist {
    let text = text.trim_start_matches('\u{feff}');
    let (text, mut truncated) = head(text);
    let mut playlist = Playlist::default();
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > MAX_LINE {
            // The line is not read at all, so the `#EXTINF` before it
            // has no location to describe.
            truncated = true;
            pending = None;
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
        let Some(location) = entry_location(base, line) else {
            // A dropped location does not describe the `#EXTINF` before
            // it, and must not hand it to the next location.
            pending = None;
            continue;
        };
        if playlist.entries.len() >= MAX_ENTRIES {
            // The cap hides entries the file does have.
            truncated = true;
            break;
        }
        let (duration_secs, title) = pending.take().unwrap_or((None, None));
        playlist.entries.push(M3uEntry {
            location,
            title,
            duration_secs,
        });
    }
    playlist.truncated = truncated;
    playlist
}

/// Read a playlist file and parse it. At most [`MAX_BYTES`] + 1 of the
/// file is read, so a large file is never held in memory; the file is
/// read lossily, like before.
pub fn read(path: &Path) -> std::io::Result<Playlist> {
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path)?;
    // One byte past the cap tells `parse` that there is more.
    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    let base = path.parent().unwrap_or(Path::new(""));
    Ok(parse(&String::from_utf8_lossy(&bytes), base))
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
        let p = parse(text, Path::new("/lists"));
        assert!(!p.truncated);
        let e = &p.entries;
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
    fn keeps_only_locations_the_player_can_open() {
        let text = "\
https://example.org/a.mkv
HTTP://example.org/b.mkv
ftp://example.org/c.flac
udp://@239.0.0.1:1234
file:///home/me/My%20Film.mkv
javascript:alert(1)
data:text/plain,hi
kinora://media/1
made-up://example.org/x
file://other-computer/share/x.mkv
file:///home/me/a%00b.mkv
../outside.mkv
music/../../outside.mkv
music/../Two.flac
./abs/Movie.mkv
/music/a.mkv
music\\..\\One.flac
";
        let p = parse(text, Path::new("/lists"));
        let locations: Vec<&str> = p.entries.iter().map(|e| e.location.as_str()).collect();
        assert_eq!(
            locations,
            [
                "https://example.org/a.mkv",
                "HTTP://example.org/b.mkv",
                "ftp://example.org/c.flac",
                "udp://@239.0.0.1:1234",
                "/home/me/My Film.mkv",
                "/lists/Two.flac",
                "/lists/abs/Movie.mkv",
                "/music/a.mkv",
                "/lists/One.flac",
            ]
        );
        assert!(!p.truncated);
    }

    #[test]
    fn drops_control_characters() {
        let p = parse(
            "/music/nul\u{0}l.mkv\n/music/del\u{7f}.mkv\n/music/ok.mkv\n",
            Path::new("/lists"),
        );
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].location, "/music/ok.mkv");
    }

    #[test]
    fn drops_an_extinf_without_a_location() {
        let p = parse(
            "#EXTINF:10,A title\n#EXTINF:20,Another\n",
            Path::new("/lists"),
        );
        assert!(p.entries.is_empty());
        assert!(!p.truncated);
    }

    #[test]
    fn a_dropped_location_does_not_take_the_title() {
        let p = parse(
            "#EXTINF:10,Title\njavascript:alert(1)\n/music/a.mkv\n",
            Path::new("/lists"),
        );
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].title, None);
    }

    #[test]
    fn caps_the_entries() {
        let text = "/music/a.mkv\n".repeat(MAX_ENTRIES + 5);
        let p = parse(&text, Path::new("/lists"));
        assert_eq!(p.entries.len(), MAX_ENTRIES);
        assert!(p.truncated);
        assert!(!p.entries[MAX_ENTRIES - 1].location.is_empty());
        // A file with exactly MAX_ENTRIES entries is not truncated.
        let full = "/music/a.mkv\n".repeat(MAX_ENTRIES);
        let p = parse(&full, Path::new("/lists"));
        assert_eq!(p.entries.len(), MAX_ENTRIES);
        assert!(!p.truncated);
    }

    #[test]
    fn caps_a_line() {
        let long = "a".repeat(MAX_LINE + 1);
        let p = parse(
            &format!("#EXTINF:10,Title\n{long}\n/music/a.mkv\n"),
            Path::new("/lists"),
        );
        assert!(p.truncated);
        assert_eq!(p.entries.len(), 1);
        // The `#EXTINF` described the line that was not read, not the
        // one after it.
        assert_eq!(
            (p.entries[0].location.as_str(), &p.entries[0].title),
            ("/music/a.mkv", &None)
        );
    }

    #[test]
    fn cuts_a_huge_text_after_its_last_complete_line() {
        // Long enough lines that the entry cap stays out of the way.
        let location = format!("/music/{}.mkv", "a".repeat(1000));
        let line = format!("{location}\n");
        let text = line.repeat(MAX_BYTES / line.len() + 3);
        let p = parse(&text, Path::new("/lists"));
        assert!(p.truncated);
        assert!(p.entries.len() <= MAX_BYTES / line.len() + 3);
        assert!(p.entries.iter().all(|e| e.location == location));
        assert!(p.entries.len() >= MAX_BYTES / line.len() - 1);
        // The entry cut in half is not read as a location.
        assert!(p.entries.len() * line.len() <= MAX_BYTES);
    }

    #[test]
    fn a_text_of_one_line_past_the_cap_reads_nothing() {
        let text = "a".repeat(MAX_BYTES + 1);
        let p = parse(&text, Path::new("/lists"));
        assert!(p.truncated);
        assert!(p.entries.is_empty());
    }

    #[test]
    fn reads_a_playlist_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("evening.m3u8");
        std::fs::write(&path, "#EXTM3U\n#EXTINF:60,One\nOne.flac\n").unwrap();
        let p = read(&path).unwrap();
        assert!(!p.truncated);
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].title.as_deref(), Some("One"));
        assert_eq!(
            p.entries[0].location,
            dir.path().join("One.flac").display().to_string()
        );
    }

    #[test]
    fn reads_a_file_larger_than_the_cap_without_loading_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.m3u");
        {
            let mut file = std::fs::File::create(&path).unwrap();
            std::io::Write::write_all(&mut file, b"/music/a.mkv\n").unwrap();
            // A sparse 2 GB file: only the cap is ever read.
            file.set_len(2 << 30).unwrap();
        }
        let p = read(&path).unwrap();
        assert!(p.truncated);
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].location, "/music/a.mkv");
    }

    #[test]
    fn reads_invalid_utf8_lossily() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("odd.m3u");
        std::fs::write(&path, b"/music/\xff.a.mkv\n").unwrap();
        let p = read(&path).unwrap();
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[0].location, "/music/\u{fffd}.a.mkv");
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bytes.m3u");
        let bytes: Vec<u8> = (0..=255u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let p = read(&path).unwrap();
        assert!(p.entries.len() <= MAX_ENTRIES);
        // Every location that was kept is one the player can open.
        assert!(p.entries.iter().all(|e| !has_control(&e.location)));
    }
}
