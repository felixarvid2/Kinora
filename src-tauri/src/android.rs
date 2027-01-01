//! Calls between Rust and Kotlin (`Bridge.kt`): one function in each
//! direction with JSON, and the surface mpv draws into.

use std::sync::{Mutex, MutexGuard, OnceLock, mpsc};
use std::time::{Duration, Instant};

use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::jint;
use jni::{JNIEnv, JavaVM};
use kinora_network::{CredentialStore, NetworkError};
use kinora_playback::{PlaybackSnapshot, Player};
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::device::{Playing, Root};
use crate::playback::{PlaybackService, Step};
use crate::{CommandError, CommandResult};

pub(crate) mod output;

struct Java {
    vm: JavaVM,
    bridge: GlobalRef,
}

/// Where the video goes. The reference keeps the `Surface` alive.
struct Surface {
    window: GlobalRef,
    width: i32,
    height: i32,
}

/// A new surface (or none), and where to say that mpv has it.
type Change = (Option<Surface>, mpsc::Sender<()>);

static JAVA: OnceLock<Java> = OnceLock::new();
static APP: OnceLock<AppHandle> = OnceLock::new();
static SURFACE: Mutex<Option<Surface>> = Mutex::new(None);
/// To the thread that tells mpv about the surface.
static SURFACES: OnceLock<mpsc::Sender<Change>> = OnceLock::new();
/// Events that came before the app was ready.
static EARLY: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static SHOWN: Mutex<Option<(Playing, Instant)>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

unsafe extern "C" {
    /// FFmpeg's: decoders of the phone and Android's audio output need it.
    fn av_jni_set_java_vm(vm: *mut std::ffi::c_void, log: *mut std::ffi::c_void) -> i32;
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_kinora_Bridge_init<'a>(
    mut env: JNIEnv<'a>,
    _: JClass<'a>,
    bridge: JClass<'a>,
    environment: JObjectArray<'a>,
) {
    // Names and values by turns.
    let count = env.get_array_length(&environment).unwrap_or(0);
    for i in (0..count - 1).step_by(2) {
        let mut text = |i| -> jni::errors::Result<String> {
            let s = JString::from(env.get_object_array_element(&environment, i)?);
            Ok(env.get_string(&s)?.into())
        };
        if let (Ok(name), Ok(value)) = (text(i), text(i + 1)) {
            // SAFETY: Kotlin calls this first, before Rust has any threads.
            unsafe { std::env::set_var(name, value) };
        }
    }
    let (Ok(vm), Ok(bridge)) = (env.get_java_vm(), env.new_global_ref(bridge)) else {
        return;
    };
    // SAFETY: the VM outlives the process's native code; no log context.
    unsafe { av_jni_set_java_vm(vm.get_java_vm_pointer().cast(), std::ptr::null_mut()) };
    let _ = JAVA.set(Java { vm, bridge });
    kinora_network::provide_store(Box::new(PhoneStore));
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_kinora_Bridge_event<'a>(
    mut env: JNIEnv<'a>,
    _: JClass<'a>,
    name: JString<'a>,
    value: JString<'a>,
) {
    let mut text = |s: &JString| env.get_string(s).map(String::from).unwrap_or_default();
    let (name, value) = (text(&name), text(&value));
    match APP.get() {
        Some(app) => handle(app, &name, &value),
        None => lock(&EARLY).push((name, value)),
    }
}

/// The surface is there, has another size, or (null) is about to go.
///
/// Android calls this on its main thread, and a frame of mpv's may be waiting
/// for that thread to finish drawing (as when the phone is turned). So another
/// thread tells mpv, and only a surface that goes is waited for: mpv should
/// have let go of it when this returns.
#[unsafe(no_mangle)]
extern "system" fn Java_app_kinora_Bridge_surface<'a>(
    env: JNIEnv<'a>,
    _: JClass<'a>,
    surface: JObject<'a>,
    width: jint,
    height: jint,
) {
    let new = (!surface.is_null())
        .then(|| env.new_global_ref(&surface).ok())
        .flatten()
        .map(|window| Surface {
            window,
            width,
            height,
        });
    let goes = new.is_none();
    let (done, finished) = mpsc::channel();
    let worker = SURFACES.get_or_init(|| {
        let (send, changes) = mpsc::channel::<Change>();
        let thread = std::thread::Builder::new().name("surface".into());
        if let Err(e) = thread.spawn(move || {
            for (new, done) in changes {
                change_surface(new);
                let _ = done.send(());
            }
        }) {
            tracing::error!(error = %e, "the video cannot be shown");
        }
        send
    });
    // It still has its reference when this gives up waiting, and drawing into
    // a surface that is gone is an error to mpv, not a crash.
    if worker.send((new, done)).is_ok()
        && goes
        && finished.recv_timeout(Duration::from_secs(2)).is_err()
    {
        tracing::warn!("mpv is slow to let go of the surface");
    }
}

fn change_surface(mut new: Option<Surface>) {
    let env = JAVA
        .get()
        .and_then(|j| j.vm.attach_current_thread_permanently().ok());
    let old = {
        let mut current = lock(&SURFACE);
        // A resize creates a new JNI global reference to the same Java
        // Surface. mpv keeps the original raw handle in wid until detach.
        // Keep that exact reference alive across rotation and mini-player moves.
        if let (Some(env), Some(active), Some(next)) =
            (env.as_ref(), current.as_ref(), new.as_mut())
            && env
                .is_same_object(&active.window, &next.window)
                .unwrap_or(false)
        {
            next.window = active.window.clone();
        }
        std::mem::replace(&mut *current, new)
    };
    let Some(app) = APP.get() else { return };
    let result = app.state::<PlaybackService>().with_player(|p| {
        let now = lock(&SURFACE);
        match (&old, &*now) {
            (Some(o), Some(n)) if pointer(o) == pointer(n) => p.resize_surface(n.width, n.height),
            (_, Some(n)) => output::attach(p, n),
            (_, None) => p.detach_surface(),
        }
    });
    // Without a player there is nothing to tell.
    if let Err(e) = result {
        tracing::debug!(error = %e, "surface");
    }
    // Only now may the old reference go.
    drop(old);
    output::refresh();
}

fn pointer(s: &Surface) -> i64 {
    s.window.as_obj().as_raw() as i64
}

/// A new player gets the surface there is.
pub fn give_surface(player: &Player) {
    if let Some(s) = &*lock(&SURFACE)
        && let Err(e) = output::attach(player, s)
    {
        tracing::error!(error = %e, "the video cannot be shown");
    }
    output::refresh();
}

/// The app is up: Kotlin's events get handled from here on.
pub fn ready(app: AppHandle) {
    let _ = APP.set(app.clone());
    output::start(app.clone());
    for (name, value) in std::mem::take(&mut *lock(&EARLY)) {
        handle(&app, &name, &value);
    }
}

fn handle(app: &AppHandle, name: &str, value: &str) {
    let app = app.clone();
    match name {
        "tv_output" => output::refresh(),
        "tv_voice" => {
            use tauri::Emitter;
            let _ = app.emit("device://voice-search", value);
        }
        "tv_watch" => {
            use tauri::Emitter;
            let _ = app.emit("device://watch-next", ());
        }
        "visible" => {
            // Nobody sees a film with the screen off; music plays on.
            if value == "false" {
                crate::commands::tv::phone::close();
                crate::commands::tv::update(&app);
                // Not on Android's main thread: see `Java_app_kinora_Bridge_surface`.
                tauri::async_runtime::spawn_blocking(move || {
                    let playback = app.state::<PlaybackService>();
                    if playback
                        .snapshot()
                        .is_some_and(|s| s.has_video && !s.paused && s.cast_device.is_none())
                    {
                        let _ = playback.with_player(Player::pause);
                    }
                });
            }
        }
        "open" => {
            let location = value.to_string();
            let known = ["content://", "file://", "http://", "https://"];
            if !known.iter().any(|k| location.starts_with(k)) {
                return;
            }
            tauri::async_runtime::spawn(async move {
                use tauri::Emitter;
                let result = app
                    .state::<PlaybackService>()
                    .open(&app, location.clone(), true)
                    .await;
                let _ = match result {
                    Ok(r) => app.emit("device://opened", r.location),
                    Err(e) => app.emit(
                        crate::playback::ERROR_EVENT,
                        json!({ "location": location, "message": e.to_string() }),
                    ),
                };
            });
        }
        "media" | "media_seek" => {
            let (name, value) = (name.to_string(), value.to_string());
            tauri::async_runtime::spawn(async move {
                let playback = app.state::<PlaybackService>();
                if playback.screen_pending() {
                    return;
                }
                if let Some(s) = playback.snapshot().filter(|s| s.cast_device.is_some()) {
                    use kinora_cast::Control;
                    let command = match (name.as_str(), value.as_str()) {
                        ("media", "play") => Control::Pause(false),
                        ("media", "pause") => Control::Pause(true),
                        ("media", "toggle") => Control::Pause(!s.paused),
                        ("media", "forward") => Control::Seek(s.position + 10.),
                        ("media", "rewind") => Control::Seek(s.position - 10.),
                        ("media", "stop") => Control::Stop,
                        ("media_seek", ms) => match ms.parse::<f64>() {
                            Ok(ms) => Control::Seek(ms / 1000.),
                            Err(_) => return,
                        },
                        _ => return,
                    };
                    let _ = playback.cast_control(command);
                    return;
                }
                let result = match (name.as_str(), value.as_str()) {
                    ("media", "play") => playback.with_player(Player::play),
                    ("media", "pause") => playback.with_player(Player::pause),
                    ("media", "toggle") => playback.with_player(Player::toggle_pause),
                    ("media", "forward" | "rewind") => {
                        let position = playback.snapshot().map_or(0.0, |s| s.position);
                        let step = if value == "forward" { 10.0 } else { -10.0 };
                        playback.seek(&app, (position + step).max(0.0)).await
                    }
                    ("media", "stop") => playback.with_player(Player::stop),
                    ("media", "next") => playback.step(&app, Step::Next).await.map(|_| ()),
                    ("media", "previous") => playback.step(&app, Step::Previous).await.map(|_| ()),
                    ("media_seek", ms) => match ms.parse::<f64>() {
                        Ok(ms) => playback.seek(&app, ms / 1000.0).await,
                        Err(_) => return,
                    },
                    _ => return,
                };
                if let Err(e) = result {
                    tracing::debug!(%value, error = %e, "media button");
                }
            });
        }
        "warning" => tracing::warn!("{value}"),
        "no_browser" => tracing::warn!("no app opens web links"),
        _ => tracing::debug!(%name, "unknown event"),
    }
}

/// Call `Bridge.call` from any thread.
pub(crate) fn call(name: &str, args: Value) -> CommandResult<Value> {
    let error = |e: String| CommandError::Internal(format!("Android ({name}): {e}"));
    let java = JAVA.get().ok_or_else(|| error("not started".into()))?;
    let mut env = java
        .vm
        .attach_current_thread_permanently()
        .map_err(|e| error(e.to_string()))?;
    let answer = env.with_local_frame(16, |env| -> jni::errors::Result<Result<String, String>> {
        let n = env.new_string(name)?;
        let a = env.new_string(args.to_string())?;
        // SAFETY of the cast: `bridge` is the class given to `init`.
        let class: &JClass = java.bridge.as_obj().into();
        let result = env.call_static_method(
            class,
            "call",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&n), JValue::Object(&a)],
        );
        if env.exception_check()? {
            let e = env.exception_occurred()?;
            env.exception_clear()?;
            let text = env
                .call_method(&e, "toString", "()Ljava/lang/String;", &[])?
                .l()?;
            return Ok(Err(env.get_string(&JString::from(text))?.into()));
        }
        let text = JString::from(result?.l()?);
        Ok(Ok(env.get_string(&text)?.into()))
    });
    let text = match answer {
        Ok(Ok(text)) => text,
        Ok(Err(e)) => return Err(error(e)),
        Err(e) => return Err(error(e.to_string())),
    };
    let mut value: Value = serde_json::from_str(&text).map_err(|e| error(e.to_string()))?;
    Ok(value["value"].take())
}

/// Android filters Wi-Fi multicast packets while no app needs them.
pub struct Multicast;

impl Multicast {
    pub fn acquire() -> Option<Self> {
        call("cast_multicast", json!({"enable":true}))
            .ok()
            .map(|_| Self)
    }
}

impl Drop for Multicast {
    fn drop(&mut self) {
        let _ = call("cast_multicast", json!({"enable":false}));
    }
}

pub fn app_update(action: String, version: Option<String>) -> CommandResult<Value> {
    // Match the installed ABI even on devices supporting multiple variants.
    call(
        "app_update",
        json!({ "action": action, "version": version, "arch": std::env::consts::ARCH }),
    )
}

pub fn charging() -> bool {
    call("charging", json!({}))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn wifi_connected() -> bool {
    call("wifi_connected", json!({}))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn audio_mode(mode: kinora_core::settings::AudioMode) -> CommandResult<()> {
    if call("audio_mode", json!({ "mode": mode }))?.as_bool() == Some(true) {
        Ok(())
    } else {
        Err(CommandError::Playback(
            "Audio effects are unavailable on this output.".into(),
        ))
    }
}

pub fn storage_allowed() -> CommandResult<bool> {
    Ok(call("storage_allowed", json!({}))?.as_bool() == Some(true))
}

pub fn ask_for_storage() -> CommandResult<()> {
    call("storage_ask", json!({})).map(|_| ())
}

pub fn storage_roots() -> CommandResult<Vec<Root>> {
    serde_json::from_value(call("storage_roots", json!({}))?)
        .map_err(|e| CommandError::Internal(e.to_string()))
}

pub fn set_video_area(area: Option<crate::video_area::Area>) -> CommandResult<()> {
    call("video_area", json!({ "area": area })).map(|_| ())
}

pub fn watching(on: bool, width: i32, height: i32, keep_awake: bool) -> CommandResult<()> {
    call(
        "watching",
        json!({ "on": on, "width": width, "height": height, "keepAwake": keep_awake }),
    )
    .map(|_| ())
}

/// Move a screenshot to the phone's pictures, where its gallery finds it.
/// It stays where it is when that fails.
pub fn save_picture(path: std::path::PathBuf) -> std::path::PathBuf {
    match call("save_picture", json!({ "path": path })) {
        Ok(Value::String(shown)) => shown.into(),
        Ok(_) => path,
        Err(e) => {
            tracing::warn!(error = %e, "the screenshot stays in Kinora's own folder");
            path
        }
    }
}

pub fn open_url(url: &str) -> CommandResult<()> {
    call("open_url", json!({ "url": url })).map(|_| ())
}

pub fn restart() -> CommandResult<()> {
    call("restart", json!({})).map(|_| ())
}

/// A document another app offers (`content://`): the file itself when Kinora
/// may read it, so that it has its place in the library; else what mpv opens
/// in its stead, with its name as the title.
pub fn open_document(
    location: String,
    title: Option<String>,
) -> CommandResult<(String, Option<String>, Option<String>)> {
    if let Some(path) = location.strip_prefix("file://") {
        let path = percent_decode(path);
        return Ok((path, title, None));
    }
    if !location.starts_with("content://") {
        return Ok((location, title, None));
    }
    let document = call("content_open", json!({ "uri": location }))?;
    let fd = document["fd"]
        .as_i64()
        .and_then(|fd| i32::try_from(fd).ok())
        .ok_or_else(|| CommandError::Invalid("the file could not be opened".into()))?;
    if storage_allowed().unwrap_or(false)
        && let Ok(path) = std::fs::read_link(format!("/proc/self/fd/{fd}"))
        && let Some(root) = storage_roots()?.iter().find(|r| path.starts_with(&r.path))
        && std::fs::File::open(&path).is_ok()
    {
        tracing::debug!(volume = %root.name, "the document is a file in shared storage");
        // SAFETY: Kotlin detached the descriptor for us, and nothing uses it.
        unsafe { libc::close(fd) };
        return Ok((path.display().to_string(), title, None));
    }
    let title = title.or_else(|| document["name"].as_str().map(String::from));
    Ok((location, title, Some(format!("fdclose://{fd}"))))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Keep the notification and the lock screen up to date. Called for every
/// state the player sends.
pub fn show_playing(app: &AppHandle, s: &PlaybackSnapshot) {
    output::observe(s);
    if s.idle || s.location.is_none() {
        // The next in the queue may be on its way: Android would not let the
        // service start again from the background.
        let active = lock(&SHOWN).as_ref().is_some_and(|(p, _)| p.active);
        if active {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let idle = app
                    .state::<PlaybackService>()
                    .snapshot()
                    .is_none_or(|s| s.idle);
                if idle {
                    show(Playing::default());
                }
            });
        }
        return;
    }
    let location = s.location.as_deref().unwrap_or_default();
    let queue = app.state::<PlaybackService>().queue();
    let entry = queue
        .current
        .and_then(|i| queue.entries.get(i))
        .filter(|e| e.location == location);
    let named = |t: &Option<String>| t.clone().filter(|t| !t.is_empty());
    let title = entry
        .and_then(|e| e.given_title())
        .or_else(|| named(&s.media_title))
        .unwrap_or_else(|| location.rsplit('/').next().unwrap_or(location).to_string());
    show(Playing {
        active: true,
        paused: s.paused,
        casting: s.cast_device.is_some(),
        buffering: s.cast_device.is_some() && s.buffering,
        title,
        subtitle: entry.and_then(|e| named(&e.subtitle)).unwrap_or_default(),
        position: (s.position * 1000.0) as i64,
        duration: s.duration.map_or(-1, |d| (d * 1000.0) as i64),
        speed: s.speed,
        has_next: queue.has_next,
        has_previous: queue.has_previous,
    });
}

fn show(playing: Playing) {
    let mut shown = lock(&SHOWN);
    if let Some((before, at)) = &*shown
        && !playing.differs_from(before, at.elapsed().as_millis() as i64)
    {
        return;
    }
    if let Err(e) = call("session", json!(playing)) {
        tracing::warn!(error = %e, "the playback notification");
    }
    *shown = Some((playing, Instant::now()));
}

/// Passwords, encrypted with a key in the phone's keystore.
struct PhoneStore;

impl PhoneStore {
    fn call(name: &str, args: Value) -> kinora_network::Result<Value> {
        call(name, args).map_err(|e| NetworkError::Keychain(e.to_string()))
    }
}

impl CredentialStore for PhoneStore {
    fn set(&self, reference: &str, password: &str) -> kinora_network::Result<()> {
        Self::call("secret_set", json!({ "key": reference, "value": password })).map(|_| ())
    }

    fn get(&self, reference: &str) -> kinora_network::Result<Option<String>> {
        Ok(Self::call("secret_get", json!({ "key": reference }))?
            .as_str()
            .map(String::from))
    }

    fn delete(&self, reference: &str) -> kinora_network::Result<()> {
        Self::call("secret_delete", json!({ "key": reference })).map(|_| ())
    }
}
