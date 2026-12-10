use std::collections::HashSet;
use std::sync::Arc;

use chrono::Utc;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, LOCATION};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::warn;

use crate::error::{AppError, AppResult};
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
    #[serde(default)]
    pub comments: u32,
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
            is_hidden: false,
            comments_count: self.comments,
            new_comments_count: 0,
            has_new_comments: false,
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

    /// Fetches a GitHub-hosted image through a strict host allowlist, manually following up to
    /// 6 redirects without leaking `Authorization` headers to non-GitHub hosts (e.g. S3 signed URLs).
    /// Returns a `data:<mime>;base64,<data>` URI capped at 15 MB.
    pub async fn proxy_github_image(
        &self,
        token: Option<&str>,
        raw_url: &str,
    ) -> AppResult<String> {
        const MAX_IMAGE_BYTES: usize = 15 * 1024 * 1024;
        const MAX_REDIRECTS: usize = 6;

        let validated = validate_github_image_url(raw_url)?;
        let initial_blob_parts = parse_github_blob_url(validated);

        let mut current_url = validated.to_string();
        let mut hops = 0usize;

        let mut resp = loop {
            let host = extract_allowed_https_host(&current_url)?;
            let mut req = self.no_redirect_http().get(&current_url);
            if let Some(tok) = token {
                if is_github_auth_host(&host) {
                    req = req.header(AUTHORIZATION, Self::auth_header(tok)?);
                }
            }

            let res = req.send().await?;
            let status = res.status();

            if status.is_redirection() {
                if hops >= MAX_REDIRECTS {
                    return Err(AppError::GitHubApi {
                        status: status.as_u16(),
                        message: "Too many redirects while fetching GitHub image".to_string(),
                    });
                }
                let loc = res
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| AppError::GitHubApi {
                        status: status.as_u16(),
                        message: "Redirect response missing Location header".to_string(),
                    })?;

                let next_url = if loc.starts_with('/') {
                    format!("https://{host}{loc}")
                } else {
                    loc.to_string()
                };
                // Re-validate every redirect target against the strict allowlist.
                validate_github_image_url(&next_url)?;
                current_url = next_url;
                hops += 1;
                continue;
            }

            break res;
        };

        // Private repo `github.com/{owner}/{repo}/blob/{branch}/{path}?raw=true` URLs return
        // 404/401/HTML without browser cookies; fall back cleanly to the authenticated Contents API.
        let need_contents_fallback = if !resp.status().is_success() {
            true
        } else {
            resp.headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.to_ascii_lowercase().starts_with("text/html"))
        };

        if need_contents_fallback {
            if let (Some(tok), Some((owner, repo, branch, path))) = (token, initial_blob_parts) {
                let api_url = format!(
                    "{GITHUB_API_BASE}/repos/{owner}/{repo}/contents/{path}?ref={branch}"
                );
                let api_resp = self
                    .http()
                    .get(&api_url)
                    .header(AUTHORIZATION, Self::auth_header(tok)?)
                    .header(ACCEPT, "application/vnd.github.raw+json")
                    .send()
                    .await?;
                if api_resp.status().is_success() {
                    resp = api_resp;
                }
            }
        }

        if !resp.status().is_success() {
            return Err(AppError::GitHubApi {
                status: resp.status().as_u16(),
                message: format!("Failed to fetch GitHub image (HTTP {})", resp.status().as_u16()),
            });
        }

        if let Some(len) = resp.content_length() {
            if len as usize > MAX_IMAGE_BYTES {
                return Err(AppError::InvalidInput(
                    "Image exceeds the 15 MB proxy size limit".to_string(),
                ));
            }
        }

        let header_ct = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);

        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            if bytes.len().saturating_add(chunk.len()) > MAX_IMAGE_BYTES {
                return Err(AppError::InvalidInput(
                    "Image exceeds the 15 MB proxy size limit".to_string(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }

        let mime = detect_image_mime(header_ct.as_deref(), &bytes).ok_or_else(|| {
            AppError::InvalidInput(
                "Response is not a supported image format (PNG, JPEG, GIF, WebP)".to_string(),
            )
        })?;

        let b64 = encode_base64(&bytes);
        Ok(format!("data:{mime};base64,{b64}"))
    }

    /// Ensures the orphan branch `gh-board-assets` exists in `repo_full_name` without touching `main`.
    async fn ensure_assets_orphan_branch(
        &self,
        token: &str,
        repo_full_name: &str,
    ) -> AppResult<()> {
        const ASSETS_BRANCH: &str = "gh-board-assets";
        let ref_url =
            format!("{GITHUB_API_BASE}/repos/{repo_full_name}/git/ref/heads/{ASSETS_BRANCH}");
        let check = self
            .http()
            .get(&ref_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;

        self.update_rate_limit(check.headers());
        if check.status().is_success() {
            return Ok(());
        }
        if check.status() != StatusCode::NOT_FOUND {
            let _: serde_json::Value = self.parse_json_response(check).await?;
            return Ok(());
        }

        // 1. Create README.md blob
        let blob_url = format!("{GITHUB_API_BASE}/repos/{repo_full_name}/git/blobs");
        let blob_resp = self
            .http()
            .post(&blob_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({
                "content": "# gh-board image assets\n",
                "encoding": "utf-8"
            }))
            .send()
            .await?;
        let blob_val: serde_json::Value = self.parse_json_response(blob_resp).await?;
        let blob_sha = blob_val["sha"]
            .as_str()
            .ok_or_else(|| AppError::GitHubApi {
                status: 500,
                message: "Git blob creation did not return a sha".to_string(),
            })?
            .to_string();

        // 2. Create root tree with README.md
        let tree_url = format!("{GITHUB_API_BASE}/repos/{repo_full_name}/git/trees");
        let tree_resp = self
            .http()
            .post(&tree_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({
                "tree": [{
                    "path": "README.md",
                    "mode": "100644",
                    "type": "blob",
                    "sha": blob_sha
                }]
            }))
            .send()
            .await?;
        let tree_val: serde_json::Value = self.parse_json_response(tree_resp).await?;
        let tree_sha = tree_val["sha"]
            .as_str()
            .ok_or_else(|| AppError::GitHubApi {
                status: 500,
                message: "Git tree creation did not return a sha".to_string(),
            })?
            .to_string();

        // 3. Create orphan commit (parents: [])
        let commit_url = format!("{GITHUB_API_BASE}/repos/{repo_full_name}/git/commits");
        let commit_resp = self
            .http()
            .post(&commit_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({
                "message": "chore: initialize gh-board-assets branch",
                "tree": tree_sha,
                "parents": []
            }))
            .send()
            .await?;
        let commit_val: serde_json::Value = self.parse_json_response(commit_resp).await?;
        let commit_sha = commit_val["sha"]
            .as_str()
            .ok_or_else(|| AppError::GitHubApi {
                status: 500,
                message: "Git commit creation did not return a sha".to_string(),
            })?
            .to_string();

        // 4. Create refs/heads/gh-board-assets (tolerate 422 if another upload raced to create it)
        let refs_url = format!("{GITHUB_API_BASE}/repos/{repo_full_name}/git/refs");
        let ref_resp = self
            .http()
            .post(&refs_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({
                "ref": format!("refs/heads/{ASSETS_BRANCH}"),
                "sha": commit_sha
            }))
            .send()
            .await?;
        self.update_rate_limit(ref_resp.headers());
        if ref_resp.status() == StatusCode::UNPROCESSABLE_ENTITY {
            return Ok(());
        }
        let _: serde_json::Value = self.parse_json_response(ref_resp).await?;
        Ok(())
    }

    /// Uploads a base64-encoded image to the orphan `gh-board-assets` branch in `repo_full_name`
    /// and returns a GitHub `?raw=true` URL that renders natively on github.com.
    pub async fn upload_issue_image(
        &self,
        token: &str,
        repo_full_name: &str,
        filename: &str,
        data_base64: &str,
    ) -> AppResult<String> {
        const MAX_UPLOAD_BYTES: usize = 10 * 1024 * 1024;
        const ASSETS_BRANCH: &str = "gh-board-assets";

        let (owner, repo) = validate_repo_full_name(repo_full_name)?;
        let clean_repo = format!("{owner}/{repo}");
        let safe_name = sanitize_image_filename(filename)?;
        let clean_b64 = clean_and_validate_base64_image(data_base64, MAX_UPLOAD_BYTES)?;

        self.ensure_assets_orphan_branch(token, &clean_repo).await?;

        let ts_ms = Utc::now().timestamp_millis();
        let file_path = format!("images/{ts_ms}-{safe_name}");
        let put_url = format!("{GITHUB_API_BASE}/repos/{clean_repo}/contents/{file_path}");

        let resp = self
            .http()
            .put(&put_url)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/vnd.github+json")
            .json(&json!({
                "message": "chore: attach issue image via Kanbit",
                "content": clean_b64,
                "branch": ASSETS_BRANCH
            }))
            .send()
            .await?;

        let _: serde_json::Value = self.parse_json_response(resp).await?;
        Ok(format!(
            "https://github.com/{clean_repo}/blob/{ASSETS_BRANCH}/{file_path}?raw=true"
        ))
    }
}

// ---------------------------------------------------------------------------
// Image proxy allowlist, filename sanitization, MIME sniffing, & RFC 4648 base64
// ---------------------------------------------------------------------------

fn is_valid_dns_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_valid_subdomain_of(host: &str, suffix: &str) -> bool {
    let Some(prefix) = host.strip_suffix(suffix) else {
        return false;
    };
    !prefix.is_empty() && prefix.split('.').all(is_valid_dns_label)
}

fn is_github_s3_asset_host(host: &str) -> bool {
    let Some(rest) = host.strip_prefix("github-production-user-asset-") else {
        return false;
    };
    let Some(bucket_suffix) = rest.strip_suffix(".s3.amazonaws.com") else {
        return false;
    };
    !bucket_suffix.is_empty()
        && bucket_suffix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Returns `true` ONLY for GitHub-controlled hosts that accept `Authorization: Bearer` tokens.
/// Explicitly returns `false` for S3 signed asset hosts and `*.githubassets.com` to prevent token leaks.
pub fn is_github_auth_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "github.com" || is_valid_subdomain_of(&lower, ".githubusercontent.com")
}

fn extract_allowed_https_host(url: &str) -> AppResult<String> {
    let rest = url.strip_prefix("https://").ok_or_else(|| {
        AppError::InvalidInput("GitHub image URL must use https://".to_string())
    })?;

    let authority_end = rest
        .find(|c| matches!(c, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return Err(AppError::InvalidInput(
            "Invalid authority in GitHub image URL".to_string(),
        ));
    }

    let host_raw = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => {
            return Err(AppError::InvalidInput(
                "Non-standard port is not allowed in GitHub image URL".to_string(),
            ));
        }
        None => authority,
    };

    let host = host_raw.to_ascii_lowercase();
    let allowed = matches!(
        host.as_str(),
        "github.com"
            | "raw.githubusercontent.com"
            | "user-images.githubusercontent.com"
            | "private-user-images.githubusercontent.com"
            | "avatars.githubusercontent.com"
            | "objects.githubusercontent.com"
    ) || is_valid_subdomain_of(&host, ".githubusercontent.com")
        || is_valid_subdomain_of(&host, ".githubassets.com")
        || is_github_s3_asset_host(&host);

    if !allowed {
        return Err(AppError::InvalidInput(format!(
            "Host '{host}' is not on the GitHub image allowlist"
        )));
    }

    Ok(host)
}

/// Validates that `raw` is a clean `https://` URL targeting an allowlisted GitHub image host.
pub fn validate_github_image_url(raw: &str) -> AppResult<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "Image URL cannot be empty".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AppError::InvalidInput(
            "Image URL contains invalid control or whitespace characters".to_string(),
        ));
    }
    let _ = extract_allowed_https_host(trimmed)?;
    Ok(trimmed)
}

/// Parses `https://github.com/{owner}/{repo}/blob/{branch}/{path}[?...]` into its components
/// for private-repo Contents API fallback.
fn parse_github_blob_url(url: &str) -> Option<(String, String, String, String)> {
    let without_query = url.split(['?', '#']).next()?;
    let path = without_query.strip_prefix("https://github.com/")?;
    let mut parts = path.splitn(5, '/');
    let owner = parts.next()?.to_string();
    let repo = parts.next()?.to_string();
    let blob = parts.next()?;
    let branch = parts.next()?.to_string();
    let file_path = parts.next()?.to_string();
    if blob == "blob"
        && !owner.is_empty()
        && !repo.is_empty()
        && !branch.is_empty()
        && !file_path.is_empty()
    {
        Some((owner, repo, branch, file_path))
    } else {
        None
    }
}

/// Validates `owner/repo` format with safe GitHub repository characters.
pub fn validate_repo_full_name(raw: &str) -> AppResult<(&str, &str)> {
    let trimmed = raw.trim();
    let (owner, repo) = trimmed.split_once('/').ok_or_else(|| {
        AppError::InvalidInput("Repository full name must be in 'owner/repo' format".to_string())
    })?;
    let valid_part = |s: &str| {
        !s.is_empty()
            && !s.contains("..")
            && !s.starts_with('.')
            && !s.ends_with('.')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if !valid_part(owner) || !valid_part(repo) || repo.contains('/') {
        return Err(AppError::InvalidInput(format!(
            "Invalid repository full name: '{trimmed}'"
        )));
    }
    Ok((owner, repo))
}

/// Sanitizes an uploaded image filename to `<safe-stem>.<allowed-ext>`.
pub fn sanitize_image_filename(raw: &str) -> AppResult<String> {
    let base = raw
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim();

    let (raw_stem, raw_ext) = base.rsplit_once('.').ok_or_else(|| {
        AppError::InvalidInput("Image filename must include a valid image extension".to_string())
    })?;

    let ext = raw_ext.to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
        return Err(AppError::InvalidInput(format!(
            "Unsupported image extension '.{ext}' (allowed: png, jpg, jpeg, webp, gif)"
        )));
    }

    let mut stem = String::with_capacity(raw_stem.len().min(64));
    let mut prev_dash = false;
    for ch in raw_stem.chars() {
        if stem.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            stem.push(ch);
            prev_dash = false;
        } else if !prev_dash && !stem.is_empty() {
            stem.push('-');
            prev_dash = true;
        }
    }
    let clean_stem = stem.trim_matches(|c| c == '-' || c == '_');
    let final_stem = if clean_stem.is_empty() {
        "image"
    } else {
        clean_stem
    };

    Ok(format!("{final_stem}.{ext}"))
}

/// Strips optional `data:...;base64,` prefix, validates RFC 4648 base64 characters/length,
/// and enforces decoded byte limit.
pub fn clean_and_validate_base64_image(raw: &str, max_bytes: usize) -> AppResult<String> {
    let trimmed = raw.trim();
    let payload = if trimmed.starts_with("data:") {
        let Some((meta, rest)) = trimmed.split_once(',') else {
            return Err(AppError::InvalidInput("Malformed data URI".to_string()));
        };
        if !meta.to_ascii_lowercase().contains(";base64") {
            return Err(AppError::InvalidInput(
                "Image data URI must be base64-encoded".to_string(),
            ));
        }
        rest
    } else {
        trimmed
    };

    let clean: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if clean.is_empty() {
        return Err(AppError::InvalidInput(
            "Image base64 payload cannot be empty".to_string(),
        ));
    }
    if clean.len() % 4 != 0 {
        return Err(AppError::InvalidInput(
            "Invalid base64 length".to_string(),
        ));
    }

    let bytes = clean.as_bytes();
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let data_part = &bytes[..bytes.len() - pad];
    if !data_part
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/')
    {
        return Err(AppError::InvalidInput(
            "Image payload contains invalid base64 characters".to_string(),
        ));
    }

    let decoded_len = (bytes.len() / 4) * 3 - pad;
    if decoded_len == 0 {
        return Err(AppError::InvalidInput(
            "Decoded image payload is empty".to_string(),
        ));
    }
    if decoded_len > max_bytes {
        return Err(AppError::InvalidInput(format!(
            "Image size exceeds the {} MB upload limit",
            max_bytes / (1024 * 1024)
        )));
    }

    Ok(clean)
}

/// Detects a safe raster image MIME type from `Content-Type` header or magic bytes.
pub fn detect_image_mime(content_type: Option<&str>, bytes: &[u8]) -> Option<String> {
    if let Some(ct) = content_type {
        let base = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if matches!(
            base.as_str(),
            "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
        ) {
            return Some(if base == "image/jpg" {
                "image/jpeg".to_string()
            } else {
                base
            });
        }
        // Only allow magic-byte sniffing when header is generic octet-stream or binary.
        if !base.is_empty()
            && base != "application/octet-stream"
            && base != "binary/octet-stream"
        {
            return None;
        }
    }

    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png".to_string())
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg".to_string())
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif".to_string())
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp".to_string())
    } else {
        None
    }
}

/// Pure-Rust RFC 4648 standard Base64 encoder (zero external crate dependencies).
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_base64_for_test(encoded: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let val = |c: u8| -> u8 {
            match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => panic!("unexpected base64 char: {}", c as char),
            }
        };
        for chunk in encoded.as_bytes().chunks(4) {
            let a = val(chunk[0]) as u32;
            let b = val(chunk[1]) as u32;
            let c = if chunk[2] == b'=' { 0 } else { val(chunk[2]) as u32 };
            let d = if chunk[3] == b'=' { 0 } else { val(chunk[3]) as u32 };
            let n = (a << 18) | (b << 12) | (c << 6) | d;
            out.push(((n >> 16) & 0xFF) as u8);
            if chunk[2] != b'=' {
                out.push(((n >> 8) & 0xFF) as u8);
            }
            if chunk[3] != b'=' {
                out.push((n & 0xFF) as u8);
            }
        }
        out
    }

    #[test]
    fn prop_validate_github_image_url_rejects_non_https_control_and_untrusted_hosts() {
        let allowed_urls = [
            "https://github.com/user-attachments/assets/abc-123",
            "https://github.com/org/repo/blob/gh-board-assets/images/1-a.png?raw=true",
            "https://raw.githubusercontent.com/org/repo/main/img.png",
            "https://user-images.githubusercontent.com/12345/abc.png",
            "https://private-user-images.githubusercontent.com/12345/abc.png?jwt=xyz",
            "https://avatars.githubusercontent.com/u/1?v=4",
            "https://objects.githubusercontent.com/github-production-release-asset/1",
            "https://camo.githubusercontent.com/deadbeef",
            "https://github.githubassets.com/images/foo.png",
            "https://github-production-user-asset-6210df.s3.amazonaws.com/1/abc.png?X-Amz-Signature=1",
        ];
        for url in allowed_urls {
            assert!(
                validate_github_image_url(url).is_ok(),
                "expected allowlisted URL to pass: {url}"
            );
        }

        // Verify Authorization header is ONLY permitted on GitHub hosts, never S3 or githubassets.
        assert!(is_github_auth_host("github.com"));
        assert!(is_github_auth_host("private-user-images.githubusercontent.com"));
        assert!(is_github_auth_host("raw.githubusercontent.com"));
        assert!(!is_github_auth_host("github-production-user-asset-6210df.s3.amazonaws.com"));
        assert!(!is_github_auth_host("github.githubassets.com"));
        assert!(!is_github_auth_host("evil.com"));

        let bad_hosts = [
            "evil.com",
            "127.0.0.1",
            "localhost",
            "169.254.169.254",
            "evilgithub.com",
            "github.com.evil.com",
            "raw.githubusercontent.com.evil.com",
            "user@github.com",
            "github.com:8443",
            "my-bucket.s3.amazonaws.com",
            "github-production-user-asset-a.b.s3.amazonaws.com",
            ".githubusercontent.com",
        ];
        let bad_schemes = ["http://", "file://", "javascript:", "ftp://", "data:"];
        let ctrl_chars = ['\n', '\r', '\0', '\t', ' '];

        let mut seed: u64 = 0xCAFE_BABE_1234_5678;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..180 {
            match case % 3 {
                0 => {
                    let host = bad_hosts[(next() as usize) % bad_hosts.len()];
                    let candidate = format!("https://{host}/img/{case}.png");
                    assert!(
                        validate_github_image_url(&candidate).is_err(),
                        "untrusted host must be rejected: {candidate}"
                    );
                }
                1 => {
                    let scheme = bad_schemes[(next() as usize) % bad_schemes.len()];
                    let candidate = format!("{scheme}github.com/user-attachments/assets/{case}");
                    assert!(
                        validate_github_image_url(&candidate).is_err(),
                        "non-https scheme must be rejected: {candidate}"
                    );
                }
                _ => {
                    let ch = ctrl_chars[(next() as usize) % ctrl_chars.len()];
                    let candidate = format!("https://github.com/user-attachments/{ch}a/{case}");
                    assert!(
                        validate_github_image_url(&candidate).is_err(),
                        "control/whitespace char must be rejected: {candidate:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn prop_sanitize_image_filename_safe_and_extension_checked() {
        let valid_exts = ["png", "PNG", "jpg", "JPG", "jpeg", "webp", "gif"];
        let invalid_exts = ["svg", "html", "exe", "js", "bat", "ps1", "txt", ""];
        let prefixes = ["", "../../etc/", "C:\\Users\\test\\", "dir/sub/", ".../"];
        let stems = [
            "screenshot 2026-12-06",
            "my@weird#file!name",
            "___",
            "a".repeat(90).leak(),
            "valid_name-1",
        ];

        let mut seed: u64 = 0xBEEF_1234_ABCD_9876;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for _ in 0..140 {
            let prefix = prefixes[(next() as usize) % prefixes.len()];
            let stem = stems[(next() as usize) % stems.len()];

            let good_ext = valid_exts[(next() as usize) % valid_exts.len()];
            let input = format!("{prefix}{stem}.{good_ext}");
            let safe = sanitize_image_filename(&input).expect("valid image filename should pass");
            assert!(!safe.contains('/') && !safe.contains('\\') && !safe.contains(".."));
            assert!(safe.ends_with(&format!(".{}", good_ext.to_ascii_lowercase())));
            let (out_stem, _) = safe.rsplit_once('.').unwrap();
            assert!(!out_stem.is_empty() && out_stem.len() <= 64);
            assert!(out_stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));

            let bad_ext = invalid_exts[(next() as usize) % invalid_exts.len()];
            let bad_input = format!("{prefix}{stem}.{bad_ext}");
            assert!(
                sanitize_image_filename(&bad_input).is_err(),
                "invalid extension must be rejected: {bad_input}"
            );
        }
    }

    #[test]
    fn prop_base64_encode_roundtrip_and_rfc4648_vectors() {
        // RFC 4648 Section 10 test vectors
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");

        let mut seed: u64 = 0x7777_8888_9999_AAAA;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for _ in 0..150 {
            let len = 1 + ((next() as usize) % 256);
            let mut raw = Vec::with_capacity(len);
            for _ in 0..len {
                raw.push((next() & 0xFF) as u8);
            }
            let encoded = encode_base64(&raw);
            assert_eq!(encoded.len() % 4, 0);
            let cleaned = clean_and_validate_base64_image(
                &format!("data:image/png;base64,{encoded}"),
                10 * 1024 * 1024,
            )
            .expect("encoded base64 should validate");
            assert_eq!(cleaned, encoded);
            assert_eq!(decode_base64_for_test(&cleaned), raw);
        }

        // Over-limit payload must be rejected.
        let ten_bytes = encode_base64(&[1u8; 10]);
        assert!(clean_and_validate_base64_image(&ten_bytes, 5).is_err());
    }

    #[test]
    fn detect_image_mime_sniffs_magic_bytes_and_rejects_html() {
        assert_eq!(
            detect_image_mime(Some("image/png; charset=binary"), b"").as_deref(),
            Some("image/png")
        );
        assert_eq!(
            detect_image_mime(
                Some("application/octet-stream"),
                &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]
            )
            .as_deref(),
            Some("image/png")
        );
        assert_eq!(
            detect_image_mime(None, &[0xFF, 0xD8, 0xFF, 0xE0]).as_deref(),
            Some("image/jpeg")
        );
        assert_eq!(
            detect_image_mime(Some("application/octet-stream"), b"GIF89a...").as_deref(),
            Some("image/gif")
        );
        assert_eq!(
            detect_image_mime(None, b"RIFF1234WEBPdata").as_deref(),
            Some("image/webp")
        );
        assert_eq!(detect_image_mime(Some("text/html"), b"<html>login</html>"), None);
        assert_eq!(
            detect_image_mime(Some("image/svg+xml"), b"<svg><script/></svg>"),
            None
        );
    }
}
