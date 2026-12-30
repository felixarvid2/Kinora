//! A subtitle plugin for the host's tests. The query's title is the base
//! URL of a test server; every result's id is a URL on it, which `download`
//! fetches through the host. `loop` as an id never returns.

wit_bindgen::generate!({
    path: "../../wit",
    world: "subtitle-provider",
});

use exports::kinora::plugin::subtitles::{Guest, Subtitle, SubtitleQuery};
use kinora::plugin::host;

struct Plugin;

fn subtitle(id: String, language: &str, name: &str, format: &str) -> Subtitle {
    Subtitle {
        id,
        language: language.into(),
        name: name.into(),
        format: format.into(),
        hearing_impaired: false,
    }
}

impl Guest for Plugin {
    fn search(query: SubtitleQuery) -> Result<Vec<Subtitle>, String> {
        // The real app never shares URLs as titles. Its fixture server
        // has a fixed loopback address. Host tests use a dynamic port.
        let base = if query.title.starts_with("http://127.0.0.1:") {
            query.title
        } else {
            "http://127.0.0.1:18691".into()
        };
        let wanted = query.languages.first().cloned().unwrap_or_else(|| "en".into());
        let episode = match (query.season, query.episode) {
            (Some(s), Some(e)) => format!(" S{s:02}E{e:02}"),
            _ => String::new(),
        };
        let file = query.file_name.unwrap_or_default();
        Ok(vec![
            subtitle(format!("{base}/good.srt"), &wanted, &format!("Good{episode} for {file}"), "srt"),
            subtitle(format!("{base}/latin.srt"), "sv", "Windows-1252", "SubRip"),
            subtitle(format!("{base}/good.vtt"), "en", "WebVTT", "vtt"),
            subtitle(format!("{base}/page.srt"), "en", "Not a subtitle", "srt"),
            subtitle(format!("{base}/big.srt"), "en", "Too big", "srt"),
            subtitle(format!("{base}/good.srt"), "en", "A format Kinora does not load", "sub"),
            subtitle("loop".into(), "en\u{7}<script>", "Never ends", "srt"),
        ])
    }

    fn download(id: String) -> Result<Vec<u8>, String> {
        if id == "loop" {
            let mut n = 0u64;
            loop {
                n = std::hint::black_box(n.wrapping_add(1));
            }
        }
        let r = host::http_get(&id)?;
        if r.status != 200 {
            return Err(format!("the server answered {}", r.status));
        }
        Ok(r.body)
    }
}

export!(Plugin);
