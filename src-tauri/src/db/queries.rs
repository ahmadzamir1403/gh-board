use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::db::migrations::DEFAULT_LABEL_BOARD_ID;
use crate::error::{AppError, AppResult};
use crate::models::{
    BoardColumn, BoardFilter, BoardSnapshot, CreateIssueInput, Issue, IssueComment, IssueDetail,
    IssueLabel, IssuePatch, IssueState, LinkedPr, ProjectV2Summary, QuickView, Repository,
    SubIssueRef, SyncConfig, SyncMode, SyncStatusEvent, UpdateIssuePayload, UserRef,
};

const SYNC_CONFIG_KEY: &str = "sync_config";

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
                (SELECT COUNT(*) FROM issues i WHERE i.repo_id = r.id AND i.state = 'OPEN')
         FROM repositories r
         ORDER BY r.owner ASC, r.name ASC"
    } else {
        "SELECT r.id, r.owner, r.name, r.full_name, r.is_hidden, r.last_synced_at,
                (SELECT COUNT(*) FROM issues i WHERE i.repo_id = r.id AND i.state = 'OPEN')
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

    let open_set: std::collections::HashSet<&str> =
        open_issue_ids.iter().map(String::as_str).collect();

    let mut closed_count = 0usize;
    for id in existing_ids {
        if !open_set.contains(id.as_str()) {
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
    let assignees_json = serde_json::to_string(&issue.assignees)?;
    let labels_json = serde_json::to_string(&issue.labels)?;
    let linked_prs_json = serde_json::to_string(&issue.linked_prs)?;

    conn.execute(
        "INSERT INTO issues (
            id, repo_id, number, title, body, state, column_id, project_item_id,
            parent_issue_id, author_login, assignees_json, labels_json, linked_prs_json,
            html_url, created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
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
            updated_at = excluded.updated_at",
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
        ],
    )?;
    Ok(())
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

    conn.execute("DELETE FROM issues WHERE id = ?1", [local_issue_id])?;
    upsert_issue(conn, remote_issue)?;

    if let Some((pos, pinned_at)) = was_pinned {
        conn.execute(
            "INSERT OR REPLACE INTO pinned_items (issue_id, position, pinned_at) VALUES (?1, ?2, ?3)",
            params![remote_issue.id, pos, pinned_at],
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
}

fn raw_row_to_issue(raw: RawIssueRow, sub_issues: Vec<SubIssueRef>) -> Issue {
    let assignees: Vec<UserRef> = serde_json::from_str(&raw.assignees_json).unwrap_or_default();
    let labels: Vec<IssueLabel> = serde_json::from_str(&raw.labels_json).unwrap_or_default();
    let linked_prs: Vec<LinkedPr> = serde_json::from_str(&raw.linked_prs_json).unwrap_or_default();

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
    }
}

pub fn get_issue_by_id(conn: &Connection, issue_id: &str) -> AppResult<Issue> {
    let raw = conn
        .query_row(
            "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                    i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                    i.assignees_json, i.labels_json, i.linked_prs_json,
                    i.html_url, i.created_at, i.updated_at,
                    EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id)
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
        let mut stmt =
            conn.prepare("SELECT issue_id FROM pinned_items ORDER BY position ASC, pinned_at ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        ids
    };

    // Load all candidate issues joined with repositories, then build sub-issue trees & apply filters.
    let mut stmt = conn.prepare(
        "SELECT i.id, i.repo_id, r.full_name, i.number, i.title, i.body, i.state,
                i.column_id, i.project_item_id, i.parent_issue_id, i.author_login,
                i.assignees_json, i.labels_json, i.linked_prs_json,
                i.html_url, i.created_at, i.updated_at,
                EXISTS(SELECT 1 FROM pinned_items p WHERE p.issue_id = i.id),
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
        };
        let repo_hidden = row.get::<_, i64>(18)? != 0;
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

    let mut issues = Vec::new();
    for (raw, repo_hidden) in raw_rows {
        if !filter.show_hidden_repos && repo_hidden {
            continue;
        }
        let sub_issues = children_map.remove(&raw.id).unwrap_or_default();
        let issue = raw_row_to_issue(raw, sub_issues);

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
        if let Some(ref user) = current_user_lower {
            let mention_handle = format!("@{user}");
            let keep = match filter.quick_view {
                QuickView::Board => true,
                QuickView::MyIssues => issue
                    .author_login
                    .as_deref()
                    .map(|a| a.eq_ignore_ascii_case(user))
                    .unwrap_or(false),
                QuickView::Assigned => issue
                    .assignees
                    .iter()
                    .any(|a| a.login.eq_ignore_ascii_case(user)),
                QuickView::Mentions => issue.body.to_lowercase().contains(&mention_handle),
            };
            if !keep {
                continue;
            }
        }

        issues.push(issue);
    }

    Ok(BoardSnapshot {
        repositories,
        projects,
        columns,
        issues,
        pinned_issue_ids,
        sync_config,
        sync_status,
        current_user,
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
    upsert_issue_comments(conn, issue_id, std::slice::from_ref(comment))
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

/// Moves an issue to `target_column_id` locally and returns its previous `column_id` for rollback.
pub fn move_issue_column(
    conn: &Connection,
    issue_id: &str,
    target_column_id: &str,
) -> AppResult<Option<String>> {
    let target_col = get_column_by_id(conn, target_column_id)?;
    let existing = get_issue_by_id(conn, issue_id)?;
    let prev_column_id = existing.column_id.clone();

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

    Ok(prev_column_id)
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
    let new_column_id = if let Some(ref cid) = patch.column_id {
        let _ = get_column_by_id(conn, cid)?;
        Some(cid.clone())
    } else {
        existing.column_id
    };

    let new_labels = match &patch.labels {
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
            let prev = move_issue_column(conn, &issue.id, "col-in-progress")?;
            assert_eq!(prev.as_deref(), Some("col-todo"));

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
}
