use std::sync::Arc;

use kinora_db::ItemDetail;
use kinora_metadata::{Candidate, ImageCandidate, LookupKind, MatchOutcome};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::library::CHANGED_EVENT;
use crate::metadata::{MetadataService, to_command_error};
use crate::plugins::PluginService;
use crate::{AppState, CommandError, CommandResult};

/// Match a library's pending items now. `retry` also retries items that
/// found no match before. Fails when online lookups are off.
#[tauri::command]
pub async fn match_library(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    id: i64,
    retry: bool,
) -> CommandResult<bool> {
    metadata.matcher(&state).await?;
    Ok(metadata.start(&app, id, retry))
}

#[tauri::command]
pub fn cancel_matching(metadata: State<'_, MetadataService>, id: i64) -> bool {
    metadata.cancel(id)
}

#[tauri::command]
pub fn running_matches(metadata: State<'_, MetadataService>) -> Vec<i64> {
    metadata.running()
}

/// Search the provider for an item (fix match). `query` and `year` default
/// to the item's own title and year; albums are narrowed by their artist.
#[tauri::command]
pub async fn search_metadata(
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    plugins: State<'_, Arc<PluginService>>,
    item_id: i64,
    query: Option<String>,
    year: Option<i64>,
) -> CommandResult<Vec<Candidate>> {
    let matcher = metadata.matcher(&state).await?;
    let t = state.db.match_target(item_id).await?;
    let kind = LookupKind::from_item_kind(&t.kind)
        .ok_or_else(|| CommandError::Invalid(format!("{} items cannot be matched", t.kind)))?;
    let query = query
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty())
        .unwrap_or(t.title);
    let artist = (kind == LookupKind::Album)
        .then_some(t.parent_title.as_deref())
        .flatten();
    let year = year.or(t.year);
    let built_in = matcher.search(kind, &query, year, artist).await;
    // Installed metadata plugins are asked as well; their results follow.
    let from_plugins = plugins.search(kind, &query, year).await;
    match built_in {
        Ok(mut found) => {
            found.extend(from_plugins);
            Ok(found)
        }
        // No built-in provider for this kind (a film without a TMDB key)
        // or it failed: plugins may still have answers.
        Err(_) if !from_plugins.is_empty() => Ok(from_plugins),
        Err(e) => Err(to_command_error(e)),
    }
}

/// Apply a candidate the user chose.
#[tauri::command]
pub async fn apply_match(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    plugins: State<'_, Arc<PluginService>>,
    item_id: i64,
    provider: String,
    provider_id: String,
) -> CommandResult<ItemDetail> {
    let matcher = metadata.matcher(&state).await?;
    if provider.starts_with(crate::plugins::PROVIDER_PREFIX) {
        let found = plugins.details(&provider, &provider_id)?;
        apply_plugin_match(&state, &matcher, item_id, &provider, found).await?;
    } else {
        matcher
            .apply_candidate(item_id, &provider, &provider_id)
            .await
            .map_err(to_command_error)?;
    }
    let detail = state.db.item_detail(item_id).await?;
    let _ = app.emit(CHANGED_EVENT, detail.summary.library_id);
    Ok(detail)
}

/// Apply a candidate a plugin offered in place of the item's match, with
/// the poster fetched as the plugin would fetch it.
async fn apply_plugin_match(
    state: &AppState,
    matcher: &kinora_metadata::Matcher,
    item_id: i64,
    provider: &str,
    (details, poster): (
        kinora_metadata::Details,
        Option<crate::plugins::PluginPoster>,
    ),
) -> CommandResult<()> {
    let t = state.db.match_target(item_id).await?;
    let kind = LookupKind::from_item_kind(&t.kind)
        .ok_or_else(|| CommandError::Invalid(format!("{} items cannot be matched", t.kind)))?;
    matcher
        .replace_match(item_id, kind, &details)
        .await
        .map_err(to_command_error)?;
    // Without a poster the match still holds.
    if let Some((plugin, url)) = poster {
        let poster_kind = if kind == LookupKind::Album {
            "cover"
        } else {
            "poster"
        };
        match plugin.fetch_image(&url).await {
            Ok((bytes, _)) => {
                if let Err(e) = matcher
                    .store_artwork_bytes(item_id, poster_kind, provider, &url, &bytes)
                    .await
                {
                    tracing::warn!(item_id, error = %e, "plugin poster not saved");
                }
            }
            Err(e) => {
                tracing::warn!(item_id, plugin = %provider, error = %e, "plugin poster not fetched")
            }
        }
    }
    Ok(())
}

/// Fetch an item's metadata again (or match it, if it has none).
#[tauri::command]
pub async fn refresh_item_metadata(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    plugins: State<'_, Arc<PluginService>>,
    item_id: i64,
) -> CommandResult<MatchOutcome> {
    let matcher = metadata.matcher(&state).await?;
    // A match the user took from a plugin is refreshed from that plugin;
    // the built-in provider would replace it with its own guess.
    let from_plugin = state
        .db
        .item_detail(item_id)
        .await?
        .external_ids
        .into_iter()
        .find(|e| e.provider.starts_with(crate::plugins::PROVIDER_PREFIX));
    let outcome = if let Some(e) = from_plugin {
        let t = state.db.match_target(item_id).await?;
        match plugins.refresh(&t, &e.provider, &e.external_id).await? {
            Ok(found) => {
                let title = found.0.meta.title.clone().unwrap_or(t.title);
                apply_plugin_match(&state, &matcher, item_id, &e.provider, found).await?;
                MatchOutcome::Matched {
                    provider: e.provider,
                    id: e.external_id,
                    title,
                }
            }
            Err(reason) => MatchOutcome::Skipped { reason },
        }
    } else {
        matcher
            .refresh_item(item_id)
            .await
            .map_err(to_command_error)?
    };
    let library_id = state.db.item_detail(item_id).await?.summary.library_id;
    let _ = app.emit(CHANGED_EVENT, library_id);
    Ok(outcome)
}

/// The artwork picker's data: what the providers offer and what is shown now.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkChoices {
    pub candidates: Vec<ImageCandidate>,
    pub selected: Vec<SelectedImage>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedImage {
    pub kind: String,
    /// `user`, `local`, `generated` or a provider name.
    pub source: String,
    pub remote_url: Option<String>,
}

const PICKABLE: [&str; 3] = ["poster", "backdrop", "cover"];

fn check_kind(kind: &str) -> CommandResult<()> {
    if PICKABLE.contains(&kind) {
        Ok(())
    } else {
        Err(CommandError::Invalid(format!(
            "{kind} artwork cannot be chosen"
        )))
    }
}

async fn selected_images(state: &AppState, item_id: i64) -> CommandResult<Vec<SelectedImage>> {
    let mut out = Vec::new();
    for kind in PICKABLE {
        if let Some(a) = state.db.selected_artwork(item_id, kind).await? {
            out.push(SelectedImage {
                kind: kind.into(),
                source: a.source,
                remote_url: a.remote_url,
            });
        }
    }
    Ok(out)
}

/// Images the providers offer for an item. Without online lookups (or a
/// provider id) the list is empty, but the current images are still shown.
#[tauri::command]
pub async fn artwork_choices(
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
) -> CommandResult<ArtworkChoices> {
    let candidates = match metadata.matcher(&state).await {
        Ok(m) => m
            .artwork_candidates(item_id)
            .await
            .map_err(to_command_error)?,
        Err(_) => vec![],
    };
    Ok(ArtworkChoices {
        candidates,
        selected: selected_images(&state, item_id).await?,
    })
}

async fn changed(app: &AppHandle, state: &AppState, item_id: i64) -> CommandResult<ItemDetail> {
    let detail = state.db.item_detail(item_id).await?;
    let _ = app.emit(CHANGED_EVENT, detail.summary.library_id);
    Ok(detail)
}

/// Use one of the offered images. Automatic matching and local files do
/// not replace it.
#[tauri::command]
pub async fn choose_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
    kind: String,
    url: String,
) -> CommandResult<ItemDetail> {
    check_kind(&kind)?;
    let matcher = metadata.matcher(&state).await?;
    matcher
        .choose_artwork(item_id, &kind, &url)
        .await
        .map_err(to_command_error)?;
    changed(&app, &state, item_id).await
}

/// Use an image file (JPEG, PNG or WebP) as the item's artwork.
#[tauri::command]
pub async fn artwork_from_file(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
    kind: String,
    path: String,
) -> CommandResult<ItemDetail> {
    check_kind(&kind)?;
    let matcher = metadata.offline_matcher(&state).await?;
    matcher
        .artwork_from_file(item_id, &kind, std::path::Path::new(&path))
        .await
        .map_err(to_command_error)?;
    changed(&app, &state, item_id).await
}

/// Undo the user's artwork choice.
#[tauri::command]
pub async fn reset_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    metadata: State<'_, MetadataService>,
    item_id: i64,
    kind: String,
) -> CommandResult<ItemDetail> {
    check_kind(&kind)?;
    let matcher = metadata.offline_matcher(&state).await?;
    matcher
        .reset_artwork(item_id, &kind)
        .await
        .map_err(to_command_error)?;
    changed(&app, &state, item_id).await
}
