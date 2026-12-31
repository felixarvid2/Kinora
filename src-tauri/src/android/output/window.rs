//! mpv's Android EGL backend chooses the buffer format but does not signal
//! an HDR colour space to SurfaceFlinger. Both ends must agree on the curve.

use super::super::{JAVA, SURFACE, lock};
use kinora_playback::tv::Transfer;
use std::ffi::c_void;
use std::sync::OnceLock;

// android/data_space.h and android/hardware_buffer.h
const BT2020_PQ: i32 = 163_971_072;
const BT2020_HLG: i32 = 168_165_376;
const RGBA_1010102: i32 = 43;
type Window = *mut c_void;
type Get = unsafe extern "C" fn(Window) -> i32;
type Set = unsafe extern "C" fn(Window, i32) -> i32;

#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jni::sys::jobject) -> Window;
    fn ANativeWindow_getFormat(window: Window) -> i32;
    fn ANativeWindow_release(window: Window);
}

/// Data-space symbols are new in API 28. Loading them on demand keeps the
/// same library usable on Android 8 (API 26/27).
fn functions() -> Option<(Get, Set)> {
    static DATA_SPACE: OnceLock<Option<(Get, Set)>> = OnceLock::new();
    *DATA_SPACE.get_or_init(|| {
        // SAFETY: NDK functions from native_window.h with the declared ABI.
        // Keep this one handle for the process lifetime, as long as the cached symbols.
        unsafe {
            let lib = libc::dlopen(c"libandroid.so".as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let get = libc::dlsym(lib, c"ANativeWindow_getBuffersDataSpace".as_ptr());
            let set = libc::dlsym(lib, c"ANativeWindow_setBuffersDataSpace".as_ptr());
            if get.is_null() || set.is_null() {
                libc::dlclose(lib);
                return None;
            }
            Some((
                std::mem::transmute::<*mut c_void, Get>(get),
                std::mem::transmute::<*mut c_void, Set>(set),
            ))
        }
    })
}

/// Return true for an HDR transfer only if the actual player surface is
/// ten bit and reading the tag back confirms it. Never overwrite another
/// producer's SDR colour space.
pub(super) fn signal(transfer: Transfer) -> bool {
    let Some((get, set)) = functions() else {
        return false;
    };
    let Some(env) = JAVA
        .get()
        .and_then(|j| j.vm.attach_current_thread_permanently().ok())
    else {
        return false;
    };
    let Some(surface) = lock(&SURFACE).as_ref().map(|s| s.window.clone()) else {
        return false;
    };
    // SAFETY: the calling thread is attached. The GlobalRef keeps the Java
    // surface alive until fromSurface acquires its own native reference.
    // The acquired reference is released exactly once below.
    unsafe {
        let w = ANativeWindow_fromSurface(env.get_native_interface(), surface.as_obj().as_raw());
        if w.is_null() {
            return false;
        }
        let current = get(w);
        let desired = match transfer {
            Transfer::Sdr if !matches!(current, BT2020_PQ | BT2020_HLG) => current,
            Transfer::Sdr => 0, // default, ADATASPACE_UNKNOWN
            Transfer::Pq => BT2020_PQ,
            Transfer::Hlg => BT2020_HLG,
        };
        let ok = current >= 0
            && (transfer == Transfer::Sdr || ANativeWindow_getFormat(w) == RGBA_1010102)
            && (current == desired || (set(w, desired) == 0 && get(w) == desired));
        ANativeWindow_release(w);
        ok
    }
}
