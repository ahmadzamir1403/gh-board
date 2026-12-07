use serde::{Deserialize, Serialize};
use tauri::{AppHandle, WebviewWindow};

use crate::error::{AppError, AppResult};

const MAX_DROP_URL_LEN: usize = 2048;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DropPasteResult {
    pub pasted: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDragStateEvent {
    pub issue_id: String,
    pub issue_number: i64,
    pub outside: bool,
    pub over_valid_target: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDragCompletedEvent {
    pub issue_id: String,
    pub issue_number: i64,
    pub repo_full_name: String,
    pub url: String,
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

/// Starts an OS-level cursor watcher while an issue card is being dragged.
/// When the pointer leaves the `gh-board` window on Windows, displays a native per-pixel
/// anti-aliased floating glass pill next to the cursor anywhere on screen and pastes the
/// issue URL on release.
#[tauri::command]
pub fn start_external_drag_watch(
    app: AppHandle,
    window: WebviewWindow,
    issue_id: String,
    issue_number: i64,
    repo_full_name: String,
    url: String,
) -> AppResult<()> {
    let clean_url = validate_drop_url(&url)?.to_string();

    #[cfg(target_os = "windows")]
    {
        let self_hwnd = window
            .hwnd()
            .map(|h| h.0 as usize)
            .map_err(|e| AppError::InvalidInput(format!("Unable to resolve window handle: {e}")))?;

        win32::start_drag_watch(
            app,
            self_hwnd,
            issue_id,
            issue_number,
            repo_full_name,
            clean_url,
        );
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, window, issue_id, issue_number, repo_full_name, clean_url);
        Ok(())
    }
}

/// Cancels any active OS-level external drag watcher (e.g. if the user presses Escape).
#[tauri::command]
pub fn stop_external_drag_watch() -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        win32::cancel_active_drag_watch();
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Once};
    use std::thread;
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Emitter};

    use super::{DropPasteResult, ExternalDragCompletedEvent, ExternalDragStateEvent};
    use crate::error::AppResult;

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HICON = *mut c_void;
    type HCURSOR = *mut c_void;
    type HBRUSH = *mut c_void;
    type HFONT = *mut c_void;
    type HBITMAP = *mut c_void;
    type HGDIOBJ = *mut c_void;
    type HMENU = *mut c_void;
    type BOOL = i32;

    const GA_ROOT: u32 = 2;
    const SM_SWAPBUTTON: i32 = 23;
    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

    const SW_HIDE: i32 = 0;
    const SW_SHOWNOACTIVATE: i32 = 4;

    const HWND_TOPMOST: HWND = (-1isize) as HWND;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    const ULW_ALPHA: u32 = 0x0000_0002;
    const AC_SRC_OVER: u8 = 0x00;
    const AC_SRC_ALPHA: u8 = 0x01;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;

    const PM_REMOVE: u32 = 0x0001;
    const TRANSPARENT_BK: i32 = 1;
    const FW_MEDIUM: i32 = 500;
    const FW_SEMIBOLD: i32 = 600;
    const DEFAULT_CHARSET: u32 = 1;
    const OUT_DEFAULT_PRECIS: u32 = 0;
    const CLIP_DEFAULT_PRECIS: u32 = 0;
    const ANTIALIASED_QUALITY: u32 = 4;
    const DEFAULT_PITCH: u32 = 0;

    const DT_SINGLELINE: u32 = 0x0020;
    const DT_VCENTER: u32 = 0x0004;
    const DT_CENTER: u32 = 0x0001;
    const DT_LEFT: u32 = 0x0000;

    // Sleek compact pill inside a padded transparent canvas for soft drop-shadow room
    const SHADOW_PAD: i32 = 10;
    const PILL_W: i32 = 166;
    const PILL_H: i32 = 28;
    const CANVAS_W: i32 = PILL_W + SHADOW_PAD * 2;
    const CANVAS_H: i32 = PILL_H + SHADOW_PAD * 2;
    const PILL_OFFSET_X: i32 = 14 - SHADOW_PAD;
    const PILL_OFFSET_Y: i32 = 14 - SHADOW_PAD;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct POINT {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct SIZE {
        pub cx: i32,
        pub cy: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct BLENDFUNCTION {
        blend_op: u8,
        blend_flags: u8,
        source_constant_alpha: u8,
        alpha_format: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub(super) struct BITMAPINFOHEADER {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RGBQUAD {
        blue: u8,
        green: u8,
        red: u8,
        reserved: u8,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct BITMAPINFO {
        bmi_header: BITMAPINFOHEADER,
        bmi_colors: [RGBQUAD; 1],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct MSG {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: POINT,
    }

    impl Default for MSG {
        fn default() -> Self {
            Self {
                hwnd: ptr::null_mut(),
                message: 0,
                w_param: 0,
                l_param: 0,
                time: 0,
                pt: POINT::default(),
            }
        }
    }

    #[repr(C)]
    pub(super) struct WNDCLASSEXW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: HICON,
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

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
        fn GetWindowRect(hwnd: HWND, lp_rect: *mut RECT) -> BOOL;
        fn WindowFromPoint(point: POINT) -> HWND;
        fn GetAncestor(hwnd: HWND, ga_flags: u32) -> HWND;
        fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut u32) -> u32;
        fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> BOOL;
        fn GetForegroundWindow() -> HWND;
        fn SendInput(c_inputs: u32, p_inputs: *const INPUT, cb_size: i32) -> u32;

        fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: HWND,
            h_menu: HMENU,
            h_instance: HINSTANCE,
            lp_param: *mut c_void,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> BOOL;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> BOOL;
        fn DestroyWindow(hwnd: HWND) -> BOOL;
        fn UpdateLayeredWindow(
            hwnd: HWND,
            hdc_dst: HDC,
            ppt_dst: *const POINT,
            psize: *const SIZE,
            hdc_src: HDC,
            ppt_src: *const POINT,
            cr_key: u32,
            pblend: *const BLENDFUNCTION,
            dw_flags: u32,
        ) -> BOOL;
        fn DrawTextW(
            hdc: HDC,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut RECT,
            format: u32,
        ) -> i32;
        fn PeekMessageW(
            lp_msg: *mut MSG,
            hwnd: HWND,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
            w_remove_msg: u32,
        ) -> BOOL;
        fn TranslateMessage(lp_msg: *const MSG) -> BOOL;
        fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: HDC) -> HDC;
        fn DeleteDC(hdc: HDC) -> BOOL;
        fn CreateDIBSection(
            hdc: HDC,
            lpbmi: *const BITMAPINFO,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> HBITMAP;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn DeleteObject(ho: HGDIOBJ) -> BOOL;
        fn SetBkMode(hdc: HDC, mode: i32) -> i32;
        fn SetTextColor(hdc: HDC, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> HFONT;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[inline]
    fn sd_round_rect(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, rad: f32) -> f32 {
        let qx = (px - cx).abs() - (hx - rad);
        let qy = (py - cy).abs() - (hy - rad);
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - rad
    }

    /// Alpha-composites straight `(r, g, b, a)` over a premultiplied `[r, g, b, a]` pixel.
    #[inline]
    fn blend_over(dst: &mut [f32; 4], sr: f32, sg: f32, sb: f32, sa: f32) {
        if sa <= 0.0 {
            return;
        }
        let inv = 1.0 - sa;
        dst[0] = sr * sa + dst[0] * inv;
        dst[1] = sg * sa + dst[1] * inv;
        dst[2] = sb * sa + dst[2] * inv;
        dst[3] = sa + dst[3] * inv;
    }

    static PILL_CLASS_ONCE: Once = Once::new();
    static ACTIVE_WATCH: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

    unsafe extern "system" fn pill_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    fn ensure_pill_class_registered() -> Vec<u16> {
        let class_name = to_wide("GhBoardDragPillWindow");
        PILL_CLASS_ONCE.call_once(|| {
            let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
            let wc = WNDCLASSEXW {
                cb_size: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(pill_wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance,
                h_icon: ptr::null_mut(),
                h_cursor: ptr::null_mut(),
                hbr_background: ptr::null_mut(),
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: ptr::null_mut(),
            };
            unsafe {
                let _ = RegisterClassExW(&wc);
            }
        });
        class_name
    }

    fn render_text_mask(
        text: &str,
        font_face: &str,
        font_height: i32,
        weight: i32,
        rect: RECT,
        flags: u32,
        out_mask: &mut [u8],
    ) {
        let wide_text = to_wide(text);
        let wide_face = to_wide(font_face);

        let bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: CANVAS_W,
                bi_height: -CANVAS_H, // top-down
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                ..Default::default()
            },
            bmi_colors: [RGBQUAD::default()],
        };

        unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return;
            }
            let mut bits: *mut c_void = ptr::null_mut();
            let bmp = CreateDIBSection(
                dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                ptr::null_mut(),
                0,
            );
            if bmp.is_null() || bits.is_null() {
                DeleteDC(dc);
                return;
            }

            let prev_bmp = SelectObject(dc, bmp);
            let font = CreateFontW(
                font_height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                DEFAULT_PITCH,
                wide_face.as_ptr(),
            );
            let prev_font = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT_BK);
            SetTextColor(dc, 0x00FF_FFFF); // pure white on pure black -> exact glyph alpha

            let mut draw_rect = rect;
            DrawTextW(
                dc,
                wide_text.as_ptr(),
                (wide_text.len().saturating_sub(1)) as i32,
                &mut draw_rect,
                flags,
            );

            let total = (CANVAS_W * CANVAS_H) as usize;
            let src = std::slice::from_raw_parts(bits as *const u8, total * 4);
            for i in 0..total {
                // Red channel (offset 2 in BGRA) holds grayscale anti-aliased glyph coverage
                out_mask[i] = src[i * 4 + 2];
            }

            SelectObject(dc, prev_font);
            SelectObject(dc, prev_bmp);
            DeleteObject(font);
            DeleteObject(bmp);
            DeleteDC(dc);
        }
    }

    struct FloatingPill {
        hwnd: HWND,
        issue_number: i64,
        over_valid_target: bool,
        visible: bool,
        rendered: bool,
    }

    impl FloatingPill {
        fn new(issue_number: i64) -> Option<Self> {
            let class_name = ensure_pill_class_registered();
            let h_instance = unsafe { GetModuleHandleW(ptr::null()) };
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;

            let hwnd = unsafe {
                CreateWindowExW(
                    ex_style,
                    class_name.as_ptr(),
                    ptr::null(),
                    WS_POPUP,
                    -10000,
                    -10000,
                    CANVAS_W,
                    CANVAS_H,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    h_instance,
                    ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                return None;
            }

            Some(Self {
                hwnd,
                issue_number,
                over_valid_target: true,
                visible: false,
                rendered: false,
            })
        }

        fn paint_layered_surface(&mut self, pt: POINT) {
            let w = CANVAS_W as usize;
            let h = CANVAS_H as usize;
            let total = w * h;

            let pill_x0 = SHADOW_PAD as f32;
            let pill_y0 = SHADOW_PAD as f32;
            let pill_cx = pill_x0 + (PILL_W as f32) * 0.5;
            let pill_cy = pill_y0 + (PILL_H as f32) * 0.5;
            let pill_hx = (PILL_W as f32) * 0.5;
            let pill_hy = (PILL_H as f32) * 0.5;
            let pill_rad = pill_hy;

            // Inner #number chip geometry on the left side of the pill
            let num_text = format!("#{}", self.issue_number);
            let chip_w = (22 + (num_text.len() as i32) * 6).clamp(32, 66);
            let chip_h = 18;
            let chip_x0 = SHADOW_PAD + 6;
            let chip_y0 = SHADOW_PAD + (PILL_H - chip_h) / 2;
            let chip_cx = (chip_x0 as f32) + (chip_w as f32) * 0.5;
            let chip_cy = (chip_y0 as f32) + (chip_h as f32) * 0.5;
            let chip_hx = (chip_w as f32) * 0.5;
            let chip_hy = (chip_h as f32) * 0.5;

            let mut badge_mask = vec![0u8; total];
            render_text_mask(
                &num_text,
                "Consolas",
                -11,
                FW_SEMIBOLD,
                RECT {
                    left: chip_x0,
                    top: chip_y0,
                    right: chip_x0 + chip_w,
                    bottom: chip_y0 + chip_h,
                },
                DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                &mut badge_mask,
            );

            let label_text = if self.over_valid_target {
                "Paste link"
            } else {
                "Drop on app"
            };
            let mut label_mask = vec![0u8; total];
            render_text_mask(
                label_text,
                "Segoe UI",
                -12,
                FW_MEDIUM,
                RECT {
                    left: chip_x0 + chip_w + 8,
                    top: SHADOW_PAD,
                    right: SHADOW_PAD + PILL_W - 10,
                    bottom: SHADOW_PAD + PILL_H,
                },
                DT_SINGLELINE | DT_VCENTER | DT_LEFT,
                &mut label_mask,
            );

            let bmi = BITMAPINFO {
                bmi_header: BITMAPINFOHEADER {
                    bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                    bi_width: CANVAS_W,
                    bi_height: -CANVAS_H,
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    ..Default::default()
                },
                bmi_colors: [RGBQUAD::default()],
            };

            unsafe {
                let dc = CreateCompatibleDC(ptr::null_mut());
                if dc.is_null() {
                    return;
                }
                let mut bits: *mut c_void = ptr::null_mut();
                let bmp = CreateDIBSection(
                    dc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    ptr::null_mut(),
                    0,
                );
                if bmp.is_null() || bits.is_null() {
                    DeleteDC(dc);
                    return;
                }
                let prev_bmp = SelectObject(dc, bmp);
                let out = std::slice::from_raw_parts_mut(bits as *mut u8, total * 4);

                let valid = self.over_valid_target;
                let (border_r, border_g, border_b, border_a) = if valid {
                    (96.0 / 255.0, 165.0 / 255.0, 250.0 / 255.0, 0.58)
                } else {
                    (148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0, 0.28)
                };
                let (chip_bg_r, chip_bg_g, chip_bg_b, chip_bg_a) = if valid {
                    (59.0 / 255.0, 130.0 / 255.0, 246.0 / 255.0, 0.22)
                } else {
                    (148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0, 0.14)
                };
                let (badge_txt_r, badge_txt_g, badge_txt_b) = if valid {
                    (147.0 / 255.0, 197.0 / 255.0, 253.0 / 255.0)
                } else {
                    (148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0)
                };
                let (label_txt_r, label_txt_g, label_txt_b) = if valid {
                    (241.0 / 255.0, 245.0 / 255.0, 249.0 / 255.0)
                } else {
                    (148.0 / 255.0, 163.0 / 255.0, 184.0 / 255.0)
                };

                for y in 0..h {
                    let py = y as f32 + 0.5;
                    let grad_t = ((py - pill_y0) / (PILL_H as f32)).clamp(0.0, 1.0);
                    let bg_r = (24.0 - 8.0 * grad_t) / 255.0;
                    let bg_g = (30.0 - 10.0 * grad_t) / 255.0;
                    let bg_b = (42.0 - 14.0 * grad_t) / 255.0;

                    for x in 0..w {
                        let px = x as f32 + 0.5;
                        let idx = y * w + x;
                        let mut col = [0.0f32; 4];

                        // 1. Soft floating drop shadow
                        let d_shadow =
                            sd_round_rect(px, py - 2.5, pill_cx, pill_cy, pill_hx, pill_hy, pill_rad);
                        if d_shadow < 8.0 {
                            let s = (1.0 - (d_shadow.max(0.0) / 8.0)).clamp(0.0, 1.0);
                            blend_over(&mut col, 0.0, 0.0, 0.0, 0.36 * s * s);
                        }

                        // 2. Anti-aliased obsidian glass pill fill
                        let d_pill =
                            sd_round_rect(px, py, pill_cx, pill_cy, pill_hx, pill_hy, pill_rad);
                        let fill_cov = (0.5 - d_pill).clamp(0.0, 1.0);
                        if fill_cov > 0.0 {
                            blend_over(&mut col, bg_r, bg_g, bg_b, 0.94 * fill_cov);

                            // Subtle top inner sheen
                            if py < pill_y0 + 2.2 {
                                let sheen = ((pill_y0 + 2.2 - py) / 2.2).clamp(0.0, 1.0);
                                blend_over(&mut col, 1.0, 1.0, 1.0, 0.07 * sheen * fill_cov);
                            }

                            // Crisp 1px anti-aliased hairline border
                            let inner_cov = (0.5 - (d_pill + 1.05)).clamp(0.0, 1.0);
                            let rim_cov = (fill_cov - inner_cov).clamp(0.0, 1.0);
                            if rim_cov > 0.0 {
                                blend_over(
                                    &mut col,
                                    border_r,
                                    border_g,
                                    border_b,
                                    border_a * rim_cov,
                                );
                            }

                            // Left #number chip background
                            let d_chip = sd_round_rect(
                                px,
                                py,
                                chip_cx,
                                chip_cy,
                                chip_hx,
                                chip_hy,
                                chip_hy,
                            );
                            let chip_cov = (0.5 - d_chip).clamp(0.0, 1.0);
                            if chip_cov > 0.0 {
                                blend_over(
                                    &mut col,
                                    chip_bg_r,
                                    chip_bg_g,
                                    chip_bg_b,
                                    chip_bg_a * chip_cov,
                                );
                            }
                        }

                        // 3. Anti-aliased #number badge text
                        let b_alpha = (badge_mask[idx] as f32) / 255.0;
                        if b_alpha > 0.0 {
                            blend_over(&mut col, badge_txt_r, badge_txt_g, badge_txt_b, b_alpha);
                        }

                        // 4. Anti-aliased action label text
                        let l_alpha = (label_mask[idx] as f32) / 255.0;
                        if l_alpha > 0.0 {
                            blend_over(&mut col, label_txt_r, label_txt_g, label_txt_b, l_alpha);
                        }

                        // Write premultiplied BGRA bytes
                        let a_u8 = (col[3].clamp(0.0, 1.0) * 255.0).round() as u8;
                        let r_u8 = (col[0].clamp(0.0, col[3]) * 255.0).round() as u8;
                        let g_u8 = (col[1].clamp(0.0, col[3]) * 255.0).round() as u8;
                        let b_u8 = (col[2].clamp(0.0, col[3]) * 255.0).round() as u8;
                        let off = idx * 4;
                        out[off] = b_u8;
                        out[off + 1] = g_u8;
                        out[off + 2] = r_u8;
                        out[off + 3] = a_u8;
                    }
                }

                let dst_pt = POINT {
                    x: pt.x + PILL_OFFSET_X,
                    y: pt.y + PILL_OFFSET_Y,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let size = SIZE {
                    cx: CANVAS_W,
                    cy: CANVAS_H,
                };
                let blend = BLENDFUNCTION {
                    blend_op: AC_SRC_OVER,
                    blend_flags: 0,
                    source_constant_alpha: 255,
                    alpha_format: AC_SRC_ALPHA,
                };

                UpdateLayeredWindow(
                    self.hwnd,
                    ptr::null_mut(),
                    &dst_pt,
                    &size,
                    dc,
                    &src_pt,
                    0,
                    &blend,
                    ULW_ALPHA,
                );

                SelectObject(dc, prev_bmp);
                DeleteObject(bmp);
                DeleteDC(dc);
            }

            self.rendered = true;
        }

        fn update_and_show(&mut self, pt: POINT, over_valid_target: bool) {
            let needs_repaint = !self.rendered || self.over_valid_target != over_valid_target;
            self.over_valid_target = over_valid_target;

            if needs_repaint {
                self.paint_layered_surface(pt);
            }

            unsafe {
                let flags = if self.visible {
                    SWP_NOSIZE | SWP_NOACTIVATE
                } else {
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW
                };
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    pt.x + PILL_OFFSET_X,
                    pt.y + PILL_OFFSET_Y,
                    0,
                    0,
                    flags,
                );
                if !self.visible {
                    ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.visible = true;
                }
            }
        }

        fn hide(&mut self) {
            if self.visible {
                unsafe {
                    ShowWindow(self.hwnd, SW_HIDE);
                }
                self.visible = false;
            }
        }

        fn pump_messages(&self) {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) } != 0 {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }

    impl Drop for FloatingPill {
        fn drop(&mut self) {
            if !self.hwnd.is_null() {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                self.hwnd = ptr::null_mut();
            }
        }
    }

    fn is_primary_mouse_down() -> bool {
        let vk = unsafe {
            if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
                VK_RBUTTON
            } else {
                VK_LBUTTON
            }
        };
        (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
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

    fn inspect_point(
        self_hwnd: HWND,
        self_root: HWND,
        self_pid: u32,
        pt: POINT,
    ) -> (bool, bool) {
        let mut rect = RECT::default();
        let outside_rect = if unsafe { GetWindowRect(self_root, &mut rect) } != 0 {
            pt.x < rect.left || pt.x >= rect.right || pt.y < rect.top || pt.y >= rect.bottom
        } else {
            false
        };

        let target_hwnd = unsafe { WindowFromPoint(pt) };
        if target_hwnd.is_null() {
            return (true, false);
        }

        let target_root = root_window(target_hwnd);
        let target_pid = window_pid(target_hwnd);
        let target_root_pid = window_pid(target_root);

        let is_self = target_root == self_root
            || target_root == self_hwnd
            || target_pid == self_pid
            || target_root_pid == self_pid;

        if is_self && !outside_rect {
            return (false, false);
        }
        if is_self {
            return (true, false);
        }

        let class_name = window_class_name(target_root);
        let valid_target = !is_shell_desktop_class(&class_name);
        (true, valid_target)
    }

    pub(super) fn cancel_active_drag_watch() {
        if let Ok(mut guard) = ACTIVE_WATCH.lock() {
            if let Some(prev) = guard.take() {
                prev.store(true, Ordering::SeqCst);
            }
        }
    }

    pub(super) fn start_drag_watch(
        app: AppHandle,
        self_hwnd_raw: usize,
        issue_id: String,
        issue_number: i64,
        repo_full_name: String,
        url: String,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut guard) = ACTIVE_WATCH.lock() {
            if let Some(prev) = guard.replace(cancel.clone()) {
                prev.store(true, Ordering::SeqCst);
            }
        }

        thread::spawn(move || {
            if !is_primary_mouse_down() {
                return;
            }

            let self_hwnd = self_hwnd_raw as HWND;
            let self_root = root_window(self_hwnd);
            let self_pid = std::process::id();

            let mut pill: Option<FloatingPill> = None;
            let mut last_outside = false;
            let mut last_valid = false;
            let started = Instant::now();
            let max_duration = Duration::from_secs(90);

            loop {
                if cancel.load(Ordering::SeqCst) || started.elapsed() > max_duration {
                    break;
                }

                let mut pt = POINT::default();
                let has_pt = unsafe { GetCursorPos(&mut pt) } != 0;
                let mouse_down = is_primary_mouse_down();

                if !has_pt {
                    if !mouse_down {
                        break;
                    }
                    thread::sleep(Duration::from_millis(8));
                    continue;
                }

                let (is_outside, over_valid_target) =
                    inspect_point(self_hwnd, self_root, self_pid, pt);

                if mouse_down {
                    if is_outside {
                        if pill.is_none() {
                            pill = FloatingPill::new(issue_number);
                        }
                        if let Some(ref mut p) = pill {
                            p.update_and_show(pt, over_valid_target);
                            p.pump_messages();
                        }
                    } else if let Some(ref mut p) = pill {
                        p.hide();
                        p.pump_messages();
                    }

                    if is_outside != last_outside || over_valid_target != last_valid {
                        last_outside = is_outside;
                        last_valid = over_valid_target;
                        let _ = app.emit(
                            "drag-paste:state",
                            ExternalDragStateEvent {
                                issue_id: issue_id.clone(),
                                issue_number,
                                outside: is_outside,
                                over_valid_target,
                            },
                        );
                    }

                    thread::sleep(Duration::from_millis(8));
                    continue;
                }

                // Mouse button was released! Destroy pill BEFORE clicking target window.
                drop(pill.take());

                if is_outside {
                    let result = paste_url_at_cursor(self_hwnd_raw, &url).unwrap_or(
                        DropPasteResult {
                            pasted: false,
                            reason: Some("unfocused".to_string()),
                        },
                    );
                    let _ = app.emit(
                        "drag-paste:completed",
                        ExternalDragCompletedEvent {
                            issue_id: issue_id.clone(),
                            issue_number,
                            repo_full_name: repo_full_name.clone(),
                            url: url.clone(),
                            pasted: result.pasted,
                            reason: result.reason,
                        },
                    );
                } else if last_outside {
                    let _ = app.emit(
                        "drag-paste:state",
                        ExternalDragStateEvent {
                            issue_id: issue_id.clone(),
                            issue_number,
                            outside: false,
                            over_valid_target: false,
                        },
                    );
                }

                break;
            }

            drop(pill);
        });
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

        thread::sleep(Duration::from_millis(25));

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
    fn win32_structs_match_abi_sizes() {
        assert_eq!(std::mem::size_of::<super::win32::INPUT>(), 40);
        assert_eq!(std::mem::size_of::<super::win32::RECT>(), 16);
        assert_eq!(std::mem::size_of::<super::win32::SIZE>(), 8);
        assert_eq!(std::mem::size_of::<super::win32::BLENDFUNCTION>(), 4);
        assert_eq!(std::mem::size_of::<super::win32::BITMAPINFOHEADER>(), 40);
        assert_eq!(std::mem::size_of::<super::win32::MSG>(), 48);
        assert_eq!(std::mem::size_of::<super::win32::WNDCLASSEXW>(), 80);
    }
}
