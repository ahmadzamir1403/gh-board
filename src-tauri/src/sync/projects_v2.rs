use async_trait::async_trait;

use crate::db::{queries, Database};
use crate::error::{AppError, SyncError};
use crate::github::GitHubClient;
use crate::models::BoardColumn;
use crate::sync::{StatusBackend, SyncBatch};

/// GitHub Projects v2 synchronization backend using GraphQL `Status` single-select fields.
#[derive(Clone)]
pub struct ProjectsV2Backend {
    db: Database,
    github: GitHubClient,
    token: String,
    project_id: String,
}

impl ProjectsV2Backend {
    pub fn new(db: Database, github: GitHubClient, token: String, project_id: String) -> Self {
        Self {
            db,
            github,
            token,
            project_id,
        }
    }

    pub fn project_id(&self) -> &str {
        &self.project_id
    }
}

#[async_trait]
impl StatusBackend for ProjectsV2Backend {
    async fn fetch_columns(&self) -> Result<Vec<BoardColumn>, SyncError> {
        let (status_field_id, columns) = self
            .github
            .fetch_project_columns(&self.token, &self.project_id)
            .await?;

        // Keep cached project `status_field_id` fresh if the project already exists in SQLite.
        let project_id = self.project_id.clone();
        let _ = self.db.with_conn(|conn| {
            if let Ok(mut proj) = queries::get_project_by_id(conn, &project_id) {
                proj.status_field_id = status_field_id.clone();
                queries::upsert_project(conn, &proj)?;
            }
            Ok(())
        });

        Ok(columns)
    }

    async fn fetch_items(&self, cursor: Option<&str>) -> Result<SyncBatch, SyncError> {
        let mut all_repos = Vec::new();
        let mut all_issues = Vec::new();
        let mut page_after: Option<String> = None;
        let mut max_updated_at: Option<String> = cursor.map(ToOwned::to_owned);

        loop {
            let page = self
                .github
                .fetch_project_items(
                    &self.token,
                    &self.project_id,
                    page_after.as_deref(),
                    cursor,
                )
                .await?;

            all_repos.extend(page.repositories);
            all_issues.extend(page.issues);

            if let Some(ref ts) = page.max_updated_at {
                if max_updated_at
                    .as_deref()
                    .map(|m| ts.as_str() > m)
                    .unwrap_or(true)
                {
                    max_updated_at = Some(ts.clone());
                }
            }

            if !page.has_next_page || page.end_cursor.is_none() {
                break;
            }
            page_after = page.end_cursor;
        }

        let unique_repo_count = {
            let mut ids: Vec<&str> = all_repos.iter().map(|r| r.id.as_str()).collect();
            ids.sort_unstable();
            ids.dedup();
            ids.len()
        };

        Ok(SyncBatch {
            repositories: all_repos,
            issues: all_issues,
            next_cursor: max_updated_at,
            synced_repos: unique_repo_count,
        })
    }

    async fn move_item_status(
        &self,
        issue_id: &str,
        target_column: &BoardColumn,
    ) -> Result<(), SyncError> {
        let option_id = target_column.project_option_id.as_deref().ok_or_else(|| {
            AppError::Sync(format!(
                "Column '{}' is missing a Project v2 project_option_id",
                target_column.name
            ))
        })?;

        let (mut issue, project) = self.db.with_conn(|conn| {
            let issue = queries::get_issue_by_id(conn, issue_id)?;
            let project = queries::get_project_by_id(conn, &self.project_id)?;
            Ok((issue, project))
        })?;

        let status_field_id = if !project.status_field_id.is_empty() {
            project.status_field_id
        } else {
            let (fetched_field_id, _) = self
                .github
                .fetch_project_columns(&self.token, &self.project_id)
                .await?;
            fetched_field_id
        };

        // Ensure the issue is attached to the Project v2 before updating its Status field.
        let project_item_id = match issue.project_item_id.clone() {
            Some(id) => id,
            None => {
                let created_item_id = self
                    .github
                    .add_issue_to_project(&self.token, &self.project_id, &issue.id)
                    .await?;
                issue.project_item_id = Some(created_item_id.clone());
                let _ = self
                    .db
                    .with_conn(|conn| queries::upsert_issue(conn, &issue));
                created_item_id
            }
        };

        self.github
            .update_project_item_status(
                &self.token,
                &self.project_id,
                &project_item_id,
                &status_field_id,
                option_id,
            )
            .await
    }
}
