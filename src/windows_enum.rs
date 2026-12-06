use crate::config::PinnedApp;

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetLastActivePopup, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindow, SwitchToThisWindow,
    GA_ROOTOWNER, GWL_EXSTYLE, SW_RESTORE, SW_SHOW, WM_CLOSE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone)]
pub struct GroupMember {
    pub hwnd: isize,
    pub icon_key: String,
    /// Relative bounds `[left, top, right, bottom]` in `0.0..=1.0` inside monitor work area.
    pub rel_rect: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct WindowItem {
    pub hwnd: isize,
    pub title: String,
    pub app_name: String,
    pub exe_path: String,
    pub aumid: Option<String>,
    pub icon_key: String,
    pub is_minimized: bool,
    pub group_members: Vec<GroupMember>,
    pub group_aspect: f32,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn get_window_class(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let len = GetClassNameW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn get_window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn get_process_info(pid: u32) -> (String, Option<String>) {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (String::new(), None);
        };

        let mut exe_buf = [0u16; 1024];
        let mut exe_len = exe_buf.len() as u32;
        let exe_path = if QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(exe_buf.as_mut_ptr()),
            &mut exe_len,
        )
        .is_ok()
        {
            String::from_utf16_lossy(&exe_buf[..exe_len as usize])
        } else {
            String::new()
        };

        let mut aumid_len = 0u32;
        let _ = GetApplicationUserModelId(handle, &mut aumid_len, PWSTR::null());
        let aumid = if aumid_len > 1 && aumid_len < 512 {
            let mut aumid_buf = vec![0u16; aumid_len as usize];
            if GetApplicationUserModelId(
                handle,
                &mut aumid_len,
                PWSTR(aumid_buf.as_mut_ptr()),
            )
            .0 == 0
            {
                let trimmed = aumid_buf
                    .iter()
                    .take_while(|&&c| c != 0)
                    .copied()
                    .collect::<Vec<u16>>();
                let s = String::from_utf16_lossy(&trimmed);
                if s.is_empty() { None } else { Some(s) }
            } else {
                None
            }
        } else {
            None
        };

        let _ = CloseHandle(handle);
        (exe_path, aumid)
    }
}

struct ChildPidSearch {
    host_pid: u32,
    found_pid: Option<u32>,
}

unsafe extern "system" fn enum_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut ChildPidSearch);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid != 0 && pid != state.host_pid {
        state.found_pid = Some(pid);
        return BOOL(0);
    }
    TRUE
}

fn resolve_real_pid(hwnd: HWND, class_name: &str) -> u32 {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if class_name == "ApplicationFrameWindow" {
            let mut search = ChildPidSearch {
                host_pid: pid,
                found_pid: None,
            };
            let _ = EnumChildWindows(
                hwnd,
                Some(enum_child_proc),
                LPARAM(&mut search as *mut ChildPidSearch as isize),
            );
            if let Some(real) = search.found_pid {
                return real;
            }
        }
        pid
    }
}

fn pe_file_description(exe_path: &str) -> Option<String> {
    if exe_path.is_empty() {
        return None;
    }
    static DESC_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let cache = DESC_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = exe_path.to_ascii_lowercase();
    if let Ok(guard) = cache.lock() {
        if let Some(found) = guard.get(&key) {
            return found.clone();
        }
    }

    let desc = query_pe_file_description(exe_path);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 128 {
            guard.clear();
        }
        guard.insert(key, desc.clone());
    }
    desc
}

fn query_pe_file_description(exe_path: &str) -> Option<String> {
    unsafe {
        let wide_path = to_wide(exe_path);
        let size = GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            0,
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
        .is_err()
        {
            return None;
        }

        // Try translation table first, then fallback to English US Unicode (040904b0)
        let mut sub_blocks = vec!["\\StringFileInfo\\040904b0\\FileDescription".to_string()];
        let mut trans_ptr: *mut c_void = std::ptr::null_mut();
        let mut trans_len = 0u32;
        let trans_q = to_wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(trans_q.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let lang_cp = std::slice::from_raw_parts(trans_ptr as *const u16, 2);
            sub_blocks.insert(
                0,
                format!(
                    "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
                    lang_cp[0], lang_cp[1]
                ),
            );
        }

        for sub in sub_blocks {
            let sub_w = to_wide(&sub);
            let mut val_ptr: *mut c_void = std::ptr::null_mut();
            let mut val_len = 0u32;
            if VerQueryValueW(
                buf.as_ptr() as *const c_void,
                PCWSTR(sub_w.as_ptr()),
                &mut val_ptr,
                &mut val_len,
            )
            .as_bool()
                && !val_ptr.is_null()
                && val_len > 1
            {
                let slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                let trimmed: Vec<u16> = slice.iter().take_while(|&&c| c != 0).copied().collect();
                let s = String::from_utf16_lossy(&trimmed).trim().to_string();
                if !s.is_empty() && !s.eq_ignore_ascii_case("Application Frame Host") {
                    return Some(s);
                }
            }
        }
        None
    }
}

fn friendly_app_name(exe_path: &str, aumid: Option<&str>, title: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let lower = stem.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "windowsterminal" | "wt" => Some("Terminal"),
        "cmd" => Some("Command Prompt"),
        "powershell" | "pwsh" => Some("PowerShell"),
        "code" => Some("VS Code"),
        "code - insiders" => Some("VS Code Insiders"),
        "cursor" => Some("Cursor"),
        "antigravity" => Some("Antigravity"),
        "msedge" => Some("Edge"),
        "chrome" => Some("Chrome"),
        "brave" => Some("Brave"),
        "firefox" => Some("Firefox"),
        "opera" | "opera_gx" => Some("Opera"),
        "vivaldi" => Some("Vivaldi"),
        "arc" => Some("Arc"),
        "explorer" => Some("File Explorer"),
        "discord" => Some("Discord"),
        "spotify" => Some("Spotify"),
        "slack" => Some("Slack"),
        "ms-teams" | "teams" => Some("Teams"),
        "notepad" => Some("Notepad"),
        "notepad++" => Some("Notepad++"),
        "devenv" => Some("Visual Studio"),
        "rider64" => Some("Rider"),
        "idea64" => Some("IntelliJ IDEA"),
        "clion64" => Some("CLion"),
        "pycharm64" => Some("PyCharm"),
        "webstorm64" => Some("WebStorm"),
        "winword" => Some("Word"),
        "excel" => Some("Excel"),
        "powerpnt" => Some("PowerPoint"),
        "onenote" => Some("OneNote"),
        "outlook" | "olk" => Some("Outlook"),
        "systemsettings" => Some("Settings"),
        "calculatorapp" | "calc" => Some("Calculator"),
        "photos" | "photosapp" => Some("Photos"),
        "winstore.app" => Some("Microsoft Store"),
        "steam" | "steamwebhelper" => Some("Steam"),
        "obs64" => Some("OBS Studio"),
        "vlc" => Some("VLC"),
        "telegram" => Some("Telegram"),
        "whatsapp" => Some("WhatsApp"),
        "figma" => Some("Figma"),
        "notion" => Some("Notion"),
        "obsidian" => Some("Obsidian"),
        "postman" => Some("Postman"),
        "taskmgr" => Some("Task Manager"),
        "snippingtool" => Some("Snipping Tool"),
        "mspaint" => Some("Paint"),
        _ => None,
    };

    if let Some(name) = mapped {
        return name.to_string();
    }

    if lower != "applicationframehost" {
        if let Some(desc) = pe_file_description(exe_path) {
            return desc;
        }
    }

    if !stem.is_empty() && lower != "applicationframehost" {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }

    if let Some(id) = aumid {
        if let Some(pkg) = id.split('_').next() {
            if let Some(short) = pkg.rsplit('.').next() {
                if !short.is_empty() {
                    return short.to_string();
                }
            }
        }
    }

    title.to_string()
}

fn is_cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked: u32 = 0;
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        hr.is_ok() && cloaked != 0
    }
}

fn is_alt_tab_window(hwnd: HWND, own_hwnd: HWND) -> bool {
    unsafe {
        if hwnd == own_hwnd || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_APPWINDOW.0) == 0 {
            return false;
        }
        if (ex_style & WS_EX_NOACTIVATE.0) != 0 && (ex_style & WS_EX_APPWINDOW.0) == 0 {
            return false;
        }

        if is_cloaked(hwnd) {
            return false;
        }

        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return false;
        }

        let class_name = get_window_class(hwnd);
        match class_name.as_str() {
            "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "Xaml_WindowedPopupClass"
            | "ForegroundStaging"
            | "ApplicationManager_DesktopShellWindow"
            | "MultitaskingViewFrame"
            | "TaskListThumbnailWnd"
            | "NotifyIconOverflowWindow" => return false,
            _ => {}
        }

        if (ex_style & WS_EX_APPWINDOW.0) == 0 {
            let mut walk = GetAncestor(hwnd, GA_ROOTOWNER);
            let mut last = HWND::default();
            while walk != last {
                last = walk;
                walk = GetLastActivePopup(walk);
                if IsWindowVisible(walk).as_bool() {
                    break;
                }
            }
            if walk != hwnd {
                return false;
            }
        }

        true
    }
}

struct EnumContext {
    own_hwnd: HWND,
    items: Vec<WindowItem>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumContext);
    if !is_alt_tab_window(hwnd, ctx.own_hwnd) {
        return TRUE;
    }

    let title = get_window_title(hwnd);
    if title.trim().is_empty() {
        return TRUE;
    }

    let class_name = get_window_class(hwnd);
    let pid = resolve_real_pid(hwnd, &class_name);
    let (exe_path, aumid) = get_process_info(pid);

    // Filter out pure ApplicationFrameHost windows with no hosted UWP content
    if class_name == "ApplicationFrameWindow"
        && exe_path.to_ascii_lowercase().ends_with("applicationframehost.exe")
        && aumid.is_none()
    {
        return TRUE;
    }

    let app_name = friendly_app_name(&exe_path, aumid.as_deref(), &title);

    let icon_key = if let Some(ref id) = aumid {
        format!("aumid:{}", id)
    } else if !exe_path.is_empty() {
        format!("window:{}:{}", exe_path.to_ascii_lowercase(), hwnd.0 as isize)
    } else {
        format!("hwnd:{}", hwnd.0 as isize)
    };

    ctx.items.push(WindowItem {
        hwnd: hwnd.0 as isize,
        title,
        app_name,
        exe_path,
        aumid,
        icon_key,
        is_minimized: IsIconic(hwnd).as_bool(),
        group_members: Vec::new(),
        group_aspect: 16.0 / 9.0,
    });

    TRUE
}

#[derive(Clone, Copy)]
struct WindowGeom {
    index: usize,
    monitor: isize,
    work_rect: RECT,
    ext_rect: RECT,
}

fn rect_area(r: RECT) -> f32 {
    let w = (r.right - r.left).max(0) as f32;
    let h = (r.bottom - r.top).max(0) as f32;
    w * h
}

fn rect_intersection_area(a: RECT, b: RECT) -> f32 {
    let l = a.left.max(b.left);
    let t = a.top.max(b.top);
    let r = a.right.min(b.right);
    let bot = a.bottom.min(b.bottom);
    let w = (r - l).max(0) as f32;
    let h = (bot - t).max(0) as f32;
    w * h
}

fn is_valid_snap_group(group: &[WindowGeom]) -> bool {
    if group.len() < 2 {
        return false;
    }
    let work = group[0].work_rect;
    let work_w = (work.right - work.left) as f32;
    let work_h = (work.bottom - work.top) as f32;
    let work_area = work_w * work_h;
    if work_w <= 1.0 || work_h <= 1.0 || work_area <= 1.0 {
        return false;
    }

    let mut sum_area = 0.0f32;
    let mut min_l = i32::MAX;
    let mut min_t = i32::MAX;
    let mut max_r = i32::MIN;
    let mut max_b = i32::MIN;

    for g in group {
        sum_area += rect_area(g.ext_rect);
        min_l = min_l.min(g.ext_rect.left);
        min_t = min_t.min(g.ext_rect.top);
        max_r = max_r.max(g.ext_rect.right);
        max_b = max_b.max(g.ext_rect.bottom);
    }

    let span_w = (max_r - min_l) as f32;
    let span_h = (max_b - min_t) as f32;
    sum_area >= work_area * 0.55 && (span_w >= work_w * 0.70 || span_h >= work_h * 0.70)
}

fn detect_snap_groups(items: &[WindowItem], geoms: &[WindowGeom]) -> Vec<(usize, WindowItem)> {
    let mut by_mon: HashMap<isize, Vec<WindowGeom>> = HashMap::new();
    for g in geoms {
        if items.get(g.index).map(|w| w.is_minimized).unwrap_or(true) {
            continue;
        }
        by_mon.entry(g.monitor).or_default().push(*g);
    }

    let mut detected_groups: Vec<Vec<WindowGeom>> = Vec::new();

    for (_mon, list) in by_mon {
        let mut current: Vec<WindowGeom> = Vec::new();
        for g in list {
            let work = g.work_rect;
            let work_w = (work.right - work.left).max(1) as f32;
            let work_h = (work.bottom - work.top).max(1) as f32;
            let gw = (g.ext_rect.right - g.ext_rect.left) as f32;
            let gh = (g.ext_rect.bottom - g.ext_rect.top) as f32;
            let g_area = rect_area(g.ext_rect);
            if g_area <= 1.0 {
                continue;
            }

            // Fullscreen or maximized window breaks the current Z-order tile group.
            if gw >= work_w * 0.95 && gh >= work_h * 0.95 {
                if is_valid_snap_group(&current) {
                    detected_groups.push(current);
                }
                current = Vec::new();
                continue;
            }

            // Require window to sit predominantly inside this monitor's work area.
            let inside = rect_intersection_area(g.ext_rect, work);
            if inside < g_area * 0.70 {
                continue;
            }

            let overlaps_current = current.iter().any(|existing| {
                let min_area = rect_area(existing.ext_rect).min(g_area).max(1.0);
                rect_intersection_area(existing.ext_rect, g.ext_rect) > min_area * 0.12
            });

            if overlaps_current {
                if is_valid_snap_group(&current) {
                    detected_groups.push(current);
                }
                current = vec![g];
            } else {
                current.push(g);
            }
        }
        if is_valid_snap_group(&current) {
            detected_groups.push(current);
        }
    }

    let mut out = Vec::new();
    for group in detected_groups {
        let min_idx = group.iter().map(|g| g.index).min().unwrap_or(0);
        let max_idx = group.iter().map(|g| g.index).max().unwrap_or(0);
        // If the foreground window (index 0) is part of this Snap Group, place the group
        // entry after its members so index 0 stays the current window and index 1 stays
        // the previous window for quick Alt+Tab back-and-forth switching.
        let insert_idx = if min_idx == 0 {
            (max_idx + 1).min(items.len())
        } else {
            min_idx
        };
        let work = group[0].work_rect;
        let work_w = (work.right - work.left).max(1) as f32;
        let work_h = (work.bottom - work.top).max(1) as f32;

        let mut members = Vec::with_capacity(group.len());
        let mut names = Vec::with_capacity(group.len());
        for g in &group {
            let win = &items[g.index];
            let l = ((g.ext_rect.left - work.left) as f32 / work_w).clamp(0.0, 1.0);
            let t = ((g.ext_rect.top - work.top) as f32 / work_h).clamp(0.0, 1.0);
            let r = ((g.ext_rect.right - work.left) as f32 / work_w).clamp(0.0, 1.0);
            let b = ((g.ext_rect.bottom - work.top) as f32 / work_h).clamp(0.0, 1.0);
            if r > l && b > t {
                members.push(GroupMember {
                    hwnd: win.hwnd,
                    icon_key: win.icon_key.clone(),
                    rel_rect: [l, t, r, b],
                });
                names.push(win.app_name.clone());
            }
        }
        if members.len() < 2 {
            continue;
        }
        let summary_title = if names.len() <= 3 {
            names.join(" + ")
        } else {
            format!("{} + {} + {} more", names[0], names[1], names.len() - 2)
        };
        let primary = &items[group[0].index];
        let item = WindowItem {
            hwnd: primary.hwnd,
            title: summary_title,
            app_name: format!("Snap Group ({})", members.len()),
            exe_path: String::new(),
            aumid: None,
            icon_key: primary.icon_key.clone(),
            is_minimized: false,
            group_members: members,
            group_aspect: (work_w / work_h).clamp(1.15, 2.35),
        };
        out.push((insert_idx, item));
    }

    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn query_window_geom(index: usize, hwnd_raw: isize) -> Option<WindowGeom> {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        if !IsWindow(hwnd).as_bool() {
            return None;
        }
        let mut ext_rect = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut ext_rect as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut ext_rect).is_err()
        {
            return None;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return None;
        }
        Some(WindowGeom {
            index,
            monitor: hmon.0 as isize,
            work_rect: mi.rcWork,
            ext_rect,
        })
    }
}

pub fn enumerate_windows(own_hwnd: HWND) -> Vec<WindowItem> {
    unsafe {
        let mut ctx = EnumContext {
            own_hwnd,
            items: Vec::with_capacity(16),
        };
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut ctx as *mut EnumContext as isize),
        );
        let geoms: Vec<WindowGeom> = ctx
            .items
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.is_minimized)
            .filter_map(|(i, w)| query_window_geom(i, w.hwnd))
            .collect();
        for (insert_idx, group_item) in detect_snap_groups(&ctx.items, &geoms) {
            ctx.items.insert(insert_idx, group_item);
        }
        ctx.items
    }
}

pub fn activate_window_group(members: &[GroupMember]) {
    for member in members.iter().rev() {
        activate_window(member.hwnd);
    }
}

pub fn activate_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        if !IsWindow(hwnd).as_bool() {
            return;
        }

        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        let fg = GetForegroundWindow();
        let fg_thread = if !fg.0.is_null() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let cur_thread = GetCurrentThreadId();
        let target_thread = GetWindowThreadProcessId(hwnd, None);

        let attached_fg = fg_thread != 0 && fg_thread != cur_thread
            && AttachThreadInput(cur_thread, fg_thread, true).as_bool();
        let attached_target = target_thread != 0 && target_thread != cur_thread
            && AttachThreadInput(cur_thread, target_thread, true).as_bool();

        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        SwitchToThisWindow(hwnd, true);

        if attached_target {
            let _ = AttachThreadInput(cur_thread, target_thread, false);
        }
        if attached_fg {
            let _ = AttachThreadInput(cur_thread, fg_thread, false);
        }
    }
}

pub fn close_window(hwnd_raw: isize) {
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut _);
        if IsWindow(hwnd).as_bool() {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn activate_or_launch_pinned(pinned: &PinnedApp, open_windows: &[WindowItem]) {
    // First check if a window matching this pinned app is already open
    for win in open_windows {
        let aumid_match = match (&pinned.aumid, &win.aumid) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        let exe_match = !pinned.exe_path.is_empty()
            && !win.exe_path.is_empty()
            && pinned.exe_path.eq_ignore_ascii_case(&win.exe_path);

        if aumid_match || exe_match {
            activate_window(win.hwnd);
            return;
        }
    }

    // Not running: launch it!
    unsafe {
        let open_verb = to_wide("open");
        if let Some(ref aumid) = pinned.aumid {
            let target = to_wide("explorer.exe");
            let args = to_wide(&format!("shell:AppsFolder\\{}", aumid));
            ShellExecuteW(
                HWND::default(),
                PCWSTR(open_verb.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR(args.as_ptr()),
                PCWSTR::null(),
                SW_SHOW,
            );
        } else if !pinned.exe_path.is_empty() {
            let target = to_wide(&pinned.exe_path);
            ShellExecuteW(
                HWND::default(),
                PCWSTR(open_verb.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOW,
            );
        }
    }
}

#[cfg(test)]
mod latency_diagnostics {
    #[test]
    #[ignore = "Read-only live desktop enumeration and shell icon timing"]
    fn measure_enumeration_and_icons() {
        use super::*;
        use crate::icons::IconCache;
        use std::time::Instant;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap(); }
        {
            let mut cache = IconCache::new();
            let mut loader = crate::icons::IconLoader::new();
            for run in 0..4 {
                let start = Instant::now();
                let items = enumerate_windows(HWND::default());
                let enumerated = start.elapsed();
                let queued = Instant::now();
                for item in &items {
                    loader.request(&item.icon_key, item.hwnd, &item.exe_path, item.aumid.as_deref());
                }
                println!("run={run} async_request_us={}", queued.elapsed().as_micros());
                let icons = Instant::now();
                for item in &items {
                    cache.get_or_load(&item.icon_key, item.hwnd, &item.exe_path, item.aumid.as_deref());
                }
                println!("run={run} windows={} enumeration_us={} icons_us={}", items.len(), enumerated.as_micros(), icons.elapsed().as_micros());
            }
        }
        unsafe { CoUninitialize(); }
    }
}

#[cfg(test)]
mod snap_group_tests {
    use super::*;

    fn fake_item(hwnd: isize, app: &str) -> WindowItem {
        WindowItem {
            hwnd,
            title: app.to_string(),
            app_name: app.to_string(),
            exe_path: String::new(),
            aumid: None,
            icon_key: format!("key:{hwnd}"),
            is_minimized: false,
            group_members: Vec::new(),
            group_aspect: 16.0 / 9.0,
        }
    }

    #[test]
    fn detects_two_pane_snap_group_with_relative_positions() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let items = vec![fake_item(1, "Edge"), fake_item(2, "Terminal")];
        let geoms = vec![
            WindowGeom { index: 0, monitor: 1, work_rect: work, ext_rect: RECT { left: 0, top: 0, right: 960, bottom: 1040 } },
            WindowGeom { index: 1, monitor: 1, work_rect: work, ext_rect: RECT { left: 960, top: 0, right: 1920, bottom: 1040 } },
        ];
        let groups = detect_snap_groups(&items, &geoms);
        assert_eq!(groups.len(), 1);
        // Placed after the active foreground group members so Alt+Tab (index 1) hits Terminal.
        assert_eq!(groups[0].0, 2);
        let g = &groups[0].1;
        assert_eq!(g.app_name, "Snap Group (2)");
        assert_eq!(g.title, "Edge + Terminal");
        assert_eq!(g.group_members.len(), 2);
        assert!((g.group_members[0].rel_rect[2] - 0.5).abs() < 0.01);
        assert!((g.group_members[1].rel_rect[0] - 0.5).abs() < 0.01);
    }

    #[test]
    fn rejects_small_floating_windows_and_overlapping_pairs() {
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let items = vec![fake_item(1, "A"), fake_item(2, "B")];
        let small = vec![
            WindowGeom { index: 0, monitor: 1, work_rect: work, ext_rect: RECT { left: 100, top: 100, right: 400, bottom: 300 } },
            WindowGeom { index: 1, monitor: 1, work_rect: work, ext_rect: RECT { left: 450, top: 100, right: 750, bottom: 300 } },
        ];
        assert!(detect_snap_groups(&items, &small).is_empty());

        let overlapping = vec![
            WindowGeom { index: 0, monitor: 1, work_rect: work, ext_rect: RECT { left: 0, top: 0, right: 1200, bottom: 1040 } },
            WindowGeom { index: 1, monitor: 1, work_rect: work, ext_rect: RECT { left: 720, top: 0, right: 1920, bottom: 1040 } },
        ];
        assert!(detect_snap_groups(&items, &overlapping).is_empty());
    }
}
