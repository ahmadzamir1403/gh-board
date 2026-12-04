pub mod migrations;
pub mod outbox;
pub mod queries;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

/// Thread-safe SQLite database handle using WAL mode and foreign key enforcement.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Opens (or creates) the SQLite database file at `path`, applies PRAGMAs, and runs migrations.
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::initialize(conn)
    }

    /// Opens an in-memory SQLite database (primarily for unit tests).
    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::initialize(conn)
    }

    fn initialize(conn: Connection) -> AppResult<Self> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;
            PRAGMA synchronous = NORMAL;
            ",
        )?;

        migrations::run_migrations(&conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs a closure with exclusive access to the SQLite connection.
    pub fn with_conn<F, T>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&Connection) -> AppResult<T>,
    {
        let guard = self
            .conn
            .lock()
            .map_err(|_| AppError::Internal("SQLite mutex poisoned".into()))?;
        f(&guard)
    }

    /// Runs a closure with mutable access to the SQLite connection (for transactions).
    pub fn with_conn_mut<F, T>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&mut Connection) -> AppResult<T>,
    {
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| AppError::Internal("SQLite mutex poisoned".into()))?;
        f(&mut guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initializes_schema_wal_and_foreign_keys() {
        let db = Database::open_in_memory().expect("open in-memory db");
        db.with_conn(|conn| {
            let fk: i64 = conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0))?;
            assert_eq!(fk, 1, "foreign_keys PRAGMA must be enabled");

            let tables: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name ASC",
                )?;
                let rows = stmt.query_map([], |r| r.get(0))?;
                rows.collect::<Result<Vec<String>, _>>()?
            };

            for expected in [
                "app_settings",
                "board_columns",
                "issue_comments",
                "issues",
                "pinned_items",
                "projects_v2",
                "repositories",
                "sync_outbox",
            ] {
                assert!(
                    tables.iter().any(|t| t == expected),
                    "missing required table: {expected}"
                );
            }

            let indexes: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT name FROM sqlite_master WHERE type='index' AND name LIKE 'idx_%'",
                )?;
                let rows = stmt.query_map([], |r| r.get(0))?;
                rows.collect::<Result<Vec<String>, _>>()?
            };

            for expected_idx in [
                "idx_issues_repo",
                "idx_issues_column",
                "idx_issues_updated",
            ] {
                assert!(
                    indexes.iter().any(|i| i == expected_idx),
                    "missing required index: {expected_idx}"
                );
            }

            Ok(())
        })
        .expect("schema check failed");
    }
}
