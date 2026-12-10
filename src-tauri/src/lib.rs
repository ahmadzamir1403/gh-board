pub mod auth;
pub mod commands;
pub mod db;
pub mod error;
pub mod github;
pub mod models;
pub mod sync;

use std::sync::Arc;

use tauri::Manager;
use tracing_subscriber::EnvFilter;

use crate::db::Database;
use crate::github::GitHubClient;
use crate::sync::SyncEngine;

/// Shared backend services managed by Tauri state and injected into IPC commands.
pub struct AppState {
    pub db: Database,
    pub github: GitHubClient,
    pub sync: Arc<SyncEngine>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();

    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
            let db_path = data_dir.join("gh-board.sqlite");

            let db = Database::open(&db_path)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
            let github = GitHubClient::new()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
            let sync = Arc::new(SyncEngine::new(db.clone(), github.clone()));

            app.manage(AppState {
                db,
                github,
                sync: sync.clone(),
            });

            sync.spawn_background_loop(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::auth::auth_status,
            commands::auth::auth_start_device_flow,
            commands::auth::auth_import_gh_cli,
            commands::auth::auth_set_pat,
            commands::auth::auth_logout,
            commands::auth::open_external_url,
            commands::drop_paste::drop_issue_link_at_cursor,
            commands::drop_paste::start_external_drag_watch,
            commands::drop_paste::stop_external_drag_watch,
            commands::board::get_board_snapshot,
            commands::issues::get_issue_detail,
            commands::board::list_available_repos,
            commands::board::list_available_projects,
            commands::board::set_sync_config,
            commands::issues::move_issue_column,
            commands::issues::pin_issue,
            commands::issues::unpin_issue,
            commands::issues::hide_issue,
            commands::issues::unhide_issue,
            commands::issues::mark_issue_comments_read,
            commands::issues::create_issue,
            commands::issues::update_issue,
            commands::issues::add_issue_comment,
            commands::issues::proxy_github_image,
            commands::issues::upload_issue_image,
            commands::board::trigger_manual_sync,
            commands::board::get_recently_closed_issues,
            commands::board::get_hidden_issues,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kanbit Tauri application");
}
