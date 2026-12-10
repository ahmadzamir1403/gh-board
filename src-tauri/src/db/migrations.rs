use rusqlite::Connection;

use crate::error::AppResult;

pub const DEFAULT_LABEL_BOARD_ID: &str = "default-label-board";

const SCHEMA_V1: &str = r#"
-- Connected repositories tracked by the workspace
CREATE TABLE IF NOT EXISTS repositories (
    id              TEXT PRIMARY KEY,
    owner           TEXT NOT NULL,
    name            TEXT NOT NULL,
    full_name       TEXT NOT NULL UNIQUE,
    is_hidden       INTEGER NOT NULL DEFAULT 0,
    etag            TEXT,
    last_synced_at  TEXT
);

-- Linked GitHub Projects v2 (optional, used in Projects v2 & Hybrid modes)
CREATE TABLE IF NOT EXISTS projects_v2 (
    id                  TEXT PRIMARY KEY,
    owner               TEXT NOT NULL,
    number              INTEGER NOT NULL,
    title               TEXT NOT NULL,
    status_field_id     TEXT NOT NULL,
    is_active           INTEGER NOT NULL DEFAULT 0
);

-- Kanban columns (sourced from ProjectV2 status options or user-defined labels)
CREATE TABLE IF NOT EXISTS board_columns (
    id                  TEXT PRIMARY KEY,
    board_id            TEXT NOT NULL,
    name                TEXT NOT NULL,
    position            INTEGER NOT NULL,
    project_option_id   TEXT,
    mapped_label        TEXT
);

-- Cached GitHub Issues
CREATE TABLE IF NOT EXISTS issues (
    id                  TEXT PRIMARY KEY,
    repo_id             TEXT NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    number              INTEGER NOT NULL,
    title               TEXT NOT NULL,
    body                TEXT NOT NULL DEFAULT '',
    state               TEXT NOT NULL,
    column_id           TEXT REFERENCES board_columns(id),
    project_item_id     TEXT,
    parent_issue_id     TEXT,
    author_login        TEXT,
    assignees_json      TEXT NOT NULL DEFAULT '[]',
    labels_json         TEXT NOT NULL DEFAULT '[]',
    linked_prs_json     TEXT NOT NULL DEFAULT '[]',
    html_url            TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    comments_count      INTEGER NOT NULL DEFAULT 0,
    seen_comments_count INTEGER,
    UNIQUE(repo_id, number)
);

-- Locally pinned items (for the top "Pinned" dropzone)
CREATE TABLE IF NOT EXISTS pinned_items (
    issue_id            TEXT PRIMARY KEY REFERENCES issues(id) ON DELETE CASCADE,
    position            INTEGER NOT NULL,
    pinned_at           TEXT NOT NULL
);

-- Locally hidden issues (hidden on this machine without closing on GitHub)
CREATE TABLE IF NOT EXISTS hidden_issues (
    issue_id            TEXT PRIMARY KEY REFERENCES issues(id) ON DELETE CASCADE,
    hidden_at           TEXT NOT NULL
);

-- Outbox queue for optimistic UI mutations
CREATE TABLE IF NOT EXISTS sync_outbox (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    action_type         TEXT NOT NULL,
    payload_json        TEXT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'PENDING',
    attempts            INTEGER NOT NULL DEFAULT 0,
    last_error          TEXT,
    created_at          TEXT NOT NULL,
    next_retry_at       TEXT
);

-- Application settings key-value store (SyncConfig, auth metadata, cursors)
CREATE TABLE IF NOT EXISTS app_settings (
    key                 TEXT PRIMARY KEY,
    value               TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

-- Cached issue comments for offline/fast inspector reads
CREATE TABLE IF NOT EXISTS issue_comments (
    id                  TEXT PRIMARY KEY,
    issue_id            TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
    author_login        TEXT NOT NULL,
    author_avatar_url   TEXT,
    body                TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_issues_repo ON issues(repo_id);
CREATE INDEX IF NOT EXISTS idx_issues_column ON issues(column_id);
CREATE INDEX IF NOT EXISTS idx_issues_updated ON issues(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_outbox_status ON sync_outbox(status, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_comments_issue ON issue_comments(issue_id, created_at ASC);
"#;

/// Applies idempotent database schema migrations and seeds default label-board columns.
pub fn run_migrations(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(SCHEMA_V1)?;
    migrate_issue_comment_columns(conn)?;
    seed_default_label_columns(conn)?;
    Ok(())
}

/// Ensures `comments_count` and `seen_comments_count` exist on existing `issues` tables.
fn migrate_issue_comment_columns(conn: &Connection) -> AppResult<()> {
    let mut stmt = conn.prepare("PRAGMA table_info(issues)")?;
    let cols: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;

    if !cols.iter().any(|c| c == "comments_count") {
        conn.execute(
            "ALTER TABLE issues ADD COLUMN comments_count INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !cols.iter().any(|c| c == "seen_comments_count") {
        conn.execute(
            "ALTER TABLE issues ADD COLUMN seen_comments_count INTEGER",
            [],
        )?;
    }
    Ok(())
}

/// Ensures the default label-based Kanban columns exist on first boot.
pub fn seed_default_label_columns(conn: &Connection) -> AppResult<()> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM board_columns WHERE board_id = ?1",
        [DEFAULT_LABEL_BOARD_ID],
        |row| row.get(0),
    )?;

    if existing == 0 {
        let defaults = [
            ("col-todo", "Todo", 0, "status:todo"),
            ("col-in-progress", "In progress", 1, "status:in-progress"),
            ("col-in-review", "In review", 2, "status:in-review"),
        ];

        for (id, name, pos, label) in defaults {
            conn.execute(
                "INSERT OR IGNORE INTO board_columns (id, board_id, name, position, project_option_id, mapped_label)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
                rusqlite::params![id, DEFAULT_LABEL_BOARD_ID, name, pos, label],
            )?;
        }
    }

    Ok(())
}
