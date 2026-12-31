//! Optional LibreTranslate-compatible endpoint. The caller must obtain
//! confirmation for each track. No inferred public service or credentials.
use reqwest::{Client, Url};
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum TranslationError {
    #[error(
        "Use an HTTPS LibreTranslate address without credentials or parameters. HTTP is allowed on localhost."
    )]
    Address,
    #[error("The translation service did not accept the request.")]
    Request,
    #[error("The translation service returned an invalid reply.")]
    Answer,
    #[error("The subtitle text exceeds the translation limit.")]
    Limit,
}

type Result<T> = std::result::Result<T, TranslationError>;

pub fn endpoint(value: &str) -> Result<Url> {
    let invalid = TranslationError::Address;
    if value.len() > 512
        || value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(invalid);
    }
    let mut url = Url::parse(value).map_err(|_| TranslationError::Address)?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid);
    }
    let path = url.path().trim_end_matches('/').to_string();
    if !path.ends_with("/translate") {
        url.set_path(&format!("{path}/translate"));
    } else if url.path().ends_with('/') {
        url.set_path(&path);
    }
    Ok(url)
}

pub struct Translator {
    client: Client,
    url: Url,
    source: String,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "translatedText")]
    text: Vec<String>,
}

impl Translator {
    pub fn new(address: &str, language: Option<&str>) -> Result<Self> {
        let url = endpoint(address)?;
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(35))
            .build()
            .map_err(|_| TranslationError::Request)?;
        let language = kinora_core::language::canonical(language.unwrap_or(""));
        let source = language
            .split('-')
            .next()
            .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase()))
            .unwrap_or("auto")
            .to_string();
        Ok(Self {
            client,
            url,
            source,
        })
    }

    /// Keep a strict 1:1 mapping. A partial response would put subsequent
    /// translations at incorrect times. Never surface request URLs or bodies.
    pub async fn swedish(&self, lines: &[&str]) -> Result<Vec<String>> {
        if lines.is_empty()
            || lines.len() > 32
            || lines.iter().any(|s| s.is_empty() || s.len() > 8192)
            || lines.iter().map(|s| s.len()).sum::<usize>() > 12_000
        {
            return Err(TranslationError::Limit);
        }
        let mut response = self
            .client
            .post(self.url.clone())
            .json(&serde_json::json!({
                "q": lines, "source": self.source, "target":"sv", "format":"text"
            }))
            .send()
            .await
            .map_err(|_| TranslationError::Request)?;
        if !response.status().is_success() {
            return Err(TranslationError::Request);
        }
        let mut bytes = vec![];
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| TranslationError::Answer)?
        {
            if bytes.len() + chunk.len() > 96 * 1024 {
                return Err(TranslationError::Answer);
            }
            bytes.extend_from_slice(&chunk);
        }
        let translated: Answer =
            serde_json::from_slice(&bytes).map_err(|_| TranslationError::Answer)?;
        if translated.text.len() != lines.len()
            || translated
                .text
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 8192)
        {
            return Err(TranslationError::Answer);
        }
        Ok(translated.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn only_a_chosen_endpoint_without_credentials() {
        for address in [
            "",
            "http://example.org",
            "file:///tmp/x",
            "https://user:pw@example.org",
            "https://x/translate?key=abc",
            "https://x/#a",
            "http://localhost.example.org",
            "https://x/\n",
        ] {
            assert!(endpoint(address).is_err(), "{address}");
        }
        assert_eq!(
            endpoint("http://[::1]:5000").unwrap().as_str(),
            "http://[::1]:5000/translate"
        );
        assert_eq!(
            endpoint("https://example.org/api/translate/")
                .unwrap()
                .as_str(),
            "https://example.org/api/translate"
        );
    }

    #[tokio::test]
    async fn posts_only_the_requested_text_and_rejects_redirects_and_missing_lines() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let client = Translator::new(&base, Some("eng")).unwrap();
        let server = tokio::spawn(async move {
            for (status, body) in [
                ("200 OK", r#"{"translatedText":["Hej","Världen"]}"#),
                ("200 OK", r#"{"translatedText":["Fel"]}"#),
                (
                    "307 Temporary Redirect\r\nLocation: /wrong",
                    r#"{"translatedText":[]}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = vec![];
                loop {
                    let mut buf = [0; 1024];
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0 && data.len() < 4096);
                    data.extend_from_slice(&buf[..n]);
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n")
                        && let Ok(json) =
                            serde_json::from_slice::<serde_json::Value>(&data[pos + 4..])
                    {
                        assert!(data.starts_with(b"POST /translate HTTP/"));
                        assert_eq!(
                            json,
                            serde_json::json!({"q":["Hello","World"],"source":"en","target":"sv","format":"text"})
                        );
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            // A redirect would transmit a second copy, even if it later failed.
            assert!(
                tokio::time::timeout(Duration::from_millis(300), listener.accept())
                    .await
                    .is_err()
            );
        });
        let lines = &["Hello", "World"];
        assert_eq!(client.swedish(lines).await.unwrap(), ["Hej", "Världen"]);
        assert!(matches!(
            client.swedish(lines).await,
            Err(TranslationError::Answer)
        ));
        assert!(matches!(
            client.swedish(lines).await,
            Err(TranslationError::Request)
        ));
        server.await.unwrap();
    }
}
