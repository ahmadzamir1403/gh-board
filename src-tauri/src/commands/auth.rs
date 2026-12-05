use std::process::Command;

use tauri::{AppHandle, Emitter, State};

use crate::auth;
use crate::error::{AppError, AppResult};
use crate::models::{AuthState, DeviceCodePrompt};
use crate::AppState;

#[tauri::command]
pub async fn auth_status(state: State<'_, AppState>) -> AppResult<AuthState> {
    auth::auth_status(&state.db, &state.github).await
}

#[tauri::command]
pub async fn auth_start_device_flow(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<DeviceCodePrompt> {
    auth::start_device_flow(app, state.db.clone(), state.github.clone()).await
}

#[tauri::command]
pub async fn auth_import_gh_cli(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<AuthState> {
    let result = auth::import_gh_cli(&state.db, &state.github).await?;
    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(result)
}

#[tauri::command]
pub async fn auth_set_pat(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
) -> AppResult<AuthState> {
    let result = auth::set_pat(&state.db, &state.github, &token).await?;
    state.sync.nudge();
    let _ = app.emit("board:updated", ());
    Ok(result)
}

#[tauri::command]
pub async fn auth_logout(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    auth::logout(&state.db)?;
    let _ = app.emit("board:updated", ());
    Ok(())
}

fn validate_external_url(raw: &str) -> AppResult<&str> {
    let trimmed = raw.trim();
    let valid_scheme = trimmed.starts_with("https://") || trimmed.starts_with("http://");
    if !valid_scheme {
        return Err(AppError::InvalidInput(
            "Only http:// and https:// URLs can be opened externally".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(AppError::InvalidInput(
            "External URL contains invalid control or whitespace characters".to_string(),
        ));
    }
    Ok(trimmed)
}

#[tauri::command]
pub fn open_external_url(url: String) -> AppResult<()> {
    let clean_url = validate_external_url(&url)?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", clean_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(clean_url).spawn()?;
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(clean_url).spawn()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_external_url;

    #[test]
    fn validates_external_urls_safely() {
        assert_eq!(
            validate_external_url("  https://github.com/login/device  ").unwrap(),
            "https://github.com/login/device"
        );
        assert_eq!(
            validate_external_url("http://localhost:1420").unwrap(),
            "http://localhost:1420"
        );
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_external_url("https://github.com/login\n/evil").is_err());
        assert!(validate_external_url("https://github.com/login bad").is_err());
    }

    #[test]
    fn prop_open_external_url_rejects_arbitrary_non_http_and_control_chars() {
        let bad_schemes = [
            "javascript:",
            "file://",
            "cmd://",
            "powershell:",
            "data:text/html,",
            "ftp://",
            "ms-msdt:",
            "vbscript:",
            "smb://",
            "",
            "HTTPS://",
        ];
        let control_chars = ['\n', '\r', '\0', '\t', '\x0b', '\x0c', '\x1b', ' '];

        let mut seed: u64 = 0xA076_1D64_78BD_642F;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for case in 0..160 {
            if case % 2 == 0 {
                // Non-http(s) scheme must always be rejected.
                let scheme = bad_schemes[(next() as usize) % bad_schemes.len()];
                let candidate = format!("{scheme}github.com/org/repo/{case}");
                assert!(
                    validate_external_url(&candidate).is_err(),
                    "expected non-http(s) URL to be rejected: {candidate:?}"
                );
            } else {
                // http(s) URL with embedded control or whitespace char must always be rejected.
                let scheme = if (next() & 1) == 0 {
                    "https://"
                } else {
                    "http://"
                };
                let bad = control_chars[(next() as usize) % control_chars.len()];
                let candidate = format!("{scheme}github.com/org{bad}repo/{case}");
                assert!(
                    validate_external_url(&candidate).is_err(),
                    "expected URL with control/whitespace char to be rejected: {candidate:?}"
                );
            }
        }

        // Well-formed http(s) URLs with leading/trailing whitespace trim cleanly and succeed.
        for case in 0..40 {
            let scheme = if case % 2 == 0 { "https://" } else { "http://" };
            let candidate = format!("  {scheme}github.com/utopiabuilder/repo-{case}?tab=issues#L{case}  ");
            let parsed = validate_external_url(&candidate).expect("valid URL must pass");
            assert_eq!(parsed, candidate.trim());
        }
    }
}
