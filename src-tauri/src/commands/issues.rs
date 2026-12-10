use chrono::Utc;
use tauri::{AppHandle, Emitter, State};
use tracing::warn;
use uuid::Uuid;

use crate::auth;
use crate::db::{outbox, queries};
use crate::error::{AppError, AppResult};
use crate::models::{
    AddCommentPayload, CreateIssueInput, CreateIssuePayload, Issue, IssueComment, IssueDetail,
    IssuePatch, MoveStatusPayload,
};
use crate::AppState;

#[tauri::command]
pub async fn get_issue_detail(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<IssueDetail> {
    let mut detail = state
        .db
        .with_conn(|conn| queries::get_issue_detail(conn, &issue_id))?;

    let mut read_state_changed = state
        .db
        .with_conn(|conn| queries::mark_issue_comments_read(conn, &issue_id, None))
        .unwrap_or(false);

    // Lazily enrich comments, sub-issues, and linked PRs from GitHub when authenticated.
    if detail.issue.number > 0 {
        if let Ok(Some(token)) = auth::get_token() {
            let full_name = detail.issue.repo_full_name.clone();
            let number = detail.issue.number;

            if let Ok(remote_comments) = state
                .github
                .fetch_issue_comments(&token, &full_name, number)
                .await
            {
                let fetched_count = remote_comments.len() as u32;
                let _ = state.db.with_conn(|conn| {
                    queries::upsert_issue_comments(conn, &issue_id, &remote_comments)?;
                    if queries::mark_issue_comments_read(conn, &issue_id, Some(fetched_count))? {
                        read_state_changed = true;
                    }
                    Ok(())
                });
                detail.comments = remote_comments;
                detail.issue.comments_count = detail.issue.comments_count.max(fetched_count);
            }

            if let Some((owner, repo_name)) = full_name.split_once('/') {
                match state
                    .github
                    .fetch_issue_relations(&token, owner, repo_name, number)
                    .await
                {
                    Ok((sub_issues, linked_prs)) => {
                        if !sub_issues.is_empty() {
                            detail.issue.sub_issues = sub_issues;
                        }
                        if !linked_prs.is_empty() {
                            detail.issue.linked_prs = linked_prs;
                            let _ = state.db.with_conn(|conn| {
                                queries::update_issue_linked_prs(
                                    conn,
                                    &issue_id,
                                    &detail.issue.linked_prs,
                                )
                            });
                        }
                    }
                    Err(err) => {
                        warn!("Lazy issue relation enrichment skipped for {full_name}#{number}: {err}");
                    }
                }
            }
        }
    }

    detail.issue.new_comments_count = 0;
    detail.issue.has_new_comments = false;
    if read_state_changed {
        let _ = app.emit("board:updated", ());
    }

    Ok(detail)
}

#[tauri::command]
pub async fn move_issue_column(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
    target_column_id: String,
) -> AppResult<()> {
    state.db.with_conn(|conn| {
        let (previous_column_id, previous_labels) =
            queries::move_issue_column(conn, &issue_id, &target_column_id)?;
        outbox::enqueue(
            conn,
            outbox::ACTION_MOVE_STATUS,
            &MoveStatusPayload {
                issue_id: issue_id.clone(),
                previous_column_id,
                previous_labels: Some(previous_labels),
                target_column_id: target_column_id.clone(),
            },
        )?;
        Ok(())
    })?;

    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn pin_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<()> {
    state
        .db
        .with_conn(|conn| queries::pin_issue(conn, &issue_id))?;
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn unpin_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<()> {
    state
        .db
        .with_conn(|conn| queries::unpin_issue(conn, &issue_id))?;
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn hide_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<()> {
    state
        .db
        .with_conn(|conn| queries::hide_issue(conn, &issue_id))?;
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn unhide_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<()> {
    state
        .db
        .with_conn(|conn| queries::unhide_issue(conn, &issue_id))?;
    let _ = app.emit("board:updated", ());
    Ok(())
}

#[tauri::command]
pub async fn mark_issue_comments_read(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
) -> AppResult<()> {
    let changed = state
        .db
        .with_conn(|conn| queries::mark_issue_comments_read(conn, &issue_id, None))?;
    if changed {
        let _ = app.emit("board:updated", ());
    }
    Ok(())
}

#[tauri::command]
pub async fn create_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateIssueInput,
) -> AppResult<Issue> {
    let author = auth::auth_status(&state.db, &state.github)
        .await
        .ok()
        .and_then(|a| a.username);

    let created = state.db.with_conn(|conn| {
        let local_issue = queries::create_issue_local(conn, &input, author.as_deref())?;
        outbox::enqueue(
            conn,
            outbox::ACTION_CREATE_ISSUE,
            &CreateIssuePayload {
                local_issue_id: local_issue.id.clone(),
                repo_id: local_issue.repo_id.clone(),
                repo_full_name: local_issue.repo_full_name.clone(),
                title: local_issue.title.clone(),
                body: local_issue.body.clone(),
                column_id: local_issue.column_id.clone(),
                labels: input.labels.clone(),
                assignees: input.assignees.clone(),
            },
        )?;
        Ok(local_issue)
    })?;

    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(created)
}

#[tauri::command]
pub async fn update_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
    patch: IssuePatch,
) -> AppResult<Issue> {
    let updated = state.db.with_conn(|conn| {
        let (issue, rollback_payload) = queries::update_issue_local(conn, &issue_id, &patch)?;
        outbox::enqueue(conn, outbox::ACTION_UPDATE_ISSUE, &rollback_payload)?;
        Ok(issue)
    })?;

    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(updated)
}

#[tauri::command]
pub async fn add_issue_comment(
    app: AppHandle,
    state: State<'_, AppState>,
    issue_id: String,
    body: String,
) -> AppResult<IssueComment> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Comment body cannot be empty".to_string(),
        ));
    }

    let auth_state = auth::auth_status(&state.db, &state.github)
        .await
        .unwrap_or_default();

    let now = Utc::now().to_rfc3339();
    let optimistic_comment = IssueComment {
        id: format!("local-comment-{}", Uuid::new_v4()),
        author_login: auth_state
            .username
            .unwrap_or_else(|| "local-user".to_string()),
        author_avatar_url: auth_state.avatar_url,
        body: trimmed.to_string(),
        created_at: now.clone(),
        updated_at: now,
    };

    state.db.with_conn(|conn| {
        let issue = queries::get_issue_by_id(conn, &issue_id)?;
        queries::insert_issue_comment(conn, &issue_id, &optimistic_comment)?;
        outbox::enqueue(
            conn,
            outbox::ACTION_ADD_COMMENT,
            &AddCommentPayload {
                local_comment_id: Some(optimistic_comment.id.clone()),
                issue_id: issue.id,
                repo_full_name: issue.repo_full_name,
                issue_number: issue.number,
                body: trimmed.to_string(),
            },
        )?;
        Ok(())
    })?;

    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(optimistic_comment)
}

#[tauri::command]
pub async fn proxy_github_image(state: State<'_, AppState>, url: String) -> AppResult<String> {
    let token = auth::get_token().ok().flatten();
    state
        .github
        .proxy_github_image(token.as_deref(), &url)
        .await
}

#[tauri::command]
pub async fn upload_issue_image(
    state: State<'_, AppState>,
    repo_full_name: String,
    filename: String,
    data_base64: String,
) -> AppResult<String> {
    let token = auth::get_token()?.ok_or_else(|| {
        AppError::Auth("Sign in to GitHub before uploading images.".to_string())
    })?;
    state
        .github
        .upload_issue_image(&token, &repo_full_name, &filename, &data_base64)
        .await
}
