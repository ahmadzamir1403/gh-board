pub mod hybrid;
pub mod labels;
pub mod projects_v2;

use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::auth;
use crate::db::{outbox, queries, Database};
use crate::error::{AppError, AppResult, SyncError};
use crate::github::GitHubClient;
use crate::models::{
    AddCommentPayload, BoardColumn, CreateIssuePayload, Issue, IssueState, MoveStatusPayload,
    OutboxCompletedEvent, OutboxFailedEvent, Repository, SyncConfig, SyncMode, SyncReport,
    SyncState, SyncStatusEvent, UpdateIssuePayload,
};
use crate::sync::hybrid::HybridBackend;
use crate::sync::labels::LabelsBackend;
use crate::sync::projects_v2::ProjectsV2Backend;

/// Batch of remote entities returned by a `StatusBackend::fetch_items` poll.
#[derive(Debug, Clone, Default)]
pub struct SyncBatch {
    pub repositories: Vec<Repository>,
    pub issues: Vec<Issue>,
    pub next_cursor: Option<String>,
    pub synced_repos: usize,
}

/// Strategy trait abstracting GitHub status columns and item synchronization across
/// Projects v2, Label-based boards, and Hybrid mode.
#[async_trait]
pub trait StatusBackend: Send + Sync {
    async fn fetch_columns(&self) -> Result<Vec<BoardColumn>, SyncError>;
    async fn fetch_items(&self, cursor: Option<&str>) -> Result<SyncBatch, SyncError>;
    async fn move_item_status(
        &self,
        issue_id: &str,
        target_column: &BoardColumn,
    ) -> Result<(), SyncError>;
}

/// Orchestrates background polling, outbox delivery, rollback, and Tauri event emissions.
pub struct SyncEngine {
    db: Database,
    github: GitHubClient,
    status: Arc<RwLock<SyncStatusEvent>>,
    notify: Arc<Notify>,
}

impl SyncEngine {
    pub fn new(db: Database, github: GitHubClient) -> Self {
        Self {
            db,
            github,
            status: Arc::new(RwLock::new(SyncStatusEvent::default())),
            notify: Arc::new(Notify::new()),
        }
    }

    pub fn current_status(&self) -> SyncStatusEvent {
        self.status
            .read()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// Signals the background sync loop to wake up immediately (e.g. after enqueueing an outbox mutation).
    pub fn nudge(&self) {
        self.notify.notify_one();
    }

    fn set_and_emit_status(&self, app: Option<&AppHandle>, next: SyncStatusEvent) {
        if let Ok(mut guard) = self.status.write() {
            *guard = next.clone();
        }
        if let Some(handle) = app {
            let _ = handle.emit("sync:status", next);
        }
    }

    fn build_backend(&self, config: &SyncConfig, token: String) -> AppResult<Box<dyn StatusBackend>> {
        match config.mode {
            SyncMode::Labels => Ok(Box::new(LabelsBackend::new(
                self.db.clone(),
                self.github.clone(),
                token,
                config.tracked_repo_ids.clone(),
            ))),
            SyncMode::ProjectsV2 => {
                let project_id = config.active_project_id.clone().ok_or_else(|| {
                    AppError::Sync(
                        "Projects v2 mode requires an active_project_id in SyncConfig".to_string(),
                    )
                })?;
                Ok(Box::new(ProjectsV2Backend::new(
                    self.db.clone(),
                    self.github.clone(),
                    token,
                    project_id,
                )))
            }
            SyncMode::Hybrid => {
                let project_id = config.active_project_id.clone().ok_or_else(|| {
                    AppError::Sync(
                        "Hybrid mode requires an active_project_id in SyncConfig".to_string(),
                    )
                })?;
                Ok(Box::new(HybridBackend::new(
                    self.db.clone(),
                    self.github.clone(),
                    token,
                    project_id,
                    config.tracked_repo_ids.clone(),
                )))
            }
        }
    }

    /// Spawns the background polling + outbox worker on the Tokio runtime.
    pub fn spawn_background_loop(self: Arc<Self>, app: AppHandle) {
        if let Err(err) = self.db.with_conn(outbox::reset_in_flight_jobs) {
            warn!("Failed to reset stale in-flight outbox jobs on startup: {err}");
        }

        tauri::async_runtime::spawn(async move {
            loop {
                let poll_secs = self
                    .db
                    .with_conn(queries::load_sync_config)
                    .map(|c| c.poll_interval_secs.max(10))
                    .unwrap_or(45);

                tokio::select! {
                    _ = self.notify.notified() => {
                        // Small debounce so rapid mutations batch cleanly.
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if let Err(err) = self.process_outbox_only(Some(&app)).await {
                            warn!("Background outbox flush error: {err}");
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_secs(poll_secs)) => {
                        if auth::get_token().ok().flatten().is_some() {
                            if let Err(err) = self.run_sync_cycle(Some(&app)).await {
                                warn!("Scheduled background sync failed: {err}");
                            }
                        }
                    }
                }
            }
        });
    }

    /// Flushes queued optimistic mutations without running a full remote read poll.
    pub async fn process_outbox_only(&self, app: Option<&AppHandle>) -> AppResult<(usize, usize)> {
        let Some(token) = auth::get_token()? else {
            return Ok((0, 0));
        };
        let config = self.db.with_conn(queries::load_sync_config)?;
        let backend = self.build_backend(&config, token.clone())?;
        let (processed, failed) = self
            .drain_outbox(backend.as_ref(), &token, &config, app)
            .await?;

        if processed > 0 || failed > 0 {
            if let Some(handle) = app {
                let _ = handle.emit("board:updated", ());
            }
        }
        Ok((processed, failed))
    }

    /// Executes a complete sync pass: drains the outbox, pulls remote columns & items,
    /// updates SQLite, and emits `sync:status` + `board:updated`.
    pub async fn run_sync_cycle(&self, app: Option<&AppHandle>) -> AppResult<SyncReport> {
        let token = auth::get_token()?.ok_or_else(|| {
            AppError::Auth("Not authenticated with GitHub. Configure auth in Settings.".to_string())
        })?;

        let prev_status = self.current_status();
        self.set_and_emit_status(
            app,
            SyncStatusEvent {
                state: SyncState::Syncing,
                message: Some("Syncing repositories and project items".to_string()),
                last_synced_at: prev_status.last_synced_at,
                rate_limit_remaining: prev_status.rate_limit_remaining,
                rate_limit_total: prev_status.rate_limit_total,
            },
        );

        let result = self.run_sync_cycle_inner(token, app).await;
        match result {
            Ok(report) => {
                let rl = self.github.rate_limit();
                self.set_and_emit_status(
                    app,
                    SyncStatusEvent {
                        state: SyncState::Idle,
                        message: None,
                        last_synced_at: Some(report.synced_at.clone()),
                        rate_limit_remaining: rl.remaining,
                        rate_limit_total: rl.limit,
                    },
                );
                if let Some(handle) = app {
                    let _ = handle.emit("board:updated", ());
                }
                Ok(report)
            }
            Err(err) => {
                let rl = self.github.rate_limit();
                self.set_and_emit_status(
                    app,
                    SyncStatusEvent {
                        state: SyncState::Error,
                        message: Some(err.to_string()),
                        last_synced_at: self.current_status().last_synced_at,
                        rate_limit_remaining: rl.remaining,
                        rate_limit_total: rl.limit,
                    },
                );
                Err(err)
            }
        }
    }

    async fn run_sync_cycle_inner(
        &self,
        token: String,
        app: Option<&AppHandle>,
    ) -> AppResult<SyncReport> {
        let config = self.db.with_conn(queries::load_sync_config)?;
        let backend = self.build_backend(&config, token.clone())?;

        // 1. Deliver pending outbox mutations first so remote state reflects local changes.
        let (processed_outbox, failed_outbox) = self
            .drain_outbox(backend.as_ref(), &token, &config, app)
            .await?;

        // 2. Refresh board columns.
        let columns = backend.fetch_columns().await?;
        self.db.with_conn(|conn| {
            for col in &columns {
                queries::upsert_board_column(conn, col)?;
            }
            Ok(())
        })?;

        // 3. Delta-fetch remote issues.
        let cursor_key = config
            .active_project_id
            .as_deref()
            .map(|pid| format!("project_cursor:{pid}"));
        let cursor = match &cursor_key {
            Some(key) => self.db.with_conn(|conn| queries::get_setting(conn, key))?,
            None => None,
        };

        let batch = backend.fetch_items(cursor.as_deref()).await?;

        let updated_issues = batch.issues.len();
        let synced_repos = batch.synced_repos;

        self.db.with_conn(|conn| {
            queries::upsert_repositories_batch(conn, &batch.repositories)?;
            queries::upsert_issues_batch(conn, &batch.issues)?;
            if let (Some(ref key), Some(ref next_cursor)) = (&cursor_key, &batch.next_cursor) {
                queries::set_setting(conn, key, next_cursor)?;
            }
            Ok(())
        })?;

        // 4. Refresh cached open mention issue IDs (includes comment mentions via GitHub Search API).
        if let Ok(auth_state) = auth::auth_status(&self.db, &self.github).await {
            if let Some(username) = auth_state.username.filter(|u| !u.trim().is_empty()) {
                match self
                    .github
                    .search_mentioned_open_issue_ids(&token, &username)
                    .await
                {
                    Ok(mentioned_ids) => {
                        if let Err(err) = self
                            .db
                            .with_conn(|conn| queries::save_mentioned_issue_ids(conn, &mentioned_ids))
                        {
                            warn!("Failed to persist mentioned_issue_ids: {err}");
                        }
                    }
                    Err(err) => {
                        warn!("Mention search skipped for @{username}: {err}");
                    }
                }
            }
        }

        let synced_at = Utc::now().to_rfc3339();
        let rl = self.github.rate_limit();
        info!(
            "Sync completed: {} repos, {} issues updated, {} outbox processed, {} failed",
            synced_repos, updated_issues, processed_outbox, failed_outbox
        );

        Ok(SyncReport {
            repos_synced: synced_repos,
            issues_updated: updated_issues,
            outbox_processed: processed_outbox,
            rate_limit_remaining: rl.remaining,
            synced_at,
        })
    }

    async fn drain_outbox(
        &self,
        backend: &dyn StatusBackend,
        token: &str,
        config: &SyncConfig,
        app: Option<&AppHandle>,
    ) -> AppResult<(usize, usize)> {
        let mut processed = 0usize;
        let mut failed = 0usize;

        while let Some(job) = self.db.with_conn(outbox::claim_next_pending)? {
            let delivery = self
                .execute_outbox_job(&job, backend, token, config)
                .await;

            match delivery {
                Ok(completed_event) => {
                    self.db
                        .with_conn(|conn| outbox::mark_completed(conn, job.id))?;
                    processed += 1;
                    if let Some(handle) = app {
                        let _ = handle.emit("outbox:completed", completed_event);
                    }
                }
                Err(err) => {
                    failed += 1;
                    let permanent = is_permanent_error(&err);
                    let err_msg = err.to_string();
                    let outcome = self.db.with_conn(|conn| {
                        outbox::record_failure(conn, job.id, &err_msg, permanent)
                    })?;

                    if let outbox::FailureOutcome::Exhausted { job: exhausted_job } = outcome {
                        let rolled_back = self
                            .db
                            .with_conn(|conn| outbox::rollback_job(conn, &exhausted_job))
                            .unwrap_or(false);

                        if let Some(handle) = app {
                            let _ = handle.emit(
                                "outbox:failed",
                                OutboxFailedEvent {
                                    outbox_id: exhausted_job.id,
                                    action_type: exhausted_job.action_type,
                                    error: err_msg,
                                    rolled_back,
                                },
                            );
                        }
                    }
                }
            }
        }

        Ok((processed, failed))
    }

    async fn execute_outbox_job(
        &self,
        job: &outbox::OutboxJob,
        backend: &dyn StatusBackend,
        token: &str,
        config: &SyncConfig,
    ) -> AppResult<OutboxCompletedEvent> {
        match job.action_type.as_str() {
            outbox::ACTION_MOVE_STATUS => {
                let payload: MoveStatusPayload = serde_json::from_str(&job.payload_json)?;
                let target_col = self
                    .db
                    .with_conn(|conn| queries::get_column_by_id(conn, &payload.target_column_id))?;
                backend
                    .move_item_status(&payload.issue_id, &target_col)
                    .await?;

                let issue_meta = self
                    .db
                    .with_conn(|conn| queries::get_issue_by_id(conn, &payload.issue_id))
                    .ok();
                let issue_number = issue_meta.as_ref().map(|i| i.number);
                let repo_full_name = issue_meta.map(|i| i.repo_full_name);
                let summary = match issue_number {
                    Some(num) => format!("Moved #{num} to {}", target_col.name),
                    None => "Synced to GitHub".to_string(),
                };

                Ok(OutboxCompletedEvent {
                    outbox_id: job.id,
                    action_type: job.action_type.clone(),
                    issue_id: Some(payload.issue_id),
                    issue_number,
                    repo_full_name,
                    summary,
                })
            }
            outbox::ACTION_CREATE_ISSUE => {
                let payload: CreateIssuePayload = serde_json::from_str(&job.payload_json)?;
                let mut labels = payload.labels.clone();
                if let Some(ref col_id) = payload.column_id {
                    if let Ok(col) = self
                        .db
                        .with_conn(|conn| queries::get_column_by_id(conn, col_id))
                    {
                        if let Some(mapped) = col.mapped_label {
                            if !labels.iter().any(|l| l.eq_ignore_ascii_case(&mapped)) {
                                labels.push(mapped);
                            }
                        }
                    }
                }

                let created = self
                    .github
                    .create_issue(
                        token,
                        &payload.repo_full_name,
                        &payload.title,
                        &payload.body,
                        &labels,
                        &payload.assignees,
                    )
                    .await?;

                let mut domain_issue = created.into_domain(
                    &payload.repo_id,
                    &payload.repo_full_name,
                    payload.column_id.clone(),
                );

                // If running in Projects v2 or Hybrid mode, also add the new issue to the active project.
                if matches!(config.mode, SyncMode::ProjectsV2 | SyncMode::Hybrid) {
                    if let Some(ref project_id) = config.active_project_id {
                        let item_id = self
                            .github
                            .add_issue_to_project(token, project_id, &domain_issue.id)
                            .await?;
                        domain_issue.project_item_id = Some(item_id.clone());

                        if let Some(ref col_id) = payload.column_id {
                            if let (Ok(col), Ok(proj)) = (
                                self.db
                                    .with_conn(|conn| queries::get_column_by_id(conn, col_id)),
                                self.db
                                    .with_conn(|conn| queries::get_project_by_id(conn, project_id)),
                            ) {
                                if let Some(ref option_id) = col.project_option_id {
                                    let _ = self
                                        .github
                                        .update_project_item_status(
                                            token,
                                            project_id,
                                            &item_id,
                                            &proj.status_field_id,
                                            option_id,
                                        )
                                        .await;
                                }
                            }
                        }
                    }
                }

                self.db.with_conn(|conn| {
                    queries::replace_local_issue(conn, &payload.local_issue_id, &domain_issue)
                })?;

                let issue_number = domain_issue.number;
                Ok(OutboxCompletedEvent {
                    outbox_id: job.id,
                    action_type: job.action_type.clone(),
                    issue_id: Some(domain_issue.id),
                    issue_number: Some(issue_number),
                    repo_full_name: Some(domain_issue.repo_full_name),
                    summary: format!("Created #{issue_number}"),
                })
            }
            outbox::ACTION_UPDATE_ISSUE => {
                let payload: UpdateIssuePayload = serde_json::from_str(&job.payload_json)?;
                self.github
                    .patch_issue(
                        token,
                        &payload.repo_full_name,
                        payload.issue_number,
                        &payload.patch,
                    )
                    .await?;

                if let Some(ref target_col_id) = payload.patch.column_id {
                    let target_col = self
                        .db
                        .with_conn(|conn| queries::get_column_by_id(conn, target_col_id))?;
                    backend
                        .move_item_status(&payload.issue_id, &target_col)
                        .await?;
                }

                let num = payload.issue_number;
                let summary = match payload.patch.state {
                    Some(IssueState::Closed) => format!("Closed #{num}"),
                    Some(IssueState::Open) => format!("Reopened #{num}"),
                    None => format!("Updated #{num}"),
                };

                Ok(OutboxCompletedEvent {
                    outbox_id: job.id,
                    action_type: job.action_type.clone(),
                    issue_id: Some(payload.issue_id),
                    issue_number: Some(num),
                    repo_full_name: Some(payload.repo_full_name),
                    summary,
                })
            }
            outbox::ACTION_ADD_COMMENT => {
                let payload: AddCommentPayload = serde_json::from_str(&job.payload_json)?;
                let comment = self
                    .github
                    .post_comment(
                        token,
                        &payload.repo_full_name,
                        payload.issue_number,
                        &payload.body,
                    )
                    .await?;
                self.db.with_conn(|conn| {
                    if let Some(ref local_id) = payload.local_comment_id {
                        let _ = conn.execute(
                            "DELETE FROM issue_comments WHERE id = ?1",
                            [local_id],
                        );
                    }
                    queries::insert_issue_comment(conn, &payload.issue_id, &comment)
                })?;

                let num = payload.issue_number;
                Ok(OutboxCompletedEvent {
                    outbox_id: job.id,
                    action_type: job.action_type.clone(),
                    issue_id: Some(payload.issue_id),
                    issue_number: Some(num),
                    repo_full_name: Some(payload.repo_full_name),
                    summary: format!("Commented on #{num}"),
                })
            }
            unknown => Err(AppError::Sync(format!(
                "Unsupported outbox action_type: {unknown}"
            ))),
        }
    }
}

fn is_permanent_error(err: &AppError) -> bool {
    match err {
        AppError::GitHubApi { status, .. } => matches!(*status, 400 | 401 | 403 | 404 | 422),
        AppError::InvalidInput(_) | AppError::NotFound(_) | AppError::Auth(_) => true,
        _ => false,
    }
}
