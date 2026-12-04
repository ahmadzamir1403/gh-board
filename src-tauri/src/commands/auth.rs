use tauri::{AppHandle, Emitter, State};

use crate::auth;
use crate::error::AppResult;
use crate::models::{AuthState, DeviceCodePrompt};
use crate::AppState;

#[tauri::command]
pub async fn auth_status(state: State<'_, AppState>) -> AppResult<AuthState> {
    auth::auth_status(&state.db, &state.github).await
}

#[tauri::command]
pub async fn auth_start_device_flow(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<DeviceCodePrompt> {
    auth::start_device_flow(app, state.db.clone(), state.github.clone()).await
}

#[tauri::command]
pub async fn auth_import_gh_cli(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<AuthState> {
    let result = auth::import_gh_cli(&state.db, &state.github).await?;
    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(result)
}

#[tauri::command]
pub async fn auth_set_pat(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> AppResult<AuthState> {
    let result = auth::set_pat(&state.db, &state.github, &token).await?;
    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(result)
}

#[tauri::command]
pub async fn auth_logout(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    auth::logout(&state.db)?;
    let _ = app.emit("board:updated", ());
    Ok(())
}
