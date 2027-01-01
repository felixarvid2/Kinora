//! The play queue: play an item with what follows it, add to the queue,
//! move through it.

use kinora_db::{Database, QueueRow};
use kinora_playback::{QueueEntry, RepeatMode};
use serde::Deserialize;
use tauri::{AppHandle, Manager, State};

use crate::playback::{OpenResult, PlaybackService, QueueView, Step, StreamSource};
use crate::{AppState, CommandError, CommandResult};

pub(crate) fn entry(row: QueueRow) -> QueueEntry {
    QueueEntry {
        subtitle: row.subtitle(),
        item_id: Some(row.item_id),
        show_id: row.show_id,
        location: row.path,
        title: row.title,
        kind: Some(row.kind),
        duration_ms: row.runtime_ms,
        named: false,
    }
}

/// Entries for `ids`: a playable item adds itself, a show, season, album
/// or artist everything in it.
async fn entries_for(db: &Database, ids: &[i64]) -> CommandResult<Vec<QueueEntry>> {
    let mut out = Vec::new();
    for &id in ids {
        let (rows, _) = db.queue_for_item(id).await?;
        let own: Vec<QueueRow> = rows.iter().filter(|r| r.item_id == id).cloned().collect();
        out.extend(
            if own.is_empty() { rows } else { own }
                .into_iter()
                .map(entry),
        );
    }
    Ok(out)
}

/// Play a library item and queue what follows it: the rest of the show
/// for an episode, the album for a track, every episode of a season or
/// show, every track of an album or artist.
#[tauri::command]
pub async fn play_item(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    id: i64,
    resume: Option<bool>,
    start_paused: Option<bool>,
) -> CommandResult<OpenResult> {
    let (rows, start) = state.db.queue_for_item(id).await?;
    if rows.is_empty() {
        return Err(CommandError::NotFound(format!(
            "item {id} has no file that can be played"
        )));
    }
    let entries = rows.into_iter().map(entry).collect();
    playback
        .play_queue_with_pause(
            &app,
            entries,
            start,
            resume.unwrap_or(true),
            start_paused.unwrap_or(false),
        )
        .await
}

/// Opening a local cut from the catalogue shares the portable checkpoint,
/// including its duration check. Keep the online replay descriptor local.
#[tauri::command]
pub async fn play_catalogue_version(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    location: String,
    file_id: i64,
    title: String,
    start_paused: Option<bool>,
) -> CommandResult<OpenResult> {
    let path = state.db.catalogue_version_file(&location, file_id).await?;
    if !tokio::fs::metadata(&path).await.is_ok_and(|f| f.is_file()) {
        return Err(CommandError::NotFound(
            "The local version is missing".into(),
        ));
    }
    let replay = state.db.stream_replay(&location).await?;
    let mut entry = QueueEntry::for_location(&location);
    entry.title = title;
    entry.named = true;
    playback
        .play_stream(
            &app,
            entry,
            StreamSource::Direct(path, replay),
            start_paused.unwrap_or(false),
        )
        .await
}

/// Play one particular version (file) of an item, with the same queue as
/// `play_item`. The item's default version does not change.
#[tauri::command]
pub async fn play_version(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    id: i64,
    file_id: i64,
    resume: Option<bool>,
) -> CommandResult<OpenResult> {
    let detail = state.db.item_detail(id).await?;
    let file = detail
        .files
        .iter()
        .find(|f| f.file.id == file_id)
        .ok_or_else(|| {
            CommandError::Invalid(format!("file {file_id} is not a version of item {id}"))
        })?;
    if file.file.missing {
        return Err(CommandError::NotFound(format!(
            "{} is missing",
            file.file.path
        )));
    }
    let (mut rows, start) = state.db.queue_for_item(id).await?;
    match rows.iter_mut().find(|r| r.item_id == id) {
        Some(row) => row.path = file.file.path.clone(),
        None => {
            return Err(CommandError::NotFound(format!(
                "item {id} cannot be played"
            )));
        }
    }
    let entries = rows.into_iter().map(entry).collect();
    playback
        .play_queue(&app, entries, start, resume.unwrap_or(true))
        .await
}

/// Play these items, in this order (a playlist, a selection).
#[tauri::command]
pub async fn play_items(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    ids: Vec<i64>,
    start: Option<usize>,
) -> CommandResult<OpenResult> {
    let entries = entries_for(&state.db, &ids).await?;
    playback
        .play_queue(&app, entries, start.unwrap_or(0), true)
        .await
}

/// Keep the catalogue identity in the queue, never a short-lived proxy URL.
#[tauri::command]
pub async fn play_stream(
    app: AppHandle,
    location: String,
    source: String,
    title: String,
    previous: Option<String>,
    replay: Option<kinora_db::StreamReplay>,
    start_paused: Option<bool>,
) -> CommandResult<OpenResult> {
    let replay = replay.filter(|r| match r {
        kinora_db::StreamReplay::Torrent { .. } => source.starts_with("http://127.0.0.1:"),
        kinora_db::StreamReplay::Direct { url } => source == *url,
        kinora_db::StreamReplay::Debrid { .. } | kinora_db::StreamReplay::Stremio { .. } => false,
    });
    let prepared = app.state::<super::stremio::Stremio>().next.take(
        app.state::<AppState>().db.user_id(),
        &location,
        &super::preload::Target::Direct {
            url: source.clone(),
        },
    );
    play_catalogue(
        &app,
        &app.state::<PlaybackService>(),
        location,
        prepared
            .map(|m| m.source)
            .unwrap_or(StreamSource::Direct(source, replay)),
        title,
        previous,
        start_paused.unwrap_or_default(),
    )
    .await
}

pub(super) async fn play_catalogue(
    app: &AppHandle,
    playback: &PlaybackService,
    location: String,
    source: StreamSource,
    title: String,
    previous: Option<String>,
    start_paused: bool,
) -> CommandResult<OpenResult> {
    let http = |url: &str| url.starts_with("http://") || url.starts_with("https://");
    if !location.starts_with("kinora-stream://v1/") || !http(source.url()) {
        return Err(CommandError::Invalid("invalid stream".into()));
    }
    // Validate before moving a legacy checkpoint or replacing the queue.
    if let Some(episode) = kinora_torrent::Episode::from_location(&location)
        && episode.matches_url(source.url()) == Some(false)
    {
        return Err(CommandError::Invalid("wrong_episode".into()));
    }
    if let Some(old) = previous.filter(|s| http(s)) {
        app.state::<AppState>()
            .db
            .adopt_stream_position(&old, &location)
            .await?;
    }
    let mut entry = QueueEntry::for_location(&location);
    entry.title = title.chars().take(500).collect();
    entry.named = true;
    playback.play_stream(app, entry, source, start_paused).await
}

/// Play files or URLs in this order (a folder on a network share).
#[tauri::command]
pub async fn play_locations(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    locations: Vec<String>,
    start: Option<usize>,
    titles: Option<Vec<String>>,
) -> CommandResult<OpenResult> {
    let titles = titles.unwrap_or_default();
    let entries = locations
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut e = QueueEntry::for_location(l);
            if let Some(t) = titles.get(i).map(|t| t.trim()).filter(|t| !t.is_empty()) {
                e.title = t.chars().take(500).collect();
                e.named = true;
            }
            e
        })
        .collect();
    playback
        .play_queue(&app, entries, start.unwrap_or(0), true)
        .await
}

#[tauri::command]
pub fn queue_state(playback: State<'_, PlaybackService>) -> QueueView {
    playback.queue()
}

/// Add items after the current entry (`next`) or at the end.
#[tauri::command]
pub async fn queue_add(
    app: AppHandle,
    state: State<'_, AppState>,
    playback: State<'_, PlaybackService>,
    ids: Vec<i64>,
    next: bool,
) -> CommandResult<usize> {
    let entries = entries_for(&state.db, &ids).await?;
    let n = entries.len();
    if n == 0 {
        return Err(CommandError::NotFound("nothing playable to add".into()));
    }
    playback.edit_queue(&app, |q| {
        if next {
            q.insert_next(entries)
        } else {
            q.append(entries)
        }
    });
    Ok(n)
}

/// Every way of changing the queue, as one tagged command.
#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum QueueCommand {
    Next,
    Previous,
    Jump {
        index: usize,
    },
    Remove {
        index: usize,
    },
    Move {
        from: usize,
        to: usize,
    },
    /// Remove everything except the entry that is playing.
    ClearUpcoming,
    StopAfterCurrent {
        location: String,
    },
    Shuffle,
    SetRepeat {
        mode: RepeatMode,
    },
}

#[tauri::command]
pub async fn queue_command(
    app: AppHandle,
    playback: State<'_, PlaybackService>,
    command: QueueCommand,
) -> CommandResult<QueueView> {
    match command {
        QueueCommand::Next => drop(playback.step(&app, Step::Next).await?),
        QueueCommand::Previous => drop(playback.step(&app, Step::Previous).await?),
        QueueCommand::Jump { index } => drop(playback.step(&app, Step::To(index)).await?),
        QueueCommand::Remove { index } => {
            if !playback.edit_queue(&app, |q| q.remove(index)) {
                return Err(CommandError::Invalid(
                    "that entry is playing or does not exist".into(),
                ));
            }
        }
        QueueCommand::Move { from, to } => {
            playback.edit_queue(&app, |q| q.move_entry(from, to));
        }
        QueueCommand::ClearUpcoming => playback.edit_queue(&app, |q| {
            let current = q.current().cloned();
            q.replace(current.into_iter().collect(), 0);
        }),
        QueueCommand::StopAfterCurrent { location } => {
            playback.edit_queue(&app, |q| q.stop_after(&location));
        }
        QueueCommand::Shuffle => {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1);
            playback.edit_queue(&app, |q| q.shuffle_upcoming(seed));
        }
        QueueCommand::SetRepeat { mode } => playback.edit_queue(&app, |q| q.set_repeat(mode)),
    }
    Ok(playback.queue())
}
