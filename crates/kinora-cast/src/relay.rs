//! An individual Cast session exposes exactly one movie and, optionally,
//! one WebVTT track. Never give the receiver a loopback URL or credentials.

use std::{
    convert::Infallible,
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use crate::transcode::{HLS, INDEX, Job};
use anyhow::{Result, ensure};
use axum::body::{Body, Bytes};
use hyper::{
    Method, Request, Response, StatusCode, header::*, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};
use tower_http::services::ServeFile;

pub(crate) struct Relay {
    pub movie: String,
    pub captions: Option<String>,
    fetched: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
    video_requested: Arc<AtomicBool>,
    last_segment: Arc<AtomicUsize>,
    task: Option<JoinHandle<()>>,
    pub job: Option<Job>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Dropping the accept loop's JoinSet also closes in-flight requests.
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

struct Routes {
    first_visible: Arc<std::sync::atomic::AtomicUsize>,
    segments: Option<(String, std::path::PathBuf)>,
    master: Option<String>,
    delay: Option<f64>,
    fmp4: bool,
    relative_offset: Option<f64>,
    vod: Option<crate::vod::Vod>,
    last_segment: Arc<AtomicUsize>,
    source: String,
    client: Option<reqwest::Client>,
    movie: String,
    mime: &'static str,
    captions: String,
    vtt: Option<Bytes>,
    fetched: Arc<AtomicBool>,
    requested: Arc<AtomicBool>,
    video_requested: Arc<AtomicBool>,
}

impl Relay {
    // Server VOD has no phone listener. Only a scoped media URL is
    // exposed to the TV. Receiver status is the source of playback proof.
    pub fn server(master: String, text: bool) -> Self {
        let captions =
            text.then(|| format!("{}/captions.vtt", master.trim_end_matches("/master.m3u8")));
        Self {
            movie: master,
            captions,
            task: None,
            job: None,
            fetched: Default::default(),
            requested: Default::default(),
            video_requested: Default::default(),
            last_segment: Default::default(),
        }
    }

    pub fn is_server_backed(&self) -> bool {
        self.task.is_none()
    }

    pub fn renew(&mut self, request: u64) {
        let original = self.movie.split('?').next().unwrap();
        self.movie = format!("{original}?load={request}");
        self.requested.store(false, Ordering::Relaxed);
        self.video_requested.store(false, Ordering::Relaxed);
    }

    pub async fn remote_seek(&self, current: f64, time: f64) -> Option<f64> {
        let job = self.job.as_ref()?;
        let target = job.vod?.requested_time(
            job.offset,
            current,
            time,
            self.last_segment.load(Ordering::Relaxed),
        )?;
        (!job.cached(current, target).await).then_some(target)
    }

    pub fn contacted(&self) -> bool {
        self.requested.load(Ordering::Relaxed)
    }

    pub fn video_requested(&self) -> bool {
        self.video_requested.load(Ordering::Relaxed)
    }

    pub fn captions_requested(&self) -> bool {
        self.fetched.load(Ordering::Relaxed)
    }

    pub async fn start(
        local: IpAddr,
        peer: IpAddr,
        source: String,
        mime: &'static str,
        vtt: Option<Vec<u8>>,
    ) -> Result<Self> {
        Self::build(local, peer, source, mime, vtt, None).await
    }

    pub async fn hls(local: IpAddr, peer: IpAddr, job: Job, vtt: Option<Vec<u8>>) -> Result<Self> {
        Self::build(local, peer, String::new(), HLS, vtt, Some(job)).await
    }

    async fn build(
        local: IpAddr,
        peer: IpAddr,
        source: String,
        mime: &'static str,
        vtt: Option<Vec<u8>>,
        job: Option<Job>,
    ) -> Result<Self> {
        let client = if job.is_some() {
            None
        } else if let Ok(url) = reqwest::Url::parse(&source)
            && matches!(url.scheme(), "http" | "https")
        {
            Some(
                reqwest::Client::builder()
                    .no_proxy()
                    .connect_timeout(Duration::from_secs(10))
                    .build()?,
            )
        } else {
            ensure!(
                std::path::Path::new(&source).is_absolute()
                    && tokio::fs::metadata(&source).await?.is_file(),
                "Cannot cast this source"
            );
            None
        };
        let listener = TcpListener::bind((local, 0)).await?;
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).map_err(|_| anyhow::anyhow!("Cannot create a Cast URL"))?;
        let base = format!("/{:032x}", u128::from_be_bytes(secret));
        let host = format!("http://{}", listener.local_addr()?);
        let fetched = Arc::new(AtomicBool::new(false));
        let requested = Arc::new(AtomicBool::new(false));
        let video_requested = Arc::new(AtomicBool::new(false));
        let embedded = job.as_ref().and_then(|j| j.embedded.as_ref());
        let last_segment = Arc::new(AtomicUsize::new(usize::MAX));
        let relative_offset = job
            .as_ref()
            .filter(|j| j.fmp4 || (j.vod.is_some() && !j.copy))
            .map(|j| j.offset);
        let master = if let Some(j) = &job {
            Some(master_playlist(
                embedded.map(|s| s.language.as_str()),
                j.codecs().await?.as_deref(),
                j.fmp4,
                j.vod.map(|_| j.start),
            ))
        } else {
            None
        };
        let routes = Arc::new(Routes {
            first_visible: job
                .as_ref()
                .map(|j| j.first_visible.clone())
                .unwrap_or_default(),
            fetched: fetched.clone(),
            requested: requested.clone(),
            video_requested: video_requested.clone(),
            segments: job
                .as_ref()
                .map(|j| (format!("{base}/"), j.dir.path().to_owned())),
            movie: if job.is_some() {
                format!("{base}/master.m3u8")
            } else {
                format!("{base}/video")
            },
            master,
            delay: embedded.map(|s| s.delay),
            last_segment: last_segment.clone(),
            relative_offset,
            fmp4: job.as_ref().is_some_and(|job| job.fmp4),
            vod: job.as_ref().and_then(|job| job.vod),
            captions: format!("{base}/subtitles.vtt"),
            mime,
            source,
            client,
            vtt: vtt.map(Bytes::from),
        });
        let movie = format!("{host}{}", routes.movie);
        let captions = routes
            .vtt
            .as_ref()
            .map(|_| format!("{host}{}", routes.captions));
        let task = tokio::spawn(async move {
            let mut active = JoinSet::new();
            while let Ok((socket, from)) = listener.accept().await {
                while active.try_join_next().is_some() {}
                if from.ip() != peer || active.len() >= 16 {
                    continue;
                }
                let routes = routes.clone();
                active.spawn(async move {
                    let service = service_fn(move |req| {
                        let routes = routes.clone();
                        async move { Ok::<_, Infallible>(routes.respond(req).await) }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(socket), service)
                        .await;
                });
            }
        });
        Ok(Self {
            movie,
            captions,
            fetched,
            requested,
            video_requested,
            last_segment,
            task: Some(task),
            job,
        })
    }
}

fn empty(status: StatusCode) -> Response<Body> {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = status;
    res
}

fn master_playlist(
    language: Option<&str>,
    codecs: Option<&str>,
    fmp4: bool,
    start: Option<f64>,
) -> String {
    let version = if fmp4 { 7 } else { 3 };
    let mut list = format!("#EXTM3U\n#EXT-X-VERSION:{version}\n");
    if let Some(seconds) = start.filter(|s| s.is_finite() && *s > 0.) {
        list.push_str(&format!(
            "#EXT-X-START:TIME-OFFSET={seconds:.6},PRECISE=YES\n"
        ));
    }
    if let Some(lang) = language {
        // Never interpolate arbitrary file metadata into a playlist.
        let lang = if !lang.is_empty()
            && lang.len() <= 35
            && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            lang
        } else {
            "und"
        };
        list.push_str(&format!("#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{lang}\",LANGUAGE=\"{lang}\",DEFAULT=YES,AUTOSELECT=YES,FORCED=NO,URI=\"index_vtt.m3u8\"\n"));
    }
    list.push_str("#EXT-X-STREAM-INF:BANDWIDTH=8000000");
    if let Some(codecs) = codecs {
        list.push_str(&format!(",CODECS=\"{codecs}\""));
    }
    if language.is_some() {
        list.push_str(",SUBTITLES=\"subs\"");
    }
    list.push_str(&format!("\n{INDEX}\n"));
    list
}

fn text_response(method: &Method, text: String, mime: &'static str) -> Response<Body> {
    let len = text.len();
    let mut res = Response::new(if *method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(text)
    });
    res.headers_mut().insert(CONTENT_LENGTH, len.into());
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    res
}

// FFmpeg keeps an append-only index for timing and WebVTT generation.
// Serve a sliding playlist so a receiver never retries an evicted segment.
// Both tracks share the same sequence numbers and original segment names.
fn playlist(index: &str, first: usize, subtitles: bool) -> String {
    let mut out = String::new();
    let mut number = 0;
    for line in index.lines() {
        if line.starts_with("#EXT-X-PLAYLIST-TYPE:")
            || (subtitles && line.starts_with("#EXT-X-MAP:"))
        {
            continue;
        }
        if line.starts_with("#EXT-X-MEDIA-SEQUENCE:") {
            out.push_str(&format!("#EXT-X-MEDIA-SEQUENCE:{first}"));
        } else if line.starts_with("#EXTINF:") && number < first {
            continue;
        } else if line.starts_with("part") {
            number += 1;
            if number <= first {
                continue;
            }
            if subtitles && let Some((stem, _)) = line.rsplit_once('.') {
                out.push_str(stem);
                out.push_str(".vtt");
            } else {
                out.push_str(line);
            }
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

impl Routes {
    async fn respond(&self, req: Request<hyper::body::Incoming>) -> Response<Body> {
        let path = req.uri().path();
        let movie = path == self.movie;
        let segment = self.segments.as_ref().and_then(|(prefix, dir)| {
            let name = path.strip_prefix(prefix)?;
            if name == "init.mp4" && self.fmp4 {
                return Some((dir.join(name), "video/mp4", None));
            }
            if name == INDEX || (self.delay.is_some() && name == "index_vtt.m3u8") {
                return Some((dir.join(INDEX), HLS, None));
            }
            let (id, ext) = name.strip_prefix("part")?.split_once('.')?;
            if id.len() != 6 || !id.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let id = id.parse::<usize>().ok()?;
            if self.vod.is_some_and(|movie| !movie.contains(id)) {
                return None;
            }
            match ext {
                "m4s" if self.fmp4 => Some((dir.join(name), "video/mp4", Some(id))),
                "ts" if !self.fmp4 => Some((dir.join(name), "video/mp2t", Some(id))),
                "vtt" if self.delay.is_some() => Some((dir.clone(), "text/vtt", Some(id))),
                _ => None,
            }
        });
        if !movie && segment.is_none() && (path != self.captions || self.vtt.is_none()) {
            return empty(StatusCode::NOT_FOUND);
        }
        self.requested.store(true, Ordering::Relaxed);
        let video = *req.method() == Method::GET
            && ((movie && self.master.is_none())
                || path.ends_with(".ts")
                || path.ends_with(".m4s"));
        let mut res = match *req.method() {
            Method::OPTIONS => empty(StatusCode::NO_CONTENT),
            Method::GET | Method::HEAD if movie && self.master.is_some() => {
                text_response(req.method(), self.master.as_ref().unwrap().clone(), HLS)
            }
            Method::GET | Method::HEAD if segment.is_some() => {
                let (file, mime, part) = segment.unwrap();
                if let Some(id) = part {
                    if video {
                        self.last_segment.store(id, Ordering::Relaxed);
                    }
                    if let Some(vod) = self.vod {
                        let dir = &self.segments.as_ref().unwrap().1;
                        if !vod.available(dir, id, self.fmp4, mime == "text/vtt").await {
                            let mut res = empty(StatusCode::SERVICE_UNAVAILABLE);
                            res.headers_mut()
                                .insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
                            res.headers_mut().insert(RETRY_AFTER, 1.into());
                            return res;
                        }
                    }
                }
                if let Some(id) = part.filter(|_| mime == "text/vtt") {
                    let count = self.vod.filter(|_| id == 0).map_or(1, |v| v.first_parts);
                    let Ok(text) = crate::transcode::subtitle_fragment(
                        &file,
                        id,
                        self.delay.unwrap(),
                        self.relative_offset,
                        count,
                    )
                    .await
                    else {
                        return empty(StatusCode::NOT_FOUND);
                    };
                    if *req.method() == Method::GET {
                        self.fetched.store(true, Ordering::Relaxed);
                    }
                    text_response(req.method(), text, mime)
                } else if mime == HLS {
                    let subtitles = path.ends_with("/index_vtt.m3u8");
                    let text = if let Some(vod) = self.vod {
                        vod.playlist(self.fmp4, subtitles)
                    } else {
                        let first = self.first_visible.load(Ordering::Relaxed);
                        let Ok(index) = tokio::fs::read_to_string(file).await else {
                            return empty(StatusCode::NOT_FOUND);
                        };
                        playlist(&index, first, subtitles)
                    };
                    text_response(req.method(), text, HLS)
                } else {
                    let Ok(res) = ServeFile::new(file).try_call(req).await else {
                        return empty(StatusCode::BAD_GATEWAY);
                    };
                    let mut res = res.map(Body::new);
                    res.headers_mut()
                        .insert(CONTENT_TYPE, HeaderValue::from_static(mime));
                    res
                }
            }
            Method::GET | Method::HEAD if movie => match self.video(req).await {
                Ok(mut res) => {
                    res.headers_mut()
                        .insert(CONTENT_TYPE, HeaderValue::from_static(self.mime));
                    res
                }
                Err(_) => empty(StatusCode::BAD_GATEWAY),
            },
            Method::GET | Method::HEAD => {
                let vtt = self.vtt.as_ref().unwrap();
                let mut res = Response::new(if req.method() == Method::HEAD {
                    Body::empty()
                } else {
                    self.fetched.store(true, Ordering::Relaxed);
                    Body::from(vtt.clone())
                });
                res.headers_mut().insert(CONTENT_LENGTH, vtt.len().into());
                res.headers_mut().insert(
                    CONTENT_TYPE,
                    HeaderValue::from_static("text/vtt; charset=utf-8"),
                );
                res
            }
            _ => empty(StatusCode::METHOD_NOT_ALLOWED),
        };
        // The default receiver requires CORS on *both* resources with text tracks.
        if video && res.status().is_success() {
            self.video_requested.store(true, Ordering::Relaxed);
        }
        let headers = res.headers_mut();
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
        headers.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        headers.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Range, Content-Type, Accept, Origin, X-Requested-With, Cache-Control, Pragma, If-None-Match, If-Modified-Since"),
        );
        headers.insert(
            ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("Content-Length, Content-Range, Accept-Ranges"),
        );
        headers.insert(
            "access-control-allow-private-network",
            HeaderValue::from_static("true"),
        );
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        res
    }

    async fn video(&self, req: Request<hyper::body::Incoming>) -> Result<Response<Body>> {
        let Some(client) = &self.client else {
            return Ok(ServeFile::new(&self.source)
                .try_call(req)
                .await?
                .map(Body::new));
        };
        // Forward only the range. A Cast request must never choose the upstream
        // URL, inject cookies or receive the original server's Set-Cookie.
        let mut upstream = client.request(req.method().clone(), &self.source);
        if let Some(range) = req.headers().get(RANGE) {
            upstream = upstream.header(RANGE, range);
        }
        let response = upstream.send().await?;
        let mut res = Response::builder().status(response.status());
        for key in [CONTENT_LENGTH, CONTENT_RANGE, ACCEPT_RANGES] {
            if let Some(value) = response.headers().get(&key) {
                res = res.header(key, value);
            }
        }
        Ok(res.body(Body::from_stream(response.bytes_stream()))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_is_the_exact_position_in_the_first_part() {
        let list = master_playlist(Some("en"), None, true, Some(10.333));
        assert!(list.contains("#EXT-X-START:TIME-OFFSET=10.333000,PRECISE=YES\n"));
        assert!(!master_playlist(None, None, true, Some(0.)).contains("#EXT-X-START"));
        assert!(!master_playlist(None, None, false, None).contains("#EXT-X-START"));
    }

    #[test]
    fn playlists_retire_the_same_video_and_subtitle_segments() {
        let index = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:EVENT\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:3.1,\npart000000.m4s\n#EXTINF:4.0,\npart000001.m4s\n#EXT-X-ENDLIST\n";
        let video = playlist(index, 1, false);
        let text = playlist(index, 1, true);
        for list in [&video, &text] {
            assert!(list.contains("#EXT-X-MEDIA-SEQUENCE:1\n"));
            assert!(
                !list.contains("EVENT")
                    && !list.contains("part000000")
                    && !list.contains("#EXTINF:3.1")
            );
            assert!(
                list.contains("#EXTINF:4.0,\npart000001") && list.ends_with("#EXT-X-ENDLIST\n")
            );
        }
        assert!(video.contains("init.mp4") && video.contains("part000001.m4s"));
        assert!(!text.contains("init.mp4") && text.contains("part000001.vtt"));
    }
}
