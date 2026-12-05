/// Errors from the playback engine.
#[derive(Debug, thiserror::Error)]
pub enum PlaybackError {
    #[error("libmpv could not be initialised: {0}")]
    Init(String),
    #[error("mpv rejected `{command}`: {message}")]
    Command { command: String, message: String },
    #[error("the player has shut down")]
    ShutDown,
    #[error("invalid argument: {0}")]
    Invalid(String),
}

pub type PlaybackResult<T> = Result<T, PlaybackError>;

/// Readable text for libmpv's error codes.
pub(crate) fn describe(e: &libmpv2::Error) -> String {
    match e {
        libmpv2::Error::Raw(code) => {
            // SAFETY: mpv_error_string returns a static, NUL-terminated string for any code.
            let s = unsafe { std::ffi::CStr::from_ptr(libmpv2_sys::mpv_error_string(*code)) };
            s.to_string_lossy().into_owned()
        }
        other => other.to_string(),
    }
}
