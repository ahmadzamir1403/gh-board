use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::warn;

use crate::db::migrations::DEFAULT_LABEL_BOARD_ID;
use crate::db::{queries, Database};
use crate::error::SyncError;
use crate::github::{ConditionalResponse, GitHubClient};
use crate::models::{BoardColumn, IssueLabel};
use crate::sync::{StatusBackend, SyncBatch};

/// Converts a Kanban column display name into a normalized `status:*` GitHub label.
///
/// Examples:
/// - `"Todo"` -> `"status:todo"`
/// - `"In progress"` -> `"status:in-progress"`
/// - `"In review"` -> `"status:in-review"`
pub fn column_name_to_status_label(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_end_matches('-');
    format!("status:{trimmed}")
}

/// Returns the target `status:*` label name for a `BoardColumn`.
pub fn target_status_label_for_column(column: &BoardColumn) -> String {
    column
        .mapped_label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| column_name_to_status_label(&column.name))
}

/// Resolves which `BoardColumn` an issue belongs to based on its `status:*` labels.
/// Falls back to the first column (typically `Todo`) if no matching status label is present.
pub fn resolve_column_for_labels(
    labels: &[IssueLabel],
    columns: &[BoardColumn],
) -> Option<String> {
    for label in labels {
        let lower = label.name.to_lowercase();
        if !lower.starts_with("status:") {
            continue;
        }
        for col in columns {
            let expected = target_status_label_for_column(col).to_lowercase();
            if lower == expected {
                return Some(col.id.clone());
            }
        }
    }

    columns.first().map(|c| c.id.clone())
}

/// Label-based synchronization backend mapping Kanban columns to `status:*` issue labels via REST.
#[derive(Clone)]
pub struct LabelsBackend {
    db: Database,
    github: GitHubClient,
    token: String,
    tracked_repo_ids: Vec<String>,
}

impl LabelsBackend {
    pub fn new(
        db: Database,
        github: GitHubClient,
        token: String,
        tracked_repo_ids: Vec<String>,
    ) -> Self {
        Self {
            db,
            github,
            token,
            tracked_repo_ids,
        }
    }
}

#[async_trait]
impl StatusBackend for LabelsBackend {
    async fn fetch_columns(&self) -> Result<Vec<BoardColumn>, SyncError> {
        self.db
            .with_conn(|conn| queries::list_columns_for_board(conn, DEFAULT_LABEL_BOARD_ID))
    }

    async fn fetch_items(&self, _cursor: Option<&str>) -> Result<SyncBatch, SyncError> {
        let columns = self.fetch_columns().await?;

        // Refresh repository discovery whenever tracked_repo_ids is empty so newly authorized
        // orgs/repos (e.g. after switching auth method) are always discovered while preserving
        // existing `is_hidden` preferences via `upsert_repositories_batch`.
        let mut discovered_repos = Vec::new();
        if self.tracked_repo_ids.is_empty() {
            match self.github.list_user_repos(&self.token).await {
                Ok(remote_repos) => {
                    self.db
                        .with_conn(|conn| queries::upsert_repositories_batch(conn, &remote_repos))?;
                    discovered_repos = remote_repos;
                }
                Err(err) => {
                    warn!("Repository discovery failed during label sync, using cached repos: {err}");
                }
            }
        }

        let repos = self.db.with_conn(|conn| {
            let all = queries::list_repositories(conn, false)?;
            if self.tracked_repo_ids.is_empty() {
                Ok(all)
            } else {
                Ok(all
                    .into_iter()
                    .filter(|r| self.tracked_repo_ids.contains(&r.id))
                    .collect())
            }
        })?;

        let now = Utc::now().to_rfc3339();
        let sem = Arc::new(Semaphore::new(8));
        let columns_arc = Arc::new(columns);

        enum RepoFetchOutcome {
            NotModified {
                repo_id: String,
            },
            Modified {
                repo_id: String,
                etag: Option<String>,
                open_issue_ids: Vec<String>,
                issues: Vec<crate::models::Issue>,
            },
            Skipped,
        }

        let mut set: JoinSet<RepoFetchOutcome> = JoinSet::new();
        for repo in repos {
            let existing_etag = self
                .db
                .with_conn(|conn| queries::get_repository_etag(conn, &repo.id))?;
            let github = self.github.clone();
            let token = self.token.clone();
            let cols = columns_arc.clone();
            let permit_sem = sem.clone();

            set.spawn(async move {
                let Ok(_permit) = permit_sem.acquire_owned().await else {
                    return RepoFetchOutcome::Skipped;
                };

                match github
                    .fetch_repo_issues(&token, &repo.full_name, existing_etag.as_deref())
                    .await
                {
                    Ok(ConditionalResponse::NotModified) => {
                        RepoFetchOutcome::NotModified { repo_id: repo.id }
                    }
                    Ok(ConditionalResponse::Modified { data, etag }) => {
                        let mut open_issue_ids = Vec::with_capacity(data.len());
                        let mut mapped = Vec::with_capacity(data.len());
                        for rest_issue in data {
                            open_issue_ids.push(rest_issue.node_id.clone());
                            let domain_labels: Vec<IssueLabel> = rest_issue
                                .labels
                                .iter()
                                .map(|l| IssueLabel {
                                    name: l.name.clone(),
                                    color: l.color.clone(),
                                    description: l.description.clone(),
                                })
                                .collect();
                            let column_id = resolve_column_for_labels(&domain_labels, &cols);
                            mapped.push(rest_issue.into_domain(
                                &repo.id,
                                &repo.full_name,
                                column_id,
                            ));
                        }
                        RepoFetchOutcome::Modified {
                            repo_id: repo.id,
                            etag,
                            open_issue_ids,
                            issues: mapped,
                        }
                    }
                    Err(err) => {
                        warn!("Skipping repo {}: {err}", repo.full_name);
                        RepoFetchOutcome::Skipped
                    }
                }
            });
        }

        let mut issues = Vec::new();
        let mut synced_repos = 0usize;
        let mut outcomes = Vec::new();
        while let Some(joined) = set.join_next().await {
            if let Ok(outcome) = joined {
                outcomes.push(outcome);
            }
        }

        // Apply all per-repo sync metadata and missing-closed reconciliation in a single transaction.
        self.db.with_conn(|conn| {
            let tx = rusqlite::Transaction::new_unchecked(
                conn,
                rusqlite::TransactionBehavior::Immediate,
            )?;
            for outcome in outcomes {
                match outcome {
                    RepoFetchOutcome::NotModified { repo_id } => {
                        queries::update_repository_sync_meta(&tx, &repo_id, None, &now)?;
                        synced_repos += 1;
                    }
                    RepoFetchOutcome::Modified {
                        repo_id,
                        etag,
                        open_issue_ids,
                        issues: repo_issues,
                    } => {
                        queries::mark_missing_open_issues_closed(&tx, &repo_id, &open_issue_ids)?;
                        queries::update_repository_sync_meta(
                            &tx,
                            &repo_id,
                            etag.as_deref(),
                            &now,
                        )?;
                        issues.extend(repo_issues);
                        synced_repos += 1;
                    }
                    RepoFetchOutcome::Skipped => {}
                }
            }
            tx.commit()?;
            Ok(())
        })?;

        Ok(SyncBatch {
            repositories: discovered_repos,
            issues,
            next_cursor: None,
            synced_repos,
        })
    }

    async fn move_item_status(
        &self,
        issue_id: &str,
        target_column: &BoardColumn,
    ) -> Result<(), SyncError> {
        let issue = self
            .db
            .with_conn(|conn| queries::get_issue_by_id(conn, issue_id))?;

        let target_label = target_status_label_for_column(target_column);
        let existing_label_names: Vec<String> =
            issue.labels.iter().map(|l| l.name.clone()).collect();

        let updated_labels = self
            .github
            .swap_status_label(
                &self.token,
                &issue.repo_full_name,
                issue.number,
                &existing_label_names,
                &target_label,
            )
            .await?;

        // Persist authoritative label metadata returned by GitHub.
        let mut refreshed = issue;
        refreshed.labels = updated_labels;
        refreshed.column_id = Some(target_column.id.clone());
        let _ = self
            .db
            .with_conn(|conn| queries::upsert_issue(conn, &refreshed));

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_columns() -> Vec<BoardColumn> {
        vec![
            BoardColumn {
                id: "col-todo".to_string(),
                board_id: DEFAULT_LABEL_BOARD_ID.to_string(),
                name: "Todo".to_string(),
                position: 0,
                project_option_id: None,
                mapped_label: Some("status:todo".to_string()),
            },
            BoardColumn {
                id: "col-in-progress".to_string(),
                board_id: DEFAULT_LABEL_BOARD_ID.to_string(),
                name: "In progress".to_string(),
                position: 1,
                project_option_id: None,
                mapped_label: Some("status:in-progress".to_string()),
            },
            BoardColumn {
                id: "col-in-review".to_string(),
                board_id: DEFAULT_LABEL_BOARD_ID.to_string(),
                name: "In review".to_string(),
                position: 2,
                project_option_id: None,
                mapped_label: Some("status:in-review".to_string()),
            },
        ]
    }

    #[test]
    fn normalizes_column_names_to_status_labels() {
        assert_eq!(column_name_to_status_label("Todo"), "status:todo");
        assert_eq!(
            column_name_to_status_label("In progress"),
            "status:in-progress"
        );
        assert_eq!(
            column_name_to_status_label("In Review!!"),
            "status:in-review"
        );
        assert_eq!(
            column_name_to_status_label("  Ready for QA  "),
            "status:ready-for-qa"
        );
    }

    #[test]
    fn resolves_column_from_status_labels_with_todo_fallback() {
        let cols = sample_columns();

        let in_review_labels = vec![
            IssueLabel {
                name: "bug".to_string(),
                color: "d73a4a".to_string(),
                description: None,
            },
            IssueLabel {
                name: "status:in-review".to_string(),
                color: "1f6feb".to_string(),
                description: None,
            },
        ];
        assert_eq!(
            resolve_column_for_labels(&in_review_labels, &cols).as_deref(),
            Some("col-in-review")
        );

        // Case-insensitive match
        let upper_labels = vec![IssueLabel {
            name: "STATUS:IN-PROGRESS".to_string(),
            color: "1f6feb".to_string(),
            description: None,
        }];
        assert_eq!(
            resolve_column_for_labels(&upper_labels, &cols).as_deref(),
            Some("col-in-progress")
        );

        // No status label -> falls back to first column (Todo)
        let unlabeled = vec![IssueLabel {
            name: "enhancement".to_string(),
            color: "a2eeef".to_string(),
            description: None,
        }];
        assert_eq!(
            resolve_column_for_labels(&unlabeled, &cols).as_deref(),
            Some("col-todo")
        );
    }

    #[test]
    fn prop_label_column_resolution_total_and_case_insensitive() {
        let cols = sample_columns();
        let noise_labels = [
            "bug",
            "enhancement",
            "priority:high",
            "needs-triage",
            "frontend",
            "status:unknown-custom",
        ];

        let mut seed: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for _ in 0..160 {
            let mut labels: Vec<IssueLabel> = Vec::new();
            let noise_count = (next() as usize) % 4;
            for _ in 0..noise_count {
                let name = noise_labels[(next() as usize) % noise_labels.len()];
                labels.push(IssueLabel {
                    name: name.to_string(),
                    color: "30363d".to_string(),
                    description: None,
                });
            }

            let include_status = (next() & 1) == 1;
            let expected_col_id = if include_status {
                let col_idx = (next() as usize) % cols.len();
                let target_col = &cols[col_idx];
                let raw_label = target_status_label_for_column(target_col);
                // Randomly vary ASCII casing of every character in the status label.
                let mixed: String = raw_label
                    .chars()
                    .map(|c| {
                        if (next() & 1) == 1 {
                            c.to_ascii_uppercase()
                        } else {
                            c.to_ascii_lowercase()
                        }
                    })
                    .collect();
                let insert_pos = (next() as usize) % (labels.len() + 1);
                labels.insert(
                    insert_pos,
                    IssueLabel {
                        name: mixed,
                        color: "1f6feb".to_string(),
                        description: None,
                    },
                );
                target_col.id.as_str()
            } else {
                cols[0].id.as_str()
            };

            let resolved = resolve_column_for_labels(&labels, &cols);
            assert_eq!(
                resolved.as_deref(),
                Some(expected_col_id),
                "labels={labels:?} should resolve to {expected_col_id}"
            );
        }

        // Empty columns always returns None cleanly without panicking.
        assert_eq!(resolve_column_for_labels(&[], &[]), None);
    }
}
