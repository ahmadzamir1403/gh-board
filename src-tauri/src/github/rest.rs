use std::collections::HashSet;
use std::sync::Arc;

use reqwest::header::{ACCEPT, AUTHORIZATION};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::warn;

use crate::error::AppResult;
use crate::github::{ConditionalResponse, GitHubClient, GITHUB_API_BASE};
use crate::models::{
    Issue, IssueComment, IssueLabel, IssuePatch, IssueState, Repository, UserRef,
};

/// Result of validating a GitHub access token via `GET /user`.
#[derive(Debug, Clone)]
pub struct ValidatedUser {
    pub login: String,
    pub avatar_url: Option<String>,
    pub scopes: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct RestUser {
    pub login: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RestRepo {
    node_id: String,
    name: String,
    full_name: String,
    owner: RestOwner,
    open_issues_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RestOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct RestOrg {
    login: String,
}

#[derive(Debug, Deserialize)]
struct RestSearchIssuesResponse {
    #[serde(default)]
    items: Vec<RestSearchIssueItem>,
}

#[derive(Debug, Deserialize)]
struct RestSearchIssueItem {
    node_id: String,
}

#[derive(Debug, Deserialize)]
pub struct RestLabel {
    pub name: String,
    pub color: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RestIssue {
    pub node_id: String,
    pub number: i64,
    pub title: String,
    pub body: Option<String>,
    pub state: String,
    pub user: Option<RestUser>,
    #[serde(default)]
    pub assignees: Vec<RestUser>,
    #[serde(default)]
    pub labels: Vec<RestLabel>,
    pub html_url: String,
    pub created_at: String,
    pub updated_at: String,
    /// Present on Pull Requests returned by GitHub's `/issues` endpoint.
    pub pull_request: Option<serde_json::Value>,
}

impl RestIssue {
    pub fn into_domain(
        self,
        repo_id: &str,
        repo_full_name: &str,
        column_id: Option<String>,
    ) -> Issue {
        Issue {
            id: self.node_id,
            repo_id: repo_id.to_string(),
            repo_full_name: repo_full_name.to_string(),
            number: self.number,
            title: self.title,
            body: self.body.unwrap_or_default(),
            state: IssueState::from_db(&self.state),
            column_id,
            project_item_id: None,
            parent_issue_id: None,
            author_login: self.user.map(|u| u.login),
            assignees: self
                .assignees
                .into_iter()
                .map(|a| UserRef {
                    login: a.login,
                    avatar_url: a.avatar_url,
                })
                .collect(),
            labels: self
                .labels
                .into_iter()
                .map(|l| IssueLabel {
                    name: l.name,
                    color: l.color,
                    description: l.description,
                })
                .collect(),
            linked_prs: Vec::new(),
            sub_issues: Vec::new(),
            html_url: self.html_url,
            created_at: self.created_at,
            updated_at: self.updated_at,
            is_pinned: false,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RestComment {
    node_id: Option<String>,
    id: u64,
    user: Option<RestUser>,
    body: Option<String>,
    created_at: String,
    updated_at: String,
}

impl From<RestComment> for IssueComment {
    fn from(c: RestComment) -> Self {
        let (author_login, author_avatar_url) = match c.user {
            Some(u) => (u.login, u.avatar_url),
            None => ("ghost".to_string(), None),
        };
        Self {
            id: c.node_id.unwrap_or_else(|| c.id.to_string()),
            author_login,
            author_avatar_url,
            body: c.body.unwrap_or_default(),
            created_at: c.created_at,
            updated_at: c.updated_at,
        }
    }
}

impl GitHubClient {
    /// Validates a token against `GET /user` and extracts `X-OAuth-Scopes`.
    pub async fn validate_token(&self, token: &str) -> AppResult<ValidatedUser> {
        let url = format!("{GITHUB_API_BASE}/user");
        let resp = self
            .http()
            .get(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;

        let scopes = resp
            .headers()
            .get("x-oauth-scopes")
            .and_then(|v| v.to_str().ok())
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let user: RestUser = self.parse_json_response(resp).await?;
        Ok(ValidatedUser {
            login: user.login,
            avatar_url: user.avatar_url,
            scopes,
        })
    }

    /// Lists organization logins the authenticated user belongs to (`GET /user/orgs`).
    pub async fn list_user_orgs(&self, token: &str) -> AppResult<Vec<String>> {
        let mut orgs = Vec::new();
        for page in 1..=5 {
            let url = format!("{GITHUB_API_BASE}/user/orgs?per_page=100&page={page}");
            let resp = self
                .http()
                .get(&url)
                .header(AUTHORIZATION, Self::auth_header(token)?)
                .header(ACCEPT, "application/vnd.github+json")
                .send()
                .await?;

            let batch: Vec<RestOrg> = self.parse_json_response(resp).await?;
            let batch_len = batch.len();
            orgs.extend(batch.into_iter().map(|o| o.login));
            if batch_len < 100 {
                break;
            }
        }
        Ok(orgs)
    }

    /// Lists repositories accessible to the authenticated user across personal repos
    /// (paginated `/user/repos`) and all accessible organizations (`/user/orgs` -> `/orgs/{org}/repos`),
    /// deduplicated by GitHub `node_id`.
    pub async fn list_user_repos(&self, token: &str) -> AppResult<Vec<Repository>> {
        let mut seen = HashSet::new();
        let mut repos = Vec::new();

        // 1. Fetch paginated /user/repos (owner, collaborator, organization_member).
        for page in 1..=5 {
            let url = format!(
                "{GITHUB_API_BASE}/user/repos?affiliation=owner,collaborator,organization_member&sort=updated&per_page=100&page={page}"
            );
            let resp = self
                .http()
                .get(&url)
                .header(AUTHORIZATION, Self::auth_header(token)?)
                .header(ACCEPT, "application/vnd.github+json")
                .send()
                .await?;

            let batch: Vec<RestRepo> = self.parse_json_response(resp).await?;
            let batch_len = batch.len();
            for r in batch {
                if seen.insert(r.node_id.clone()) {
                    repos.push(Repository {
                        id: r.node_id,
                        owner: r.owner.login,
                        name: r.name,
                        full_name: r.full_name,
                        is_hidden: false,
                        open_issue_count: r.open_issues_count.unwrap_or(0),
                        last_synced_at: None,
                    });
                }
            }
            if batch_len < 100 {
                break;
            }
        }

        // 2. Also query /user/orgs -> /orgs/{org}/repos concurrently (bounded concurrency 8)
        //    so org repos beyond /user/repos page limits or SSO/org-only memberships are always discovered.
        match self.list_user_orgs(token).await {
            Ok(orgs) => {
                let sem = Arc::new(Semaphore::new(8));
                let mut set: JoinSet<Vec<Repository>> = JoinSet::new();

                for org in orgs {
                    let client = self.clone();
                    let token = token.to_string();
                    let permit_sem = sem.clone();
                    set.spawn(async move {
                        let Ok(_permit) = permit_sem.acquire_owned().await else {
                            return Vec::new();
                        };
                        let mut org_repos = Vec::new();
                        for page in 1..=5 {
                            let url = format!(
                                "{GITHUB_API_BASE}/orgs/{org}/repos?sort=updated&per_page=100&page={page}"
                            );
                            let auth_header = match Self::auth_header(&token) {
                                Ok(h) => h,
                                Err(err) => {
                                    warn!("Skipping org {org} repos (auth header): {err}");
                                    break;
                                }
                            };
                            let resp = match client
                                .http()
                                .get(&url)
                                .header(AUTHORIZATION, auth_header)
                                .header(ACCEPT, "application/vnd.github+json")
                                .send()
                                .await
                            {
                                Ok(r) => r,
                                Err(err) => {
                                    warn!("Skipping org {org} repos (HTTP error): {err}");
                                    break;
                                }
                            };

                            let batch: Vec<RestRepo> = match client.parse_json_response(resp).await
                            {
                                Ok(b) => b,
                                Err(err) => {
                                    warn!("Skipping org {org} repos: {err}");
                                    break;
                                }
                            };

                            let batch_len = batch.len();
                            for r in batch {
                                org_repos.push(Repository {
                                    id: r.node_id,
                                    owner: r.owner.login,
                                    name: r.name,
                                    full_name: r.full_name,
                                    is_hidden: false,
                                    open_issue_count: r.open_issues_count.unwrap_or(0),
                                    last_synced_at: None,
                                });
                            }
                            if batch_len < 100 {
                                break;
                            }
                        }
                        org_repos
                    });
                }

                while let Some(joined) = set.join_next().await {
                    if let Ok(org_repos) = joined {
                        for repo in org_repos {
                            if seen.insert(repo.id.clone()) {
                                repos.push(repo);
                            }
                        }
                    }
                }
            }
            Err(err) => {
                warn!("Could not list user organizations via /user/orgs: {err}");
            }
        }

        Ok(repos)
    }

    /// Fetches all open issues for `owner/repo` using conditional `ETag` (`If-None-Match`)
    /// on page 1 and paginating subsequent pages when 100 items are returned.
    /// Pull requests are filtered out automatically.
    pub async fn fetch_repo_issues(
        &self,
        token: &str,
        full_name: &str,
        etag: Option<&str>,
    ) -> AppResult<ConditionalResponse<Vec<RestIssue>>> {
        const MAX_ISSUE_PAGES: usize = 10;
        let first_url = format!(
            "{GITHUB_API_BASE}/repos/{full_name}/issues?state=open&per_page=100&page=1"
        );
        match self
            .get_conditional_json::<Vec<RestIssue>>(token, &first_url, etag)
            .await?
        {
            ConditionalResponse::NotModified => Ok(ConditionalResponse::NotModified),
            ConditionalResponse::Modified { data, etag } => {
                let mut raw_len = data.len();
                let mut only_issues: Vec<RestIssue> = data
                    .into_iter()
                    .filter(|item| item.pull_request.is_none())
                    .collect();

                let mut page = 2usize;
                while raw_len == 100 && page <= MAX_ISSUE_PAGES {
                    let next_url = format!(
                        "{GITHUB_API_BASE}/repos/{full_name}/issues?state=open&per_page=100&page={page}"
                    );
                    match self
                        .get_conditional_json::<Vec<RestIssue>>(token, &next_url, None)
                        .await?
                    {
                        ConditionalResponse::Modified {
                            data: next_data, ..
                        } => {
                            raw_len = next_data.len();
                            only_issues.extend(
                                next_data
                                    .into_iter()
                                    .filter(|item| item.pull_request.is_none()),
                            );
                            page += 1;
                        }
                        ConditionalResponse::NotModified => break,
                    }
                }

                Ok(ConditionalResponse::Modified {
                    data: only_issues,
                    etag,
                })
            }
        }
    }

    /// Fetches recently closed issues for `owner/repo` sorted by `updated` desc.
    /// Pull requests are filtered out automatically.
    pub async fn fetch_repo_closed_issues(
        &self,
        token: &str,
        full_name: &str,
        per_page: u32,
    ) -> AppResult<Vec<RestIssue>> {
        let count = per_page.clamp(1, 100);
        let url = format!(
            "{GITHUB_API_BASE}/repos/{full_name}/issues?state=closed&sort=updated&direction=desc&per_page={count}"
        );
        let resp = self
            .http()
            .get(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;

        let raw: Vec<RestIssue> = self.parse_json_response(resp).await?;
        Ok(raw
            .into_iter()
            .filter(|item| item.pull_request.is_none())
            .collect())
    }

    /// Searches GitHub for open issues mentioning `login` (including comment mentions),
    /// paginating up to 3 pages (`per_page=100`) and returning deduplicated issue `node_id`s.
    pub async fn search_mentioned_open_issue_ids(
        &self,
        token: &str,
        login: &str,
    ) -> AppResult<Vec<String>> {
        let trimmed = login.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }

        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        for page in 1..=3 {
            let url = format!(
                "{GITHUB_API_BASE}/search/issues?q=is:issue+is:open+mentions:{trimmed}&per_page=100&page={page}"
            );
            let resp = self
                .http()
                .get(&url)
                .header(AUTHORIZATION, Self::auth_header(token)?)
                .header(ACCEPT, "application/vnd.github+json")
                .send()
                .await?;

            let parsed: RestSearchIssuesResponse = self.parse_json_response(resp).await?;
            let batch_len = parsed.items.len();
            for item in parsed.items {
                if seen.insert(item.node_id.clone()) {
                    ids.push(item.node_id);
                }
            }
            if batch_len < 100 {
                break;
            }
        }
        Ok(ids)
    }

    /// Fetches all comments for an issue.
    pub async fn fetch_issue_comments(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
    ) -> AppResult<Vec<IssueComment>> {
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}/comments?per_page=100");
        let resp = self
            .http()
            .get(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;

        let raw: Vec<RestComment> = self.parse_json_response(resp).await?;
        Ok(raw.into_iter().map(Into::into).collect())
    }

    /// Creates a new GitHub Issue via REST API.
    pub async fn create_issue(
        &self,
        token: &str,
        full_name: &str,
        title: &str,
        body: &str,
        labels: &[String],
        assignees: &[String],
    ) -> AppResult<RestIssue> {
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues");
        let payload = json!({
            "title": title,
            "body": body,
            "labels": labels,
            "assignees": assignees,
        });

        let resp = self
            .http()
            .post(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&payload)
            .send()
            .await?;

        self.parse_json_response(resp).await
    }

    /// Updates title, body, state, labels, or assignees on an existing GitHub Issue.
    pub async fn patch_issue(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
        patch: &IssuePatch,
    ) -> AppResult<RestIssue> {
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}");
        let mut body = serde_json::Map::new();

        if let Some(ref title) = patch.title {
            body.insert("title".to_string(), json!(title));
        }
        if let Some(ref desc) = patch.body {
            body.insert("body".to_string(), json!(desc));
        }
        if let Some(state) = patch.state {
            let state_str = match state {
                IssueState::Open => "open",
                IssueState::Closed => "closed",
            };
            body.insert("state".to_string(), json!(state_str));
        }
        if let Some(ref labels) = patch.labels {
            body.insert("labels".to_string(), json!(labels));
        }
        if let Some(ref assignees) = patch.assignees {
            body.insert("assignees".to_string(), json!(assignees));
        }

        let resp = self
            .http()
            .patch(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&body)
            .send()
            .await?;

        self.parse_json_response(resp).await
    }

    /// Adds one or more labels to an issue (`POST /repos/{full_name}/issues/{number}/labels`).
    pub async fn add_issue_labels(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
        labels: &[String],
    ) -> AppResult<Vec<IssueLabel>> {
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}/labels");
        let resp = self
            .http()
            .post(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({ "labels": labels }))
            .send()
            .await?;

        let raw: Vec<RestLabel> = self.parse_json_response(resp).await?;
        Ok(raw
            .into_iter()
            .map(|l| IssueLabel {
                name: l.name,
                color: l.color,
                description: l.description,
            })
            .collect())
    }

    /// Removes a single label from an issue (`DELETE /repos/{full_name}/issues/{number}/labels/{name}`).
    pub async fn remove_issue_label(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
        label_name: &str,
    ) -> AppResult<()> {
        let encoded = label_name.replace(' ', "%20").replace(':', "%3A");
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}/labels/{encoded}");
        let resp = self
            .http()
            .delete(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;

        self.update_rate_limit(resp.headers());
        // 404 is acceptable when removing a label that was already removed remotely.
        if resp.status().as_u16() == 404 {
            return Ok(());
        }
        let _: serde_json::Value = self.parse_json_response(resp).await?;
        Ok(())
    }

    /// Atomically replaces all labels on an issue, swapping any `status:*` label for `target_status_label`.
    pub async fn swap_status_label(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
        existing_labels: &[String],
        target_status_label: &str,
    ) -> AppResult<Vec<IssueLabel>> {
        let mut next_labels: Vec<String> = existing_labels
            .iter()
            .filter(|l| !l.to_lowercase().starts_with("status:"))
            .cloned()
            .collect();
        next_labels.push(target_status_label.to_string());

        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}/labels");
        let resp = self
            .http()
            .put(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({ "labels": next_labels }))
            .send()
            .await?;

        let raw: Vec<RestLabel> = self.parse_json_response(resp).await?;
        Ok(raw
            .into_iter()
            .map(|l| IssueLabel {
                name: l.name,
                color: l.color,
                description: l.description,
            })
            .collect())
    }

    /// Posts a new comment on an issue (`POST /repos/{full_name}/issues/{number}/comments`).
    pub async fn post_comment(
        &self,
        token: &str,
        full_name: &str,
        number: i64,
        body: &str,
    ) -> AppResult<IssueComment> {
        let url = format!("{GITHUB_API_BASE}/repos/{full_name}/issues/{number}/comments");
        let resp = self
            .http()
            .post(&url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({ "body": body }))
            .send()
            .await?;

        let raw: RestComment = self.parse_json_response(resp).await?;
        Ok(raw.into())
    }
}
