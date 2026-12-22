//! Reads mpv events through the C API directly.
//!
//! libmpv2's `wait_event` turns an `END_FILE` event that carries an error
//! into a bare `Err`, losing which event it was; non-fatal errors then look
//! like a failed file. Reading the raw `mpv_event` keeps the event id, the
//! end-file reason and its error code.

use std::ffi::{CStr, c_char, c_int, c_void};

use libmpv2::Mpv;
use libmpv2_sys as sys;

/// A property value, borrowed from the event until the next `wait`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Value<'a> {
    None,
    Flag(bool),
    Int(i64),
    Double(f64),
    Str(&'a str),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RawEvent<'a> {
    Shutdown,
    StartFile,
    FileLoaded,
    /// A seek is done (or playback started) and the picture is there.
    PlaybackRestart,
    /// `error` is an mpv error code (0 when there was none).
    EndFile {
        reason: u32,
        error: i32,
    },
    Property {
        name: &'a str,
        value: Value<'a>,
    },
    /// Only after [`request_log`].
    Log {
        part: &'a str,
        failed: bool,
        text: &'a str,
    },
    Other,
}

/// Wait up to `timeout` seconds for the next event.
pub(crate) fn wait(mpv: &Mpv, timeout: f64) -> Option<RawEvent<'_>> {
    // SAFETY: the handle is valid for the lifetime of `mpv`; the returned
    // event (and the data it points to) stays valid until the next call to
    // mpv_wait_event on this handle, which only this thread makes. The
    // returned borrow is tied to `mpv` and every caller drops it before
    // waiting again.
    unsafe {
        let event = &*sys::mpv_wait_event(mpv.ctx.as_ptr(), timeout);
        match event.event_id {
            sys::mpv_event_id_MPV_EVENT_NONE => None,
            sys::mpv_event_id_MPV_EVENT_SHUTDOWN => Some(RawEvent::Shutdown),
            sys::mpv_event_id_MPV_EVENT_START_FILE => Some(RawEvent::StartFile),
            sys::mpv_event_id_MPV_EVENT_FILE_LOADED => Some(RawEvent::FileLoaded),
            sys::mpv_event_id_MPV_EVENT_PLAYBACK_RESTART => Some(RawEvent::PlaybackRestart),
            sys::mpv_event_id_MPV_EVENT_END_FILE => {
                let data = &*(event.data as *const sys::mpv_event_end_file);
                Some(RawEvent::EndFile {
                    reason: data.reason,
                    error: data.error,
                })
            }
            sys::mpv_event_id_MPV_EVENT_PROPERTY_CHANGE => {
                let prop = &*(event.data as *const sys::mpv_event_property);
                let Some(name) = cstr(prop.name) else {
                    return Some(RawEvent::Other);
                };
                Some(RawEvent::Property {
                    name,
                    value: value(prop.format, prop.data),
                })
            }
            sys::mpv_event_id_MPV_EVENT_LOG_MESSAGE => {
                let data = &*(event.data as *const sys::mpv_event_log_message);
                let (Some(part), Some(text)) = (cstr(data.prefix), cstr(data.text)) else {
                    return Some(RawEvent::Other);
                };
                Some(RawEvent::Log {
                    part,
                    failed: data.log_level <= sys::mpv_log_level_MPV_LOG_LEVEL_ERROR,
                    text: text.trim_end(),
                })
            }
            _ => Some(RawEvent::Other),
        }
    }
}

/// Have mpv send what it logs, at `v` (verbose) and up, as events.
pub(crate) fn request_log(mpv: &Mpv) {
    // SAFETY: the handle is valid and the level a NUL-terminated string.
    unsafe { sys::mpv_request_log_messages(mpv.ctx.as_ptr(), c"v".as_ptr()) };
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: mpv passes NUL-terminated strings.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

unsafe fn value<'a>(format: sys::mpv_format, data: *mut c_void) -> Value<'a> {
    if data.is_null() {
        return Value::None;
    }
    // SAFETY: `format` describes what `data` points to (see client.h).
    unsafe {
        match format {
            sys::mpv_format_MPV_FORMAT_FLAG => Value::Flag(*(data as *const c_int) != 0),
            sys::mpv_format_MPV_FORMAT_INT64 => Value::Int(*(data as *const i64)),
            sys::mpv_format_MPV_FORMAT_DOUBLE => Value::Double(*(data as *const f64)),
            sys::mpv_format_MPV_FORMAT_STRING | sys::mpv_format_MPV_FORMAT_OSD_STRING => {
                cstr(*(data as *const *const c_char)).map_or(Value::None, Value::Str)
            }
            _ => Value::None,
        }
    }
}

/// Readable text for an mpv error code.
pub(crate) fn error_text(code: i32) -> String {
    // SAFETY: mpv_error_string returns a static string for any code.
    unsafe { CStr::from_ptr(sys::mpv_error_string(code)) }
        .to_string_lossy()
        .into_owned()
}
