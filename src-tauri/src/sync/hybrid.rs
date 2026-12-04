use std::collections::HashMap;

use async_trait::async_trait;

use crate::db::Database;
use crate::error::SyncError;
use crate::github::GitHubClient;
use crate::models::{BoardColumn, Issue};
use crate::sync::labels::LabelsBackend;
use crate::sync::projects_v2::ProjectsV2Backend;
use crate::sync::{StatusBackend, SyncBatch};

/// Hybrid synchronization backend that updates the GitHub Project v2 `Status` single-select field
/// AND mirrors the corresponding `status:*` label onto the underlying GitHub issue.
pub struct HybridBackend {
    projects: ProjectsV2Backend,
    labels: LabelsBackend,
}

impl HybridBackend {
    pub fn new(
        db: Database,
        github: GitHubClient,
        token: String,
        project_id: String,
        tracked_repo_ids: Vec<String>,
    ) -> Self {
        let projects = ProjectsV2Backend::new(db.clone(), github.clone(), token.clone(), project_id);
        let labels = LabelsBackend::new(db, github, token, tracked_repo_ids);
        Self { projects, labels }
    }
}

#[async_trait]
impl StatusBackend for HybridBackend {
    async fn fetch_columns(&self) -> Result<Vec<BoardColumn>, SyncError> {
        let project_cols = self.projects.fetch_columns().await?;
        if !project_cols.is_empty() {
            Ok(project_cols)
        } else {
            self.labels.fetch_columns().await
        }
    }

    async fn fetch_items(&self, cursor: Option<&str>) -> Result<SyncBatch, SyncError> {
        let project_batch = self.projects.fetch_items(cursor).await?;
        let label_batch = self.labels.fetch_items(None).await?;

        // Merge issues by GitHub node_id, letting Project v2 status & project_item_id take precedence.
        let mut by_id: HashMap<String, Issue> = HashMap::new();
        for issue in label_batch.issues {
            by_id.insert(issue.id.clone(), issue);
        }
        for issue in project_batch.issues {
            by_id.insert(issue.id.clone(), issue);
        }

        let mut repositories = project_batch.repositories;
        repositories.extend(label_batch.repositories);

        Ok(SyncBatch {
            repositories,
            issues: by_id.into_values().collect(),
            next_cursor: project_batch.next_cursor,
            synced_repos: project_batch.synced_repos.max(label_batch.synced_repos),
        })
    }

    async fn move_item_status(
        &self,
        issue_id: &str,
        target_column: &BoardColumn,
    ) -> Result<(), SyncError> {
        // 1. Update GitHub Project v2 Status single-select field.
        self.projects.move_item_status(issue_id, target_column).await?;

        // 2. Mirror the corresponding `status:*` label on the GitHub issue.
        self.labels.move_item_status(issue_id, target_column).await?;

        Ok(())
    }
}
