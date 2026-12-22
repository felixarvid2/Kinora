//! Still frames for videos that have no artwork.

use std::path::Path;
use std::time::Duration;

use tokio::process::Command;

use crate::tools::tool_path;

/// Extract one frame at `at_seconds`, scaled to `width` pixels, as JPEG.
/// Uses FFmpeg's `thumbnail` filter to skip black or near-identical frames.
pub async fn extract(
    video: &Path,
    at_seconds: f64,
    width: u32,
    dest: &Path,
) -> std::io::Result<()> {
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let mut cmd = Command::new(tool_path("ffmpeg"));
    cmd.args([
        "-v",
        "error",
        "-y",
        "-ss",
        &format!("{:.2}", at_seconds.max(0.0)),
        "-i",
    ])
    .arg(video)
    .args([
        "-vf",
        &format!("thumbnail=50,scale={width}:-2"),
        "-frames:v",
        "1",
        "-q:v",
        "4",
    ])
    .arg(dest)
    .kill_on_drop(true)
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let out = tokio::time::timeout(Duration::from_secs(60), crate::start::output(&mut cmd))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "ffmpeg timed out"))??;
    if !out.status.success() || !dest.is_file() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn extracts_a_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("v.mp4");
        assert!(
            std::process::Command::new(tool_path("ffmpeg"))
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=640x360:duration=3",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast"
                ])
                .arg(&video)
                .status()
                .unwrap()
                .success()
        );
        let dest = dir.path().join("thumbs/v.jpg");
        extract(&video, 1.0, 320, &dest).await.unwrap();
        let bytes = std::fs::read(&dest).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "JPEG magic");
        assert!(
            extract(
                &dir.path().join("missing.mp4"),
                1.0,
                320,
                &dir.path().join("x.jpg")
            )
            .await
            .is_err()
        );
    }
}
