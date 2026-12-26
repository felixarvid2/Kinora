//! Read-only cache reports. No magnet, tracker, filename or account change is
//! needed. The service and credential are paired before building a request.
use super::{AGENT, MAX_RESPONSE, Result};
use reqwest::{Client, RequestBuilder, StatusCode, header};
use serde::Deserialize;
use std::{collections::BTreeSet, time::Duration};

const DMM: &str = "https://debridmediamanager.com/api/sponsor/availability";
const STREMTHRU: &str = "https://stremthru.13377001.xyz/v0/store/torz/check";

pub enum Availability<'a> {
    Dmm(&'a str),
    StremThru(&'a str),
}

#[derive(Deserialize)]
struct Report {
    hash: String,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Deserialize)]
struct DmmResponse {
    available: Vec<Report>,
}
#[derive(Deserialize)]
struct StremResponse {
    data: StremData,
}
#[derive(Deserialize)]
struct StremData {
    items: Vec<Report>,
}

fn secret(value: &str) -> Result<header::HeaderValue> {
    let mut value = header::HeaderValue::from_str(value).map_err(|_| "rd_plus_auth")?;
    value.set_sensitive(true);
    Ok(value)
}

impl Availability<'_> {
    fn request(&self, http: &Client, hashes: &[String]) -> Result<RequestBuilder> {
        Ok(match self {
            Self::Dmm(key) => http
                .post(DMM)
                .header("x-api-key", secret(key)?)
                .json(&serde_json::json!({"service":"rd","hashes":hashes})),
            Self::StremThru(token) => http
                .get(format!("{STREMTHRU}?hash={}", hashes.join(",")))
                .header("x-stremthru-store-name", "realdebrid")
                .header(
                    "x-stremthru-store-authorization",
                    secret(&format!("Bearer {token}"))?,
                ),
        })
    }

    fn parse(&self, data: &[u8], wanted: &[String]) -> Result<Vec<String>> {
        let reports = match self {
            Self::Dmm(_) => serde_json::from_slice::<DmmResponse>(data).map(|d| d.available),
            Self::StremThru(_) => {
                serde_json::from_slice::<StremResponse>(data).map(|s| s.data.items)
            }
        }
        .map_err(|_| "rd_plus_request")?;
        Ok(reports
            .into_iter()
            .filter(|r| matches!(self, Self::Dmm(_)) || r.status.as_deref() == Some("cached"))
            .map(|r| r.hash.to_ascii_lowercase())
            .filter(|hash| wanted.contains(hash))
            .collect())
    }

    pub async fn check(&self, hashes: Vec<String>) -> Result<Vec<String>> {
        if hashes.is_empty()
            || hashes.len() > 500
            || hashes
                .iter()
                .any(|h| h.len() != 40 || !h.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("rd_magnet");
        }
        static POOL: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
        let http = crate::pooled_client(&POOL, || {
            Client::builder()
                .user_agent(AGENT)
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()
        })
        .map_err(|_| "rd_plus_request")?;
        let mut hits = BTreeSet::new();
        // DMM permits 100 hashes per request. Keep StremThru URLs under 5 KiB.
        // A pair at a time bounds concurrent requests even for a 500-hash list.
        let mut batches = hashes.chunks(100);
        while let Some(first) = batches.next() {
            if let Some(second) = batches.next() {
                let (a, b) = tokio::try_join!(self.batch(&http, first), self.batch(&http, second))?;
                hits.extend(a);
                hits.extend(b);
            } else {
                hits.extend(self.batch(&http, first).await?);
            }
        }
        Ok(hits.into_iter().collect())
    }

    async fn batch(&self, http: &Client, batch: &[String]) -> Result<Vec<String>> {
        let mut response = self
            .request(http, batch)?
            .send()
            .await
            .map_err(|_| "rd_plus_request")?;
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err("rd_plus_auth"),
            StatusCode::TOO_MANY_REQUESTS => return Err("rd_plus_limit"),
            StatusCode::OK => (),
            _ => return Err("rd_plus_request"),
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "rd_plus_request")? {
            if body.len() + chunk.len() > MAX_RESPONSE {
                return Err("rd_plus_request");
            }
            body.extend_from_slice(&chunk);
        }
        self.parse(&body, batch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn credentials_are_scoped_to_distinct_hosts() {
        let http = Client::new();
        let hashes = ["a".repeat(40), "b".repeat(40)];
        let req = Availability::Dmm("dmm-key")
            .request(&http, &hashes)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(req.url().as_str(), DMM);
        assert_eq!(req.method(), "POST");
        assert!(req.headers()["x-api-key"].is_sensitive());
        assert_eq!(req.headers()["x-api-key"], "dmm-key");
        assert!(
            !req.headers()
                .contains_key("x-stremthru-store-authorization")
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(req.body().unwrap().as_bytes().unwrap())
                .unwrap(),
            json!({"service":"rd","hashes":hashes})
        );
        let req = Availability::StremThru("rd-token")
            .request(&http, &hashes)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(
            req.url().as_str(),
            format!("{STREMTHRU}?hash={}", hashes.join(","))
        );
        assert_eq!(req.method(), "GET");
        assert_eq!(req.headers()["x-stremthru-store-name"], "realdebrid");
        assert!(req.headers()["x-stremthru-store-authorization"].is_sensitive());
        assert_eq!(
            req.headers()["x-stremthru-store-authorization"],
            "Bearer rd-token"
        );
        assert!(!req.headers().contains_key("x-api-key"));
    }

    #[test]
    fn only_positive_requested_hashes_are_reported() {
        let hashes = ["a".repeat(40), "b".repeat(40)];
        let dmm = Availability::Dmm("key");
        let st = Availability::StremThru("token");
        let response =
            json!({"available":[{"hash":"A".repeat(40),"files":[]},{"hash":"c".repeat(40)}]});
        assert_eq!(
            dmm.parse(response.to_string().as_bytes(), &hashes).unwrap(),
            hashes[..1]
        );
        let response = json!({"data":{"items":[{"hash":hashes[0],"status":"unknown"},
            {"hash":hashes[1],"status":"cached","files":[]},{"hash":"c".repeat(40),"status":"cached"}]}});
        assert_eq!(
            st.parse(response.to_string().as_bytes(), &hashes).unwrap(),
            hashes[1..]
        );
        assert!(st.parse(b"{}", &hashes).is_err());
        assert!(dmm.parse(b"{}", &hashes).is_err());
    }

    #[tokio::test]
    async fn malformed_hashes_never_reach_the_network() {
        let st = Availability::StremThru("token");
        assert_eq!(
            st.check(vec!["z".repeat(40)]).await.unwrap_err(),
            "rd_magnet"
        );
        assert_eq!(
            st.check(vec!["a".repeat(40); 501]).await.unwrap_err(),
            "rd_magnet"
        );
    }
}
