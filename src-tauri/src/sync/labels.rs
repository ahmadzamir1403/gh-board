use async_trait::async_trait;
use chrono::Utc;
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
        // existing `is_hidden` preferences via `upsert_repository`.
        let mut discovered_repos = Vec::new();
        if self.tracked_repo_ids.is_empty() {
            match self.github.list_user_repos(&self.token).await {
                Ok(remote_repos) => {
                    self.db.with_conn(|conn| {
                        for repo in &remote_repos {
                            queries::upsert_repository(conn, repo, None)?;
                        }
                        Ok(())
                    })?;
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

        let mut issues = Vec::new();
        let mut synced_repos = 0usize;
        let now = Utc::now().to_rfc3339();

        for repo in &repos {
            let existing_etag = self
                .db
                .with_conn(|conn| queries::get_repository_etag(conn, &repo.id))?;

            match self
                .github
                .fetch_repo_issues(&self.token, &repo.full_name, existing_etag.as_deref())
                .await
            {
                Ok(ConditionalResponse::NotModified) => {
                    self.db.with_conn(|conn| {
                        queries::update_repository_sync_meta(conn, &repo.id, None, &now)
                    })?;
                    synced_repos += 1;
                }
                Ok(ConditionalResponse::Modified { data, etag }) => {
                    let mut open_issue_ids = Vec::with_capacity(data.len());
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
                        let column_id = resolve_column_for_labels(&domain_labels, &columns);
                        issues.push(rest_issue.into_domain(&repo.id, &repo.full_name, column_id));
                    }

                    self.db.with_conn(|conn| {
                        queries::mark_missing_open_issues_closed(conn, &repo.id, &open_issue_ids)?;
                        queries::update_repository_sync_meta(
                            conn,
                            &repo.id,
                            etag.as_deref(),
                            &now,
                        )
                    })?;
                    synced_repos += 1;
                }
                Err(err) => {
                    warn!("Skipping repo {}: {err}", repo.full_name);
                    continue;
                }
            }
        }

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
}
