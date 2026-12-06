//! Does what the query's title says, so the host's limits can be tested.

wit_bindgen::generate!({
    path: "../../wit",
    world: "metadata-provider",
});

use exports::kinora::plugin::metadata::Guest;
use kinora::plugin::host::{self, Level};
use kinora::plugin::types::{Candidate, SearchQuery};

struct Plugin;

fn candidate(title: &str) -> Candidate {
    Candidate {
        id: "1".into(),
        title: title.into(),
        year: None,
        overview: None,
        poster_url: None,
        genres: Vec::new(),
    }
}

impl Guest for Plugin {
    fn search(query: SearchQuery) -> Result<Vec<Candidate>, String> {
        let title = query.title.as_str();
        if let Some(url) = title.strip_prefix("fetch ") {
            let r = host::http_get(url)?;
            let mut c = candidate("fetched");
            c.overview = Some(format!(
                "{} {} {}",
                r.status,
                r.content_type.unwrap_or_default(),
                String::from_utf8_lossy(&r.body)
            ));
            return Ok(vec![c]);
        }
        if let Some(url) = title.strip_prefix("hammer ") {
            // Keeps asking, whatever the answer.
            loop {
                let _ = std::hint::black_box(host::http_get(url));
            }
        }
        if let Some(path) = title.strip_prefix("read ") {
            return match std::fs::read(path) {
                Ok(bytes) => Ok(vec![candidate(&format!("read {} bytes", bytes.len()))]),
                Err(e) => Err(format!("cannot read: {e}")),
            };
        }
        match title {
            "loop" => {
                let mut n = 0u64;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            "grow" => {
                let mut chunks = Vec::new();
                loop {
                    chunks.push(std::hint::black_box(vec![1u8; 16 << 20]));
                }
            }
            "chatter" => loop {
                host::log(Level::Debug, "still here");
            },
            "panic" => panic!("asked to panic"),
            "error" => Err("nothing here".into()),
            "many" => Ok((0..500)
                .map(|i| {
                    let mut c = candidate(&format!("item {i}\u{7}"));
                    c.year = Some(if i == 0 { 99_999 } else { 2000 });
                    c.poster_url = Some(if i == 0 {
                        "file:///etc/passwd".into()
                    } else {
                        "https://images.example.org/p.jpg".into()
                    });
                    c
                })
                .collect()),
            _ => {
                host::log(Level::Info, &format!("searching for {title}"));
                let mut c = candidate(title);
                c.year = query.year;
                c.genres = vec!["Drama".into()];
                Ok(vec![c])
            }
        }
    }
}

export!(Plugin);
