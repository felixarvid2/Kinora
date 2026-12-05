//! Downloading artwork into the cache folder.

use std::path::Path;

use kinora_core::AppPaths;

use crate::http::Http;
use crate::{MetadataError, Result};

/// Recognise the image formats providers serve, from their first bytes.
/// Anything else (an HTML error page, a truncated download) is rejected.
pub fn image_extension(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xFF, 0xD8, 0xFF, ..] => Some("jpg"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("webp"),
        _ => None,
    }
}

/// Download `url` to `cache/artwork/{item_id}-{kind}.{ext}` and return the
/// path relative to the data folder (what the `artwork` table stores).
/// Returns `None` when the provider has no image (404).
pub async fn download(
    http: &Http,
    paths: &AppPaths,
    provider: &str,
    url: &str,
    item_id: i64,
    kind: &str,
) -> Result<Option<String>> {
    // Cover Art Archive images are served from archive.org after a redirect;
    // rate-limit them separately from the MusicBrainz API.
    let limiter_key = if url.contains("coverartarchive.org") {
        "coverartarchive"
    } else {
        provider
    };
    let Some(bytes) = http.get_bytes(limiter_key, url).await? else {
        return Ok(None);
    };
    let ext = image_extension(&bytes)
        .ok_or_else(|| MetadataError::Parse(format!("{url} is not an image")))?;
    let dir = paths.artwork_cache();
    tokio::fs::create_dir_all(&dir).await?;
    let name = format!("{item_id}-{kind}.{ext}");
    // Write to a temporary name first so a crash never leaves a half image.
    let tmp = dir.join(format!(".{name}.part"));
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, dir.join(&name)).await?;
    Ok(Some(relative(paths.root(), &dir.join(&name))))
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_images() {
        assert_eq!(image_extension(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_extension(b"\x89PNG\r\n"), Some("png"));
        assert_eq!(image_extension(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(image_extension(b"<html>"), None);
    }

    #[test]
    fn relative_paths_use_slashes() {
        assert_eq!(
            relative(
                Path::new("/data"),
                Path::new("/data/cache/artwork/1-poster.jpg")
            ),
            "cache/artwork/1-poster.jpg"
        );
    }
}
