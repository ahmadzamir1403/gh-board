use serde::{Deserialize, Serialize};
use tauri::WebviewWindow;

use crate::error::{AppError, AppResult};

const MAX_DROP_URL_LEN: usize = 2048;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DropPasteResult {
    pub pasted: bool,
    pub reason: Option<String>,
}

/// Validates that a URL to be typed into an external window is strictly `http(s)://`
/// and contains no whitespace or control characters (preventing accidental Enter/newline injection).
pub fn validate_drop_url(raw: &str) -> AppResult<&str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err(AppError::InvalidInput(
            "URL contains invalid control characters".to_string(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DROP_URL_LEN {
        return Err(AppError::InvalidInput(
            "Issue URL is empty or exceeds maximum length".to_string(),
        ));
    }
    let valid_scheme = trimmed.starts_with("https://") || trimmed.starts_with("http://");
    if !valid_scheme {
        return Err(AppError::InvalidInput(
            "Only http:// and https:// URLs can be pasted via external drop".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace()) {
        return Err(AppError::InvalidInput(
            "URL contains invalid whitespace characters".to_string(),
        ));
    }
    Ok(trimmed)
}

#[tauri::command]
pub async fn drop_issue_link_at_cursor(
    window: WebviewWindow,
    url: String,
) -> AppResult<DropPasteResult> {
    let clean_url = validate_drop_url(&url)?.to_string();

    #[cfg(target_os = "windows")]
    {
        let self_hwnd = window
            .hwnd()
            .map(|h| h.0 as usize)
            .map_err(|e| AppError::InvalidInput(format!("Unable to resolve window handle: {e}")))?;

        tokio::task::spawn_blocking(move || win32::paste_url_at_cursor(self_hwnd, &clean_url))
            .await
            .map_err(|e| AppError::InvalidInput(format!("Drop-paste task failed: {e}")))?
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, clean_url);
        Ok(DropPasteResult {
            pasted: false,
            reason: Some("unsupported_platform".to_string()),
        })
    }
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::thread;
    use std::time::Duration;

    use super::DropPasteResult;
    use crate::error::AppResult;

    type HWND = *mut c_void;
    type BOOL = i32;

    const GA_ROOT: u32 = 2;
    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MOUSEINPUT {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KEYBDINPUT {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HARDWAREINPUT {
        u_msg: u32,
        w_param_l: u16,
        w_param_h: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union INPUT_UNION {
        mi: MOUSEINPUT,
        ki: KEYBDINPUT,
        hi: HARDWAREINPUT,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct INPUT {
        r#type: u32,
        u: INPUT_UNION,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
        fn WindowFromPoint(point: POINT) -> HWND;
        fn GetAncestor(hwnd: HWND, ga_flags: u32) -> HWND;
        fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut u32) -> u32;
        fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> BOOL;
        fn GetForegroundWindow() -> HWND;
        fn SendInput(c_inputs: u32, p_inputs: *const INPUT, cb_size: i32) -> u32;
    }

    fn window_class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn window_pid(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        pid
    }

    fn root_window(hwnd: HWND) -> HWND {
        if hwnd.is_null() {
            return hwnd;
        }
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        if root.is_null() {
            hwnd
        } else {
            root
        }
    }

    fn is_shell_desktop_class(class_name: &str) -> bool {
        matches!(
            class_name,
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "NotifyIconOverflowWindow"
        )
    }

    pub(super) fn paste_url_at_cursor(self_hwnd_raw: usize, url: &str) -> AppResult<DropPasteResult> {
        let self_hwnd = self_hwnd_raw as HWND;
        let self_root = root_window(self_hwnd);
        let self_pid = std::process::id();

        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) } == 0 {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("desktop_or_self".to_string()),
            });
        }

        let target_hwnd = unsafe { WindowFromPoint(pt) };
        if target_hwnd.is_null() {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("desktop_or_self".to_string()),
            });
        }

        let target_root = root_window(target_hwnd);
        let target_pid = window_pid(target_hwnd);
        let target_root_pid = window_pid(target_root);

        if target_root == self_root
            || target_root == self_hwnd
            || target_pid == self_pid
            || target_root_pid == self_pid
        {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("desktop_or_self".to_string()),
            });
        }

        let class_name = window_class_name(target_root);
        if is_shell_desktop_class(&class_name) {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("desktop_or_self".to_string()),
            });
        }

        // Wait briefly for WebView2 to finish releasing implicit drag mouse capture.
        thread::sleep(Duration::from_millis(25));

        // Focus the target window and click the exact pane under the cursor
        // (so split terminals, chat boxes, and editor panes receive input focus).
        unsafe {
            let _ = SetForegroundWindow(target_root);
        }
        let click_inputs = [
            INPUT {
                r#type: INPUT_MOUSE,
                u: INPUT_UNION {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouse_data: 0,
                        dw_flags: MOUSEEVENTF_LEFTDOWN,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            },
            INPUT {
                r#type: INPUT_MOUSE,
                u: INPUT_UNION {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouse_data: 0,
                        dw_flags: MOUSEEVENTF_LEFTUP,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            },
        ];
        unsafe {
            SendInput(
                click_inputs.len() as u32,
                click_inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            );
        }

        // Give the target app/terminal a moment to activate its focused input control.
        thread::sleep(Duration::from_millis(75));

        let fg = unsafe { GetForegroundWindow() };
        let fg_root = root_window(fg);
        let fg_pid = if fg.is_null() { 0 } else { window_pid(fg) };
        let focused_target = !fg.is_null()
            && fg_root != self_root
            && fg_pid != self_pid
            && (fg_root == target_root || fg_pid == target_root_pid || fg_pid == target_pid);

        if !focused_target {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("unfocused".to_string()),
            });
        }

        // Inject the validated URL using KEYEVENTF_UNICODE (keyboard-layout independent,
        // does not clobber the clipboard, and works across terminals and text inputs).
        let utf16: Vec<u16> = url.encode_utf16().collect();
        let mut key_inputs = Vec::with_capacity(utf16.len() * 2);
        for code_unit in utf16 {
            key_inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                u: INPUT_UNION {
                    ki: KEYBDINPUT {
                        w_vk: 0,
                        w_scan: code_unit,
                        dw_flags: KEYEVENTF_UNICODE,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            });
            key_inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                u: INPUT_UNION {
                    ki: KEYBDINPUT {
                        w_vk: 0,
                        w_scan: code_unit,
                        dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dw_extra_info: 0,
                    },
                },
            });
        }

        let sent = unsafe {
            SendInput(
                key_inputs.len() as u32,
                key_inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        };

        if sent == 0 {
            return Ok(DropPasteResult {
                pasted: false,
                reason: Some("unfocused".to_string()),
            });
        }

        Ok(DropPasteResult {
            pasted: true,
            reason: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::validate_drop_url;

    #[test]
    fn validates_drop_urls_strictly() {
        assert_eq!(
            validate_drop_url("  https://github.com/ahmadzamir1403/gh-board/issues/8  ").unwrap(),
            "https://github.com/ahmadzamir1403/gh-board/issues/8"
        );
        assert!(validate_drop_url("https://github.com/a/b/issues/1\nrm -rf /").is_err());
        assert!(validate_drop_url("https://github.com/a/b/issues/1\r").is_err());
        assert!(validate_drop_url("https://github.com/a/b/issues/1\t").is_err());
        assert!(validate_drop_url("javascript:alert(1)").is_err());
        assert!(validate_drop_url("").is_err());
    }

    #[cfg(all(target_os = "windows", target_pointer_width = "64"))]
    #[test]
    fn win32_input_struct_matches_abi_size() {
        assert_eq!(std::mem::size_of::<super::win32::INPUT>(), 40);
    }
}
