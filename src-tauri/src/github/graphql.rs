use reqwest::header::{ACCEPT, AUTHORIZATION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::github::{GitHubClient, GITHUB_GRAPHQL_URL};
use crate::models::{
    BoardColumn, Issue, IssueLabel, IssueState, LinkedPr, ProjectV2Summary, Repository,
    SubIssueRef, UserRef,
};
use crate::sync::labels::column_name_to_status_label;

#[derive(Debug, Serialize)]
struct GraphQLRequest<'a> {
    query: &'a str,
    variables: Value,
}

#[derive(Debug, Deserialize)]
struct GraphQLResponse<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<GraphQLErrorItem>,
}

#[derive(Debug, Deserialize)]
struct GraphQLErrorItem {
    message: String,
}

/// Paginated batch of GitHub Project v2 items with updatedAt delta cursor tracking.
#[derive(Debug, Clone)]
pub struct ProjectItemsPage {
    pub repositories: Vec<Repository>,
    pub issues: Vec<Issue>,
    pub end_cursor: Option<String>,
    pub has_next_page: bool,
    pub max_updated_at: Option<String>,
}

impl GitHubClient {
    async fn execute_graphql<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
        query: &str,
        variables: Value,
    ) -> AppResult<T> {
        let resp = self
            .http()
            .post(GITHUB_GRAPHQL_URL)
            .header(AUTHORIZATION, Self::auth_header(token)?)
            .header(ACCEPT, "application/json")
            .json(&GraphQLRequest { query, variables })
            .send()
            .await?;

        let parsed: GraphQLResponse<T> = self.parse_json_response(resp).await?;

        if !parsed.errors.is_empty() {
            let joined = parsed
                .errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ");
            return Err(AppError::GraphQL(joined));
        }

        parsed
            .data
            .ok_or_else(|| AppError::GraphQL("GraphQL response contained no data".to_string()))
    }

    /// Lists GitHub Projects v2 accessible to the authenticated viewer (user + org projects).
    pub async fn fetch_viewer_projects(&self, token: &str) -> AppResult<Vec<ProjectV2Summary>> {
        const QUERY: &str = r#"
            query ViewerProjects {
              viewer {
                login
                projectsV2(first: 20) {
                  nodes {
                    id
                    number
                    title
                    field(name: "Status") {
                      ... on ProjectV2SingleSelectField {
                        id
                      }
                    }
                  }
                }
                organizations(first: 15) {
                  nodes {
                    login
                    projectsV2(first: 20) {
                      nodes {
                        id
                        number
                        title
                        field(name: "Status") {
                          ... on ProjectV2SingleSelectField {
                            id
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
        "#;

        let data: Value = self.execute_graphql(token, QUERY, json!({})).await?;
        let mut projects = Vec::new();

        let viewer_login = data["viewer"]["login"]
            .as_str()
            .unwrap_or("viewer")
            .to_string();

        if let Some(nodes) = data["viewer"]["projectsV2"]["nodes"].as_array() {
            for node in nodes {
                if let Some(summary) = parse_project_summary(node, &viewer_login) {
                    projects.push(summary);
                }
            }
        }

        if let Some(orgs) = data["viewer"]["organizations"]["nodes"].as_array() {
            for org in orgs {
                let org_login = org["login"].as_str().unwrap_or("org").to_string();
                if let Some(nodes) = org["projectsV2"]["nodes"].as_array() {
                    for node in nodes {
                        if let Some(summary) = parse_project_summary(node, &org_login) {
                            projects.push(summary);
                        }
                    }
                }
            }
        }

        Ok(projects)
    }

    /// Fetches the `Status` single-select field ID and its ordered column options for a Project v2.
    pub async fn fetch_project_columns(
        &self,
        token: &str,
        project_id: &str,
    ) -> AppResult<(String, Vec<BoardColumn>)> {
        const QUERY: &str = r#"
            query ProjectStatusField($projectId: ID!) {
              node(id: $projectId) {
                ... on ProjectV2 {
                  id
                  field(name: "Status") {
                    ... on ProjectV2SingleSelectField {
                      id
                      name
                      options {
                        id
                        name
                      }
                    }
                  }
                }
              }
            }
        "#;

        let data: Value = self
            .execute_graphql(token, QUERY, json!({ "projectId": project_id }))
            .await?;

        let field = &data["node"]["field"];
        let status_field_id = field["id"]
            .as_str()
            .ok_or_else(|| {
                AppError::GraphQL(format!(
                    "Project {project_id} does not expose a single-select Status field"
                ))
            })?
            .to_string();

        let options = field["options"].as_array().cloned().unwrap_or_default();
        let mut columns = Vec::with_capacity(options.len());
        for (idx, opt) in options.iter().enumerate() {
            let opt_id = match opt["id"].as_str() {
                Some(id) => id.to_string(),
                None => continue,
            };
            let name = opt["name"].as_str().unwrap_or("Untitled").to_string();
            let mapped_label = Some(column_name_to_status_label(&name));
            columns.push(BoardColumn {
                id: format!("pv2-{project_id}-{opt_id}"),
                board_id: project_id.to_string(),
                name,
                position: idx as i32,
                project_option_id: Some(opt_id),
                mapped_label,
            });
        }

        Ok((status_field_id, columns))
    }

    /// Fetches paginated Project v2 items with `updatedAt` delta cursor filtering.
    pub async fn fetch_project_items(
        &self,
        token: &str,
        project_id: &str,
        after_cursor: Option<&str>,
        updated_since: Option<&str>,
    ) -> AppResult<ProjectItemsPage> {
        const QUERY: &str = r#"
            query ProjectItems($projectId: ID!, $after: String) {
              node(id: $projectId) {
                ... on ProjectV2 {
                  items(first: 50, after: $after) {
                    pageInfo {
                      hasNextPage
                      endCursor
                    }
                    nodes {
                      id
                      updatedAt
                      fieldValueByName(name: "Status") {
                        ... on ProjectV2ItemFieldSingleSelectValue {
                          optionId
                          name
                        }
                      }
                      content {
                        ... on Issue {
                          id
                          number
                          title
                          body
                          state
                          url
                          createdAt
                          updatedAt
                          comments {
                            totalCount
                          }
                          author {
                            login
                          }
                          repository {
                            id
                            name
                            nameWithOwner
                            owner {
                              login
                            }
                          }
                          assignees(first: 10) {
                            nodes {
                              login
                              avatarUrl
                            }
                          }
                          labels(first: 20) {
                            nodes {
                              name
                              color
                              description
                            }
                          }
                          closedByPullRequestsReferences(first: 10) {
                            nodes {
                              number
                              title
                              state
                              url
                            }
                          }
                        }
                      }
                    }
                  }
                }
              }
            }
        "#;

        let data: Value = self
            .execute_graphql(
                token,
                QUERY,
                json!({
                    "projectId": project_id,
                    "after": after_cursor,
                }),
            )
            .await?;

        let items_obj = &data["node"]["items"];
        let has_next_page = items_obj["pageInfo"]["hasNextPage"]
            .as_bool()
            .unwrap_or(false);
        let end_cursor = items_obj["pageInfo"]["endCursor"]
            .as_str()
            .map(ToOwned::to_owned);

        let mut repositories = Vec::new();
        let mut issues = Vec::new();
        let mut max_updated_at: Option<String> = updated_since.map(ToOwned::to_owned);

        if let Some(nodes) = items_obj["nodes"].as_array() {
            for item in nodes {
                let item_id = match item["id"].as_str() {
                    Some(id) => id.to_string(),
                    None => continue,
                };
                let item_updated_at = item["updatedAt"].as_str().unwrap_or_default();

                // Skip unchanged items when performing an incremental updatedAt delta sync.
                if let Some(since) = updated_since {
                    let content_updated = item["content"]["updatedAt"].as_str().unwrap_or_default();
                    if !item_updated_at.is_empty()
                        && item_updated_at <= since
                        && content_updated <= since
                    {
                        continue;
                    }
                }

                let content = &item["content"];
                let Some(issue_id) = content["id"].as_str() else {
                    // Draft issue or pull request — skip non-Issue nodes.
                    continue;
                };

                let repo_node = &content["repository"];
                let Some(repo_id) = repo_node["id"].as_str() else {
                    continue;
                };
                let repo_name = repo_node["name"].as_str().unwrap_or_default().to_string();
                let repo_owner = repo_node["owner"]["login"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let repo_full_name = repo_node["nameWithOwner"]
                    .as_str()
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| format!("{repo_owner}/{repo_name}"));

                repositories.push(Repository {
                    id: repo_id.to_string(),
                    owner: repo_owner,
                    name: repo_name,
                    full_name: repo_full_name.clone(),
                    is_hidden: false,
                    open_issue_count: 0,
                    last_synced_at: None,
                });

                let option_id = item["fieldValueByName"]["optionId"].as_str();
                let column_id = option_id.map(|oid| format!("pv2-{project_id}-{oid}"));

                let assignees = content["assignees"]["nodes"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|u| {
                                Some(UserRef {
                                    login: u["login"].as_str()?.to_string(),
                                    avatar_url: u["avatarUrl"].as_str().map(ToOwned::to_owned),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                let labels = content["labels"]["nodes"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|l| {
                                Some(IssueLabel {
                                    name: l["name"].as_str()?.to_string(),
                                    color: l["color"].as_str().unwrap_or("30363d").to_string(),
                                    description: l["description"].as_str().map(ToOwned::to_owned),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                let linked_prs = content["closedByPullRequestsReferences"]["nodes"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|pr| {
                                Some(LinkedPr {
                                    number: pr["number"].as_i64()?,
                                    title: pr["title"].as_str().unwrap_or_default().to_string(),
                                    state: pr["state"].as_str().unwrap_or("OPEN").to_string(),
                                    html_url: pr["url"].as_str().unwrap_or_default().to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                let updated_at = content["updatedAt"]
                    .as_str()
                    .unwrap_or(item_updated_at)
                    .to_string();

                let effective_ts = if item_updated_at > updated_at.as_str() {
                    item_updated_at
                } else {
                    updated_at.as_str()
                };
                if !effective_ts.is_empty()
                    && max_updated_at
                        .as_deref()
                        .map(|m| effective_ts > m)
                        .unwrap_or(true)
                {
                    max_updated_at = Some(effective_ts.to_string());
                }

                issues.push(Issue {
                    id: issue_id.to_string(),
                    repo_id: repo_id.to_string(),
                    repo_full_name,
                    number: content["number"].as_i64().unwrap_or_default(),
                    title: content["title"].as_str().unwrap_or_default().to_string(),
                    body: content["body"].as_str().unwrap_or_default().to_string(),
                    state: IssueState::from_db(content["state"].as_str().unwrap_or("OPEN")),
                    column_id,
                    project_item_id: Some(item_id),
                    parent_issue_id: None,
                    author_login: content["author"]["login"].as_str().map(ToOwned::to_owned),
                    assignees,
                    labels,
                    linked_prs,
                    sub_issues: Vec::new(),
                    html_url: content["url"].as_str().unwrap_or_default().to_string(),
                    created_at: content["createdAt"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    updated_at,
                    is_pinned: false,
                    is_hidden: false,
                    comments_count: content["comments"]["totalCount"]
                        .as_u64()
                        .unwrap_or(0) as u32,
                    new_comments_count: 0,
                    has_new_comments: false,
                });
            }
        }

        Ok(ProjectItemsPage {
            repositories,
            issues,
            end_cursor,
            has_next_page,
            max_updated_at,
        })
    }

    /// Updates a Project v2 item's `Status` single-select field via `updateProjectV2ItemFieldValue`.
    pub async fn update_project_item_status(
        &self,
        token: &str,
        project_id: &str,
        item_id: &str,
        status_field_id: &str,
        option_id: &str,
    ) -> AppResult<()> {
        const MUTATION: &str = r#"
            mutation UpdateProjectItemStatus(
              $projectId: ID!,
              $itemId: ID!,
              $fieldId: ID!,
              $optionId: String!
            ) {
              updateProjectV2ItemFieldValue(
                input: {
                  projectId: $projectId
                  itemId: $itemId
                  fieldId: $fieldId
                  value: { singleSelectOptionId: $optionId }
                }
              ) {
                projectV2Item {
                  id
                }
              }
            }
        "#;

        let _: Value = self
            .execute_graphql(
                token,
                MUTATION,
                json!({
                    "projectId": project_id,
                    "itemId": item_id,
                    "fieldId": status_field_id,
                    "optionId": option_id,
                }),
            )
            .await?;

        Ok(())
    }

    /// Adds an existing GitHub Issue (`content_id` node ID) to a Project v2, returning the `ProjectV2Item` ID.
    pub async fn add_issue_to_project(
        &self,
        token: &str,
        project_id: &str,
        content_id: &str,
    ) -> AppResult<String> {
        const MUTATION: &str = r#"
            mutation AddIssueToProject($projectId: ID!, $contentId: ID!) {
              addProjectV2ItemById(input: { projectId: $projectId, contentId: $contentId }) {
                item {
                  id
                }
              }
            }
        "#;

        let data: Value = self
            .execute_graphql(
                token,
                MUTATION,
                json!({
                    "projectId": project_id,
                    "contentId": content_id,
                }),
            )
            .await?;

        data["addProjectV2ItemById"]["item"]["id"]
            .as_str()
            .map(ToOwned::to_owned)
            .ok_or_else(|| {
                AppError::GraphQL("addProjectV2ItemById returned no item ID".to_string())
            })
    }

    /// Queries sub-issues and linked Pull Requests for a single issue (lazy inspector enrichment).
    pub async fn fetch_issue_relations(
        &self,
        token: &str,
        owner: &str,
        repo: &str,
        number: i64,
    ) -> AppResult<(Vec<SubIssueRef>, Vec<LinkedPr>)> {
        const QUERY: &str = r#"
            query IssueRelations($owner: String!, $repo: String!, $number: Int!) {
              repository(owner: $owner, name: $repo) {
                issue(number: $number) {
                  trackedIssues(first: 25) {
                    nodes {
                      id
                      number
                      title
                      state
                      url
                    }
                  }
                  closedByPullRequestsReferences(first: 15) {
                    nodes {
                      number
                      title
                      state
                      url
                    }
                  }
                }
              }
            }
        "#;

        let data: Value = self
            .execute_graphql(
                token,
                QUERY,
                json!({
                    "owner": owner,
                    "repo": repo,
                    "number": number,
                }),
            )
            .await?;

        let issue_node = &data["repository"]["issue"];
        let sub_issues = issue_node["trackedIssues"]["nodes"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|n| {
                        Some(SubIssueRef {
                            id: n["id"].as_str()?.to_string(),
                            number: n["number"].as_i64()?,
                            title: n["title"].as_str().unwrap_or_default().to_string(),
                            state: IssueState::from_db(n["state"].as_str().unwrap_or("OPEN")),
                            html_url: n["url"].as_str().map(ToOwned::to_owned),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let linked_prs = issue_node["closedByPullRequestsReferences"]["nodes"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|pr| {
                        Some(LinkedPr {
                            number: pr["number"].as_i64()?,
                            title: pr["title"].as_str().unwrap_or_default().to_string(),
                            state: pr["state"].as_str().unwrap_or("OPEN").to_string(),
                            html_url: pr["url"].as_str().unwrap_or_default().to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok((sub_issues, linked_prs))
    }
}

fn parse_project_summary(node: &Value, owner: &str) -> Option<ProjectV2Summary> {
    let id = node["id"].as_str()?.to_string();
    let number = node["number"].as_i64()?;
    let title = node["title"].as_str()?.to_string();
    let status_field_id = node["field"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_string();

    Some(ProjectV2Summary {
        id,
        owner: owner.to_string(),
        number,
        title,
        status_field_id,
        is_active: false,
    })
}
