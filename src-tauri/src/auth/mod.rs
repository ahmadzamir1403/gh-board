use std::time::Duration;

use keyring::Entry;
use serde::Deserialize;
use tauri::{AppHandle, Emitter};
use tokio::process::Command;
use tracing::{info, warn};

use crate::db::{queries, Database};
use crate::error::{AppError, AppResult};
use crate::github::GitHubClient;
use crate::models::{AuthMethod, AuthState, DeviceCodePrompt};

const KEYRING_SERVICE: &str = "gh-board";
const KEYRING_USERNAME: &str = "github_token";
const AUTH_META_KEY: &str = "auth_state_meta";
const REQUIRED_OAUTH_SCOPES: &str = "repo read:org project";
const DEFAULT_OAUTH_CLIENT_ID: &str = "Ov23liepZfuUVJ9QAgZr";

/// Stores the raw GitHub access token securely in the OS credential manager (Windows Credential Manager).
pub fn store_token(token: &str) -> AppResult<()> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USERNAME)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    entry
        .set_password(token)
        .map_err(|e| AppError::Keyring(e.to_string()))
}

/// Retrieves the raw GitHub access token from the OS credential manager.
/// Never expose this return value to the frontend IPC layer.
pub fn get_token() -> AppResult<Option<String>> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USERNAME)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    match entry.get_password() {
        Ok(secret) if !secret.trim().is_empty() => Ok(Some(secret)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(AppError::Keyring(e.to_string())),
    }
}

/// Removes the stored GitHub token from the OS credential manager.
pub fn delete_token() -> AppResult<()> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USERNAME)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(AppError::Keyring(e.to_string())),
    }
}

fn save_auth_meta(db: &Database, state: &AuthState) -> AppResult<()> {
    let serialized = serde_json::to_string(state)?;
    db.with_conn(|conn| queries::set_setting(conn, AUTH_META_KEY, &serialized))
}

fn load_auth_meta(db: &Database) -> AppResult<Option<AuthState>> {
    let raw = db.with_conn(|conn| queries::get_setting(conn, AUTH_META_KEY))?;
    match raw {
        Some(val) => Ok(Some(serde_json::from_str(&val)?)),
        None => Ok(None),
    }
}

/// Immediately discovers accessible repositories (personal + orgs) and Projects v2
/// into SQLite after authentication so organizations appear right away.
pub async fn hydrate_remote_catalog(db: &Database, github: &GitHubClient, token: &str) {
    match github.list_user_repos(token).await {
        Ok(remote_repos) => {
            if let Err(err) = db.with_conn(|conn| {
                for repo in &remote_repos {
                    queries::upsert_repository(conn, repo, None)?;
                }
                Ok(())
            }) {
                warn!("Failed to upsert discovered repositories into SQLite: {err}");
            } else {
                info!("Hydrated {} repositories after authentication", remote_repos.len());
            }
        }
        Err(err) => {
            warn!("Initial repository discovery after auth failed: {err}");
        }
    }

    match github.fetch_viewer_projects(token).await {
        Ok(remote_projects) => {
            let active_id = db
                .with_conn(queries::load_sync_config)
                .ok()
                .and_then(|c| c.active_project_id);
            if let Err(err) = db.with_conn(|conn| {
                for mut proj in remote_projects {
                    proj.is_active = active_id.as_deref() == Some(proj.id.as_str());
                    queries::upsert_project(conn, &proj)?;
                }
                Ok(())
            }) {
                warn!("Failed to upsert discovered Projects v2 into SQLite: {err}");
            }
        }
        Err(err) => {
            // Tolerate missing `project` scope or GraphQL errors cleanly.
            warn!("Initial Projects v2 discovery after auth skipped: {err}");
        }
    }
}

/// Returns the current authentication status without exposing any secret token.
pub async fn auth_status(db: &Database, github: &GitHubClient) -> AppResult<AuthState> {
    let Some(token) = get_token()? else {
        return Ok(AuthState::default());
    };

    if let Some(meta) = load_auth_meta(db)? {
        if meta.authenticated {
            return Ok(meta);
        }
    }

    // Fallback: validate the keyring token against GitHub `/user` to populate metadata.
    match github.validate_token(&token).await {
        Ok(validated) => {
            let state = AuthState {
                authenticated: true,
                method: AuthMethod::Pat,
                username: Some(validated.login),
                avatar_url: validated.avatar_url,
                scopes: validated.scopes,
            };
            save_auth_meta(db, &state)?;
            Ok(state)
        }
        Err(err) => {
            warn!("Stored token validation failed: {err}");
            Ok(AuthState::default())
        }
    }
}

/// Imports a GitHub token by safely invoking `gh auth token`, validates it against `/user`,
/// and stores it in the Windows Credential Manager.
pub async fn import_gh_cli(db: &Database, github: &GitHubClient) -> AppResult<AuthState> {
    let mut cmd = Command::new("gh");
    cmd.args(["auth", "token"]);

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd.output().await.map_err(|e| {
        AppError::Auth(format!(
            "Failed to run `gh auth token` (is GitHub CLI installed and on PATH?): {e}"
        ))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Auth(format!(
            "`gh auth token` exited with status {}: {}",
            output.status,
            stderr.trim()
        )));
    }

    let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if token.is_empty() {
        return Err(AppError::Auth(
            "GitHub CLI returned an empty token. Run `gh auth login` first.".to_string(),
        ));
    }

    let validated = github.validate_token(&token).await?;
    store_token(&token)?;

    let state = AuthState {
        authenticated: true,
        method: AuthMethod::GhCli,
        username: Some(validated.login),
        avatar_url: validated.avatar_url,
        scopes: validated.scopes,
    };
    save_auth_meta(db, &state)?;
    hydrate_remote_catalog(db, github, &token).await;
    info!("Imported GitHub CLI token for {:?}", state.username);
    Ok(state)
}

/// Validates a user-supplied Personal Access Token against GitHub `/user` + `X-OAuth-Scopes`,
/// then stores it in the OS credential manager.
pub async fn set_pat(
    db: &Database,
    github: &GitHubClient,
    raw_token: &str,
) -> AppResult<AuthState> {
    let token = raw_token.trim();
    if token.is_empty() {
        return Err(AppError::InvalidInput(
            "Personal Access Token cannot be empty".to_string(),
        ));
    }

    let validated = github.validate_token(token).await?;
    store_token(token)?;

    let state = AuthState {
        authenticated: true,
        method: AuthMethod::Pat,
        username: Some(validated.login),
        avatar_url: validated.avatar_url,
        scopes: validated.scopes,
    };
    save_auth_meta(db, &state)?;
    hydrate_remote_catalog(db, github, token).await;
    info!("Stored GitHub PAT for {:?}", state.username);
    Ok(state)
}

/// Clears the token from Windows Credential Manager and removes cached auth metadata.
pub fn logout(db: &Database) -> AppResult<()> {
    delete_token()?;
    db.with_conn(|conn| queries::delete_setting(conn, AUTH_META_KEY))?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    #[serde(default = "default_device_interval")]
    interval: u64,
}

fn default_device_interval() -> u64 {
    5
}

#[derive(Debug, Deserialize)]
struct DeviceTokenPollResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    interval: Option<u64>,
}

/// Starts GitHub OAuth Device Flow (`POST https://github.com/login/device/code`), returning
/// `DeviceCodePrompt` immediately and spawning a background task that polls until authorized.
pub async fn start_device_flow(
    app: AppHandle,
    db: Database,
    github: GitHubClient,
) -> AppResult<DeviceCodePrompt> {
    let client_id = std::env::var("GH_BOARD_OAUTH_CLIENT_ID")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_OAUTH_CLIENT_ID.to_string());

    let resp = github
        .http()
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .form(&[
            ("client_id", client_id.as_str()),
            ("scope", REQUIRED_OAUTH_SCOPES),
        ])
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        return Err(AppError::Auth(format!(
            "GitHub device flow initiation failed ({status}): {text}"
        )));
    }

    let body_value: serde_json::Value = resp.json().await?;
    if let Some(err) = body_value.get("error").and_then(|v| v.as_str()) {
        let desc = body_value
            .get("error_description")
            .and_then(|v| v.as_str())
            .unwrap_or("No additional details provided");
        return Err(AppError::Auth(format!(
            "GitHub device flow error: {err} ({desc})"
        )));
    }

    let payload: DeviceCodeResponse = serde_json::from_value(body_value)?;
    let prompt = DeviceCodePrompt {
        user_code: payload.user_code.clone(),
        verification_uri: payload.verification_uri.clone(),
        expires_in: payload.expires_in,
        interval: payload.interval,
    };

    // Spawn background polling task so the IPC command returns the verification code immediately.
    let device_code = payload.device_code;
    let expires_in = payload.expires_in;
    let initial_interval = payload.interval.max(5);

    tauri::async_runtime::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(expires_in);
        let mut poll_secs = initial_interval;

        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(poll_secs)).await;

            let poll_res = github
                .http()
                .post("https://github.com/login/oauth/access_token")
                .header("Accept", "application/json")
                .form(&[
                    ("client_id", client_id.as_str()),
                    ("device_code", device_code.as_str()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
                .send()
                .await;

            let resp = match poll_res {
                Ok(r) => r,
                Err(e) => {
                    warn!("Device flow poll HTTP error: {e}");
                    continue;
                }
            };

            let body: DeviceTokenPollResponse = match resp.json().await {
                Ok(b) => b,
                Err(e) => {
                    warn!("Device flow poll JSON parse error: {e}");
                    continue;
                }
            };

            if let Some(access_token) = body.access_token {
                match github.validate_token(&access_token).await {
                    Ok(validated) => {
                        if let Err(e) = store_token(&access_token) {
                            warn!("Failed to store device-flow token in keyring: {e}");
                            break;
                        }
                        let state = AuthState {
                            authenticated: true,
                            method: AuthMethod::DeviceFlow,
                            username: Some(validated.login),
                            avatar_url: validated.avatar_url,
                            scopes: validated.scopes,
                        };
                        let _ = save_auth_meta(&db, &state);
                        hydrate_remote_catalog(&db, &github, &access_token).await;
                        info!("Completed GitHub OAuth device flow for {:?}", state.username);
                        let _ = app.emit("board:updated", ());
                    }
                    Err(e) => {
                        warn!("Device flow token validation failed: {e}");
                    }
                }
                break;
            }

            match body.error.as_deref() {
                Some("authorization_pending") => continue,
                Some("slow_down") => {
                    poll_secs = body.interval.unwrap_or(poll_secs + 5);
                }
                Some("expired_token") | Some("access_denied") => {
                    warn!(
                        "Device flow ended: {:?} ({:?})",
                        body.error, body.error_description
                    );
                    break;
                }
                other => {
                    warn!(
                        "Unexpected device flow response: {:?} ({:?})",
                        other, body.error_description
                    );
                    break;
                }
            }
        }
    });

    Ok(prompt)
}
