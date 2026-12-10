use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::db::migrations::DEFAULT_LABEL_BOARD_ID;
use crate::db::outbox;
use crate::error::{AppError, AppResult};
use crate::models::{
    BoardColumn, BoardFilter, BoardSnapshot, CreateIssueInput, Issue, IssueComment, IssueDetail,
    IssueLabel, IssuePatch, IssueState, LinkedPr, ProjectV2Summary, QuickView, Repository,
    SubIssueRef, SyncConfig, SyncMode, SyncStatusEvent, UpdateIssuePayload, UserRef, ViewCounts,
};

const SYNC_CONFIG_KEY: &str = "sync_config";
pub const MENTIONED_ISSUE_IDS_KEY: &str = "mentioned_issue_ids";

// ---------------------------------------------------------------------------
// App Settings (Key-Value)
// ---------------------------------------------------------------------------

pub fn get_setting(conn: &Connection, key: &str) -> AppResult<Option<String>> {
    let val = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(val)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> AppResult<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, value, now],
    )?;
    Ok(())
}

pub fn delete_setting(conn: &Connection, key: &str) -> AppResult<()> {
    conn.execute("DELETE FROM app_settings WHERE key = ?1", [key])?;
    Ok(())
}

pub fn load_sync_config(conn: &Connection) -> AppResult<SyncConfig> {
    match get_setting(conn, SYNC_CONFIG_KEY)? {
        Some(raw) => Ok(serde_json::from_str(&raw)?),
        None => Ok(SyncConfig::default()),
    }
}

pub fn load_mentioned_issue_ids(conn: &Connection) -> HashSet<String> {
    match get_setting(conn, MENTIONED_ISSUE_IDS_KEY) {
        Ok(Some(raw)) => serde_json::from_str::<Vec<String>>(&raw)
            .unwrap_or_default()
            .into_iter()
            .collect(),
        _ => HashSet::new(),
    }
}

pub fn save_mentioned_issue_ids(conn: &Connection, ids: &[String]) -> AppResult<()> {
    let json = serde_json::to_string(ids)?;
    set_setting(conn, MENTIONED_ISSUE_IDS_KEY, &json)
}

pub fn save_sync_config(conn: &Connection, config: &SyncConfig) -> AppResult<()> {
    let json = serde_json::to_string(config)?;
    set_setting(conn, SYNC_CONFIG_KEY, &json)?;

    // Keep projects_v2.is_active aligned with config.active_project_id.
    conn.execute("UPDATE projects_v2 SET is_active = 0", [])?;
    if let Some(ref active_id) = config.active_project_id {
        conn.execute(
            "UPDATE projects_v2 SET is_active = 1 WHERE id = ?1",
            [active_id],
        )?;
    }

    // Keep repositories.is_hidden aligned with tracked_repo_ids when explicitly configured.
    if !config.tracked_repo_ids.is_empty() {
        conn.execute("UPDATE repositories SET is_hidden = 1", [])?;
        for repo_id in &config.tracked_repo_ids {
            conn.execute(
                "UPDATE repositories SET is_hidden = 0 WHERE id = ?1",
                [repo_id],
            )?;
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Repositories
// ---------------------------------------------------------------------------

pub fn upsert_repository(
    conn: &Connection,
    repo: &Repository,
    etag: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO repositories (id, owner, name, full_name, is_hidden, etag, last_synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            owner = excluded.owner,
            name = excluded.name,
            full_name = excluded.full_name,
            etag = COALESCE(excluded.etag, repositories.etag),
            last_synced_at = COALESCE(excluded.last_synced_at, repositories.last_synced_at)",
        params![
            repo.id,
            repo.owner,
            repo.name,
            repo.full_name,
            if repo.is_hidden { 1 } else { 0 },
            etag,
            repo.last_synced_at,
        ],
    )?;
    Ok(())
}

/// Batch-upserts repositories inside a single `BEGIN IMMEDIATE` SQLite transaction.
pub fn upsert_repositories_batch(conn: &Connection, repos: &[Repository]) -> AppResult<()> {
    if repos.is_empty() {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    for repo in repos {
        upsert_repository(&tx, repo, None)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn set_repository_hidden(conn: &Connection, repo_id: &str, hidden: bool) -> AppResult<()> {
    conn.execute(
        "UPDATE repositories SET is_hidden = ?1 WHERE id = ?2",
        params![if hidden { 1 } else { 0 }, repo_id],
    )?;
    Ok(())
}

pub fn get_repository_etag(conn: &Connection, repo_id: &str) -> AppResult<Option<String>> {
    let etag = conn
        .query_row(
            "SELECT etag FROM repositories WHERE id = ?1",
            [repo_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    Ok(etag)
}

pub fn update_repository_sync_meta(
    conn: &Connection,
    repo_id: &str,
    etag: Option<&str>,
    last_synced_at: &str,
) -> AppResult<()> {
    conn.execute(
        "UPDATE repositories
         SET etag = COALESCE(?1, etag), last_synced_at = ?2
         WHERE id = ?3",
        params![etag, last_synced_at, repo_id],
    )?;
    Ok(())
}

pub fn get_repository_by_id(conn: &Connection, repo_id: &str) -> AppResult<Repository> {
    conn.query_row(
        "SELECT r.id, r.owner, r.name, r.full_name, r.is_hidden, r.last_synced_at,
                (SELECT COUNT(*) FROM issues i WHERE i.repo_id = r.id AND i.state = 'OPEN')
         FROM repositories r
         WHERE r.id = ?1",
        [repo_id],
        |row| {
            Ok(Repository {
                id: row.get(0)?,
                owner: row.get(1)?,
                name: row.get(2)?,
                full_name: row.get(3)?,
                is_hidden: row.get::<_, i64>(4)? != 0,
                last_synced_at: row.get(5)?,
                open_issue_count: row.get::<_, u32>(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound(format!("Repository {repo_id}")))
}

pub fn list_repositories(conn: &Connection, include_hidden: bool) -> AppResult<Vec<Repository>> {
    let sql = if include_hidden {
        "SELECT r.id, r.owner, r.name, r.full_name, r.is_hidden, r.last_synced_at,
                (SELECT COUNT(*) FROM issues i WHERE i.repo_id = r.id AND i.state = 'OPEN'
                    AND NOT EXISTS (SELECT 1 FROM hidden_issues h WHERE h.issue_id = i.id))
         FROM repositories r
         ORDER BY r.owner ASC, r.name ASC"
    } else {
        "SELECT r.id, r.owner, r.name, r.full_name, r.is_hidden, r.last_synced_at,
                (SELECT COUNT(*) FROM issues i WHERE i.repo_id = r.id AND i.state = 'OPEN'
                    AND NOT EXISTS (SELECT 1 FROM hidden_issues h WHERE h.issue_id = i.id))
         FROM repositories r
         WHERE r.is_hidden = 0
         ORDER BY r.owner ASC, r.name ASC"
    };

    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        Ok(Repository {
            id: row.get(0)?,
            owner: row.get(1)?,
            name: row.get(2)?,
            full_name: row.get(3)?,
            is_hidden: row.get::<_, i64>(4)? != 0,
            last_synced_at: row.get(5)?,
            open_issue_count: row.get::<_, u32>(6)?,
        })
    })?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn mark_missing_open_issues_closed(
    conn: &Connection,
    repo_id: &str,
    open_issue_ids: &[String],
) -> AppResult<usize> {
    let mut stmt = conn.prepare(
        "SELECT id FROM issues WHERE repo_id = ?1 AND state = 'OPEN' AND id NOT LIKE 'local-%'",
    )?;
    let existing_ids: Vec<String> = stmt
        .query_map([repo_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;

    let open_set: HashSet<&str> = open_issue_ids.iter().map(String::as_str).collect();
    let pending_mutations = outbox::pending_issue_mutations(conn)?;

    let mut closed_count = 0usize;
    for id in existing_ids {
        if !open_set.contains(id.as_str()) && !pending_mutations.contains(&id) {
            closed_count += conn.execute(
                "UPDATE issues SET state = 'CLOSED' WHERE id = ?1",
                [&id],
            )?;
        }
    }
    Ok(closed_count)
}

// ---------------------------------------------------------------------------
// Projects v2 & Columns
// ---------------------------------------------------------------------------

pub fn upsert_project(conn: &Connection, project: &ProjectV2Summary) -> AppResult<()> {
    conn.execute(
        "INSERT INTO projects_v2 (id, owner, number, title, status_field_id, is_active)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            owner = excluded.owner,
            number = excluded.number,
            title = excluded.title,
            status_field_id = excluded.status_field_id",
        params![
            project.id,
            project.owner,
            project.number,
            project.title,
            project.status_field_id,
            if project.is_active { 1 } else { 0 },
        ],
    )?;
    Ok(())
}

pub fn get_project_by_id(conn: &Connection, project_id: &str) -> AppResult<ProjectV2Summary> {
    conn.query_row(
        "SELECT id, owner, number, title, status_field_id, is_active
         FROM projects_v2
         WHERE id = ?1",
        [project_id],
        |row| {
            Ok(ProjectV2Summary {
                id: row.get(0)?,
                owner: row.get(1)?,
                number: row.get(2)?,
                title: row.get(3)?,
                status_field_id: row.get(4)?,
                is_active: row.get::<_, i64>(5)? != 0,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound(format!("Project {project_id}")))
}

pub fn list_projects(conn: &Connection) -> AppResult<Vec<ProjectV2Summary>> {
    let mut stmt = conn.prepare(
        "SELECT id, owner, number, title, status_field_id, is_active
         FROM projects_v2
         ORDER BY owner ASC, number ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(ProjectV2Summary {
            id: row.get(0)?,
            owner: row.get(1)?,
            number: row.get(2)?,
            title: row.get(3)?,
            status_field_id: row.get(4)?,
            is_active: row.get::<_, i64>(5)? != 0,
        })
    })?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn upsert_board_column(conn: &Connection, column: &BoardColumn) -> AppResult<()> {
    conn.execute(
        "INSERT INTO board_columns (id, board_id, name, position, project_option_id, mapped_label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            board_id = excluded.board_id,
            name = excluded.name,
            position = excluded.position,
            project_option_id = excluded.project_option_id,
            mapped_label = excluded.mapped_label",
        params![
            column.id,
            column.board_id,
            column.name,
            column.position,
            column.project_option_id,
            column.mapped_label,
        ],
    )?;
    Ok(())
}

pub fn get_column_by_id(conn: &Connection, column_id: &str) -> AppResult<BoardColumn> {
    conn.query_row(
        "SELECT id, board_id, name, position, project_option_id, mapped_label
         FROM board_columns
         WHERE id = ?1",
        [column_id],
        |row| {
            Ok(BoardColumn {
                id: row.get(0)?,
                board_id: row.get(1)?,
                name: row.get(2)?,
                position: row.get(3)?,
                project_option_id: row.get(4)?,
                mapped_label: row.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound(format!("Board column {column_id}")))
}

pub fn list_columns_for_board(conn: &Connection, board_id: &str) -> AppResult<Vec<BoardColumn>> {
    let mut stmt = conn.prepare(
        "SELECT id, board_id, name, position, project_option_id, mapped_label
         FROM board_columns
         WHERE board_id = ?1
         ORDER BY position ASC",
    )?;
    let rows = stmt.query_map([board_id], |row| {
        Ok(BoardColumn {
            id: row.get(0)?,
            board_id: row.get(1)?,
            name: row.get(2)?,
            position: row.get(3)?,
            project_option_id: row.get(4)?,
            mapped_label: row.get(5)?,
        })
    })?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn active_board_id(config: &SyncConfig) -> &str {
    match config.mode {
        SyncMode::ProjectsV2 | SyncMode::Hybrid => config
            .active_project_id
            .as_deref()
            .unwrap_or(DEFAULT_LABEL_BOARD_ID),
        SyncMode::Labels => DEFAULT_LABEL_BOARD_ID,
    }
}

// ---------------------------------------------------------------------------
// Issues & Board Snapshot
// ---------------------------------------------------------------------------

pub fn upsert_issue(conn: &Connection, issue: &Issue) -> AppResult<()> {
    upsert_issue_with_protection(conn, issue, false)
}

fn upsert_issue_with_protection(
    conn: &Connection,
    issue: &Issue,
    preserve_local_status: bool,
) -> AppResult<()> {
    let assignees_json = serde_json::to_string(&issue.assignees)?;
    let labels_json = serde_json::to_string(&issue.labels)?;
    let linked_prs_json = serde_json::to_string(&issue.linked_prs)?;

    let sql = if preserve_local_status {
        "INSERT INTO issues (
            id, repo_id, number, title, body, state, column_id, project_item_id,
            parent_issue_id, author_login, assignees_json, labels_json, linked_prs_json,
            html_url, created_at, updated_at, comments_count, seen_comments_count
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17)
        ON CONFLICT(id) DO UPDATE SET
            title = issues.title,
            body = issues.body,
            state = issues.state,
            column_id = issues.column_id,
            project_item_id = COALESCE(excluded.project_item_id, issues.project_item_id),
            parent_issue_id = COALESCE(excluded.parent_issue_id, issues.parent_issue_id),
            author_login = COALESCE(excluded.author_login, issues.author_login),
            assignees_json = issues.assignees_json,
            labels_json = issues.labels_json,
            linked_prs_json = CASE
                WHEN excluded.linked_prs_json = '[]' AND issues.linked_prs_json != '[]'
                THEN issues.linked_prs_json
                ELSE excluded.linked_prs_json
            END,
            html_url = excluded.html_url,
            updated_at = excluded.updated_at,
            comments_count = excluded.comments_count,
            seen_comments_count = CASE
                WHEN issues.seen_comments_count IS NULL THEN excluded.comments_count
                WHEN excluded.comments_count < issues.seen_comments_count THEN excluded.comments_count
                ELSE issues.seen_comments_count
            END"
    } else {
        "INSERT INTO issues (
            id, repo_id, number, title, body, state, column_id, project_item_id,
            parent_issue_id, author_login, assignees_json, labels_json, linked_prs_json,
            html_url, created_at, updated_at, comments_count, seen_comments_count
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17)
        ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            body = excluded.body,
            state = excluded.state,
            column_id = COALESCE(excluded.column_id, issues.column_id),
            project_item_id = COALESCE(excluded.project_item_id, issues.project_item_id),
            parent_issue_id = COALESCE(excluded.parent_issue_id, issues.parent_issue_id),
            author_login = COALESCE(excluded.author_login, issues.author_login),
            assignees_json = excluded.assignees_json,
            labels_json = excluded.labels_json,
            linked_prs_json = CASE
                WHEN excluded.linked_prs_json = '[]' AND issues.linked_prs_json != '[]'
                THEN issues.linked_prs_json
                ELSE excluded.linked_prs_json
            END,
            html_url = excluded.html_url,
            updated_at = excluded.updated_at,
            comments_count = excluded.comments_count,
            seen_comments_count = CASE
                WHEN issues.seen_comments_count IS NULL THEN excluded.comments_count
                WHEN excluded.comments_count < issues.seen_comments_count THEN excluded.comments_count
                ELSE issues.seen_comments_count
            END"
    };

    conn.execute(
        sql,
        params![
            issue.id,
            issue.repo_id,
            issue.number,
            issue.title,
            issue.body,
            issue.state.as_str(),
            issue.column_id,
            issue.project_item_id,
            issue.parent_issue_id,
            issue.author_login,
            assignees_json,
            labels_json,
            linked_prs_json,
            issue.html_url,
            issue.created_at,
            issue.updated_at,
            issue.comments_count,
        ],
    )?;
    Ok(())
}

/// Updates only `linked_prs_json` for an issue so lazy relation enrichment never clobbers
/// concurrent local mutations (`title`, `body`, `state`, `column_id`, `labels`, `assignees`).
pub fn update_issue_linked_prs(
    conn: &Connection,
    issue_id: &str,
    linked_prs: &[LinkedPr],
) -> AppResult<()> {
    let linked_prs_json = serde_json::to_string(linked_prs)?;
    conn.execute(
        "UPDATE issues SET linked_prs_json = ?1 WHERE id = ?2",
        params![linked_prs_json, issue_id],
    )?;
    Ok(())
}

/// Batch-upserts remote issues inside a single `BEGIN IMMEDIATE` transaction while enforcing
/// `PendingOutboxDominatesRemotePoll`: issues with a `PENDING` or `IN_FLIGHT` `MOVE_STATUS` or
/// `UPDATE_ISSUE` outbox job keep their local `title`, `body`, `state`, `column_id`,
/// `assignees_json`, and `labels_json`.
pub fn upsert_issues_batch(conn: &Connection, issues: &[Issue]) -> AppResult<()> {
    if issues.is_empty() {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let protected_ids = outbox::pending_issue_mutations(&tx)?;
    for issue in issues {
        let protected = protected_ids.contains(&issue.id);
        upsert_issue_with_protection(&tx, issue, protected)?;
    }
    tx.commit()?;
    Ok(())
}

/// Returns cached closed issues for the requested repositories ordered by `updated_at` desc.
pub fn list_closed_issues_for_repos(
    conn: &Connection,
    repo_ids: &[String],
    limit: usize,
) -> AppResult<Vec<Issue>> {
    if repo_ids.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let repo_set: HashSet<&str> = repo_ids.iter().map(String::as_str).collect();
    let mut stmt = conn.prepare(
        "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                i.assignees_json, i.labels_json, i.linked_prs_json,
                i.html_url, i.created_at, i.updated_at,
                EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id),
                EXISTS(SELECT 1 FROM hidden_issues h WHERE h.issue_id = i.id),
                i.comments_count, i.seen_comments_count
         FROM issues i
         INNER JOIN repositories r ON r.id = i.repo_id
         WHERE i.state = 'CLOSED'
         ORDER BY i.updated_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RawIssueRow {
            id: row.get(0)?,
            repo_id: row.get(1)?,
            repo_full_name: row.get(2)?,
            number: row.get(3)?,
            title: row.get(4)?,
            body: row.get(5)?,
            state: row.get(6)?,
            column_id: row.get(7)?,
            project_item_id: row.get(8)?,
            parent_issue_id: row.get(9)?,
            author_login: row.get(10)?,
            assignees_json: row.get(11)?,
            labels_json: row.get(12)?,
            linked_prs_json: row.get(13)?,
            html_url: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
            is_pinned: row.get::<_, i64>(17)? != 0,
            is_hidden: row.get::<_, i64>(18)? != 0,
            comments_count: row.get::<_, u32>(19)?,
            seen_comments_count: row.get::<_, Option<u32>>(20)?,
        })
    })?;

    let mut out = Vec::new();
    for item in rows {
        let raw = item?;
        if repo_set.contains(raw.repo_id.as_str()) {
            out.push(raw_row_to_issue(raw, Vec::new()));
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

/// Replaces a temporary optimistic local issue with the real GitHub issue after `CREATE_ISSUE` syncs.
pub fn replace_local_issue(
    conn: &Connection,
    local_issue_id: &str,
    remote_issue: &Issue,
) -> AppResult<()> {
    let was_pinned: Option<(i32, String)> = conn
        .query_row(
            "SELECT position, pinned_at FROM pinned_items WHERE issue_id = ?1",
            [local_issue_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let was_hidden: Option<String> = conn
        .query_row(
            "SELECT hidden_at FROM hidden_issues WHERE issue_id = ?1",
            [local_issue_id],
            |row| row.get(0),
        )
        .optional()?;

    conn.execute("DELETE FROM issues WHERE id = ?1", [local_issue_id])?;
    upsert_issue(conn, remote_issue)?;

    if let Some((pos, pinned_at)) = was_pinned {
        conn.execute(
            "INSERT OR REPLACE INTO pinned_items (issue_id, position, pinned_at) VALUES (?1, ?2, ?3)",
            params![remote_issue.id, pos, pinned_at],
        )?;
    }
    if let Some(hidden_at) = was_hidden {
        conn.execute(
            "INSERT OR REPLACE INTO hidden_issues (issue_id, hidden_at) VALUES (?1, ?2)",
            params![remote_issue.id, hidden_at],
        )?;
    }
    Ok(())
}

struct RawIssueRow {
    id: String,
    repo_id: String,
    repo_full_name: String,
    number: i64,
    title: String,
    body: String,
    state: String,
    column_id: Option<String>,
    project_item_id: Option<String>,
    parent_issue_id: Option<String>,
    author_login: Option<String>,
    assignees_json: String,
    labels_json: String,
    linked_prs_json: String,
    html_url: String,
    created_at: String,
    updated_at: String,
    is_pinned: bool,
    is_hidden: bool,
    comments_count: u32,
    seen_comments_count: Option<u32>,
}

fn raw_row_to_issue(raw: RawIssueRow, sub_issues: Vec<SubIssueRef>) -> Issue {
    let assignees: Vec<UserRef> = serde_json::from_str(&raw.assignees_json).unwrap_or_default();
    let labels: Vec<IssueLabel> = serde_json::from_str(&raw.labels_json).unwrap_or_default();
    let linked_prs: Vec<LinkedPr> = serde_json::from_str(&raw.linked_prs_json).unwrap_or_default();
    let seen = raw.seen_comments_count.unwrap_or(raw.comments_count);
    let new_comments_count = raw.comments_count.saturating_sub(seen);

    Issue {
        id: raw.id,
        repo_id: raw.repo_id,
        repo_full_name: raw.repo_full_name,
        number: raw.number,
        title: raw.title,
        body: raw.body,
        state: IssueState::from_db(&raw.state),
        column_id: raw.column_id,
        project_item_id: raw.project_item_id,
        parent_issue_id: raw.parent_issue_id,
        author_login: raw.author_login,
        assignees,
        labels,
        linked_prs,
        sub_issues,
        html_url: raw.html_url,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        is_pinned: raw.is_pinned,
        is_hidden: raw.is_hidden,
        comments_count: raw.comments_count,
        new_comments_count,
        has_new_comments: new_comments_count > 0,
    }
}

pub fn get_issue_by_id(conn: &Connection, issue_id: &str) -> AppResult<Issue> {
    let raw = conn
        .query_row(
            "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                    i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                    i.assignees_json, i.labels_json, i.linked_prs_json,
                    i.html_url, i.created_at, i.updated_at,
                    EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id),
                    EXISTS(SELECT 1 FROM hidden_issues h WHERE h.issue_id = i.id),
                    i.comments_count, i.seen_comments_count
             FROM issues i
             INNER JOIN repositories r ON r.id = i.repo_id
             WHERE i.id = ?1",
            [issue_id],
            |row| {
                Ok(RawIssueRow {
                    id: row.get(0)?,
                    repo_id: row.get(1)?,
                    repo_full_name: row.get(2)?,
                    number: row.get(3)?,
                    title: row.get(4)?,
                    body: row.get(5)?,
                    state: row.get(6)?,
                    column_id: row.get(7)?,
                    project_item_id: row.get(8)?,
                    parent_issue_id: row.get(9)?,
                    author_login: row.get(10)?,
                    assignees_json: row.get(11)?,
                    labels_json: row.get(12)?,
                    linked_prs_json: row.get(13)?,
                    html_url: row.get(14)?,
                    created_at: row.get(15)?,
                    updated_at: row.get(16)?,
                    is_pinned: row.get::<_, i64>(17)? != 0,
                    is_hidden: row.get::<_, i64>(18)? != 0,
                    comments_count: row.get::<_, u32>(19)?,
                    seen_comments_count: row.get::<_, Option<u32>>(20)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("Issue {issue_id}")))?;

    let mut sub_stmt = conn.prepare(
        "SELECT id, number, title, state, html_url
         FROM issues
         WHERE parent_issue_id = ?1
         ORDER BY number ASC",
    )?;
    let sub_rows = sub_stmt.query_map([issue_id], |row| {
        let state_str: String = row.get(3)?;
        Ok(SubIssueRef {
            id: row.get(0)?,
            number: row.get(1)?,
            title: row.get(2)?,
            state: IssueState::from_db(&state_str),
            html_url: row.get(4)?,
        })
    })?;
    let mut sub_issues = Vec::new();
    for s in sub_rows {
        sub_issues.push(s?);
    }

    Ok(raw_row_to_issue(raw, sub_issues))
}

pub fn get_board_snapshot(
    conn: &Connection,
    filter: &BoardFilter,
    sync_status: SyncStatusEvent,
    current_user: Option<String>,
) -> AppResult<BoardSnapshot> {
    let sync_config = load_sync_config(conn)?;
    let repositories = list_repositories(conn, true)?;
    let projects = list_projects(conn)?;

    let board_id = active_board_id(&sync_config);
    let mut columns = list_columns_for_board(conn, board_id)?;
    if columns.is_empty() && board_id != DEFAULT_LABEL_BOARD_ID {
        columns = list_columns_for_board(conn, DEFAULT_LABEL_BOARD_ID)?;
    }

    let pinned_issue_ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT p.issue_id
             FROM pinned_items p
             WHERE NOT EXISTS (SELECT 1 FROM hidden_issues h WHERE h.issue_id = p.issue_id)
             ORDER BY p.position ASC, p.pinned_at ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        ids
    };

    let hidden_issue_count: u32 = conn.query_row(
        "SELECT COUNT(*)
         FROM hidden_issues h
         INNER JOIN issues i ON i.id = h.issue_id
         WHERE i.state = 'OPEN'",
        [],
        |row| row.get(0),
    )?;

    // Load all candidate issues joined with repositories, then build sub-issue trees & apply filters.
    let mut stmt = conn.prepare(
        "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                i.assignees_json, i.labels_json, i.linked_prs_json,
                i.html_url, i.created_at, i.updated_at,
                EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id),
                EXISTS(SELECT 1 FROM hidden_issues h WHERE h.issue_id = i.id),
                i.comments_count, i.seen_comments_count,
                r.is_hidden
         FROM issues i
         INNER JOIN repositories r ON r.id = i.repo_id
         ORDER BY i.updated_at DESC",
    )?;

    let mut raw_rows: Vec<(RawIssueRow, bool)> = Vec::new();
    let mapped = stmt.query_map([], |row| {
        let raw = RawIssueRow {
            id: row.get(0)?,
            repo_id: row.get(1)?,
            repo_full_name: row.get(2)?,
            number: row.get(3)?,
            title: row.get(4)?,
            body: row.get(5)?,
            state: row.get(6)?,
            column_id: row.get(7)?,
            project_item_id: row.get(8)?,
            parent_issue_id: row.get(9)?,
            author_login: row.get(10)?,
            assignees_json: row.get(11)?,
            labels_json: row.get(12)?,
            linked_prs_json: row.get(13)?,
            html_url: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
            is_pinned: row.get::<_, i64>(17)? != 0,
            is_hidden: row.get::<_, i64>(18)? != 0,
            comments_count: row.get::<_, u32>(19)?,
            seen_comments_count: row.get::<_, Option<u32>>(20)?,
        };
        let repo_hidden = row.get::<_, i64>(21)? != 0;
        Ok((raw, repo_hidden))
    })?;

    for item in mapped {
        raw_rows.push(item?);
    }

    // Group sub-issues by parent_issue_id.
    let mut children_map: HashMap<String, Vec<SubIssueRef>> = HashMap::new();
    for (raw, _) in &raw_rows {
        if let Some(ref parent_id) = raw.parent_issue_id {
            children_map
                .entry(parent_id.clone())
                .or_default()
                .push(SubIssueRef {
                    id: raw.id.clone(),
                    number: raw.number,
                    title: raw.title.clone(),
                    state: IssueState::from_db(&raw.state),
                    html_url: Some(raw.html_url.clone()),
                });
        }
    }

    let search_lower = {
        let trimmed = filter.search.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_lowercase())
        }
    };
    let assignee_lower = filter
        .assignee
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let required_labels: Vec<String> = filter
        .labels
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let current_user_lower = current_user.as_deref().map(str::to_lowercase);
    let mentioned_ids = load_mentioned_issue_ids(conn);
    let mention_handle = current_user_lower.as_deref().map(|u| format!("@{u}"));

    let mut view_counts = ViewCounts::default();
    let mut issues = Vec::new();
    for (raw, repo_hidden) in raw_rows {
        if !filter.show_hidden_repos && repo_hidden {
            continue;
        }
        let sub_issues = children_map.remove(&raw.id).unwrap_or_default();
        let issue = raw_row_to_issue(raw, sub_issues);

        if issue.is_hidden {
            continue;
        }
        if !filter.include_closed && issue.state == IssueState::Closed {
            continue;
        }
        if !filter.repo_ids.is_empty() && !filter.repo_ids.contains(&issue.repo_id) {
            continue;
        }
        if let Some(ref needle) = search_lower {
            let num_token = format!("#{}", issue.number);
            let matches = issue.title.to_lowercase().contains(needle)
                || issue.repo_full_name.to_lowercase().contains(needle)
                || num_token.contains(needle)
                || issue.number.to_string() == *needle
                || issue
                    .labels
                    .iter()
                    .any(|l| l.name.to_lowercase().contains(needle))
                || issue
                    .assignees
                    .iter()
                    .any(|a| a.login.to_lowercase().contains(needle));
            if !matches {
                continue;
            }
        }
        if filter.unassigned && !issue.assignees.is_empty() {
            continue;
        }
        if let Some(ref wanted_assignee) = assignee_lower {
            if !issue
                .assignees
                .iter()
                .any(|a| a.login.to_lowercase() == *wanted_assignee)
            {
                continue;
            }
        }
        if !required_labels.is_empty() {
            let all_match = required_labels.iter().all(|wanted| {
                issue
                    .labels
                    .iter()
                    .any(|l| l.name.to_lowercase() == *wanted)
            });
            if !all_match {
                continue;
            }
        }

        // Compute quick-view predicates once so view_counts and returned issues are guaranteed exact.
        let is_my_issue = current_user_lower.as_deref().is_some_and(|user| {
            issue
                .author_login
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(user))
        });
        let is_assigned = current_user_lower.as_deref().is_some_and(|user| {
            issue
                .assignees
                .iter()
                .any(|a| a.login.eq_ignore_ascii_case(user))
        });
        let is_mention = mention_handle.as_deref().is_some_and(|handle| {
            issue.title.to_lowercase().contains(handle)
                || issue.body.to_lowercase().contains(handle)
                || mentioned_ids.contains(&issue.id)
        });

        view_counts.board += 1;
        if is_my_issue {
            view_counts.my_issues += 1;
        }
        if is_assigned {
            view_counts.assigned += 1;
        }
        if is_mention {
            view_counts.mentions += 1;
        }

        let keep = match filter.quick_view {
            QuickView::Board => true,
            QuickView::MyIssues => is_my_issue,
            QuickView::Assigned => is_assigned,
            QuickView::Mentions => is_mention,
        };
        if !keep {
            continue;
        }

        issues.push(issue);
    }

    Ok(BoardSnapshot {
        repositories,
        projects,
        columns,
        issues,
        pinned_issue_ids,
        hidden_issue_count,
        sync_config,
        sync_status,
        current_user,
        view_counts,
    })
}

// ---------------------------------------------------------------------------
// Issue Comments & Detail
// ---------------------------------------------------------------------------

pub fn upsert_issue_comments(
    conn: &Connection,
    issue_id: &str,
    comments: &[IssueComment],
) -> AppResult<()> {
    for c in comments {
        conn.execute(
            "INSERT INTO issue_comments (id, issue_id, author_login, author_avatar_url, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                body = excluded.body,
                updated_at = excluded.updated_at",
            params![
                c.id,
                issue_id,
                c.author_login,
                c.author_avatar_url,
                c.body,
                c.created_at,
                c.updated_at,
            ],
        )?;
    }
    Ok(())
}

pub fn insert_issue_comment(
    conn: &Connection,
    issue_id: &str,
    comment: &IssueComment,
) -> AppResult<()> {
    upsert_issue_comments(conn, issue_id, std::slice::from_ref(comment))?;
    // Self-posted comments increment both total and seen counts so they never trigger an unread badge.
    conn.execute(
        "UPDATE issues
         SET comments_count = comments_count + 1,
             seen_comments_count = COALESCE(seen_comments_count, comments_count) + 1
         WHERE id = ?1",
        [issue_id],
    )?;
    Ok(())
}

/// Marks an issue's comments as seen (optionally syncing `comments_count` with a freshly fetched count).
/// Returns `true` if unread comment state changed.
pub fn mark_issue_comments_read(
    conn: &Connection,
    issue_id: &str,
    known_count: Option<u32>,
) -> AppResult<bool> {
    let current: Option<(u32, Option<u32>)> = conn
        .query_row(
            "SELECT comments_count, seen_comments_count FROM issues WHERE id = ?1",
            [issue_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let Some((existing_count, existing_seen)) = current else {
        return Ok(false);
    };

    let target_count = match known_count {
        Some(c) => existing_count.max(c),
        None => existing_count,
    };

    let changed = existing_count != target_count || existing_seen != Some(target_count);
    if changed {
        conn.execute(
            "UPDATE issues SET comments_count = ?1, seen_comments_count = ?1 WHERE id = ?2",
            params![target_count, issue_id],
        )?;
    }
    Ok(changed)
}

pub fn list_issue_comments(conn: &Connection, issue_id: &str) -> AppResult<Vec<IssueComment>> {
    let mut stmt = conn.prepare(
        "SELECT id, author_login, author_avatar_url, body, created_at, updated_at
         FROM issue_comments
         WHERE issue_id = ?1
         ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map([issue_id], |row| {
        Ok(IssueComment {
            id: row.get(0)?,
            author_login: row.get(1)?,
            author_avatar_url: row.get(2)?,
            body: row.get(3)?,
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_issue_detail(conn: &Connection, issue_id: &str) -> AppResult<IssueDetail> {
    let issue = get_issue_by_id(conn, issue_id)?;
    let comments = list_issue_comments(conn, issue_id)?;
    Ok(IssueDetail { issue, comments })
}

// ---------------------------------------------------------------------------
// Optimistic Local Mutations
// ---------------------------------------------------------------------------

/// Moves an issue to `target_column_id` locally and returns its previous `(column_id, labels)` for rollback.
pub fn move_issue_column(
    conn: &Connection,
    issue_id: &str,
    target_column_id: &str,
) -> AppResult<(Option<String>, Vec<IssueLabel>)> {
    let target_col = get_column_by_id(conn, target_column_id)?;
    let existing = get_issue_by_id(conn, issue_id)?;
    let prev_column_id = existing.column_id.clone();
    let prev_labels = existing.labels.clone();

    // Update any local `status:*` label optimistically to reflect the move immediately.
    let mut labels = existing.labels;
    if let Some(ref mapped) = target_col.mapped_label {
        labels.retain(|l| !l.name.to_lowercase().starts_with("status:"));
        labels.push(IssueLabel {
            name: mapped.clone(),
            color: "1f6feb".to_string(),
            description: None,
        });
    }
    let labels_json = serde_json::to_string(&labels)?;
    let now = Utc::now().to_rfc3339();

    let updated = conn.execute(
        "UPDATE issues
         SET column_id = ?1, labels_json = ?2, updated_at = ?3
         WHERE id = ?4",
        params![target_column_id, labels_json, now, issue_id],
    )?;

    if updated == 0 {
        return Err(AppError::NotFound(format!("Issue {issue_id}")));
    }

    Ok((prev_column_id, prev_labels))
}

pub fn pin_issue(conn: &Connection, issue_id: &str) -> AppResult<()> {
    // Verify issue exists first.
    let _ = get_issue_by_id(conn, issue_id)?;
    let next_pos: i32 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM pinned_items",
        [],
        |row| row.get(0),
    )?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO pinned_items (issue_id, position, pinned_at) VALUES (?1, ?2, ?3)",
        params![issue_id, next_pos, now],
    )?;
    Ok(())
}

pub fn unpin_issue(conn: &Connection, issue_id: &str) -> AppResult<()> {
    conn.execute("DELETE FROM pinned_items WHERE issue_id = ?1", [issue_id])?;
    Ok(())
}

pub fn hide_issue(conn: &Connection, issue_id: &str) -> AppResult<()> {
    let _ = get_issue_by_id(conn, issue_id)?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR REPLACE INTO hidden_issues (issue_id, hidden_at) VALUES (?1, ?2)",
        params![issue_id, now],
    )?;
    Ok(())
}

pub fn unhide_issue(conn: &Connection, issue_id: &str) -> AppResult<()> {
    conn.execute("DELETE FROM hidden_issues WHERE issue_id = ?1", [issue_id])?;
    Ok(())
}

pub fn list_hidden_issues(conn: &Connection) -> AppResult<Vec<Issue>> {
    let mut stmt = conn.prepare(
        "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                i.assignees_json, i.labels_json, i.linked_prs_json,
                i.html_url, i.created_at, i.updated_at,
                EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id),
                1,
                i.comments_count, i.seen_comments_count
         FROM hidden_issues h
         INNER JOIN issues i ON i.id = h.issue_id
         INNER JOIN repositories r ON r.id = i.repo_id
         WHERE i.state = 'OPEN'
         ORDER BY h.hidden_at DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RawIssueRow {
            id: row.get(0)?,
            repo_id: row.get(1)?,
            repo_full_name: row.get(2)?,
            number: row.get(3)?,
            title: row.get(4)?,
            body: row.get(5)?,
            state: row.get(6)?,
            column_id: row.get(7)?,
            project_item_id: row.get(8)?,
            parent_issue_id: row.get(9)?,
            author_login: row.get(10)?,
            assignees_json: row.get(11)?,
            labels_json: row.get(12)?,
            linked_prs_json: row.get(13)?,
            html_url: row.get(14)?,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
            is_pinned: row.get::<_, i64>(17)? != 0,
            is_hidden: row.get::<_, i64>(18)? != 0,
            comments_count: row.get::<_, u32>(19)?,
            seen_comments_count: row.get::<_, Option<u32>>(20)?,
        })
    })?;

    let mut out = Vec::new();
    for item in rows {
        out.push(raw_row_to_issue(item?, Vec::new()));
    }
    Ok(out)
}

/// Inserts an optimistic local issue row before pushing to GitHub via the outbox.
pub fn create_issue_local(
    conn: &Connection,
    input: &CreateIssueInput,
    author_login: Option<&str>,
) -> AppResult<Issue> {
    if input.title.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Issue title cannot be empty".to_string(),
        ));
    }
    let repo = get_repository_by_id(conn, &input.repo_id)?;

    // Generate a temporary negative number unique within this repo until GitHub assigns the real number.
    let min_num: i64 = conn.query_row(
        "SELECT COALESCE(MIN(number), 0) FROM issues WHERE repo_id = ?1",
        [&repo.id],
        |row| row.get(0),
    )?;
    let temp_number = if min_num <= 0 { min_num - 1 } else { -1 };

    let local_id = format!("local-issue-{}", Uuid::new_v4());
    let now = Utc::now().to_rfc3339();

    // Ensure column_id is valid if provided, or default to first column.
    let column_id = match &input.column_id {
        Some(cid) => {
            let _ = get_column_by_id(conn, cid)?;
            Some(cid.clone())
        }
        None => {
            let cfg = load_sync_config(conn)?;
            let cols = list_columns_for_board(conn, active_board_id(&cfg))?;
            cols.first().map(|c| c.id.clone())
        }
    };

    let mut label_names = input.labels.clone();
    if let Some(ref cid) = column_id {
        if let Ok(col) = get_column_by_id(conn, cid) {
            if let Some(mapped) = col.mapped_label {
                if !label_names
                    .iter()
                    .any(|l| l.eq_ignore_ascii_case(&mapped))
                {
                    label_names.push(mapped);
                }
            }
        }
    }

    let labels: Vec<IssueLabel> = label_names
        .into_iter()
        .map(|name| IssueLabel {
            name,
            color: "30363d".to_string(),
            description: None,
        })
        .collect();

    let assignees: Vec<UserRef> = input
        .assignees
        .iter()
        .map(|login| UserRef {
            login: login.clone(),
            avatar_url: None,
        })
        .collect();

    let issue = Issue {
        id: local_id,
        repo_id: repo.id.clone(),
        repo_full_name: repo.full_name.clone(),
        number: temp_number,
        title: input.title.trim().to_string(),
        body: input.body.clone(),
        state: IssueState::Open,
        column_id,
        project_item_id: None,
        parent_issue_id: None,
        author_login: author_login.map(ToOwned::to_owned),
        assignees,
        labels,
        linked_prs: Vec::new(),
        sub_issues: Vec::new(),
        html_url: format!("https://github.com/{}/issues", repo.full_name),
        created_at: now.clone(),
        updated_at: now,
        is_pinned: false,
        is_hidden: false,
        comments_count: 0,
        new_comments_count: 0,
        has_new_comments: false,
    };

    upsert_issue(conn, &issue)?;
    Ok(issue)
}

/// Applies an optimistic local patch to an existing issue and returns both the updated issue
/// and an `UpdateIssuePayload` containing the previous values for rollback.
pub fn update_issue_local(
    conn: &Connection,
    issue_id: &str,
    patch: &IssuePatch,
) -> AppResult<(Issue, UpdateIssuePayload)> {
    let existing = get_issue_by_id(conn, issue_id)?;

    let rollback_payload = UpdateIssuePayload {
        issue_id: existing.id.clone(),
        repo_full_name: existing.repo_full_name.clone(),
        issue_number: existing.number,
        previous_title: existing.title.clone(),
        previous_body: existing.body.clone(),
        previous_state: existing.state,
        previous_column_id: existing.column_id.clone(),
        previous_labels: existing.labels.clone(),
        previous_assignees: existing.assignees.clone(),
        patch: patch.clone(),
    };

    let new_title = patch.title.clone().unwrap_or(existing.title);
    let new_body = patch.body.clone().unwrap_or(existing.body);
    let new_state = patch.state.unwrap_or(existing.state);

    let new_labels: Vec<IssueLabel> = match &patch.labels {
        Some(names) => names
            .iter()
            .map(|name| {
                existing
                    .labels
                    .iter()
                    .find(|l| l.name.eq_ignore_ascii_case(name))
                    .cloned()
                    .unwrap_or_else(|| IssueLabel {
                        name: name.clone(),
                        color: "30363d".to_string(),
                        description: None,
                    })
            })
            .collect(),
        None => existing.labels,
    };

    let new_column_id = if let Some(ref cid) = patch.column_id {
        let _ = get_column_by_id(conn, cid)?;
        Some(cid.clone())
    } else if new_state == IssueState::Open {
        let cfg = load_sync_config(conn)?;
        let board_id = active_board_id(&cfg);
        let mut active_cols = list_columns_for_board(conn, board_id)?;
        if active_cols.is_empty() && board_id != DEFAULT_LABEL_BOARD_ID {
            active_cols = list_columns_for_board(conn, DEFAULT_LABEL_BOARD_ID)?;
        }
        let existing_valid = existing
            .column_id
            .as_deref()
            .is_some_and(|cid| active_cols.iter().any(|c| c.id == cid));
        if existing_valid {
            existing.column_id
        } else {
            crate::sync::labels::resolve_column_for_labels(&new_labels, &active_cols)
                .or(existing.column_id)
        }
    } else {
        existing.column_id
    };

    let new_assignees = match &patch.assignees {
        Some(logins) => logins
            .iter()
            .map(|login| {
                existing
                    .assignees
                    .iter()
                    .find(|a| a.login.eq_ignore_ascii_case(login))
                    .cloned()
                    .unwrap_or_else(|| UserRef {
                        login: login.clone(),
                        avatar_url: None,
                    })
            })
            .collect(),
        None => existing.assignees,
    };

    let now = Utc::now().to_rfc3339();
    let labels_json = serde_json::to_string(&new_labels)?;
    let assignees_json = serde_json::to_string(&new_assignees)?;

    conn.execute(
        "UPDATE issues
         SET title = ?1, body = ?2, state = ?3, column_id = ?4,
             labels_json = ?5, assignees_json = ?6, updated_at = ?7
         WHERE id = ?8",
        params![
            new_title,
            new_body,
            new_state.as_str(),
            new_column_id,
            labels_json,
            assignees_json,
            now,
            issue_id,
        ],
    )?;

    let updated = get_issue_by_id(conn, issue_id)?;
    Ok((updated, rollback_payload))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    fn seed_repo(conn: &Connection) -> Repository {
        let repo = Repository {
            id: "R_kgDO1".to_string(),
            owner: "Utopiaspace".to_string(),
            name: "sales-module".to_string(),
            full_name: "Utopiaspace/sales-module".to_string(),
            is_hidden: false,
            open_issue_count: 0,
            last_synced_at: None,
        };
        upsert_repository(conn, &repo, Some("W/\"etag-1\"")).unwrap();
        repo
    }

    #[test]
    fn optimistic_move_column_and_pinning_work() {
        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo = seed_repo(conn);
            let issue = create_issue_local(
                conn,
                &CreateIssueInput {
                    repo_id: repo.id.clone(),
                    title: "Implement OAuth device flow".to_string(),
                    body: "Details here".to_string(),
                    column_id: Some("col-todo".to_string()),
                    labels: vec!["auth".to_string()],
                    assignees: vec!["alice".to_string()],
                },
                Some("alice"),
            )?;

            assert_eq!(issue.column_id.as_deref(), Some("col-todo"));
            assert!(!issue.is_pinned);

            // Optimistic move to In progress
            let (prev, prev_labels) = move_issue_column(conn, &issue.id, "col-in-progress")?;
            assert_eq!(prev.as_deref(), Some("col-todo"));
            assert!(prev_labels.iter().any(|l| l.name == "status:todo"));

            let moved = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(moved.column_id.as_deref(), Some("col-in-progress"));
            assert!(moved
                .labels
                .iter()
                .any(|l| l.name == "status:in-progress"));
            assert!(!moved.labels.iter().any(|l| l.name == "status:todo"));

            // Pin and unpin without changing column status
            pin_issue(conn, &issue.id)?;
            let snapshot = get_board_snapshot(
                conn,
                &BoardFilter::default(),
                SyncStatusEvent::default(),
                Some("alice".to_string()),
            )?;
            assert_eq!(snapshot.pinned_issue_ids, vec![issue.id.clone()]);
            assert!(snapshot.issues[0].is_pinned);
            assert_eq!(
                snapshot.issues[0].column_id.as_deref(),
                Some("col-in-progress")
            );

            unpin_issue(conn, &issue.id)?;
            let snapshot2 = get_board_snapshot(
                conn,
                &BoardFilter::default(),
                SyncStatusEvent::default(),
                Some("alice".to_string()),
            )?;
            assert!(snapshot2.pinned_issue_ids.is_empty());
            assert!(!snapshot2.issues[0].is_pinned);

            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn sync_config_persists_in_app_settings_and_updates_repo_visibility() {
        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo1 = Repository {
                id: "R_1".to_string(),
                owner: "Utopiaspace".to_string(),
                name: "sales-module".to_string(),
                full_name: "Utopiaspace/sales-module".to_string(),
                is_hidden: false,
                open_issue_count: 0,
                last_synced_at: None,
            };
            let repo2 = Repository {
                id: "R_2".to_string(),
                owner: "Utopiaspace".to_string(),
                name: "ops-development".to_string(),
                full_name: "Utopiaspace/ops-development".to_string(),
                is_hidden: false,
                open_issue_count: 0,
                last_synced_at: None,
            };
            upsert_repository(conn, &repo1, None)?;
            upsert_repository(conn, &repo2, None)?;

            let _ = create_issue_local(
                conn,
                &CreateIssueInput {
                    repo_id: repo1.id.clone(),
                    title: "Visible issue".to_string(),
                    body: String::new(),
                    column_id: Some("col-todo".to_string()),
                    labels: vec![],
                    assignees: vec![],
                },
                Some("alice"),
            )?;
            let _ = create_issue_local(
                conn,
                &CreateIssueInput {
                    repo_id: repo2.id.clone(),
                    title: "Hidden repo issue".to_string(),
                    body: String::new(),
                    column_id: Some("col-todo".to_string()),
                    labels: vec![],
                    assignees: vec![],
                },
                Some("alice"),
            )?;

            // Tracking only R_1 marks R_2 as hidden and keeps R_1 visible.
            let cfg = SyncConfig {
                mode: SyncMode::Hybrid,
                active_project_id: Some("PVT_123".to_string()),
                poll_interval_secs: 30,
                tracked_repo_ids: vec!["R_1".to_string()],
            };
            save_sync_config(conn, &cfg)?;
            let loaded = load_sync_config(conn)?;
            assert_eq!(loaded.mode, SyncMode::Hybrid);
            assert_eq!(loaded.active_project_id.as_deref(), Some("PVT_123"));
            assert_eq!(loaded.poll_interval_secs, 30);
            assert_eq!(loaded.tracked_repo_ids, vec!["R_1".to_string()]);

            assert!(!get_repository_by_id(conn, "R_1")?.is_hidden);
            assert!(get_repository_by_id(conn, "R_2")?.is_hidden);

            // Snapshot returns ALL repositories (so Sidebar/Settings can unhide) while filtering issues.
            let snap_hidden_excluded = get_board_snapshot(
                conn,
                &BoardFilter {
                    show_hidden_repos: false,
                    ..BoardFilter::default()
                },
                SyncStatusEvent::default(),
                Some("alice".to_string()),
            )?;
            assert_eq!(snap_hidden_excluded.repositories.len(), 2);
            assert_eq!(snap_hidden_excluded.issues.len(), 1);
            assert_eq!(snap_hidden_excluded.issues[0].repo_id, "R_1");

            // Empty tracked_repo_ids leaves existing is_hidden flags untouched.
            let cfg_empty = SyncConfig {
                mode: SyncMode::Labels,
                active_project_id: None,
                poll_interval_secs: 45,
                tracked_repo_ids: vec![],
            };
            save_sync_config(conn, &cfg_empty)?;
            assert!(!get_repository_by_id(conn, "R_1")?.is_hidden);
            assert!(get_repository_by_id(conn, "R_2")?.is_hidden);

            Ok(())
        })
        .unwrap();
    }

    struct XorShift64(u64);

    impl XorShift64 {
        fn new(seed: u64) -> Self {
            Self(seed)
        }
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn range(&mut self, max: usize) -> usize {
            (self.next() as usize) % max
        }
        fn coin(&mut self) -> bool {
            (self.next() & 1) == 1
        }
    }

    fn make_remote_issue(
        id: &str,
        repo_id: &str,
        repo_full_name: &str,
        number: i64,
        title: &str,
        body: &str,
        state: IssueState,
        column_id: Option<&str>,
        author: Option<&str>,
        assignees: &[&str],
        labels: &[&str],
    ) -> Issue {
        Issue {
            id: id.to_string(),
            repo_id: repo_id.to_string(),
            repo_full_name: repo_full_name.to_string(),
            number,
            title: title.to_string(),
            body: body.to_string(),
            state,
            column_id: column_id.map(ToOwned::to_owned),
            project_item_id: None,
            parent_issue_id: None,
            author_login: author.map(ToOwned::to_owned),
            assignees: assignees
                .iter()
                .map(|l| UserRef {
                    login: (*l).to_string(),
                    avatar_url: None,
                })
                .collect(),
            labels: labels
                .iter()
                .map(|l| IssueLabel {
                    name: (*l).to_string(),
                    color: "1f6feb".to_string(),
                    description: None,
                })
                .collect(),
            linked_prs: Vec::new(),
            sub_issues: Vec::new(),
            html_url: format!("https://github.com/{repo_full_name}/issues/{number}"),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: format!("2026-01-01T00:00:{:02}Z", (number.abs() % 59)),
            is_pinned: false,
            is_hidden: false,
            comments_count: 0,
            new_comments_count: 0,
            has_new_comments: false,
        }
    }

    #[test]
    fn prop_snapshot_always_returns_all_repos_while_filtering_hidden_issues() {
        let mut rng = XorShift64::new(0x1111_2222_3333_4444);

        for case in 0..120 {
            let db = Database::open_in_memory().unwrap();
            db.with_conn(|conn| {
                let repo_count = 2 + rng.range(5);
                let mut repos = Vec::new();
                let mut hidden_set = HashSet::new();
                for r in 0..repo_count {
                    let is_hidden = rng.coin();
                    let id = format!("R_{case}_{r}");
                    if is_hidden {
                        hidden_set.insert(id.clone());
                    }
                    repos.push(Repository {
                        id,
                        owner: "utopiabuilder".to_string(),
                        name: format!("svc-{r}"),
                        full_name: format!("utopiabuilder/svc-{r}"),
                        is_hidden,
                        open_issue_count: 0,
                        last_synced_at: None,
                    });
                }
                upsert_repositories_batch(conn, &repos)?;

                let mut issues = Vec::new();
                let mut expected_visible_issues = 0usize;
                for i in 0..10 {
                    let repo = &repos[rng.range(repos.len())];
                    if !hidden_set.contains(&repo.id) {
                        expected_visible_issues += 1;
                    }
                    issues.push(make_remote_issue(
                        &format!("I_{case}_{i}"),
                        &repo.id,
                        &repo.full_name,
                        (i + 1) as i64,
                        &format!("Issue {i}"),
                        "",
                        IssueState::Open,
                        Some("col-todo"),
                        Some("alice"),
                        &[],
                        &[],
                    ));
                }
                upsert_issues_batch(conn, &issues)?;

                let snap_hide = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        show_hidden_repos: false,
                        ..BoardFilter::default()
                    },
                    SyncStatusEvent::default(),
                    Some("alice".to_string()),
                )?;
                assert_eq!(snap_hide.repositories.len(), repo_count);
                assert_eq!(snap_hide.issues.len(), expected_visible_issues);
                assert!(snap_hide
                    .issues
                    .iter()
                    .all(|iss| !hidden_set.contains(&iss.repo_id)));

                let snap_show = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        show_hidden_repos: true,
                        ..BoardFilter::default()
                    },
                    SyncStatusEvent::default(),
                    Some("alice".to_string()),
                )?;
                assert_eq!(snap_show.repositories.len(), repo_count);
                assert_eq!(snap_show.issues.len(), issues.len());
                Ok(())
            })
            .unwrap();
        }
    }

    #[test]
    fn prop_save_sync_config_aligns_visibility_and_preserves_empty_tracked() {
        let mut rng = XorShift64::new(0x2222_3333_4444_5555);

        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo_ids: Vec<String> = (0..6).map(|i| format!("R_vis_{i}")).collect();
            let repos: Vec<Repository> = repo_ids
                .iter()
                .enumerate()
                .map(|(i, id)| Repository {
                    id: id.clone(),
                    owner: "utopiabuilder".to_string(),
                    name: format!("repo-{i}"),
                    full_name: format!("utopiabuilder/repo-{i}"),
                    is_hidden: false,
                    open_issue_count: 0,
                    last_synced_at: None,
                })
                .collect();
            upsert_repositories_batch(conn, &repos)?;

            for _ in 0..120 {
                let mut tracked = Vec::new();
                for id in &repo_ids {
                    if rng.coin() {
                        tracked.push(id.clone());
                    }
                }

                let before_hidden: HashMap<String, bool> = list_repositories(conn, true)?
                    .into_iter()
                    .map(|r| (r.id, r.is_hidden))
                    .collect();

                let cfg = SyncConfig {
                    mode: SyncMode::Labels,
                    active_project_id: None,
                    poll_interval_secs: 45,
                    tracked_repo_ids: tracked.clone(),
                };
                save_sync_config(conn, &cfg)?;

                let after_hidden: HashMap<String, bool> = list_repositories(conn, true)?
                    .into_iter()
                    .map(|r| (r.id, r.is_hidden))
                    .collect();

                if tracked.is_empty() {
                    assert_eq!(
                        after_hidden, before_hidden,
                        "empty tracked_repo_ids must preserve existing is_hidden flags"
                    );
                } else {
                    for id in &repo_ids {
                        let expected_hidden = !tracked.contains(id);
                        assert_eq!(after_hidden[id], expected_hidden);
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn prop_mark_missing_open_issues_closed_never_closes_local_or_pending_outbox() {
        let mut rng = XorShift64::new(0x3333_4444_5555_6666);

        for case in 0..120 {
            let db = Database::open_in_memory().unwrap();
            db.with_conn(|conn| {
                let repo = seed_repo(conn);
                let local_issue = create_issue_local(
                    conn,
                    &CreateIssueInput {
                        repo_id: repo.id.clone(),
                        title: format!("Unsynced local {case}"),
                        body: String::new(),
                        column_id: Some("col-todo".to_string()),
                        labels: vec![],
                        assignees: vec![],
                    },
                    Some("alice"),
                )?;

                let mut remote_ids = Vec::new();
                let mut pending_ids = HashSet::new();
                let mut returned_open_ids = Vec::new();

                for i in 0..6 {
                    let id = format!("I_rem_{case}_{i}");
                    let iss = make_remote_issue(
                        &id,
                        &repo.id,
                        &repo.full_name,
                        (i + 1) as i64,
                        &format!("Remote {i}"),
                        "",
                        IssueState::Open,
                        Some("col-todo"),
                        Some("alice"),
                        &[],
                        &[],
                    );
                    upsert_issue(conn, &iss)?;
                    remote_ids.push(id.clone());

                    if rng.coin() {
                        returned_open_ids.push(id.clone());
                    }
                    if rng.coin() {
                        outbox::enqueue(
                            conn,
                            outbox::ACTION_MOVE_STATUS,
                            &crate::models::MoveStatusPayload {
                                issue_id: id.clone(),
                                previous_column_id: Some("col-todo".to_string()),
                                previous_labels: None,
                                target_column_id: "col-in-progress".to_string(),
                            },
                        )?;
                        pending_ids.insert(id);
                    }
                }

                mark_missing_open_issues_closed(conn, &repo.id, &returned_open_ids)?;

                // Local unsynced issue MUST remain OPEN.
                assert_eq!(get_issue_by_id(conn, &local_issue.id)?.state, IssueState::Open);

                // Every remote issue in returned_open_ids OR pending_ids MUST remain OPEN;
                // every other missing remote issue MUST be marked CLOSED.
                for id in &remote_ids {
                    let st = get_issue_by_id(conn, id)?.state;
                    if returned_open_ids.contains(id) || pending_ids.contains(id) {
                        assert_eq!(st, IssueState::Open, "protected issue {id} was closed");
                    } else {
                        assert_eq!(st, IssueState::Closed, "missing issue {id} should be closed");
                    }
                }
                Ok(())
            })
            .unwrap();
        }
    }

    #[test]
    fn prop_pending_outbox_dominates_stale_remote_poll() {
        let mut rng = XorShift64::new(0x4444_5555_6666_7777);
        let cols = ["col-todo", "col-in-progress", "col-in-review"];

        for case in 0..120 {
            let db = Database::open_in_memory().unwrap();
            db.with_conn(|conn| {
                let repo = seed_repo(conn);
                let issue_id = format!("I_race_{case}");
                let initial_col = cols[rng.range(cols.len())];
                let local_target_col = cols[rng.range(cols.len())];
                let stale_remote_col = cols[rng.range(cols.len())];

                let initial = make_remote_issue(
                    &issue_id,
                    &repo.id,
                    &repo.full_name,
                    42,
                    "Race condition test",
                    "body",
                    IssueState::Open,
                    Some(initial_col),
                    Some("alice"),
                    &[],
                    &[],
                );
                upsert_issue(conn, &initial)?;

                let is_state_mutation = rng.coin();
                let expected_title;
                let expected_body;
                let expected_state;
                let expected_col;
                let expected_labels;
                let expected_assignees;

                if is_state_mutation {
                    let target_state = if rng.coin() {
                        IssueState::Closed
                    } else {
                        IssueState::Open
                    };
                    let (updated, rollback) = update_issue_local(
                        conn,
                        &issue_id,
                        &IssuePatch {
                            title: Some(format!("Local edited title {case}")),
                            body: Some(format!("Local edited body {case}")),
                            state: Some(target_state),
                            column_id: Some(local_target_col.to_string()),
                            labels: Some(vec!["local-priority".to_string()]),
                            assignees: Some(vec!["carol".to_string()]),
                        },
                    )?;
                    outbox::enqueue(conn, outbox::ACTION_UPDATE_ISSUE, &rollback)?;
                    expected_title = updated.title;
                    expected_body = updated.body;
                    expected_state = updated.state;
                    expected_col = updated.column_id;
                    expected_labels = updated.labels;
                    expected_assignees = updated.assignees;
                } else {
                    let (prev, prev_labels) =
                        move_issue_column(conn, &issue_id, local_target_col)?;
                    outbox::enqueue(
                        conn,
                        outbox::ACTION_MOVE_STATUS,
                        &crate::models::MoveStatusPayload {
                            issue_id: issue_id.clone(),
                            previous_column_id: prev,
                            previous_labels: Some(prev_labels),
                            target_column_id: local_target_col.to_string(),
                        },
                    )?;
                    let moved = get_issue_by_id(conn, &issue_id)?;
                    expected_title = moved.title;
                    expected_body = moved.body;
                    expected_state = moved.state;
                    expected_col = moved.column_id;
                    expected_labels = moved.labels;
                    expected_assignees = moved.assignees;
                }

                // Simulate a stale remote poll returning conflicting values across all 6 mutable fields.
                let stale_remote_state = if expected_state == IssueState::Open {
                    IssueState::Closed
                } else {
                    IssueState::Open
                };
                let stale = make_remote_issue(
                    &issue_id,
                    &repo.id,
                    &repo.full_name,
                    42,
                    "Stale remote title",
                    "Stale remote body",
                    stale_remote_state,
                    Some(stale_remote_col),
                    Some("alice"),
                    &["bob"],
                    &["stale-label"],
                );
                upsert_issues_batch(conn, &[stale])?;

                // Also verify targeted linked_prs enrichment never clobbers pending mutations.
                let enriched_prs = vec![LinkedPr {
                    number: 77,
                    title: "Fix PR".to_string(),
                    state: "OPEN".to_string(),
                    html_url: "https://github.com/Utopiaspace/sales-module/pull/77".to_string(),
                }];
                update_issue_linked_prs(conn, &issue_id, &enriched_prs)?;

                let after = get_issue_by_id(conn, &issue_id)?;
                assert_eq!(after.title, expected_title, "case {case}: stale poll overwrote title");
                assert_eq!(after.body, expected_body, "case {case}: stale poll overwrote body");
                assert_eq!(after.state, expected_state, "case {case}: stale poll overwrote state");
                assert_eq!(after.column_id, expected_col, "case {case}: stale poll overwrote column_id");
                assert_eq!(after.labels, expected_labels, "case {case}: stale poll overwrote labels");
                assert_eq!(after.assignees, expected_assignees, "case {case}: stale poll overwrote assignees");
                assert_eq!(after.linked_prs, enriched_prs);
                Ok(())
            })
            .unwrap();
        }
    }

    #[test]
    fn prop_view_counts_equal_individual_quick_view_counts_across_random_filters() {
        let mut rng = XorShift64::new(0x5555_6666_7777_8888);
        let users = ["alice", "bob", "carol"];
        let label_pool = ["bug", "ops", "ui", "backend"];
        let search_pool = ["", "bug", "deploy", "#3", "svc-0"];

        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repos = vec![
                Repository {
                    id: "R_vc_0".to_string(),
                    owner: "utopiabuilder".to_string(),
                    name: "svc-0".to_string(),
                    full_name: "utopiabuilder/svc-0".to_string(),
                    is_hidden: false,
                    open_issue_count: 0,
                    last_synced_at: None,
                },
                Repository {
                    id: "R_vc_1".to_string(),
                    owner: "utopiabuilder".to_string(),
                    name: "svc-1".to_string(),
                    full_name: "utopiabuilder/svc-1".to_string(),
                    is_hidden: true,
                    open_issue_count: 0,
                    last_synced_at: None,
                },
            ];
            upsert_repositories_batch(conn, &repos)?;

            let mut issues = Vec::new();
            let mut mentioned_cache = Vec::new();
            for i in 0..24 {
                let repo = &repos[i % 2];
                let author = users[rng.range(users.len())];
                let assignees: Vec<&str> = if rng.coin() {
                    vec![]
                } else {
                    vec![users[rng.range(users.len())]]
                };
                let labels = vec![label_pool[rng.range(label_pool.len())]];
                let title = if i % 5 == 0 {
                    format!("Deploy fix for @alice #{i}")
                } else {
                    format!("Task {i} bug")
                };
                let body = if i % 4 == 0 {
                    "Please check @bob and @alice".to_string()
                } else {
                    "Standard description".to_string()
                };
                let id = format!("I_vc_{i}");
                if i % 7 == 0 {
                    mentioned_cache.push(id.clone());
                }
                issues.push(make_remote_issue(
                    &id,
                    &repo.id,
                    &repo.full_name,
                    (i + 1) as i64,
                    &title,
                    &body,
                    if i % 6 == 0 {
                        IssueState::Closed
                    } else {
                        IssueState::Open
                    },
                    Some("col-todo"),
                    Some(author),
                    &assignees,
                    &labels,
                ));
            }
            upsert_issues_batch(conn, &issues)?;
            save_mentioned_issue_ids(conn, &mentioned_cache)?;

            for _ in 0..150 {
                let current_user = if rng.range(5) == 0 {
                    None
                } else {
                    Some(users[rng.range(users.len())].to_string())
                };
                let base_filter = BoardFilter {
                    search: search_pool[rng.range(search_pool.len())].to_string(),
                    quick_view: QuickView::Board,
                    repo_ids: if rng.coin() {
                        vec![]
                    } else {
                        vec![repos[rng.range(2)].id.clone()]
                    },
                    labels: if rng.coin() {
                        vec![]
                    } else {
                        vec![label_pool[rng.range(label_pool.len())].to_string()]
                    },
                    assignee: if rng.coin() {
                        None
                    } else {
                        Some(users[rng.range(users.len())].to_string())
                    },
                    unassigned: rng.coin(),
                    show_hidden_repos: rng.coin(),
                    include_closed: rng.coin(),
                };

                let snap_board = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        quick_view: QuickView::Board,
                        ..base_filter.clone()
                    },
                    SyncStatusEvent::default(),
                    current_user.clone(),
                )?;
                let snap_my = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        quick_view: QuickView::MyIssues,
                        ..base_filter.clone()
                    },
                    SyncStatusEvent::default(),
                    current_user.clone(),
                )?;
                let snap_assigned = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        quick_view: QuickView::Assigned,
                        ..base_filter.clone()
                    },
                    SyncStatusEvent::default(),
                    current_user.clone(),
                )?;
                let snap_mentions = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        quick_view: QuickView::Mentions,
                        ..base_filter.clone()
                    },
                    SyncStatusEvent::default(),
                    current_user.clone(),
                )?;

                // view_counts must be identical regardless of active quick_view, and match exact counts.
                assert_eq!(snap_board.view_counts, snap_my.view_counts);
                assert_eq!(snap_board.view_counts, snap_assigned.view_counts);
                assert_eq!(snap_board.view_counts, snap_mentions.view_counts);

                assert_eq!(snap_board.view_counts.board, snap_board.issues.len());
                assert_eq!(snap_board.view_counts.my_issues, snap_my.issues.len());
                assert_eq!(snap_board.view_counts.assigned, snap_assigned.issues.len());
                assert_eq!(snap_board.view_counts.mentions, snap_mentions.issues.len());
            }

            // Also verify reopening a closed issue without column_id restores a valid column from labels / Todo fallback.
            let closed_no_col = make_remote_issue(
                "I_reopen_1",
                "R_vc_0",
                "utopiabuilder/svc-0",
                999,
                "Closed task",
                "",
                IssueState::Closed,
                None,
                Some("alice"),
                &[],
                &["status:in-review"],
            );
            upsert_issue(conn, &closed_no_col)?;
            let (reopened, _) = update_issue_local(
                conn,
                "I_reopen_1",
                &IssuePatch {
                    state: Some(IssueState::Open),
                    ..IssuePatch::default()
                },
            )?;
            assert_eq!(reopened.state, IssueState::Open);
            assert_eq!(reopened.column_id.as_deref(), Some("col-in-review"));

            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn prop_unassigned_filter_returns_only_zero_assignee_issues() {
        let mut rng = XorShift64::new(0x6666_7777_8888_9999);
        let users = ["alice", "bob", "carol"];

        for case in 0..120 {
            let db = Database::open_in_memory().unwrap();
            db.with_conn(|conn| {
                let repo = seed_repo(conn);
                let mut issues = Vec::new();
                let mut expected_unassigned = 0usize;

                for i in 0..12 {
                    let count = rng.range(3); // 0, 1, or 2 assignees
                    let assignees: Vec<&str> = (0..count)
                        .map(|_| users[rng.range(users.len())])
                        .collect();
                    if assignees.is_empty() {
                        expected_unassigned += 1;
                    }
                    issues.push(make_remote_issue(
                        &format!("I_ua_{case}_{i}"),
                        &repo.id,
                        &repo.full_name,
                        (i + 1) as i64,
                        &format!("Issue {i}"),
                        "",
                        IssueState::Open,
                        Some("col-todo"),
                        Some("alice"),
                        &assignees,
                        &[],
                    ));
                }
                upsert_issues_batch(conn, &issues)?;

                let snap = get_board_snapshot(
                    conn,
                    &BoardFilter {
                        unassigned: true,
                        ..BoardFilter::default()
                    },
                    SyncStatusEvent::default(),
                    Some("alice".to_string()),
                )?;
                assert_eq!(snap.issues.len(), expected_unassigned);
                assert!(snap.issues.iter().all(|i| i.assignees.is_empty()));
                assert_eq!(snap.view_counts.board, expected_unassigned);
                assert_eq!(snap.view_counts.assigned, 0);
                Ok(())
            })
            .unwrap();
        }
    }

    #[test]
    fn new_comment_indicator_tracks_baseline_updates_reads_and_self_comments() {
        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo = seed_repo(conn);
            let mut issue = make_remote_issue(
                "I_comments_1",
                &repo.id,
                &repo.full_name,
                42,
                "Track new comments",
                "",
                IssueState::Open,
                Some("col-todo"),
                Some("alice"),
                &[],
                &[],
            );
            issue.comments_count = 3;
            upsert_issue(conn, &issue)?;

            // Initial insert seeds baseline: 3 comments, 0 new.
            let initial = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(initial.comments_count, 3);
            assert_eq!(initial.new_comments_count, 0);
            assert!(!initial.has_new_comments);

            // Remote sync brings 2 new comments (total 5).
            issue.comments_count = 5;
            upsert_issue(conn, &issue)?;
            let with_new = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(with_new.comments_count, 5);
            assert_eq!(with_new.new_comments_count, 2);
            assert!(with_new.has_new_comments);

            // Opening the issue marks comments as read.
            assert!(mark_issue_comments_read(conn, &issue.id, Some(5))?);
            let after_read = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(after_read.new_comments_count, 0);
            assert!(!after_read.has_new_comments);

            // Posting a self comment does not trigger unread badge.
            insert_issue_comment(
                conn,
                &issue.id,
                &IssueComment {
                    id: "local-comment-1".to_string(),
                    author_login: "alice".to_string(),
                    author_avatar_url: None,
                    body: "My own reply".to_string(),
                    created_at: "2026-01-01T00:00:00Z".to_string(),
                    updated_at: "2026-01-01T00:00:00Z".to_string(),
                },
            )?;
            let after_self = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(after_self.comments_count, 6);
            assert!(!after_self.has_new_comments);

            // If a comment is deleted on GitHub (drops to 4), seen count clamps so a later comment triggers.
            issue.comments_count = 4;
            upsert_issue(conn, &issue)?;
            issue.comments_count = 5;
            upsert_issue(conn, &issue)?;
            let after_delete_then_new = get_issue_by_id(conn, &issue.id)?;
            assert_eq!(after_delete_then_new.new_comments_count, 1);
            assert!(after_delete_then_new.has_new_comments);

            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn hide_and_unhide_issue_locally_preserves_github_state_and_pin() {
        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo = seed_repo(conn);
            let issue = make_remote_issue(
                "I_hide_1",
                &repo.id,
                &repo.full_name,
                77,
                "Hide me locally",
                "",
                IssueState::Open,
                Some("col-todo"),
                Some("alice"),
                &[],
                &[],
            );
            upsert_issue(conn, &issue)?;
            pin_issue(conn, &issue.id)?;

            hide_issue(conn, &issue.id)?;

            let snap = get_board_snapshot(
                conn,
                &BoardFilter::default(),
                SyncStatusEvent::default(),
                Some("alice".to_string()),
            )?;
            assert!(snap.issues.is_empty());
            assert!(snap.pinned_issue_ids.is_empty());
            assert_eq!(snap.hidden_issue_count, 1);
            assert_eq!(snap.view_counts.board, 0);

            let hidden = list_hidden_issues(conn)?;
            assert_eq!(hidden.len(), 1);
            assert_eq!(hidden[0].id, issue.id);
            assert!(hidden[0].is_hidden);
            assert_eq!(hidden[0].state, IssueState::Open);

            unhide_issue(conn, &issue.id)?;
            let snap_restored = get_board_snapshot(
                conn,
                &BoardFilter::default(),
                SyncStatusEvent::default(),
                Some("alice".to_string()),
            )?;
            assert_eq!(snap_restored.issues.len(), 1);
            assert_eq!(snap_restored.hidden_issue_count, 0);
            assert_eq!(snap_restored.pinned_issue_ids, vec![issue.id]);

            Ok(())
        })
        .unwrap();
    }
}
