//! Export only timings and fixed counters. Neither raw logs nor free-form
//! strings from a provider, the caller, a media file or a receiver belong here.
use crate::{CommandError, CommandResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostics {
    startup: Vec<Start>,
    cast: Vec<Cast>,
    failures: BTreeMap<Failure, u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    timeline: Vec<Milestone>,
}

// Keep in sync with playbackHealth.ts. IPC callers cannot smuggle an error
// message or key into the report even if they bypass the preview.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Milestone {
    event: Event,
    ms: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Event {
    Play,
    SourceSelected,
    Open,
    Loaded,
    FirstFrame,
    Cast,
    Server,
    Connect,
    Receiver,
    Preparing,
    Remuxed,
    Encoded,
    Load,
    Accepted,
    Progress,
    BufferEmpty,
    Buffering,
    WaitingForTv,
    Paused,
    Playing,
    Reconnecting,
    SourceSlow,
    NetworkError,
    SourceUnavailable,
    EncoderBusy,
    EncoderUnavailable,
    ConversionFailed,
    ReceiverLost,
    AccessDenied,
    Failed,
    Stopped,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    category: Category,
    ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    stages: Option<BTreeMap<Stage, u64>>,
}

#[derive(Serialize, Deserialize)]
enum Category {
    BitTorrent,
    #[serde(rename = "HTTPS")]
    Https,
    #[serde(rename = "Real-Debrid")]
    RealDebrid,
    Stremio,
    Chromecast,
}

#[derive(Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "camelCase")]
enum Stage {
    Connect,
    Receiver,
    Video,
    Subtitles,
    Fallback,
    Load,
}

#[derive(Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(rename_all = "camelCase")]
enum Failure {
    StreamStart,
    SourceUnavailable,
    Playback,
    CastStart,
    CastPlayback,
    CastSubtitles,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Route {
    Server,
    Sender,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Cast {
    route: Route,
    waits: u32,
    wait_ms: u64,
    retries: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_progress_ms: Option<u64>,
}

#[tauri::command]
pub async fn export_diagnostics(destination: String, report: Diagnostics) -> CommandResult<()> {
    let path = Path::new(&destination);
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        || report.startup.len() > 20
        || report.cast.len() > 20
        || report.timeline.len() > 32
        || report.timeline.windows(2).any(|p| p[0].ms > p[1].ms)
    {
        return Err(CommandError::Invalid("Invalid diagnostics export".into()));
    }
    let bytes = serde_json::to_vec_pretty(&serde_json::json!({
        "version": kinora_core::APP_VERSION,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "measurements": report,
    }))
    .map_err(|e| CommandError::Internal(e.to_string()))?;
    // A report always gets a new file, even if a link was placed at the
    // selected destination while the save dialog was open.
    use tokio::io::AsyncWriteExt;
    let write = async {
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(path).await?;
        file.write_all(&bytes).await?;
        file.flush().await
    };
    write
        .await
        .map_err(|_| CommandError::Invalid("Cannot create diagnostics file".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn save_only_anonymous_fields_and_never_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let data = json!({
            "startup": [{"category":"Real-Debrid","ms":70}, {"category":"Chromecast","ms":100,"stages":{"receiver":25,"video":75}}],
            "cast": [{"route":"server","waits":1,"waitMs":5,"retries":0,"firstProgressMs":10}],
            "failures": {"castSubtitles":1},
            "timeline": [{"event":"play","ms":0},{"event":"firstFrame","ms":123}]
        });
        let parse = || serde_json::from_value(data.clone()).unwrap();
        let file = dir.path().join("private-name.json");
        let target = file.to_str().unwrap().to_owned();
        export_diagnostics(target.clone(), parse()).await.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(!saved.contains("private-name"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&saved).unwrap()["measurements"],
            data
        );
        assert!(export_diagnostics(target, parse()).await.is_err());
        assert!(
            export_diagnostics("history.csv".to_owned(), parse())
                .await
                .is_err()
        );
        for pointer in ["/startup/0/category", "/cast/0/route", "/startup/0/ms"] {
            let mut bad = data.clone();
            *bad.pointer_mut(pointer).unwrap() = json!("private link");
            assert!(serde_json::from_value::<Diagnostics>(bad).is_err());
        }
        for bad_events in [
            json!([{"event":"magnet:?xt=private","ms":10}]),
            json!([{"event":"play","ms":0,"url":"https://user:pass@example.org/key"}]),
            json!([{"event":"play","ms":"/private/film.mkv"}]),
        ] {
            let mut bad = data.clone();
            bad["timeline"] = bad_events;
            assert!(serde_json::from_value::<Diagnostics>(bad).is_err());
        }
        let mut long = parse();
        long.timeline = (0..33)
            .map(|ms| Milestone {
                event: Event::Playing,
                ms,
            })
            .collect();
        assert!(
            export_diagnostics(dir.path().join("long.json").display().to_string(), long)
                .await
                .is_err()
        );
        let mut bad = data;
        bad["cast"][0]["device"] = json!("Private device");
        assert!(serde_json::from_value::<Diagnostics>(bad).is_err());
    }
}
