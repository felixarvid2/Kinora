//! Kinora servers the desktop app is signed in to: their libraries are
//! browsed over the server's API, posters are cached locally, and files
//! play from the server's direct-play URL through a local proxy that adds
//! the sign-in token. Progress goes back to the server, so another device
//! continues where this one stopped.
//!
//! The token lives in the OS keychain; the database keeps only the
//! keychain entry's name. The token is sent only to the server it came
//! from, and never to mpv (see `kinora_network::server_proxy`).

mod images;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kinora_core::AppPaths;
use kinora_db::{Database, PositionUpdate, RemoteServer};
use kinora_network::kinora::normalize_url;
use kinora_network::{
    CredentialStore, KeyringStore, NetworkError, ServerClient, ServerProxy, new_reference,
};
use serde::Serialize;

use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::{CommandError, CommandResult};

/// Bind consent to one paired login and one kind of stream, including
/// when autoplay opens another episode.
#[derive(Clone, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StreamServer {
    pub id: i64,
    url: String,
    username: String,
    created_at: i64,
    pub kind: String,
    #[serde(default)]
    pub renew: bool,
    #[serde(default)]
    pub auto_next: bool,
}

pub(crate) struct CastGrant {
    pub name: String,
    client: ServerClient,
    token: String,
    server: String,
    path: String,
}

impl CastGrant {
    pub fn base(&self) -> String {
        format!("{}{}", self.server, self.path)
    }
}

impl Drop for CastGrant {
    fn drop(&mut self) {
        let (client, server, token, path) = (
            self.client.clone(),
            self.server.clone(),
            self.token.clone(),
            self.path.clone(),
        );
        tauri::async_runtime::spawn(async move {
            let _ = client.delete(&server, &token, &path).await;
        });
    }
}

/// Posters are fetched again after this long, in case they changed.
const IMAGE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// Images downloaded at the same time for one listing.
const PARALLEL_IMAGES: usize = 6;

/// A server's libraries, as its API returns them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteListing {
    pub server: RemoteServer,
    /// The server's `ItemSummary` objects, with `poster` (and `backdrop`)
    /// pointing at local copies below the data directory.
    pub items: Vec<Value>,
    /// How many items match over all pages, for a first page; None for later
    /// pages and from servers too old to count.
    pub total: Option<i64>,
}

pub struct RemoteService {
    images: images::Images,
    client: std::sync::LazyLock<ServerClient>,
    creds: Arc<dyn CredentialStore>,
    /// Tokens read from the keychain, by server id.
    tokens: Mutex<HashMap<i64, String>>,
    /// Streams to the player with the token added, started on first use.
    proxy: tokio::sync::OnceCell<Arc<ServerProxy>>,
    /// The HLS session playing from each server, ended when the next item
    /// starts (a server allows each account only a few).
    streams: Mutex<HashMap<i64, String>>,
}

/// What the player opens for a server's item.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerSource {
    pub url: String,
    /// A transcoded stream that the server started at the resume point
    /// and that carries the film's own timestamps.
    pub transcoded: bool,
    /// The item's running time, for a stream still being encoded.
    pub duration: Option<f64>,
}

impl Default for RemoteService {
    fn default() -> Self {
        Self::with_store(Arc::new(KeyringStore))
    }
}

/// `{url}/api/items/{id}/stream`: what is played and recorded for an item.
fn stream_location(url: &str, item: i64) -> String {
    format!("{url}/api/items/{item}/stream")
}

/// The item id of one of `url`'s stream locations.
fn valid_cast_id(id: &str) -> bool {
    id.len() == 43
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}

fn item_of(url: &str, location: &str) -> Option<i64> {
    location
        .strip_prefix(url)?
        .strip_prefix("/api/items/")?
        .strip_suffix("/stream")?
        .parse()
        .ok()
}

/// A short, stable name for a server-side image path, so a changed poster
/// gets a new local file.
fn fingerprint(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", h as u32)
}

fn fresh(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < IMAGE_MAX_AGE)
}

impl RemoteService {
    pub fn with_store(creds: Arc<dyn CredentialStore>) -> Self {
        Self {
            images: Default::default(),
            client: std::sync::LazyLock::new(ServerClient::new),
            creds,
            tokens: Mutex::new(HashMap::new()),
            proxy: tokio::sync::OnceCell::new(),
            streams: Mutex::new(HashMap::new()),
        }
    }

    fn cached_tokens(&self) -> std::sync::MutexGuard<'_, HashMap<i64, String>> {
        self.tokens.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn token(&self, server: &RemoteServer) -> CommandResult<String> {
        if let Some(t) = self.cached_tokens().get(&server.id) {
            return Ok(t.clone());
        }
        let token = self.creds.get(&server.credential_ref)?.ok_or_else(|| {
            CommandError::Invalid(format!(
                "Kinora has no sign-in for {} any more; sign in again",
                server.name
            ))
        })?;
        self.cached_tokens().insert(server.id, token.clone());
        Ok(token)
    }

    /// A server error, with "sign in again" when the token was refused.
    fn failed(&self, server: &RemoteServer, e: NetworkError) -> CommandError {
        match e {
            NetworkError::AuthFailed => {
                self.cached_tokens().remove(&server.id);
                CommandError::Invalid(format!(
                    "{} no longer accepts this sign-in; sign in again",
                    server.name
                ))
            }
            other => other.into(),
        }
    }

    async fn get(&self, server: &RemoteServer, path: &str) -> CommandResult<Value> {
        let token = self.token(server)?;
        self.client
            .get(&server.url, &token, path)
            .await
            .map_err(|e| self.failed(server, e))
    }

    async fn post(&self, server: &RemoteServer, path: &str, body: &Value) -> CommandResult<Value> {
        let token = self.token(server)?;
        self.client
            .post(&server.url, &token, path, body)
            .await
            .map_err(|e| self.failed(server, e))
    }

    pub async fn tv_remote(
        &self,
        db: &Database,
        id: i64,
        session: Option<&str>,
        command: Option<&Value>,
    ) -> CommandResult<Value> {
        let server = db.get_remote_server(id).await?;
        match (session, command) {
            (None, None) => self.get(&server, "/api/me/cast").await,
            (Some(session), Some(command)) if valid_cast_id(session) => {
                self.post(&server, &format!("/api/me/cast/{session}"), command)
                    .await
            }
            _ => Err(CommandError::Invalid("Invalid TV remote command".into())),
        }
    }

    /// Revalidate the exact paired login immediately before forwarding
    /// transient stream data. Never take queue IDs or source URLs from JS.
    pub(crate) async fn hand_off(
        &self,
        db: &Database,
        choice: &StreamServer,
        location: &str,
        queue: &[String],
        mut request: Value,
    ) -> CommandResult<String> {
        let server = db.get_remote_server(choice.id).await?;
        if choice.username != server.username
            || choice.url != server.url
            || choice.created_at != server.created_at
        {
            return Err(CommandError::Invalid(
                "Choose the server again after signing in".into(),
            ));
        }
        if choice.kind == "library" && request["source"].is_null() {
            let item = item_of(&server.url, location).ok_or_else(|| {
                CommandError::Invalid("Choose the server that owns this file".into())
            })?;
            request["item"] = json!(item);
            request["queue"] = json!(
                (if choice.auto_next { queue } else { &[] })
                    .iter()
                    .take(100)
                    .map_while(|url| item_of(&server.url, url))
                    .collect::<Vec<_>>()
            );
        } else if matches!(choice.kind.as_str(), "rd" | "torrent")
            && request["source"]["kind"] == choice.kind
        {
            if choice.kind == "rd" && !server.url.starts_with("https://") {
                return Err(CommandError::Invalid(
                    "Use HTTPS to send a temporary RD+ link".into(),
                ));
            }
            if kinora_db::portable_catalogue_key(location) {
                request["location"] = json!(location);
            }
        } else {
            return Err(CommandError::Invalid(
                "This source requires playback from this device".into(),
            ));
        }
        // Older versions have no independent sender. Discover that before
        // transmitting any subtitle contents or temporary links.
        if request.get("presentation").is_some()
            || request.get("preload").is_some()
            || request.get("delegation").is_some()
        {
            let support = self.get(&server, "/api/me/cast?capabilities=true").await?;
            validate_delegation(&request, &support)?;
            limit_cast_options(&mut request, &support);
        } else {
            self.get(&server, "/api/me/cast").await?;
        }
        let response = self.post(&server, "/api/me/cast", &request).await?;
        response["id"]
            .as_str()
            .filter(|v| valid_cast_id(v))
            .map(String::from)
            .ok_or_else(|| CommandError::Invalid("Invalid TV session".into()))
    }

    pub async fn screen_exchange(
        &self,
        db: &Database,
        id: i64,
        created_at: i64,
        request: kinora_db::handoff::Action,
    ) -> CommandResult<Value> {
        let server = db.get_remote_server(id).await?;
        if server.created_at != created_at || !request.valid() {
            return Err(CommandError::Invalid("invalid screen request".into()));
        }
        let token = self.token(&server)?;
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            self.client
                .post(&server.url, &token, "/api/me/handoff", &json!(&request)),
        )
        .await
        .map_err(|_| CommandError::Invalid("screen request timed out".into()))?;
        match result {
            Err(NetworkError::NotFound(_))
                if matches!(request, kinora_db::handoff::Action::Poll { .. }) =>
            {
                Ok(Value::Null)
            }
            other => other.map_err(|e| self.failed(&server, e)),
        }
    }

    pub async fn device_action(
        &self,
        db: &Database,
        id: i64,
        action: &str,
        device: Option<i64>,
        decision: Option<&kinora_db::CatalogueDecision>,
    ) -> CommandResult<Value> {
        let server = db.get_remote_server(id).await?;
        match action {
            "invite" => self.post(&server, "/api/me/invite", &json!({})).await,
            "changes" => {
                self.get(
                    &server,
                    &format!("/api/me/catalogue/changes/{}", device.unwrap_or_default()),
                )
                .await
            }
            "list" => self.get(&server, "/api/me/devices").await,
            "cancel" | "revoke" => {
                let path = if action == "cancel" {
                    "/api/me/invite".to_string()
                } else {
                    format!(
                        "/api/me/devices/{}",
                        device.ok_or_else(|| CommandError::Invalid("missing device".into()))?
                    )
                };
                self.client
                    .delete(&server.url, &self.token(&server)?, &path)
                    .await
                    .map_err(|e| self.failed(&server, e))
            }
            "sync" | "profile" => {
                let extended = action == "profile";
                let batch = db.profile_batch(&server, decision, extended).await?;
                let token = self.token(&server)?;
                let response = self
                    .client
                    .post(
                        &server.url,
                        &token,
                        "/api/me/catalogue/profile",
                        &json!(&batch),
                    )
                    .await;
                let result = match response {
                    Ok(value) => {
                        let reply = serde_json::from_value(value).map_err(|_| {
                            CommandError::Invalid("Invalid catalogue profile".into())
                        })?;
                        db.accept_profile(&server, &batch, &reply, decision).await?
                    }
                    Err(NetworkError::NotFound(_)) if !extended => {
                        let mut progress = batch.progress;
                        kinora_db::legacy_points(&mut progress.points);
                        kinora_db::legacy_points(&mut progress.base);
                        let response = self
                            .post(&server, "/api/me/catalogue/exchange", &json!(progress))
                            .await?;
                        let points: Vec<kinora_db::CataloguePoint> =
                            serde_json::from_value(response).map_err(|_| {
                                CommandError::Invalid("Invalid catalogue progress".into())
                            })?;
                        db.accept_catalogue(&server, &progress, &points, decision)
                            .await?
                    }
                    Err(NetworkError::NotFound(_)) => {
                        return Err(CommandError::Invalid(
                            "Profile sync requires Kinora Server 2.9 or later".into(),
                        ));
                    }
                    Err(error) => return Err(self.failed(&server, error)),
                };
                Ok(json!(result))
            }
            _ => Err(CommandError::Invalid("unknown device action".into())),
        }
    }

    pub async fn list(&self, db: &Database) -> CommandResult<Vec<RemoteServer>> {
        Ok(db.list_remote_servers().await?)
    }

    /// Sign in and save the server. The password is not kept.
    pub async fn add(
        &self,
        db: &Database,
        name: &str,
        address: &str,
        username: &str,
        password: &str,
    ) -> CommandResult<RemoteServer> {
        let url = normalize_url(address)?;
        let username = username.trim();
        if username.is_empty() || password.is_empty() {
            return Err(CommandError::Invalid(
                "enter the user name and password of your account on the server".into(),
            ));
        }
        if db.list_remote_servers().await?.iter().any(|s| s.url == url) {
            return Err(CommandError::Invalid(format!("{url} is already added")));
        }
        let signed = self.client.sign_in(&url, username, password).await?;
        self.save_login(db, name, url, signed).await
    }

    pub async fn pair(
        &self,
        db: &Database,
        name: &str,
        address: &str,
        code: &str,
    ) -> CommandResult<RemoteServer> {
        let url = normalize_url(address)?;
        if db.list_remote_servers().await?.iter().any(|s| s.url == url) {
            return Err(CommandError::Invalid(format!("{url} is already added")));
        }
        let signed = self.client.pair(&url, code.trim()).await?;
        self.save_login(db, name, url, signed).await
    }

    async fn save_login(
        &self,
        db: &Database,
        name: &str,
        url: String,
        signed: kinora_network::SignedIn,
    ) -> CommandResult<RemoteServer> {
        let reference = new_reference();
        self.creds.set(&reference, &signed.token)?;
        let name = if name.trim().is_empty() {
            url.split_once("://")
                .map_or(url.as_str(), |(_, h)| h)
                .to_string()
        } else {
            name.trim().to_string()
        };
        match db
            .add_remote_server(&name, &url, &signed.user_name, &reference)
            .await
        {
            Ok(server) => {
                self.cached_tokens().insert(server.id, signed.token);
                Ok(server)
            }
            Err(e) => {
                let _ = self.creds.delete(&reference);
                self.client.sign_out(&url, &signed.token).await;
                Err(e.into())
            }
        }
    }

    /// Sign in again (the token expired or was revoked on the server).
    pub async fn sign_in_again(
        &self,
        db: &Database,
        id: i64,
        password: &str,
    ) -> CommandResult<RemoteServer> {
        let server = db.get_remote_server(id).await?;
        let signed = self
            .client
            .sign_in(&server.url, &server.username, password)
            .await?;
        let reference = new_reference();
        self.creds.set(&reference, &signed.token)?;
        db.set_remote_server_credential(id, &reference).await?;
        let _ = self.creds.delete(&server.credential_ref);
        self.cached_tokens().insert(id, signed.token);
        Ok(db.get_remote_server(id).await?)
    }

    /// Sign out on the server (when it answers), forget the token and the
    /// cached posters, and remove the server.
    pub async fn remove(&self, db: &Database, paths: &AppPaths, id: i64) -> CommandResult<()> {
        let server = db.get_remote_server(id).await?;
        if let Ok(token) = self.token(&server) {
            self.client.sign_out(&server.url, &token).await;
        }
        db.remove_remote_server(id).await?;
        self.cached_tokens().remove(&id);
        if let Some(proxy) = self.proxy.get() {
            proxy.forget(id);
        }
        if let Err(e) = self.creds.delete(&server.credential_ref) {
            tracing::warn!(error = %e, "could not delete the server's token from the keychain");
        }
        let _ = std::fs::remove_dir_all(Self::image_dir(paths, id));
        Ok(())
    }

    fn image_dir(paths: &AppPaths, server: i64) -> std::path::PathBuf {
        paths.remote_cache().join(server.to_string())
    }

    /// Replace the server's image paths in `items` with local copies,
    /// downloading the ones not cached yet. An image that cannot be
    /// fetched is left out (`null`), not an error.
    async fn localise_images(
        &self,
        server: &RemoteServer,
        paths: &AppPaths,
        items: &mut [Value],
        kinds: &[&'static str],
    ) {
        let Ok(token) = self.token(server) else {
            return;
        };
        let dir = Self::image_dir(paths, server.id);
        // (item index, kind, API path, local file, path below the data folder)
        let mut jobs = Vec::new();
        for (i, item) in items.iter_mut().enumerate() {
            let Some(id) = item["id"].as_i64() else {
                continue;
            };
            for &kind in kinds {
                let Some(remote) = item[kind].as_str().map(str::to_string) else {
                    continue;
                };
                item[kind] = Value::Null;
                let file = format!("{id}-{kind}-{}", fingerprint(&remote));
                jobs.push((
                    i,
                    kind,
                    format!("/api/items/{id}/image/{kind}"),
                    dir.join(&file),
                    format!("cache/remote/{}/{file}", server.id),
                ));
            }
        }
        let mut set = JoinSet::new();
        let mut done = Vec::new();
        let mut refresh = false;
        let mut pending = jobs.into_iter();
        loop {
            while set.len() < PARALLEL_IMAGES {
                let Some((i, kind, path, local, relative)) = pending.next() else {
                    break;
                };
                if fresh(&local) {
                    done.push((i, kind, relative));
                    continue;
                }
                refresh = true;
                let shared = self.images.request(&local);
                let client = self.client.clone();
                let (base, token) = (server.url.clone(), token.clone());
                set.spawn(async move {
                    let ok = *shared.get_or_init(|| async {
                        match client.download(&base, &token, &path, &local).await {
                            Ok(found) => found,
                            Err(e) => {
                                tracing::debug!(error = %e, path, "could not fetch a server image");
                                // An older copy still beats no picture.
                                local.exists()
                            }
                        }
                    }).await;
                    ok.then_some((i, kind, relative))
                });
            }
            match set.join_next().await {
                Some(Ok(Some(r))) => done.push(r),
                Some(_) => {}
                None => break,
            }
        }
        if refresh {
            let visible = done
                .iter()
                .filter_map(|(_, _, relative)| {
                    relative.rsplit_once('/').map(|(_, file)| file.to_owned())
                })
                .collect();
            tokio::task::spawn_blocking(move || images::trim(&dir, &visible));
        }
        for (i, kind, relative) in done {
            items[i][kind] = Value::String(relative);
        }
    }

    pub async fn libraries(&self, db: &Database, id: i64) -> CommandResult<Value> {
        let server = db.get_remote_server(id).await?;
        self.get(&server, "/api/libraries").await
    }

    /// Fetch account-specific rows separately from the paged library.
    pub async fn resume_row(
        &self,
        db: &Database,
        paths: &AppPaths,
        id: i64,
        next: bool,
    ) -> CommandResult<Vec<Value>> {
        let server = db.get_remote_server(id).await?;
        let endpoint = if next {
            "/api/items/next-up?limit=12"
        } else {
            "/api/items/continue?limit=12"
        };
        let Value::Array(mut items) = self.get(&server, endpoint).await? else {
            return Err(CommandError::Invalid("the server sent no item list".into()));
        };
        items.truncate(12);
        self.localise_images(&server, paths, &mut items, &["poster"])
            .await;
        Ok(items)
    }

    /// Items matching `query` (the server's `ItemQuery`, passed through).
    pub async fn items(
        &self,
        db: &Database,
        paths: &AppPaths,
        id: i64,
        query: Value,
    ) -> CommandResult<RemoteListing> {
        if !query.is_object() {
            return Err(CommandError::Invalid("the query must be an object".into()));
        }
        let server = db.get_remote_server(id).await?;
        let reply = self.post(&server, "/api/items/query", &query).await?;
        let mut items = match reply {
            Value::Array(items) => items,
            _ => return Err(CommandError::Invalid("the server sent no item list".into())),
        };
        let first_page = query["offset"].as_i64().unwrap_or(0) == 0;
        let count = async {
            if !first_page {
                return None;
            }
            // Servers before the count endpoint answer 404.
            self.post(&server, "/api/items/count", &query)
                .await
                .ok()
                .and_then(|n| n.as_i64())
        };
        let (total, ()) = tokio::join!(
            count,
            self.localise_images(&server, paths, &mut items, &["poster"]),
        );
        Ok(RemoteListing {
            server,
            items,
            total,
        })
    }

    /// One item's details, with its poster and backdrop cached.
    pub async fn item(
        &self,
        db: &Database,
        paths: &AppPaths,
        id: i64,
        item: i64,
    ) -> CommandResult<Value> {
        let server = db.get_remote_server(id).await?;
        let detail = self.get(&server, &format!("/api/items/{item}")).await?;
        let mut one = [detail];
        self.localise_images(&server, paths, &mut one, &["poster", "backdrop"])
            .await;
        let [detail] = one;
        Ok(detail)
    }

    /// The locations to play `items` of a server, in order. The server's
    /// resume points for them are copied to this app's database first, so
    /// playback continues where any device stopped.
    pub async fn locations(
        &self,
        db: &Database,
        id: i64,
        items: &[i64],
    ) -> CommandResult<Vec<String>> {
        if items.is_empty() {
            return Err(CommandError::Invalid("nothing to play".into()));
        }
        let server = db.get_remote_server(id).await?;
        let reply = self
            .post(
                &server,
                "/api/items/query",
                &json!({ "ids": items, "limit": items.len().min(500) }),
            )
            .await?;
        let positions: HashMap<i64, Option<i64>> = reply
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| Some((i["id"].as_i64()?, i["positionMs"].as_i64())))
            .collect();
        let mut locations = Vec::with_capacity(items.len());
        for &item in items {
            let location = stream_location(&server.url, item);
            match positions.get(&item) {
                Some(Some(ms)) if *ms > 0 => {
                    let duration = db
                        .get_position(&location)
                        .await?
                        .and_then(|p| p.duration_ms);
                    db.save_position(&PositionUpdate {
                        location: &location,
                        file_id: None,
                        position_ms: *ms,
                        duration_ms: duration,
                        audio_track: None,
                        subtitle_track: None,
                        subtitle_delay_ms: 0,
                        audio_delay_ms: 0,
                    })
                    .await?;
                }
                // Finished or never started on the server.
                Some(_) => db.clear_position(&location).await?,
                None => {}
            }
            locations.push(location);
        }
        Ok(locations)
    }

    /// The server whose stream URL `location` is, if any.
    pub(crate) async fn server_of(
        &self,
        db: &Database,
        location: &str,
    ) -> Option<(RemoteServer, i64)> {
        if !location.starts_with("http") {
            return None;
        }
        db.list_remote_servers()
            .await
            .ok()?
            .into_iter()
            .find_map(|s| item_of(&s.url, location).map(|item| (s, item)))
    }

    /// Only the exact library item of an existing login may request a
    /// server handoff. Never send a local path, torrent or third-party URL.
    pub(crate) async fn cast_grant(
        &self,
        db: &Database,
        location: &str,
        target: &Value,
    ) -> Option<CastGrant> {
        let (server, item) = self.server_of(db, location).await?;
        self.issue_grant(server, &format!("/api/items/{item}/cast"), target)
            .await
    }

    pub(crate) async fn cast_stream_grant(
        &self,
        db: &Database,
        choice: &StreamServer,
        request: &Value,
    ) -> Option<CastGrant> {
        let server = db.get_remote_server(choice.id).await.ok()?;
        if choice.username != server.username
            || choice.url != server.url
            || choice.created_at != server.created_at
            || (choice.kind == "rd" && !server.url.starts_with("https://"))
            || request["source"]["kind"].as_str() != Some(choice.kind.as_str())
        {
            return None;
        }
        self.issue_grant(server, "/api/cast/streams", request).await
    }

    async fn issue_grant(
        &self,
        server: RemoteServer,
        path: &str,
        target: &Value,
    ) -> Option<CastGrant> {
        let (client, token) = self.access(&server).ok()?;
        let response = client.post(&server.url, &token, path, target).await.ok()?;
        let key = response.get("key")?.as_str()?;
        if key.len() != 43
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return None;
        }
        Some(CastGrant {
            name: server.name,
            client,
            token,
            server: server.url,
            path: format!("/api/cast/{key}"),
        })
    }

    /// The local proxy, started the first time.
    async fn proxy(&self) -> CommandResult<&Arc<ServerProxy>> {
        self.proxy
            .get_or_try_init(|| ServerProxy::start(self.client.clone()))
            .await
            .map_err(|e| CommandError::Internal(format!("the stream proxy could not start: {e}")))
    }

    /// What the player opens for a server's stream URL: a local proxy URL
    /// that adds the token, so mpv never holds it (FFmpeg would send a
    /// header it was given to any host a redirect or playlist names).
    /// With a streaming quality set for the server, the server transcodes
    /// from `start` seconds into an HLS stream. `None` for other locations.
    pub async fn player_source(
        &self,
        db: &Database,
        location: &str,
        start: f64,
    ) -> CommandResult<Option<PlayerSource>> {
        let Some((server, item)) = self.server_of(db, location).await else {
            return Ok(None);
        };
        let token = self.token(&server)?;
        let proxy = self.proxy().await?.clone();
        proxy.register(server.id, &server.url, &token);
        self.end_stream(&server).await;
        let Some(height) = server.stream_max_height else {
            return Ok(Some(PlayerSource {
                url: proxy.item_url(server.id, item),
                transcoded: false,
                duration: None,
            }));
        };
        let duration = self
            .get(&server, &format!("/api/items/{item}"))
            .await
            .ok()
            .and_then(|d| d["runtimeMs"].as_i64())
            .filter(|ms| *ms > 0)
            .map(|ms| ms as f64 / 1000.0);
        let reply = self
            .post(
                &server,
                &format!("/api/items/{item}/transcode"),
                &json!({ "maxHeight": height, "start": start.max(0.0) }),
            )
            .await?;
        let session = reply["session"]
            .as_str()
            .filter(|s| {
                !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .ok_or_else(|| CommandError::Internal("the server did not start a stream".into()))?
            .to_string();
        let url = proxy.hls_url(server.id, &session);
        let previous = self.lock_streams().insert(server.id, session);
        if let Some(previous) = previous {
            // Two items started at once: end the one that lost.
            self.end_session(&server, &previous).await;
        }
        Ok(Some(PlayerSource {
            url,
            transcoded: true,
            duration,
        }))
    }

    fn lock_streams(&self) -> std::sync::MutexGuard<'_, HashMap<i64, String>> {
        self.streams.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// End the HLS session playing from `server`, if any. The server would
    /// end it after a few idle minutes anyway.
    pub async fn end_stream(&self, server: &RemoteServer) {
        let Some(session) = self.lock_streams().remove(&server.id) else {
            return;
        };
        self.end_session(server, &session).await;
    }

    pub(crate) async fn end_handed_off_preview(
        &self,
        db: &Database,
        choice: &StreamServer,
        preview: &str,
    ) {
        let Some(proxy) = self.proxy.get() else {
            return;
        };
        let Ok(server) = db.get_remote_server(choice.id).await else {
            return;
        };
        if choice.kind != "library"
            || choice.username != server.username
            || choice.url != server.url
            || choice.created_at != server.created_at
        {
            return;
        }
        let session = {
            let mut active = self.lock_streams();
            if !active
                .get(&server.id)
                .is_some_and(|session| proxy.hls_url(server.id, session) == preview)
            {
                return;
            }
            active.remove(&server.id)
        };
        if let Some(session) = session {
            self.end_session(&server, &session).await;
        }
    }

    async fn end_session(&self, server: &RemoteServer, session: &str) {
        if let Ok(token) = self.token(server)
            && let Err(e) = self
                .client
                .delete(&server.url, &token, &format!("/api/transcode/{session}"))
                .await
        {
            tracing::warn!(error = %e, "could not end a stream on the server");
        }
    }

    /// What every device signed in to the server is playing; `None` when
    /// this account is not an administrator there.
    pub async fn now_playing(&self, db: &Database, id: i64) -> CommandResult<Option<Value>> {
        let server = db.get_remote_server(id).await?;
        let token = self.token(&server)?;
        match self.client.get(&server.url, &token, "/api/playing").await {
            Ok(list) => Ok(Some(list)),
            Err(NetworkError::AccessDenied(_)) => Ok(None),
            Err(e) => Err(self.failed(&server, e)),
        }
    }

    /// Stream at most `max_height` lines from this server, or the original
    /// file.
    pub async fn set_stream_quality(
        &self,
        db: &Database,
        id: i64,
        max_height: Option<u32>,
    ) -> CommandResult<RemoteServer> {
        Ok(db
            .set_remote_stream_quality(id, max_height.map(i64::from))
            .await?)
    }

    /// The server item a finished download at `location` (a local path)
    /// is a copy of.
    async fn download_of(
        &self,
        db: &Database,
        paths: &AppPaths,
        location: &str,
    ) -> Option<(RemoteServer, i64)> {
        let root = kinora_core::paths::canonical(paths.root()).ok()?;
        let relative = Path::new(location).strip_prefix(&root).ok()?;
        let relative = relative.to_str()?.replace('\\', "/");
        if !relative.starts_with("downloads/") {
            return None;
        }
        let d = db.download_at(&relative).await.ok()??;
        Some((db.get_remote_server(d.server_id).await.ok()?, d.item_id))
    }

    /// The server's own token and address, for a download.
    pub fn access(&self, server: &RemoteServer) -> CommandResult<(ServerClient, String)> {
        Ok((self.client.clone(), self.token(server)?))
    }

    /// Send progress for a server's item, played from the server or from a
    /// download of it; does nothing for other locations. Failures are
    /// logged: the local resume point is kept either way.
    pub async fn report(
        &self,
        db: &Database,
        paths: &AppPaths,
        location: &str,
        position: f64,
        duration: Option<f64>,
        finished: bool,
    ) -> bool {
        let found = match self.server_of(db, location).await {
            Some(f) => Some(f),
            None => self.download_of(db, paths, location).await,
        };
        let Some((server, item)) = found else {
            return false;
        };
        let body = json!({
            "positionMs": (position.max(0.0) * 1000.0) as i64,
            "durationMs": duration.map(|d| (d * 1000.0) as i64),
            "finished": finished,
        });
        if let Err(e) = self
            .post(&server, &format!("/api/items/{item}/progress"), &body)
            .await
        {
            tracing::warn!(server = %server.name, error = %e, "could not send progress to the server");
            return false;
        }
        true
    }
}

fn validate_delegation(request: &Value, support: &Value) -> CommandResult<()> {
    if let Some(delegation) = request.get("delegation")
        && ["renew", "next"]
            .iter()
            .any(|&key| delegation[key] == true && support["delegation"][key] != true)
    {
        return Err(CommandError::Invalid(
            "Enable these RD+ permissions in the Kinora Server web app first.".into(),
        ));
    }
    Ok(())
}

// A 2.8–3.5 server replies to the capability query with its session array
// and rejects unknown fields on POST. Never replay a one-use RD+ link.
fn limit_cast_options(request: &mut Value, support: &Value) {
    if let Some(fields) = request.as_object_mut() {
        if support["presentation"] != 1 {
            fields.remove("presentation");
        }
        if support["preload"] != true {
            fields.remove("preload");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_links_are_not_posted_before_consent() {
        let assist = json!({"delegation":{"renew":true,"next":true}});
        let support = json!({"delegation":{"renew":true,"next":false}});
        assert!(validate_delegation(&assist, &json!([])).is_err());
        assert!(validate_delegation(&assist, &support).is_err());
        assert!(
            validate_delegation(&json!({"delegation":{"renew":true,"next":false}}), &support)
                .is_ok()
        );
        assert!(validate_delegation(&json!({}), &json!([])).is_ok());
    }
    #[test]
    fn older_servers_keep_the_original_cast_contract() {
        let body = json!({"target":{"audio":0},"presentation":{"appId":"1234abcd"},"preload":true,"queue":[3]});
        let mut current = body.clone();
        limit_cast_options(&mut current, &json!({"presentation":1,"preload":true}));
        assert_eq!(current, body);
        let mut old = body;
        limit_cast_options(&mut old, &json!([]));
        assert_eq!(old, json!({"target":{"audio":0},"queue":[3]}));
    }

    /// The harness starts a temporary server behind the documented TLS proxy.
    #[tokio::test]
    #[ignore = "run via scripts/test-rd-https.py"]
    async fn rd_https_handoff() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::at(dir.path().join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let service = RemoteService::with_store(Arc::new(kinora_network::MemoryStore::default()));
        let server = service
            .add(
                &db,
                "",
                &std::env::var("KINORA_TEST_URL").unwrap(),
                "Test",
                &std::env::var("KINORA_TEST_PASSWORD").unwrap(),
            )
            .await
            .unwrap();
        let choice = StreamServer {
            id: server.id,
            username: server.username,
            url: server.url,
            created_at: server.created_at,
            kind: "rd".into(),
            renew: false,
            auto_next: false,
        };
        let location = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1";
        let session = service.hand_off(&db, &choice, location, &[], json!({
            "positionMs": 1_740_000, "paused": false,
            "target": {"receiver": std::env::var("KINORA_TEST_RECEIVER").unwrap(), "durationMs": 3_600_000},
            "source": {"kind":"rd","link":"https://invalid.example/expired-link"}
        })).await.unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let views = service.tv_remote(&db, server.id, None, None).await.unwrap();
                assert!(!views.to_string().contains("expired-link"));
                assert_eq!(views[0]["id"], session);
                if views[0]["phase"] == "needs_phone" {
                    assert_eq!(views[0]["positionMs"], 1_740_000);
                    assert_eq!(views[0]["location"], location);
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
        service
            .tv_remote(
                &db,
                server.id,
                Some(&session),
                Some(&json!({"action":"stop"})),
            )
            .await
            .unwrap();
        assert_eq!(
            service.tv_remote(&db, server.id, None, None).await.unwrap(),
            json!([])
        );
    }

    #[test]
    fn stream_locations_belong_to_their_server_only() {
        let url = "http://nas:8686";
        let l = stream_location(url, 42);
        assert_eq!(l, "http://nas:8686/api/items/42/stream");
        assert_eq!(item_of(url, &l), Some(42));
        assert_eq!(item_of("http://nas:868", &l), None);
        assert_eq!(item_of("http://nas", &l), None);
        assert_eq!(
            item_of(url, "http://nas:8686/api/items/42/image/poster"),
            None
        );
        assert_eq!(item_of(url, "http://nas:8686/api/items/x/stream"), None);
        assert_eq!(item_of(url, "http://other:8686/api/items/42/stream"), None);
    }

    /// The service against a real server: sign-in, posters, resume points
    /// from the server, the header for mpv, progress back, signing in
    /// again and removal.
    #[tokio::test]
    async fn the_service_uses_a_real_server() {
        use kinora_core::LibraryKind;
        use kinora_db::{FileRecord, ItemPlacement};
        use kinora_network::MemoryStore;
        use kinora_server::{AppState, auth};

        let dir = tempfile::tempdir().unwrap();
        // The server's own data folder and library.
        let server_paths = AppPaths::at(dir.path().join("server"));
        server_paths.ensure().unwrap();
        let server_db = Database::open(&server_paths.database()).await.unwrap();
        let media = dir.path().join("media");
        std::fs::create_dir_all(&media).unwrap();
        let mut items = Vec::new();
        let lib = server_db
            .create_library("Films", LibraryKind::Movies)
            .await
            .unwrap()
            .id;
        for (n, title) in ["Heat", "Ronin"].iter().enumerate() {
            let path = media.join(format!("{title}.mkv"));
            std::fs::write(&path, vec![n as u8; 1000]).unwrap();
            let file = server_db
                .upsert_file(&FileRecord {
                    library_id: lib,
                    path: path.to_str().unwrap().into(),
                    size_bytes: 1000,
                    modified_at: 1,
                    kind: "video".into(),
                    ..Default::default()
                })
                .await
                .unwrap();
            let item = server_db
                .place_file(
                    lib,
                    file,
                    &ItemPlacement::Movie {
                        title: (*title).into(),
                        year: None,
                    },
                )
                .await
                .unwrap();
            items.push(item);
        }
        std::fs::create_dir_all(server_paths.artwork_cache()).unwrap();
        std::fs::write(server_paths.artwork_cache().join("p.jpg"), b"poster bytes").unwrap();
        sqlx::query("INSERT INTO artwork (item_id, kind, source, local_path, is_selected) VALUES (?, 'poster', 'local', 'cache/artwork/p.jpg', 1)")
            .bind(items[0])
            .execute(server_db.pool())
            .await
            .unwrap();
        let ada = server_db
            .create_user("Ada", &auth::hash_password("ada password").unwrap(), false)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(kinora_server::serve(
            Arc::new(AppState::new(server_db.clone(), server_paths, 1)),
            listener,
            std::future::pending(),
        ));
        // Ada stopped Ronin at 2:00 on another device.
        server_db
            .for_user(ada.id)
            .save_position(&PositionUpdate {
                location: media.join("Ronin.mkv").to_str().unwrap(),
                file_id: None,
                position_ms: 120_000,
                duration_ms: Some(600_000),
                audio_track: None,
                subtitle_track: None,
                subtitle_delay_ms: 0,
                audio_delay_ms: 0,
            })
            .await
            .unwrap();

        // The desktop app's side.
        let paths = AppPaths::at(dir.path().join("app"));
        paths.ensure().unwrap();
        let db = Database::open(&paths.database()).await.unwrap();
        let store = Arc::new(MemoryStore::default());
        let service = RemoteService::with_store(store.clone());

        let wrong = service.add(&db, "", &addr.to_string(), "Ada", "nope").await;
        assert!(wrong.is_err());
        assert!(db.list_remote_servers().await.unwrap().is_empty());
        let server = service
            .add(&db, "", &format!("http://{addr}/"), "Ada", "ada password")
            .await
            .unwrap();
        assert_eq!(server.url, format!("http://{addr}"));
        assert_eq!(server.name, addr.to_string());
        let token = store
            .get(&server.credential_ref)
            .unwrap()
            .expect("token in the keychain");
        assert!(
            service
                .add(&db, "x", &addr.to_string(), "Ada", "ada password")
                .await
                .is_err(),
            "added once only"
        );

        let libraries = service.libraries(&db, server.id).await.unwrap();
        assert_eq!(libraries[0]["name"], "Films");
        let listing = service
            .items(
                &db,
                &paths,
                server.id,
                json!({ "libraryId": lib, "sort": "title" }),
            )
            .await
            .unwrap();
        let heat = &listing.items[0];
        assert_eq!(heat["title"], "Heat");
        let poster = heat["poster"].as_str().expect("a local poster");
        assert!(
            poster.starts_with(&format!("cache/remote/{}/", server.id)),
            "{poster}"
        );
        assert_eq!(
            std::fs::read(paths.root().join(poster)).unwrap(),
            b"poster bytes"
        );
        assert!(listing.items[1]["poster"].is_null());

        // Resume points come from the server.
        let locations = service.locations(&db, server.id, &items).await.unwrap();
        assert_eq!(
            locations[1],
            format!("http://{addr}/api/items/{}/stream", items[1])
        );
        let local = db.get_position(&locations[1]).await.unwrap().unwrap();
        assert_eq!(local.position_ms, 120_000);
        assert!(db.get_position(&locations[0]).await.unwrap().is_none());

        let target = json!({"receiver":"127.0.0.1","durationMs":600000});
        assert!(
            service
                .cast_grant(&db, "https://other.invalid/api/items/1/stream", &target)
                .await
                .is_none()
        );
        let grant = service
            .cast_grant(&db, &locations[0], &target)
            .await
            .unwrap();
        assert!(
            grant
                .base()
                .starts_with(&format!("http://{addr}/api/cast/"))
        );
        assert!(!grant.base().contains(&token));
        drop(grant);
        let sync = service
            .device_action(&db, server.id, "sync", None, None)
            .await
            .unwrap();
        assert_eq!(sync, json!({"changed":0,"conflicts":[]}));

        // The player gets a local proxy URL, never the token; the proxy
        // adds it for this server's stream URLs only.
        let url = service
            .player_source(&db, &locations[0], 0.0)
            .await
            .unwrap()
            .expect("a proxy URL for the server's stream")
            .url;
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        assert!(!url.contains(&token), "{url}");
        let part = get_local(&url, "bytes=2-5").await;
        assert!(
            part.starts_with(b"HTTP/1.1 206"),
            "{}",
            String::from_utf8_lossy(&part)
        );
        let text = String::from_utf8_lossy(&part).to_ascii_lowercase();
        assert!(text.contains("content-range: bytes 2-5/1000"), "{text}");
        assert!(part.ends_with(b"\r\n\r\n\0\0\0\0"), "{text}");
        for other in [
            format!("http://{addr}/elsewhere"),
            "http://example.invalid/api/items/1/stream".to_string(),
            "/home/ada/film.mkv".to_string(),
        ] {
            assert!(
                service
                    .player_source(&db, &other, 0.0)
                    .await
                    .unwrap()
                    .is_none(),
                "{other}"
            );
        }

        // A successful Cast handoff can retire only the corresponding
        // HLS preview, even if the viewer opened another item in between.
        let choice = StreamServer {
            id: server.id,
            username: server.username.clone(),
            url: server.url.clone(),
            created_at: server.created_at,
            kind: "library".into(),
            renew: false,
            auto_next: false,
        };
        let proxy = service.proxy().await.unwrap();
        let preview = proxy.hls_url(server.id, "preview");
        service.lock_streams().insert(server.id, "newer".into());
        service.end_handed_off_preview(&db, &choice, &preview).await;
        assert_eq!(service.lock_streams()[&server.id], "newer");
        service.lock_streams().insert(server.id, "preview".into());
        let mut stale = choice.clone();
        stale.created_at -= 1;
        service.end_handed_off_preview(&db, &stale, &preview).await;
        assert!(service.lock_streams().contains_key(&server.id));
        service.end_handed_off_preview(&db, &choice, &preview).await;
        assert!(!service.lock_streams().contains_key(&server.id));

        // Progress goes back: Heat at 0:30, Ronin finished.
        service
            .report(&db, &paths, &locations[0], 30.0, Some(600.0), false)
            .await;
        service
            .report(&db, &paths, &locations[1], 600.0, Some(600.0), true)
            .await;
        let heat = service
            .item(&db, &paths, server.id, items[0])
            .await
            .unwrap();
        assert_eq!(heat["positionMs"], 30_000);
        let row = service
            .resume_row(&db, &paths, server.id, false)
            .await
            .unwrap();
        assert!(
            row.iter()
                .any(|item| item["id"] == items[0] && item["positionMs"] == 30_000)
        );
        service
            .resume_row(&db, &paths, server.id, true)
            .await
            .unwrap();
        assert!(
            heat["poster"]
                .as_str()
                .is_some_and(|p| p.starts_with("cache/remote/"))
        );
        let ronin = service
            .item(&db, &paths, server.id, items[1])
            .await
            .unwrap();
        assert_eq!(ronin["watched"], true, "{ronin}");
        assert!(ronin["positionMs"].is_null());
        // What is playing is for the server's administrators only.
        assert_eq!(service.now_playing(&db, server.id).await.unwrap(), None);
        sqlx::query("UPDATE users SET is_admin = 1 WHERE name = 'Ada'")
            .execute(server_db.pool())
            .await
            .unwrap();
        // A device plays one thing at a time: finishing Ronin ended its
        // entry, so play Heat again.
        assert_eq!(
            service.now_playing(&db, server.id).await.unwrap(),
            Some(json!([]))
        );
        service
            .report(&db, &paths, &locations[0], 30.0, Some(600.0), false)
            .await;
        let playing = service
            .now_playing(&db, server.id)
            .await
            .unwrap()
            .expect("an administrator sees what is playing");
        assert_eq!(playing[0]["title"], "Heat", "{playing}");
        assert_eq!(playing[0]["client"], "Kinora desktop", "{playing}");
        assert_eq!(playing[0]["positionMs"], 30_000, "{playing}");
        // ...and the next play starts Ronin from the beginning.
        service
            .locations(&db, server.id, &items[1..])
            .await
            .unwrap();
        assert!(db.get_position(&locations[1]).await.unwrap().is_none());

        // Signed out elsewhere: the service says to sign in again, and can.
        sqlx::query("DELETE FROM sessions")
            .execute(server_db.pool())
            .await
            .unwrap();
        let err = service.libraries(&db, server.id).await.unwrap_err();
        assert!(err.to_string().contains("sign in again"), "{err}");
        let again = service
            .sign_in_again(&db, server.id, "ada password")
            .await
            .unwrap();
        assert_ne!(again.credential_ref, server.credential_ref);
        assert!(
            store.get(&server.credential_ref).unwrap().is_none(),
            "old token deleted"
        );
        service.libraries(&db, server.id).await.unwrap();

        // Removal signs out, deletes the token and the cached posters.
        service.remove(&db, &paths, server.id).await.unwrap();
        assert!(store.get(&again.credential_ref).unwrap().is_none());
        assert!(!paths.remote_cache().join(server.id.to_string()).exists());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions")
            .fetch_one(server_db.pool())
            .await
            .unwrap();
        assert_eq!(left, 0, "the server session ended");
    }

    #[test]
    fn fingerprints_differ_by_path() {
        assert_eq!(fingerprint("a"), fingerprint("a"));
        assert_ne!(
            fingerprint("cache/artwork/1-poster.jpg"),
            fingerprint("cache/artwork/1-poster.png")
        );
    }

    /// A raw GET of a loopback URL with a Range header; the whole answer.
    async fn get_local(url: &str, range: &str) -> Vec<u8> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
        s.write_all(
            format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nRange: {range}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        out
    }
}
