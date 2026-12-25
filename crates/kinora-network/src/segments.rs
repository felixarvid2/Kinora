//! Optional episode and movie markers. Only catalogue IDs go to IntroDB.
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Deserialize, Serialize)]
pub struct Segment {
    start_ms: u64,
    end_ms: u64,
}

#[derive(Deserialize, Serialize)]
pub struct Segments {
    imdb_id: String,
    is_movie: bool,
    season: Option<u32>,
    episode: Option<u32>,
    intro: Option<Segment>,
    outro: Option<Segment>,
    post_credits: Option<Segment>,
    no_intro: Option<bool>,
    no_outro: Option<bool>,
}

fn endpoint(imdb: &str, episode: Option<(u32, u32)>) -> Option<String> {
    let digits = imdb.strip_prefix("tt")?;
    if !(7..=8).contains(&digits.len()) || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let kind = match episode {
        Some((season, number)) if season > 0 && number > 0 => {
            format!("season={season}&episode={number}")
        }
        Some(_) => return None,
        None => "is_movie=true".into(),
    };
    Some(format!(
        "https://api.introdb.app/segments?imdb_id={imdb}&{kind}"
    ))
}

pub async fn lookup(imdb: &str, episode: Option<(u32, u32)>) -> Option<Segments> {
    let url = endpoint(imdb, episode)?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("Kinora/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    let mut response = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 32768 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    let markers: Segments = serde_json::from_slice(&body).ok()?;
    (markers.imdb_id == imdb
        && markers.is_movie == episode.is_none()
        && (markers.is_movie || markers.season.zip(markers.episode) == episode))
        .then_some(markers)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_send_valid_ids_and_exact_episode() {
        assert!(endpoint("tt1234567&extra=1", None).is_none());
        assert!(endpoint("tt1234567", Some((1, 0))).is_none());
        assert!(
            endpoint("tt1234567", None)
                .unwrap()
                .ends_with("&is_movie=true")
        );
        assert!(
            endpoint("tt12345678", Some((2, 3)))
                .unwrap()
                .ends_with("&season=2&episode=3")
        );
    }
}
