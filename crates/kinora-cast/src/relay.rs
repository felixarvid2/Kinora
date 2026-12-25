//! An individual Cast session exposes exactly one movie and, optionally,
//! one WebVTT track. Never give the receiver a loopback URL or credentials.

use std::{
    convert::Infallible,
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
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
    task: JoinHandle<()>,
    pub job: Option<Job>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Dropping the accept loop's JoinSet also closes in-flight requests.
        self.task.abort();
    }
}

struct Routes {
    segments: Option<(String, std::path::PathBuf)>,
    embedded: Option<(String, f64)>,
    source: String,
    client: Option<reqwest::Client>,
    movie: String,
    mime: &'static str,
    captions: String,
    vtt: Option<Bytes>,
    fetched: Arc<AtomicBool>,
}

impl Relay {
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
        let embedded = job
            .as_ref()
            .and_then(|j| j.embedded.as_ref())
            .map(|sub| (master_playlist(&sub.language), sub.delay));
        let routes = Arc::new(Routes {
            fetched: fetched.clone(),
            segments: job
                .as_ref()
                .map(|j| (format!("{base}/"), j.dir.path().to_owned())),
            movie: if embedded.is_some() {
                format!("{base}/master.m3u8")
            } else if job.is_some() {
                format!("{base}/{INDEX}")
            } else {
                format!("{base}/video")
            },
            embedded,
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
            task,
            job,
        })
    }
}

fn empty(status: StatusCode) -> Response<Body> {
    let mut res = Response::new(Body::empty());
    *res.status_mut() = status;
    res
}

fn master_playlist(lang: &str) -> String {
    // Never interpolate arbitrary file metadata into a playlist.
    let lang = if !lang.is_empty()
        && lang.len() <= 35
        && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        lang
    } else {
        "und"
    };
    format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n\
        #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"{lang}\",LANGUAGE=\"{lang}\",\
        DEFAULT=YES,AUTOSELECT=YES,FORCED=YES,URI=\"index_vtt.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=8000000,SUBTITLES=\"subs\"\n{INDEX}\n"
    )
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

impl Routes {
    async fn respond(&self, req: Request<hyper::body::Incoming>) -> Response<Body> {
        let path = req.uri().path();
        let movie = path == self.movie;
        let segment = self.segments.as_ref().and_then(|(prefix, dir)| {
            let name = path.strip_prefix(prefix)?;
            if self.embedded.is_some() && matches!(name, INDEX | "index_vtt.m3u8") {
                return Some((dir.join(INDEX), HLS, None));
            }
            let (id, ext) = name.strip_prefix("part")?.split_once('.')?;
            if id.len() != 6 || !id.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            match ext {
                "ts" => Some((dir.join(name), "video/mp2t", None)),
                "vtt" => Some((
                    dir.clone(),
                    "text/vtt",
                    Some((id.parse().ok()?, self.embedded.as_ref()?.1)),
                )),
                _ => None,
            }
        });
        if !movie && segment.is_none() && (path != self.captions || self.vtt.is_none()) {
            return empty(StatusCode::NOT_FOUND);
        }
        let mut res = match *req.method() {
            Method::OPTIONS => empty(StatusCode::NO_CONTENT),
            Method::GET | Method::HEAD if movie && self.embedded.is_some() => {
                text_response(req.method(), self.embedded.as_ref().unwrap().0.clone(), HLS)
            }
            Method::GET | Method::HEAD
                if segment.is_some() || (movie && self.segments.is_some()) =>
            {
                let (file, mime, subtitle) = segment
                    .unwrap_or_else(|| (self.segments.as_ref().unwrap().1.join(INDEX), HLS, None));
                if let Some((id, delay)) = subtitle {
                    let Ok(text) = crate::transcode::subtitle_fragment(&file, id, delay).await
                    else {
                        return empty(StatusCode::NOT_FOUND);
                    };
                    if *req.method() == Method::GET {
                        self.fetched.store(true, Ordering::Relaxed);
                    }
                    text_response(req.method(), text, mime)
                } else if path.ends_with("/index_vtt.m3u8") {
                    let Ok(index) = tokio::fs::read_to_string(file).await else {
                        return empty(StatusCode::NOT_FOUND);
                    };
                    text_response(req.method(), index.replace(".ts\n", ".vtt\n"), HLS)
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
        let headers = res.headers_mut();
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
        headers.insert(
            ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        headers.insert(
            ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Range, Content-Type, Accept, Origin, X-Requested-With"),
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
