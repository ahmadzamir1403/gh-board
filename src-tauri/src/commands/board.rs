use tauri::{AppHandle, Emitter, State};
use tracing::warn;

use crate::auth;
use crate::db::queries;
use crate::error::AppResult;
use crate::models::{
    BoardFilter, BoardSnapshot, ProjectV2Summary, Repository, SyncConfig, SyncReport,
};
use crate::AppState;

#[tauri::command]
pub async fn get_board_snapshot(
    state: State<'_, AppState>,
    filter: BoardFilter,
) -> AppResult<BoardSnapshot> {
    let auth_state = auth::auth_status(&state.db, &state.github)
        .await
        .unwrap_or_default();
    let sync_status = state.sync.current_status();

    state.db.with_conn(|conn| {
        queries::get_board_snapshot(conn, &filter, sync_status, auth_state.username)
    })
}

#[tauri::command]
pub async fn list_available_repos(state: State<'_, AppState>) -> AppResult<Vec<Repository>> {
    if let Some(token) = auth::get_token()? {
        match state.github.list_user_repos(&token).await {
            Ok(remote_repos) => {
                state.db.with_conn(|conn| {
                    for repo in &remote_repos {
                        queries::upsert_repository(conn, repo, None)?;
                    }
                    Ok(())
                })?;
                return state.db.with_conn(|conn| queries::list_repositories(conn, true));
            }
            Err(err) => {
                warn!("Failed to fetch live repos from GitHub, falling back to cache: {err}");
            }
        }
    }

    state.db.with_conn(|conn| queries::list_repositories(conn, true))
}

#[tauri::command]
pub async fn list_available_projects(
    state: State<'_, AppState>,
) -> AppResult<Vec<ProjectV2Summary>> {
    if let Some(token) = auth::get_token()? {
        match state.github.fetch_viewer_projects(&token).await {
            Ok(remote_projects) => {
                let config = state.db.with_conn(queries::load_sync_config)?;
                state.db.with_conn(|conn| {
                    for mut proj in remote_projects {
                        proj.is_active =
                            config.active_project_id.as_deref() == Some(proj.id.as_str());
                        queries::upsert_project(conn, &proj)?;
                    }
                    Ok(())
                })?;
                return state.db.with_conn(queries::list_projects);
            }
            Err(err) => {
                warn!("Failed to fetch live Projects v2 from GitHub, falling back to cache: {err}");
            }
        }
    }

    state.db.with_conn(queries::list_projects)
}

#[tauri::command]
pub async fn set_sync_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: SyncConfig,
) -> AppResult<()> {
    state
        .db
        .with_conn(|conn| queries::save_sync_config(conn, &config))?;
    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn trigger_manual_sync(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<SyncReport> {
    state.sync.run_sync_cycle(Some(&app)).await
}
