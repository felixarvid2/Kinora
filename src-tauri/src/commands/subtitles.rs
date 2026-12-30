//! Run subtitle tools only on the active selection, cancellable on dialog close.
use crate::playback::{
    PlaybackService,
    subtitles::{SubtitleSelection, Target},
};
use crate::{AppState, CommandError, CommandResult};
use kinora_media::{caption_sync, webvtt};
use kinora_network::translation::Translator;
use serde::Deserialize;
use std::hash::{Hash, Hasher};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Listener, State};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Sync { audio: i64 },
    Translate { address: String },
}

fn invalid(e: impl ToString) -> CommandError {
    CommandError::Invalid(e.to_string())
}

#[tauri::command]
pub async fn subtitle_tool(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    target: SubtitleSelection,
    primary: i64,
    request_id: u32,
    action: Action,
) -> CommandResult<Option<i64>> {
    let target = playback.subtitle_target(target)?;
    if target.snapshot.subtitle_track != Some(primary) {
        return Err(invalid("The subtitle changed."));
    }
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(format!("subtitle-cancel-{request_id}"), move |_| {
        let _ = cancel.send(());
    });
    let job = async {
        let mut subtitles = playback.subtitle_source(&target, false)?;
        let text_relay = kinora_cast::LocalInput::bridge(&subtitles.path)
            .await
            .map_err(|_| invalid("Cannot read subtitles from this stream."))?;
        if let Some(relay) = &text_relay {
            subtitles.path = relay.url().to_string();
        }
        match action {
            Action::Sync { audio } => {
                let s = &target.snapshot;
                if Some(audio) != s.audio_track {
                    return Err(invalid("The audio changed."));
                }
                let mut source = playback.subtitle_source(&target, true)?;
                let audio_relay = kinora_cast::LocalInput::bridge(&source.path)
                    .await
                    .map_err(|_| invalid("Cannot read audio from this stream."))?;
                if let Some(relay) = &audio_relay {
                    source.path = relay.url().to_string();
                }
                let ms = caption_sync::suggest(&source, &subtitles, s.position, s.duration)
                    .await
                    .map_err(invalid)?;
                playback.verify_subtitle_target(&target)?;
                Ok(Some(ms + (s.audio_delay * 1000.).round() as i64))
            }
            Action::Translate { address } => {
                if address.is_empty()
                    || state.settings.read().await.subtitles.translation_endpoint != address
                {
                    return Err(invalid("Check the translation address in Settings."));
                }
                let language = target
                    .snapshot
                    .tracks
                    .iter()
                    .find(|t| t.kind == kinora_playback::TrackKind::Subtitle && t.id == primary)
                    .and_then(|t| t.language.as_deref());
                let translator = Translator::new(&address, language).map_err(invalid)?;
                let cues = tokio::time::timeout(Duration::from_secs(90), subtitles.cues(None))
                    .await
                    .map_err(|_| invalid("Try a separate subtitle file for long streams."))?
                    .map_err(invalid)?;
                let progress = |percent: usize| {
                    let _ = app.emit(&format!("subtitle-progress-{request_id}"), percent);
                };
                let bytes = translate(
                    &translator,
                    &cues,
                    || playback.verify_subtitle_target(&target),
                    progress,
                )
                .await?;
                save_translation(&state, &playback, &target, bytes).await?;
                Ok(None)
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = cancelled => Err(invalid("Cancelled")),
        result = tokio::time::timeout(Duration::from_secs(600), job) =>
            result.unwrap_or_else(|_| Err(invalid("The subtitle operation timed out."))),
    };
    app.unlisten(listener);
    result
}

async fn translate(
    translator: &Translator,
    cues: &[webvtt::Cue],
    verify: impl Fn() -> CommandResult<()>,
    progress: impl Fn(usize),
) -> CommandResult<String> {
    if cues.iter().any(|c| c.text.len() > 8192)
        || cues.iter().map(|c| c.text.len()).sum::<usize>() > 512 * 1024
    {
        return Err(invalid("The subtitle track is too large."));
    }
    let mut translated = Vec::with_capacity(cues.len());
    let mut total = 0;
    for batch in cues.chunks(32) {
        for lines in batches(batch) {
            verify()?;
            let result = translator.swedish(&lines).await.map_err(invalid)?;
            total += result.iter().map(String::len).sum::<usize>();
            if total > 2 * 1024 * 1024 {
                return Err(invalid("The translated text is too large."));
            }
            translated.extend(result);
            progress(translated.len() * 100 / cues.len());
        }
    }
    webvtt::translated(cues, &translated)
        .ok_or_else(|| invalid("Translation failed. Original subtitles kept."))
}

fn batches(cues: &[webvtt::Cue]) -> Vec<Vec<&str>> {
    let mut groups = vec![];
    let mut lines = vec![];
    let mut bytes = 0;
    for cue in cues {
        if bytes + cue.text.len() > 12_000 && !lines.is_empty() {
            groups.push(std::mem::take(&mut lines));
            bytes = 0;
        }
        lines.push(cue.text.as_str());
        bytes += cue.text.len();
    }
    if !lines.is_empty() {
        groups.push(lines);
    }
    groups
}

async fn save_translation(
    state: &AppState,
    playback: &PlaybackService,
    target: &Target,
    text: String,
) -> CommandResult<()> {
    let mut key = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut key);
    let dir = state.paths.subtitle_cache();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|_| invalid("Cannot access the subtitle cache."))?;
    let path = dir.join(format!("translated-{:016x}.sv.vtt", key.finish()));
    tokio::fs::write(&path, text)
        .await
        .map_err(|_| invalid("Cannot save the translated subtitles."))?;
    playback
        .attach_subtitle(state, target, &path.to_string_lossy())
        .await
}

#[test]
fn batches_keep_order_and_count_bytes_not_characters() {
    let cues: Vec<_> = (0..5)
        .map(|i| webvtt::Cue {
            start: i,
            end: i + 1,
            text: format!("{i}{}", "å".repeat(2200)),
        })
        .collect();
    let result = batches(&cues);
    assert_eq!(result.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    assert_eq!(
        result.into_iter().flatten().collect::<Vec<_>>(),
        cues.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()
    );
}
