use std::collections::HashSet;

use chrono::{Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::AppResult;
use crate::models::{
    AddCommentPayload, CreateIssuePayload, MoveStatusPayload, UpdateIssuePayload,
};

pub const ACTION_MOVE_STATUS: &str = "MOVE_STATUS";
pub const ACTION_CREATE_ISSUE: &str = "CREATE_ISSUE";
pub const ACTION_UPDATE_ISSUE: &str = "UPDATE_ISSUE";
pub const ACTION_ADD_COMMENT: &str = "ADD_COMMENT";

pub const STATUS_PENDING: &str = "PENDING";
pub const STATUS_IN_FLIGHT: &str = "IN_FLIGHT";
pub const STATUS_FAILED: &str = "FAILED";

pub const MAX_ATTEMPTS: i64 = 5;

#[derive(Debug, Clone)]
pub struct OutboxJob {
    pub id: i64,
    pub action_type: String,
    pub payload_json: String,
    pub status: String,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub created_at: String,
    pub next_retry_at: Option<String>,
}

#[derive(Debug, Clone)]
pub enum FailureOutcome {
    RetryScheduled {
        attempts: i64,
        next_retry_at: String,
    },
    Exhausted {
        job: OutboxJob,
    },
}

/// Computes exponential backoff in seconds: 5s * 2^attempts, capped at 300s (5 minutes).
pub fn backoff_seconds(attempts: i64) -> i64 {
    let shift = attempts.clamp(0, 6) as u32;
    (5_i64.saturating_mul(1_i64 << shift)).min(300)
}

/// Inserts a new pending mutation job into `sync_outbox`.
pub fn enqueue<T: Serialize>(
    conn: &Connection,
    action_type: &str,
    payload: &T,
) -> AppResult<i64> {
    let payload_json = serde_json::to_string(payload)?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO sync_outbox (action_type, payload_json, status, attempts, last_error, created_at, next_retry_at)
         VALUES (?1, ?2, ?3, 0, NULL, ?4, NULL)",
        params![action_type, payload_json, STATUS_PENDING, now],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Resets any `IN_FLIGHT` jobs left over from a prior abnormal exit back to `PENDING`.
pub fn reset_in_flight_jobs(conn: &Connection) -> AppResult<usize> {
    let count = conn.execute(
        "UPDATE sync_outbox SET status = ?1 WHERE status = ?2",
        params![STATUS_PENDING, STATUS_IN_FLIGHT],
    )?;
    Ok(count)
}

/// Claims the oldest eligible `PENDING` job whose backoff window has elapsed and marks it `IN_FLIGHT`.
pub fn claim_next_pending(conn: &Connection) -> AppResult<Option<OutboxJob>> {
    let now = Utc::now().to_rfc3339();
    let job = conn
        .query_row(
            "SELECT id, action_type, payload_json, status, attempts, last_error, created_at, next_retry_at
             FROM sync_outbox
             WHERE status = ?1
               AND (next_retry_at IS NULL OR next_retry_at <= ?2)
             ORDER BY id ASC
             LIMIT 1",
            params![STATUS_PENDING, now],
            |row| {
                Ok(OutboxJob {
                    id: row.get(0)?,
                    action_type: row.get(1)?,
                    payload_json: row.get(2)?,
                    status: row.get(3)?,
                    attempts: row.get(4)?,
                    last_error: row.get(5)?,
                    created_at: row.get(6)?,
                    next_retry_at: row.get(7)?,
                })
            },
        )
        .optional()?;

    if let Some(mut claimed) = job {
        conn.execute(
            "UPDATE sync_outbox SET status = ?1 WHERE id = ?2",
            params![STATUS_IN_FLIGHT, claimed.id],
        )?;
        claimed.status = STATUS_IN_FLIGHT.to_string();
        Ok(Some(claimed))
    } else {
        Ok(None)
    }
}

/// Marks an outbox job as completed by removing it from the queue.
pub fn mark_completed(conn: &Connection, job_id: i64) -> AppResult<()> {
    conn.execute("DELETE FROM sync_outbox WHERE id = ?1", [job_id])?;
    Ok(())
}

/// Records a failed delivery attempt with exponential backoff, or marks the job permanently `FAILED`.
pub fn record_failure(
    conn: &Connection,
    job_id: i64,
    error_message: &str,
    permanent: bool,
) -> AppResult<FailureOutcome> {
    let mut job = conn.query_row(
        "SELECT id, action_type, payload_json, status, attempts, last_error, created_at, next_retry_at
         FROM sync_outbox
         WHERE id = ?1",
        [job_id],
        |row| {
            Ok(OutboxJob {
                id: row.get(0)?,
                action_type: row.get(1)?,
                payload_json: row.get(2)?,
                status: row.get(3)?,
                attempts: row.get(4)?,
                last_error: row.get(5)?,
                created_at: row.get(6)?,
                next_retry_at: row.get(7)?,
            })
        },
    )?;

    let new_attempts = job.attempts + 1;
    job.attempts = new_attempts;
    job.last_error = Some(error_message.to_string());

    if permanent || new_attempts >= MAX_ATTEMPTS {
        job.status = STATUS_FAILED.to_string();
        job.next_retry_at = None;
        conn.execute(
            "UPDATE sync_outbox
             SET status = ?1, attempts = ?2, last_error = ?3, next_retry_at = NULL
             WHERE id = ?4",
            params![STATUS_FAILED, new_attempts, error_message, job_id],
        )?;
        Ok(FailureOutcome::Exhausted { job })
    } else {
        let delay = backoff_seconds(new_attempts);
        let next_retry = (Utc::now() + Duration::seconds(delay)).to_rfc3339();
        conn.execute(
            "UPDATE sync_outbox
             SET status = ?1, attempts = ?2, last_error = ?3, next_retry_at = ?4
             WHERE id = ?5",
            params![
                STATUS_PENDING,
                new_attempts,
                error_message,
                next_retry,
                job_id
            ],
        )?;
        Ok(FailureOutcome::RetryScheduled {
            attempts: new_attempts,
            next_retry_at: next_retry,
        })
    }
}

/// Rolls back the optimistic local SQLite state for a permanently failed outbox job.
/// Returns `true` if local state was reverted.
pub fn rollback_job(conn: &Connection, job: &OutboxJob) -> AppResult<bool> {
    match job.action_type.as_str() {
        ACTION_MOVE_STATUS => {
            let payload: MoveStatusPayload = serde_json::from_str(&job.payload_json)?;
            let updated = if let Some(ref prev_labels) = payload.previous_labels {
                let labels_json = serde_json::to_string(prev_labels)?;
                conn.execute(
                    "UPDATE issues SET column_id = ?1, labels_json = ?2 WHERE id = ?3",
                    params![payload.previous_column_id, labels_json, payload.issue_id],
                )?
            } else {
                conn.execute(
                    "UPDATE issues SET column_id = ?1 WHERE id = ?2",
                    params![payload.previous_column_id, payload.issue_id],
                )?
            };
            Ok(updated > 0)
        }
        ACTION_CREATE_ISSUE => {
            let payload: CreateIssuePayload = serde_json::from_str(&job.payload_json)?;
            let deleted = conn.execute(
                "DELETE FROM issues WHERE id = ?1",
                [payload.local_issue_id],
            )?;
            Ok(deleted > 0)
        }
        ACTION_UPDATE_ISSUE => {
            let payload: UpdateIssuePayload = serde_json::from_str(&job.payload_json)?;
            let labels_json = serde_json::to_string(&payload.previous_labels)?;
            let assignees_json = serde_json::to_string(&payload.previous_assignees)?;
            let updated = conn.execute(
                "UPDATE issues
                 SET title = ?1, body = ?2, state = ?3, column_id = ?4,
                     labels_json = ?5, assignees_json = ?6
                 WHERE id = ?7",
                params![
                    payload.previous_title,
                    payload.previous_body,
                    payload.previous_state.as_str(),
                    payload.previous_column_id,
                    labels_json,
                    assignees_json,
                    payload.issue_id,
                ],
            )?;
            Ok(updated > 0)
        }
        ACTION_ADD_COMMENT => {
            let payload: AddCommentPayload = serde_json::from_str(&job.payload_json)?;
            if let Some(local_id) = payload.local_comment_id {
                let deleted = conn.execute(
                    "DELETE FROM issue_comments WHERE id = ?1",
                    [local_id],
                )?;
                Ok(deleted > 0)
            } else {
                Ok(false)
            }
        }
        _ => Ok(false),
    }
}

pub fn pending_count(conn: &Connection) -> AppResult<usize> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sync_outbox WHERE status IN (?1, ?2)",
        params![STATUS_PENDING, STATUS_IN_FLIGHT],
        |row| row.get(0),
    )?;
    Ok(count as usize)
}

/// Returns the set of `issue_id`s that currently have a `PENDING` or `IN_FLIGHT`
/// `MOVE_STATUS` or `UPDATE_ISSUE` mutation queued in `sync_outbox`.
/// Used by remote sync upserts to ensure stale GitHub polls never clobber local optimistic state.
pub fn pending_issue_mutations(conn: &Connection) -> AppResult<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT action_type, payload_json
         FROM sync_outbox
         WHERE status IN (?1, ?2)
           AND action_type IN (?3, ?4)",
    )?;
    let rows = stmt.query_map(
        params![
            STATUS_PENDING,
            STATUS_IN_FLIGHT,
            ACTION_MOVE_STATUS,
            ACTION_UPDATE_ISSUE
        ],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;

    let mut protected = HashSet::new();
    for item in rows {
        let (action_type, payload_json) = item?;
        match action_type.as_str() {
            ACTION_MOVE_STATUS => {
                if let Ok(payload) = serde_json::from_str::<MoveStatusPayload>(&payload_json) {
                    protected.insert(payload.issue_id);
                }
            }
            ACTION_UPDATE_ISSUE => {
                if let Ok(payload) = serde_json::from_str::<UpdateIssuePayload>(&payload_json) {
                    protected.insert(payload.issue_id);
                }
            }
            _ => {}
        }
    }
    Ok(protected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{queries, Database};
    use crate::models::{CreateIssueInput, Repository};

    #[test]
    fn outbox_enqueue_claim_retry_and_rollback_lifecycle() {
        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo = Repository {
                id: "R_test".to_string(),
                owner: "Utopiaspace".to_string(),
                name: "scaffolding".to_string(),
                full_name: "Utopiaspace/scaffolding".to_string(),
                is_hidden: false,
                open_issue_count: 0,
                last_synced_at: None,
            };
            queries::upsert_repository(conn, &repo, None)?;

            let issue = queries::create_issue_local(
                conn,
                &CreateIssueInput {
                    repo_id: repo.id.clone(),
                    title: "Test outbox move".to_string(),
                    body: String::new(),
                    column_id: Some("col-todo".to_string()),
                    labels: vec![],
                    assignees: vec![],
                },
                Some("tester"),
            )?;

            let (prev, prev_labels) = queries::move_issue_column(conn, &issue.id, "col-in-review")?;
            let job_id = enqueue(
                conn,
                ACTION_MOVE_STATUS,
                &MoveStatusPayload {
                    issue_id: issue.id.clone(),
                    previous_column_id: prev,
                    previous_labels: Some(prev_labels),
                    target_column_id: "col-in-review".to_string(),
                },
            )?;

            assert_eq!(pending_count(conn)?, 1);

            // Claim job -> IN_FLIGHT
            let claimed = claim_next_pending(conn)?.expect("job should be claimed");
            assert_eq!(claimed.id, job_id);
            assert_eq!(claimed.status, STATUS_IN_FLIGHT);
            assert!(claim_next_pending(conn)?.is_none());

            // Transient failure schedules exponential backoff retry
            let outcome1 = record_failure(conn, job_id, "network timeout", false)?;
            match outcome1 {
                FailureOutcome::RetryScheduled { attempts, .. } => assert_eq!(attempts, 1),
                other => panic!("expected RetryScheduled, got {other:?}"),
            }

            // Permanent failure exhausts job and allows rollback
            let outcome2 = record_failure(conn, job_id, "403 forbidden", true)?;
            match outcome2 {
                FailureOutcome::Exhausted { job } => {
                    assert_eq!(job.status, STATUS_FAILED);
                    let rolled_back = rollback_job(conn, &job)?;
                    assert!(rolled_back);
                }
                other => panic!("expected Exhausted, got {other:?}"),
            }

            // Verify column rolled back to col-todo
            let restored = queries::get_issue_by_id(conn, &issue.id)?;
            assert_eq!(restored.column_id.as_deref(), Some("col-todo"));

            // Enqueue another job and mark completed
            let job2 = enqueue(
                conn,
                ACTION_MOVE_STATUS,
                &MoveStatusPayload {
                    issue_id: issue.id.clone(),
                    previous_column_id: Some("col-todo".to_string()),
                    previous_labels: None,
                    target_column_id: "col-in-progress".to_string(),
                },
            )?;
            let claimed2 = claim_next_pending(conn)?.expect("second job claimed");
            assert_eq!(claimed2.id, job2);
            mark_completed(conn, job2)?;
            assert_eq!(pending_count(conn)?, 0);

            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn exponential_backoff_increases_and_caps() {
        assert_eq!(backoff_seconds(0), 5);
        assert_eq!(backoff_seconds(1), 10);
        assert_eq!(backoff_seconds(2), 20);
        assert_eq!(backoff_seconds(3), 40);
        assert_eq!(backoff_seconds(4), 80);
        assert_eq!(backoff_seconds(10), 300);
    }

    #[test]
    fn prop_outbox_backoff_monotone_bounded_and_rollback_inverts_move() {
        // Property 1: backoff_seconds is non-decreasing and bounded in [5, 300] across all inputs.
        let mut prev = backoff_seconds(-50);
        for attempts in -50..=200 {
            let b = backoff_seconds(attempts);
            assert!(
                (5..=300).contains(&b),
                "backoff out of bounds for attempts={attempts}: {b}"
            );
            assert!(
                b >= prev,
                "backoff not monotone: attempts={attempts} ({b} < {prev})"
            );
            prev = b;
        }

        // Property 2: across 120 randomized column moves, rollback strictly restores the original column.
        let cols = ["col-todo", "col-in-progress", "col-in-review"];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_u64 = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        let db = Database::open_in_memory().unwrap();
        db.with_conn(|conn| {
            let repo = Repository {
                id: "R_prop".to_string(),
                owner: "org".to_string(),
                name: "repo".to_string(),
                full_name: "org/repo".to_string(),
                is_hidden: false,
                open_issue_count: 0,
                last_synced_at: None,
            };
            queries::upsert_repository(conn, &repo, None)?;

            for case in 0..120 {
                let start_col = cols[(next_u64() as usize) % cols.len()];
                let target_col = cols[(next_u64() as usize) % cols.len()];

                let issue = queries::create_issue_local(
                    conn,
                    &CreateIssueInput {
                        repo_id: repo.id.clone(),
                        title: format!("Prop issue {case}"),
                        body: String::new(),
                        column_id: Some(start_col.to_string()),
                        labels: vec![],
                        assignees: vec![],
                    },
                    Some("dev"),
                )?;

                let original_labels = issue.labels.clone();
                let (prev_col, prev_labels) = queries::move_issue_column(conn, &issue.id, target_col)?;
                assert_eq!(prev_col.as_deref(), Some(start_col));
                assert_eq!(prev_labels, original_labels);

                let job_id = enqueue(
                    conn,
                    ACTION_MOVE_STATUS,
                    &MoveStatusPayload {
                        issue_id: issue.id.clone(),
                        previous_column_id: prev_col,
                        previous_labels: Some(prev_labels),
                        target_column_id: target_col.to_string(),
                    },
                )?;
                let claimed = claim_next_pending(conn)?.expect("claimed job");
                assert_eq!(claimed.id, job_id);

                // While IN_FLIGHT, pending_issue_mutations must contain this issue.
                let pending = pending_issue_mutations(conn)?;
                assert!(pending.contains(&issue.id));

                let outcome = record_failure(conn, job_id, "403 forbidden", true)?;
                match outcome {
                    FailureOutcome::Exhausted { job } => {
                        assert!(rollback_job(conn, &job)?);
                    }
                    other => panic!("expected Exhausted, got {other:?}"),
                }

                // After rollback, both column_id AND labels must equal their original pre-move values.
                let restored = queries::get_issue_by_id(conn, &issue.id)?;
                assert_eq!(restored.column_id.as_deref(), Some(start_col));
                assert_eq!(restored.labels, original_labels);
                assert!(!pending_issue_mutations(conn)?.contains(&issue.id));
            }
            Ok(())
        })
        .unwrap();
    }
}
