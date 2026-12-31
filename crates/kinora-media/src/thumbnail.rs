//! Still frames for videos that have no artwork.

use std::path::Path;
use std::time::Duration;

use tokio::process::Command;

use crate::tools::tool_path;

/// One small JPEG contact sheet, 4 columns by 6 rows. No audio, stream
/// protocols, temporary files or backlog of requests from rapid navigation.
pub async fn preview_frames(video: &Path, at_seconds: f64) -> Option<Vec<u8>> {
    static DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _permit = DECODER.try_acquire().ok()?;
    if !video.is_absolute()
        || kinora_core::MediaKind::from_path(video) != Some(kinora_core::MediaKind::Video)
        || !tokio::fs::metadata(video).await.ok()?.is_file()
    {
        return None;
    }
    let mut cmd = Command::new(tool_path("ffmpeg"));
    cmd.args(["-v", "quiet", "-nostdin", "-threads", "2", "-protocol_whitelist", "file",
            "-ss", &format!("{:.2}", at_seconds.max(0.0)), "-t", "3.2", "-i"])
        .arg(video)
        .args(["-map", "0:V:0", "-an", "-sn", "-filter_threads", "1",
            "-vf", "fps=8,scale=384:216:force_original_aspect_ratio=decrease,pad=384:216:(ow-iw)/2:(oh-ih)/2,setsar=1,tile=4x6",
            "-threads", "1", "-frames:v", "1", "-q:v", "6", "-f", "mjpeg", "pipe:1"])
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(5), crate::start::output(&mut cmd))
        .await
        .ok()?
        .ok()?;
    (out.status.success() && out.stdout.starts_with(&[0xff, 0xd8]) && out.stdout.len() <= 1_500_000)
        .then_some(out.stdout)
}

/// A small, reusable still for a loose file or an already cached torrent.
/// Decode one at a time even when the home screen requests a whole row.
pub async fn resume_frame(
    paths: &kinora_core::AppPaths,
    video: &Path,
    position_ms: i64,
) -> Option<String> {
    use kinora_core::MediaKind;
    use std::hash::{DefaultHasher, Hash, Hasher};

    static DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    if !video.is_absolute() || MediaKind::from_path(video) != Some(MediaKind::Video) {
        return None;
    }
    let metadata = tokio::fs::metadata(video).await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut key = DefaultHasher::new();
    (video, metadata.len(), metadata.modified().ok()).hash(&mut key);
    let relative = format!("cache/thumbnails/resume-{:016x}.jpg", key.finish());
    let dest = paths.root().join(&relative);
    if tokio::fs::try_exists(&dest).await.ok()? {
        return Some(relative);
    }
    let _permit = DECODER.acquire().await.ok()?;
    if !tokio::fs::try_exists(&dest).await.ok()? {
        let temp = dest.with_extension("part.jpg");
        // Stay in a part that was actually watched, even for sparse torrents.
        let at = (position_ms as f64 / 1000.0 - 4.0).max(0.0);
        let result =
            tokio::time::timeout(Duration::from_secs(8), extract(video, at, 640, &temp)).await;
        if !matches!(result, Ok(Ok(()))) || tokio::fs::rename(&temp, &dest).await.is_err() {
            let _ = tokio::fs::remove_file(temp).await;
            return None;
        }
    }
    Some(relative)
}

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
    if video.is_absolute() {
        cmd.args(["-protocol_whitelist", "file"]);
    }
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
        &format!("scale={width}:-2,thumbnail=50"),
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
        let paths = kinora_core::AppPaths::at(dir.path());
        #[cfg(target_os = "linux")]
        let _launcher = crate::start::LAUNCH_TEST.lock().await;
        let sheet = preview_frames(&video, 0.0).await.unwrap();
        let header = sheet.windows(2).position(|x| x == [0xff, 0xc0]).unwrap();
        assert_eq!(&sheet[header + 5..header + 7], &(216u16 * 6).to_be_bytes());
        assert_eq!(&sheet[header + 7..header + 9], &(384u16 * 4).to_be_bytes());
        assert!(
            preview_frames(Path::new("https://example.com/v.mp4"), 0.0)
                .await
                .is_none()
        );
        let first = resume_frame(&paths, &video, 5000).await.unwrap();
        assert_eq!(
            resume_frame(&paths, &video, 6000).await,
            Some(first.clone())
        );
        assert!(dir.path().join(first).is_file());
        assert!(
            resume_frame(&paths, Path::new("https://example.org/video.mp4"), 5000)
                .await
                .is_none()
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
