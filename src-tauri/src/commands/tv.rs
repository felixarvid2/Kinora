//! Features that are only available on the television variant of the Android app.

#[tauri::command]
pub fn tv_voice_search() -> bool {
    #[cfg(target_os = "android")]
    if std::env::var("KINORA_TV").as_deref() == Ok("1") {
        return crate::android::call("tv_voice", serde_json::json!({})).is_ok();
    }
    false
}

pub(crate) mod phone;
mod programs;
use crate::{AppState, CommandResult};
use serde_json::{Value, json};
use tauri::State;

// Serialize foreground/exit syncs, profile-key creation and link resolution.
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn native(name: &str, args: Value) -> CommandResult<Value> {
    #[cfg(target_os = "android")]
    if std::env::var("KINORA_TV").as_deref() == Ok("1") {
        return crate::android::call(name, args);
    }
    let _ = (name, args);
    Ok(Value::Null)
}

/// Query the connected output and decoders only when a viewer requests the TV filter.
#[tauri::command]
pub async fn tv_formats() -> CommandResult<Value> {
    tauri::async_runtime::spawn_blocking(|| native("tv_formats", json!({})))
        .await
        .map_err(|e| crate::CommandError::Internal(e.to_string()))?
}

async fn sync(state: &AppState) -> CommandResult<bool> {
    let _guard = SYNC.lock().await;
    let programs = programs::current(state).await?;
    let payload = json!({"programs":programs});
    let result = tauri::async_runtime::spawn_blocking(move || native("tv_watch_next", payload))
        .await
        .map_err(|e| crate::CommandError::Internal(e.to_string()))??;
    Ok(result.as_bool() == Some(true))
}

#[tauri::command]
pub async fn tv_watch_next(state: State<'_, AppState>) -> CommandResult<bool> {
    sync(&state).await
}

#[derive(serde::Serialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Pending {
    Unavailable,
    #[serde(untagged)]
    Current(programs::Action),
}

#[tauri::command]
pub async fn tv_pending_watch(state: State<'_, AppState>) -> CommandResult<Option<Pending>> {
    let Some(token) = native("tv_pending_watch", json!({}))?
        .as_str()
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    let _guard = SYNC.lock().await;
    let current = programs::current(&state)
        .await?
        .into_iter()
        .find(|p| p.id == token);
    Ok(Some(
        current
            .map(|p| Pending::Current(p.action))
            .unwrap_or(Pending::Unavailable),
    ))
}

#[cfg(target_os = "android")]
pub(crate) fn update(app: &tauri::AppHandle) {
    use tauri::Manager;
    if std::env::var("KINORA_TV").as_deref() != Ok("1") {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let enabled = state.settings.read().await.interface.tv_watch_next;
        if enabled && sync(&state).await.is_err() {
            tracing::warn!("TV home update unavailable");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_link_uses_the_frontend_action_shape() {
        let action = programs::Action::Library {
            id: 8,
            file: Some(12),
        };
        assert_eq!(
            json!(Pending::Current(action)),
            json!({"source":"library","id":8,"file":12})
        );
        assert_eq!(json!(Pending::Unavailable), json!({"source":"unavailable"}));
    }
}
