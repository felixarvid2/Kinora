use std::path::PathBuf;

/// Locate an FFmpeg executable (`ffmpeg` or `ffprobe`).
///
/// Order: the `KINORA_FFMPEG_DIR` environment variable, the directory of the
/// running executable (bundled builds ship FFmpeg next to Kinora), then `PATH`.
pub fn tool_path(name: &str) -> PathBuf {
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else if cfg!(target_os = "android") {
        // An app may only run files from its library folder.
        format!("lib{name}.so")
    } else {
        name.to_string()
    };
    if let Some(dir) = std::env::var_os("KINORA_FFMPEG_DIR") {
        let p = PathBuf::from(dir).join(&file);
        if p.is_file() {
            return p;
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        let p = dir.join(&file);
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(file)
}
