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

/// Most bytes of a playlist file that are read; the rest is ignored (and
/// `truncated` is set), so a hostile or mistaken file cannot fill memory.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Most entries kept from one playlist.
pub const MAX_ENTRIES: usize = 10_000;
/// Longest line looked at, in bytes. A longer line is skipped, not cut:
/// half a path would point at the wrong file.
pub const MAX_LINE: usize = 4096;
/// Longest title kept, in characters.
const MAX_TITLE: usize = 512;
/// Longest duration kept (a year); anything above is treated as unknown.
const MAX_DURATION_SECS: f64 = 31_536_000.0;

/// URL schemes accepted as stream locations. Anything else (`edl://`,
/// `lavf://`, `fd://`, `ftp://`, ...) is refused: mpv gives some schemes
/// meanings beyond a network address, such as reading arbitrary files.
const SCHEMES: &[&str] = &["http", "https", "rtsp", "rtmp", "rtmps", "mms", "mmsh"];

/// What a playlist held: the entries kept, and what was left out and why,
/// so an import can say so.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct M3uParse {
    pub entries: Vec<M3uEntry>,
    /// Lines naming a location that was refused (a NUL or control byte, a
    /// line over [`MAX_LINE`], an unsupported URL scheme, a relative path
    /// climbing out of the playlist's folder, a `file://` URL naming a
    /// host) or that were over [`MAX_ENTRIES`].
    pub skipped: usize,
    /// The input was cut at [`MAX_BYTES`] or the entry cap was reached.
    pub truncated: bool,
}

/// Read at most [`MAX_BYTES`] of a playlist file; the flag says whether
/// there was more. Bytes that are not UTF-8 are replaced, not an error.
pub fn read_capped(path: &Path) -> std::io::Result<(String, bool)> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut buf)?;
    let more = buf.len() > MAX_BYTES;
    buf.truncate(MAX_BYTES);
    Ok((String::from_utf8_lossy(&buf).into_owned(), more))
}

/// The scheme of `s` when it is a URL (`scheme://...`).
fn url_scheme(s: &str) -> Option<&str> {
    s.split_once("://")
        .map(|(scheme, _)| scheme)
        .filter(|scheme| {
            scheme.len() > 1
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        })
}

/// Join a relative path onto `base`, resolving `.` and `..` by name.
/// `None` when it would leave `base`: a playlist from a download folder
/// has no business naming `../../.ssh/...`.
fn join_inside(base: &Path, line: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    // Either separator, so playlists made on Windows work elsewhere.
    for c in line.split(['/', '\\']).filter(|c| !c.is_empty()) {
        match c {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            c => parts.push(c),
        }
    }
    Some(
        parts
            .into_iter()
            .fold(base.to_path_buf(), |acc, c| acc.join(c))
            .display()
            .to_string(),
    )
}

/// Control characters that people do have in file names.
fn is_spacing(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\t')
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// The location a line names, or `Err` when it is refused.
fn location(line: &str, base: &Path, known: &dyn Fn(&str) -> bool) -> Result<String, ()> {
    if let Some(rest) = line.strip_prefix("file://") {
        // `file:///path` and `file://localhost/path`; a host is a network
        // share this job cannot vouch for.
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        if !path.starts_with('/') {
            return Err(());
        }
        let decoded = percent_decode(path);
        // A line break or a tab is odd but allowed in a file name, and
        // encoded it is there on purpose; see `line_for`.
        return if decoded.chars().any(|c| c.is_control() && !is_spacing(c)) {
            Err(())
        } else {
            Ok(decoded)
        };
    }
    if let Some(scheme) = url_scheme(line) {
        return if SCHEMES.iter().any(|s| scheme.eq_ignore_ascii_case(s)) || known(line) {
            Ok(line.to_string())
        } else {
            Err(())
        };
    }
    if Path::new(line).is_absolute() || line.starts_with(['/', '\\']) {
        Ok(line.to_string())
    } else {
        join_inside(base, line).ok_or(())
    }
}

/// Parse playlist text. Relative paths are resolved against `base` (the
/// playlist's folder) and must stay inside it; `file://` URLs become
/// paths. Absolute paths and `http(s)`/`rtsp`/`rtmp(s)`/`mms(h)` URLs are
/// kept. Unknown `#` lines and an `#EXTINF` with no entry are ignored.
/// Never panics; work is linear in the input, and at most [`MAX_ENTRIES`]
/// entries are kept.
pub fn parse(text: &str, base: &Path) -> M3uParse {
    parse_with(text, base, &|_| false)
}

/// [`parse`] that also keeps addresses of other schemes `known` accepts:
/// files the library already has on a network share (`smb://nas/…`), which
/// an exported playlist names.
pub fn parse_with(text: &str, base: &Path, known: &dyn Fn(&str) -> bool) -> M3uParse {
    let mut out = M3uParse::default();
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    // `\r` alone ended lines in old Mac playlists.
    for line in text.trim_start_matches('\u{feff}').split(['\n', '\r']) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > MAX_LINE {
            // Not a comment we understand either way; if it was a location
            // the EXTINF before it must not stick to the next entry.
            if !line.starts_with('#') {
                out.skipped += 1;
                pending = None;
            }
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            // #EXTINF:<seconds>[ attributes],<title>
            let (head, title) = info.split_once(',').unwrap_or((info, ""));
            let secs = head
                .split_whitespace()
                .next()
                .and_then(|d| d.parse::<f64>().ok())
                .filter(|d| (0.0..=MAX_DURATION_SECS).contains(d));
            let title: String = title.chars().filter(|c| !c.is_control()).collect();
            let title = Some(title.trim().chars().take(MAX_TITLE).collect::<String>())
                .filter(|t| !t.is_empty());
            pending = Some((secs.map(|d| d.round() as i64), title));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (duration_secs, title) = pending.take().unwrap_or((None, None));
        if out.entries.len() >= MAX_ENTRIES {
            out.truncated = true;
            out.skipped += 1;
            continue;
        }
        if has_control(line) {
            out.skipped += 1;
            continue;
        }
        match location(line, base, known).ok() {
            Some(location) => out.entries.push(M3uEntry {
                location,
                title,
                duration_secs,
            }),
            None => out.skipped += 1,
        }
    }
    out
}

/// Write an extended M3U playlist (UTF-8, so `.m3u8` is the natural name).
/// [`parse`] gives the same entries back, except that a title is one line:
/// line breaks and other control characters in it become spaces.
pub fn write(entries: &[M3uEntry]) -> String {
    let mut s = String::from("#EXTM3U\n");
    for e in entries {
        if e.title.is_some() || e.duration_secs.is_some() {
            let title: Vec<&str> = e
                .title
                .as_deref()
                .unwrap_or("")
                .split(char::is_control)
                .filter(|part| !part.is_empty())
                .collect();
            s.push_str(&format!(
                "#EXTINF:{},{}\n",
                e.duration_secs.unwrap_or(-1),
                title.join(" ")
            ));
        }
        s.push_str(&line_for(&e.location));
        s.push('\n');
    }
    s
}

/// The line that names `location`. A path is written as it is, unless a
/// reader would take it for something else: a line break would make it two
/// lines, a `#` first a comment, and spaces around it would be trimmed.
/// Those are written as `file://` URLs (or `./#...` when relative).
fn line_for(location: &str) -> String {
    let plain = !has_control(location) && location.trim() == location;
    if plain && !location.starts_with('#') {
        return location.to_string();
    }
    if location.starts_with('/') {
        return format!("file://{}", percent_encode(location));
    }
    if plain {
        return format!("./{location}");
    }
    // A URL with a raw line break: encoded, as it had to be.
    if url_scheme(location).is_some() {
        return location
            .trim()
            .chars()
            .map(|c| match c {
                c if c.is_control() => percent_encode(&c.to_string()),
                c => c.to_string(),
            })
            .collect();
    }
    location.to_string()
}

fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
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
        let e = parse(text, Path::new("/lists")).entries;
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

    fn base() -> &'static Path {
        Path::new("/lists")
    }

    #[test]
    fn a_huge_file_is_capped_in_entries_and_says_so() {
        let text = "/m/a.mkv\n".repeat(MAX_ENTRIES + 500);
        let r = parse(&text, base());
        assert_eq!(r.entries.len(), MAX_ENTRIES);
        assert!(r.truncated);
        assert_eq!(r.skipped, 500);
        let r = parse(&"/m/a.mkv\n".repeat(MAX_ENTRIES), base());
        assert!(!r.truncated && r.skipped == 0);
    }

    #[test]
    fn millions_of_lines_stay_linear() {
        // A quarter of the lines first: a busy machine is as slow at both.
        let timed = |n: usize| {
            let text = "#x\n\n".repeat(2 * n) + &"#EXTINF:1,a\n".repeat(n);
            let t = std::time::Instant::now();
            assert!(parse(&text, base()).entries.is_empty());
            t.elapsed()
        };
        let (quarter, whole) = (timed(250_000), timed(1_000_000));
        assert!(
            whole < quarter * 12 + std::time::Duration::from_secs(1),
            "{whole:?} for four times what took {quarter:?}"
        );
    }

    #[test]
    fn very_long_lines_are_skipped_not_cut() {
        let long = format!("/m/{}.mkv", "a".repeat(MAX_LINE));
        let text = format!(
            "#EXTINF:5,Long\n{long}\n/m/ok.mkv\n#{}\n",
            "c".repeat(1 << 20)
        );
        let r = parse(&text, base());
        assert_eq!(r.skipped, 1);
        assert_eq!(r.entries.len(), 1);
        // The long line's EXTINF does not move on to the next entry.
        assert_eq!(r.entries[0].title, None);
        assert_eq!(r.entries[0].location, "/m/ok.mkv");
        let edge = format!("/{}", "a".repeat(MAX_LINE - 1));
        assert_eq!(parse(&edge, base()).entries.len(), 1);
    }

    #[test]
    fn a_very_long_title_is_shortened() {
        let text = format!("#EXTINF:5,{}\n/m/a.mkv\n", "é".repeat(1500));
        let r = parse(&text, base());
        assert_eq!(
            r.entries[0].title.as_ref().map(|t| t.chars().count()),
            Some(MAX_TITLE)
        );
    }

    #[test]
    fn nul_and_control_bytes_refuse_the_line() {
        let r = parse(
            "/m/a\0.mkv\nfile:///m/b%00.mkv\n/m/c\x1b[2J.mkv\n/m/ok.mkv\n",
            base(),
        );
        assert_eq!(r.skipped, 3);
        assert_eq!(r.entries.len(), 1);
        let r = parse("#EXTINF:5,Ti\0tle\x07\n/m/a.mkv", base());
        assert_eq!(r.entries[0].title.as_deref(), Some("Title"));
    }

    #[test]
    fn invalid_utf8_and_odd_line_endings_do_not_panic() {
        let bytes = b"\xff\xfe#EXTM3U\r#EXTINF:1,\xc3\r/m/\xe9.mkv\r\n/m/b.mkv";
        let r = parse(&String::from_utf8_lossy(bytes), base());
        // The leading junk is read as a relative name, like any other line.
        assert_eq!(r.entries.len(), 3);
        assert!(r.entries[2].location.ends_with("b.mkv"));
    }

    #[test]
    fn an_extinf_without_an_entry_is_dropped() {
        let r = parse("#EXTINF:5,Orphan\n", base());
        assert!(r.entries.is_empty() && r.skipped == 0);
        let r = parse(
            "#EXTINF:5,First\n#EXTINF:7,Second\n/m/a.mkv\n#EXTINF:9,Last\n",
            base(),
        );
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].title.as_deref(), Some("Second"));
        assert_eq!(r.entries[0].duration_secs, Some(7));
    }

    #[test]
    fn odd_durations_are_unknown_not_wrong() {
        for d in ["inf", "-inf", "NaN", "1e300", "-5", "abc", "99999999999"] {
            let r = parse(&format!("#EXTINF:{d},T\n/m/a.mkv"), base());
            assert_eq!(r.entries[0].duration_secs, None, "{d}");
        }
        assert_eq!(
            parse("#EXTINF:12.6,T\n/m/a.mkv", base()).entries[0].duration_secs,
            Some(13)
        );
    }

    #[test]
    fn relative_paths_cannot_climb_out_of_the_playlist_folder() {
        let r = parse("../secret.mkv\n..\\..\\x.mkv\na/../../b.mkv\n", base());
        assert!(r.entries.is_empty());
        assert_eq!(r.skipped, 3);
        let r = parse("a/../b/./c.mkv\n", base());
        assert_eq!(
            r.entries[0].location,
            Path::new("/lists")
                .join("b")
                .join("c.mkv")
                .display()
                .to_string()
        );
    }

    #[test]
    fn only_stream_schemes_are_accepted() {
        let text = "http://a/b\nHTTPS://a/b\nrtsp://a/b\nrtmp://a/b\nmms://a/b\n\
            edl://%5%/etc/passwd\nlavf://x\nfd://0\nftp://a/b\nsmb://a/b\njavascript://x\nx://y\nfile://server/share/a.mkv\n";
        let r = parse(text, base());
        // `x://y` has a one-letter scheme (a drive letter, not a URL), so it
        // is a relative path under the playlist's folder.
        assert_eq!(r.entries.len(), 6);
        assert_eq!(r.skipped, 7);
        let r = parse("file://localhost/m/a%20b.mkv\nfile:///m/c.mkv", base());
        assert_eq!(r.entries[0].location, "/m/a b.mkv");
        assert_eq!(r.entries[1].location, "/m/c.mkv");
    }

    #[test]
    fn a_skipped_entry_does_not_lend_its_extinf_to_the_next() {
        let r = parse("#EXTINF:5,Bad\nedl://x\n/m/a.mkv\n", base());
        assert_eq!(r.entries[0].title, None);
    }

    #[test]
    fn truncated_percent_escapes_do_not_panic() {
        for s in ["file:///a%", "file:///a%4", "file:///a%zz", "file:///%é"] {
            let _ = parse(s, base());
        }
    }

    #[test]
    fn a_file_is_read_up_to_the_cap_only() {
        let dir = std::env::temp_dir().join(format!("kinora-m3u-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("big.m3u");
        std::fs::write(&f, vec![b'#'; MAX_BYTES + 10]).unwrap();
        let (text, more) = read_capped(&f).unwrap();
        assert_eq!((text.len(), more), (MAX_BYTES, true));
        std::fs::write(&f, "/a.mkv\n").unwrap();
        assert_eq!(read_capped(&f).unwrap(), ("/a.mkv\n".into(), false));
        assert!(read_capped(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn odd_names_survive_export_and_import() {
        let entry = |location: &str, title: &str| M3uEntry {
            location: location.into(),
            title: Some(title.into()),
            duration_secs: Some(61),
        };
        let entries = vec![
            entry("/m/plain.mkv", "Plain"),
            entry("/m/a, b, c.mkv", ",Commas, everywhere,"),
            entry("/m/#1 hit.flac", "#1 hit"),
            entry("/m/#EXTINF:5,x.flac", "#EXTINF:9,not a header"),
            entry("/m/two\nlines\r\n.mkv", "Newline in the path"),
            entry("/m/#hash\n#EXTM3U.mkv", "Both"),
            entry("/m/tab\there.mkv", "Tab"),
            entry("/m/trailing space ", "Trailing space"),
            entry("/m/100% %41 real.mkv", "Percent signs"),
            entry("/m/100%\n%41.mkv", "Percent signs in an encoded path"),
            entry(
                "/m/Så som i himmelen – 七人の侍 🎬.mkv",
                "Älskling, 七人の侍 🎬",
            ),
            entry("/m/ö\nå.mkv", "Encoded and not ASCII"),
            entry("https://example.org/a%20b?x=1,2#frag", "Stream"),
        ];
        let text = write(&entries);
        let read = parse(&text, base());
        assert_eq!(read.entries, entries, "{text}");
        assert_eq!(read.skipped, 0);
        // One line per entry for other players too.
        assert_eq!(text.lines().count(), 1 + 2 * entries.len());
    }

    #[test]
    fn library_files_on_a_share_come_back_but_other_shares_do_not() {
        let mine = "smb://nas/media/Heat (1995)/Heat, uncut #1.mkv";
        let text = format!("{mine}\nsmb://elsewhere/x.mkv\nedl://x\n");
        let r = parse_with(&text, base(), &|l| l == mine);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].location, mine);
        assert_eq!(r.skipped, 2);
        assert!(parse(&text, base()).entries.is_empty());
    }

    #[test]
    fn a_title_with_line_breaks_becomes_one_line() {
        let e = M3uEntry {
            location: "/m/a.mkv".into(),
            title: Some("One\r\n#EXTINF:1,Two\n/etc/passwd\u{85}\tThree".into()),
            duration_secs: None,
        };
        let read = parse(&write(&[e]), base()).entries;
        assert_eq!(read.len(), 1);
        assert_eq!(
            read[0].title.as_deref(),
            Some("One #EXTINF:1,Two /etc/passwd Three")
        );
        assert_eq!(read[0].location, "/m/a.mkv");
        assert_eq!(parse(&write(&read), base()).entries, read, "stable after");
    }

    #[test]
    fn a_relative_name_with_a_hash_is_not_a_comment() {
        let e = M3uEntry {
            location: "#1.mkv".into(),
            title: None,
            duration_secs: None,
        };
        let read = parse(&write(&[e]), base()).entries;
        let want = base().join("#1.mkv").display().to_string();
        assert_eq!(read[0].location, want);
    }
}
