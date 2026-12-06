use crate::audio::{SoundBank, SoundKind};
use crate::config::{
    config_dir, is_admin_autostart_enabled, is_autostart_enabled, load_config, save_config,
    set_autostart, AppConfig, PinnedApp,
};
use crate::hook::{
    clear_wheel_if_session, current_session_id, is_alt_triggered, is_trigger_modifier_held,
    set_slots_per_wheel, set_trigger_hotkey, start_manual_session, KeyboardHook, WM_RADIAL_CANCEL,
    WM_RADIAL_CLOSE_WINDOW, WM_RADIAL_COMMIT, WM_RADIAL_OPEN_PREVIEW, WM_RADIAL_OPEN_SETTINGS,
    WM_RADIAL_RELOAD_CONFIG, WM_RADIAL_SELECT_SLOT, WM_RADIAL_SWITCH_MODE, WM_RADIAL_TAB,
    WM_RADIAL_TOGGLE_PIN, WM_TRAY_ICON,
};
use crate::icons::IconLoader;
use crate::preview::{PreviewCache, PreviewStatus};
use crate::renderer::{shortest_angle_diff, RenderState, SlotRenderItem, WheelMode, WheelRenderer};
use crate::settings_ui;
use crate::windows_enum::{
    activate_or_launch_pinned, activate_window, activate_window_group, close_window,
    enumerate_windows, WindowItem,
};
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateBitmap, CreateDIBSection, DeleteObject, EndPaint, GetMonitorInfoW,
    MonitorFromPoint, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBRUSH, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetForegroundWindow,
    GetMessageW, KillTimer, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW, HICON, HWND_TOPMOST, ICONINFO,
    IDC_ARROW, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, PM_REMOVE, SWP_HIDEWINDOW,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEWHEEL, WM_PAINT, WM_QUIT,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const TIMER_IDLE_TRIM: usize = 2;
const TRAY_ID: u32 = 1001;
const MAX_PINNED_APPS: usize = 24;

static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

const MENU_SHOW_WHEEL: usize = 2001;
const MENU_SETTINGS: usize = 2006;
const MENU_OPEN_CONFIG: usize = 2002;
const MENU_RELOAD_CONFIG: usize = 2003;
const MENU_AUTOSTART: usize = 2004;
const MENU_EXIT: usize = 2005;

fn disable_dwm_transitions(hwnd: HWND) {
    unsafe {
        let disable_transitions: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &disable_transitions as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

fn create_tray_icon() -> windows::Win32::UI::WindowsAndMessaging::HICON {
    unsafe {
        let size = 32i32;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(hbm_color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };

        if !bits.is_null() {
            let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
            let cx = 15.5f32;
            let cy = 15.5f32;
            for y in 0..size {
                for x in 0..size {
                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let r = (dx * dx + dy * dy).sqrt();
                    let angle = dy.atan2(dx); // -PI..PI
                    let idx = ((y * size + x) * 4) as usize;

                    if r <= 14.5 && r >= 6.5 {
                        // Highlighted right wedge in GTA blue, rest dark obsidian ring
                        let is_wedge = angle > -0.45 && angle < 0.45;
                        let (cr, cg, cb, ca) = if is_wedge {
                            (115u8, 180u8, 240u8, 255u8)
                        } else {
                            (28u8, 34u8, 44u8, 245u8)
                        };
                        // Subtle anti-aliasing at outer/inner edges
                        let edge = ((14.5 - r).min(r - 6.5)).clamp(0.0, 1.0);
                        let a = (ca as f32 * edge) as u8;
                        pixels[idx] = cb;
                        pixels[idx + 1] = cg;
                        pixels[idx + 2] = cr;
                        pixels[idx + 3] = a;
                    } else if r < 6.5 {
                        let edge = (6.5 - r).clamp(0.0, 1.0);
                        let a = (230.0 * edge) as u8;
                        pixels[idx] = 20;
                        pixels[idx + 1] = 16;
                        pixels[idx + 2] = 14;
                        pixels[idx + 3] = a;
                    }
                }
            }
        }

        let mask_bytes = vec![0u8; (size * size / 8) as usize];
        let hbm_mask = CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr() as *const _));

        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        hicon
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct AppState {
    hwnd: HWND,
    config: AppConfig,
    renderer: WheelRenderer,
    icon_cache: IconLoader,
    preview_cache: PreviewCache,
    sound: SoundBank,
    tray_icon: windows::Win32::UI::WindowsAndMessaging::HICON,

    visible: bool,
    preview_mode: bool,
    active_session: u32,
    monitor_rect: RECT,
    dpi_scale: f32,

    mode: WheelMode,
    windows: Vec<WindowItem>,
    selected_global: usize, // global index into current mode's list
    display_angle: f32,
    slot_scales: [f32; 12],
    open_time: Instant,
    last_frame: Instant,
    open_cursor: POINT,
    mouse_aim_engaged: bool,
    needs_redraw: bool,

    active_preview_hwnd: isize,
    active_preview_status: PreviewStatus,
    active_preview_aspect: f32,
    active_preview_title: String,
    preview_needs_reupload: bool,

    toast_text: Option<String>,
    toast_time: Option<Instant>,
}

impl AppState {
    fn new(hwnd: HWND) -> Result<Self, String> {
        let config = load_config();
        set_trigger_hotkey(&config.trigger_hotkey);
        set_slots_per_wheel(config.slots_per_wheel);
        let sound = SoundBank::new(config.sound_enabled, config.sound_volume);
        let renderer = WheelRenderer::new()?;
        let icon_cache = IconLoader::new();
        let preview_cache = PreviewCache::new();
        let tray_icon = create_tray_icon();

        Ok(Self {
            hwnd,
            config,
            renderer,
            icon_cache,
            preview_cache,
            sound,
            tray_icon,
            visible: false,
            preview_mode: false,
            active_session: 0,
            monitor_rect: RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            dpi_scale: 1.0,
            mode: WheelMode::Apps,
            windows: Vec::new(),
            selected_global: 0,
            display_angle: -FRAC_PI_2,
            slot_scales: [0.0; 12],
            open_time: Instant::now(),
            last_frame: Instant::now(),
            open_cursor: POINT::default(),
            mouse_aim_engaged: false,
            needs_redraw: false,
            active_preview_hwnd: 0,
            active_preview_status: PreviewStatus::None,
            active_preview_aspect: 16.0 / 9.0,
            active_preview_title: String::new(),
            preview_needs_reupload: false,
            toast_text: None,
            toast_time: None,
        })
    }

    fn current_list_len(&self) -> usize {
        match self.mode {
            WheelMode::Apps => self.windows.len(),
            WheelMode::Pinned => self.config.pinned.len(),
        }
    }

    fn slot_angle(&self, slot: usize) -> f32 {
        let n = self.config.slots_per_wheel.max(4) as f32;
        -FRAC_PI_2 + (slot as f32) * (TAU / n)
    }

    fn open_wheel(&mut self, shift: bool, preview: bool, session_id: u32) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_IDLE_TRIM);
        }
        self.windows = enumerate_windows(self.hwnd);
        self.mode = WheelMode::Apps;
        self.preview_mode = preview;
        self.active_session = session_id;

        // Preload icons for open windows & pinned apps
        self.preload_current_icons();

        // Pick active monitor under cursor AND read that monitor's true DPI directly
        unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            self.open_cursor = pt;
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                self.monitor_rect = mi.rcMonitor;
            }
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
            {
                self.dpi_scale = dpi_x as f32 / 96.0;
            } else {
                self.dpi_scale = 1.0;
            }
        }

        let w = (self.monitor_rect.right - self.monitor_rect.left).max(1);
        let h = (self.monitor_rect.bottom - self.monitor_rect.top).max(1);

        // Select next window (index 1, skipping foreground window) on forward Alt+Tab,
        // or last on Alt+Shift+Tab
        let fg_hwnd = unsafe { GetForegroundWindow().0 as isize };
        let len = self.windows.len();
        self.selected_global = if len <= 1 {
            0
        } else if shift {
            len - 1
        } else {
            self.windows
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, w)| !w.group_members.is_empty() || w.hwnd != fg_hwnd)
                .map(|(i, _)| i)
                .unwrap_or(1)
        };

        let slot = self.selected_global % self.config.slots_per_wheel.max(4);
        self.display_angle = self.slot_angle(slot);
        self.slot_scales = [0.0; 12];
        if len > 0 && slot < self.slot_scales.len() {
            self.slot_scales[slot] = 1.0;
        }
        self.open_time = Instant::now();
        self.last_frame = Instant::now();
        self.mouse_aim_engaged = false;
        self.visible = true;

        let _ = self.renderer.ensure_target(self.hwnd, w as u32, h as u32);
        self.preload_current_icons();
        self.clear_preview_state();
        self.refresh_selected_preview();

        // Capture real desktop underneath BEFORE showing the overlay window!
        if self.config.blur_backdrop && self.config.blur_radius > 0.5 {
            self.renderer
                .capture_blurred_backdrop(self.monitor_rect, self.config.blur_radius);
        } else {
            self.renderer
                .capture_blurred_backdrop(self.monitor_rect, 0.0);
        }

        disable_dwm_transitions(self.hwnd);

        // Present first GPU frame immediately (no VSync wait) before showing window
        self.needs_redraw = true;
        self.render_now(false);
        self.sound.play(SoundKind::Open);

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.monitor_rect.left,
                self.monitor_rect.top,
                w,
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
    }

    fn preload_current_icons(&mut self) {
        for win in &self.windows {
            if !win.group_members.is_empty() {
                continue;
            }
            self.icon_cache.request(&win.icon_key, win.hwnd, &win.exe_path, win.aumid.as_deref());
        }
        for pin in &self.config.pinned {
            self.icon_cache.request(&pinned_icon_key(pin), 0, &pin.exe_path, pin.aumid.as_deref());
        }
    }
    fn clear_preview_state(&mut self) {
        self.preview_cache.clear();
        self.active_preview_hwnd = 0;
        self.active_preview_status = PreviewStatus::None;
        self.active_preview_aspect = 16.0 / 9.0;
        self.active_preview_title.clear();
        self.preview_needs_reupload = false;
        self.renderer.clear_preview_bitmap();
        self.renderer.reset_preview_anim();
    }

    fn refresh_selected_preview(&mut self) {
        if !self.visible || !self.config.preview_enabled {
            self.active_preview_hwnd = 0;
            self.active_preview_status = PreviewStatus::None;
            self.active_preview_aspect = 16.0 / 9.0;
            self.active_preview_title.clear();
            self.renderer.clear_preview_bitmap();
            return;
        }

        if self.mode == WheelMode::Apps {
            if let Some(win) = self.windows.get(self.selected_global) {
                if !win.group_members.is_empty() {
                    let mut hash: u64 = 0xcbf29ce484222325;
                    let members: Vec<(isize, [f32; 4])> = win
                        .group_members
                        .iter()
                        .map(|m| {
                            hash ^= m.hwnd as u64;
                            hash = hash.wrapping_mul(0x100000001b3);
                            (m.hwnd, m.rel_rect)
                        })
                        .collect();
                    let group_key = -((hash & 0x3FFF_FFFF_FFFF_FFFF) as isize).max(1);
                    let group_aspect = win.group_aspect;
                    let title = win.title.clone();

                    self.active_preview_hwnd = group_key;
                    self.active_preview_title = title;
                    let cached =
                        self.preview_cache
                            .get_or_capture_group(group_key, group_aspect, &members);
                    self.active_preview_status = cached.status;
                    if cached.status == PreviewStatus::Ready {
                        if let Some(ref img) = cached.image {
                            self.active_preview_aspect = img.aspect_ratio();
                            self.renderer.set_preview_bitmap(
                                group_key,
                                img.width,
                                img.height,
                                &img.bgra_premul,
                            );
                            return;
                        }
                    }
                    self.active_preview_aspect = group_aspect;
                    self.renderer.clear_preview_bitmap();
                    return;
                }
            }
        }

        let target: Option<(isize, String)> = match self.mode {
            WheelMode::Apps => self
                .windows
                .get(self.selected_global)
                .map(|w| (w.hwnd, w.title.clone())),
            WheelMode::Pinned => self.config.pinned.get(self.selected_global).map(|pin| {
                if let Some(win) = self.windows.iter().find(|w| matches_window(pin, w)) {
                    (win.hwnd, win.title.clone())
                } else {
                    (0, pin.name.clone())
                }
            }),
        };

        let Some((hwnd, title)) = target else {
            self.active_preview_hwnd = 0;
            self.active_preview_status = PreviewStatus::None;
            self.active_preview_aspect = 16.0 / 9.0;
            self.active_preview_title.clear();
            self.renderer.clear_preview_bitmap();
            return;
        };

        self.active_preview_hwnd = hwnd;
        self.active_preview_title = title;

        if hwnd == 0 {
            self.active_preview_status = PreviewStatus::Unavailable;
            self.active_preview_aspect = 16.0 / 9.0;
            self.renderer.clear_preview_bitmap();
            return;
        }

        let cached = self.preview_cache.get_or_capture(hwnd);
        self.active_preview_status = cached.status;
        if cached.status == PreviewStatus::Ready {
            if let Some(ref img) = cached.image {
                self.active_preview_aspect = img.aspect_ratio();
                self.renderer
                    .set_preview_bitmap(hwnd, img.width, img.height, &img.bgra_premul);
                return;
            }
        }
        self.active_preview_aspect = 16.0 / 9.0;
        self.renderer.clear_preview_bitmap();
    }

    fn hide_wheel(&mut self) {
        self.visible = false;
        self.preview_mode = false;
        self.needs_redraw = false;
        self.windows.clear();
        self.clear_preview_state();
        self.renderer.clear_backdrop();
        clear_wheel_if_session(self.active_session);
        self.active_session = 0;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_HIDEWINDOW | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            // After 2.5s idle, release full-screen swapchain buffers to minimize RAM
            SetTimer(self.hwnd, TIMER_IDLE_TRIM, 2500, None);
        }
    }

    fn trim_idle_memory(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_IDLE_TRIM);
        }
        if !self.visible {
            self.renderer.release_idle_resources();
            unsafe {
                let _ = K32EmptyWorkingSet(GetCurrentProcess());
            }
        }
    }

    fn cycle(&mut self, backward: bool) {
        let len = self.current_list_len();
        if len == 0 {
            return;
        }
        if backward {
            self.selected_global = if self.selected_global == 0 {
                len - 1
            } else {
                self.selected_global - 1
            };
        } else {
            self.selected_global = (self.selected_global + 1) % len;
        }
        // Reset mouse aim anchor so keyboard selection isn't immediately overridden
        unsafe {
            let _ = GetCursorPos(&mut self.open_cursor);
        }
        self.mouse_aim_engaged = false;
        self.refresh_selected_preview();
        self.needs_redraw = true;
        self.sound.play(SoundKind::Tick);
    }

    fn switch_mode(&mut self, mode: WheelMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        let len = self.current_list_len();
        if len > 0 {
            self.selected_global = self.selected_global.min(len - 1);
            let slot = self.selected_global % self.config.slots_per_wheel.max(4);
            self.display_angle = self.slot_angle(slot);
        } else {
            self.selected_global = 0;
        }
        self.preload_current_icons();
        self.refresh_selected_preview();
        self.needs_redraw = true;
        self.sound.play(SoundKind::Tab);
    }

    fn select_slot_on_page(&mut self, slot: usize, commit_immediately: bool) {
        let per_page = self.config.slots_per_wheel.max(4);
        if slot >= per_page {
            return;
        }
        let page = self.selected_global / per_page;
        let idx = page * per_page + slot;
        if idx < self.current_list_len() {
            self.selected_global = idx;
            if commit_immediately {
                self.commit();
            } else {
                self.refresh_selected_preview();
                self.needs_redraw = true;
            }
        }
    }

    fn commit(&mut self) {
        let mode = self.mode;
        let sel = self.selected_global;
        let windows_snapshot = self.windows.clone();
        let pinned_snapshot = self.config.pinned.clone();

        self.hide_wheel();

        match mode {
            WheelMode::Apps => {
                if let Some(win) = windows_snapshot.get(sel) {
                    if !win.group_members.is_empty() {
                        activate_window_group(&win.group_members);
                    } else {
                        activate_window(win.hwnd);
                    }
                }
            }
            WheelMode::Pinned => {
                if let Some(pin) = pinned_snapshot.get(sel) {
                    activate_or_launch_pinned(pin, &windows_snapshot);
                }
            }
        }
    }

    fn toggle_pin_selected(&mut self) {
        match self.mode {
            WheelMode::Apps => {
                let Some(win) = self.windows.get(self.selected_global).cloned() else {
                    return;
                };
                if !win.group_members.is_empty() {
                    self.show_toast("Select an app to pin");
                    return;
                }
                if win.exe_path.is_empty() && win.aumid.is_none() {
                    return;
                }
                if let Some(pos) = self.config.pinned.iter().position(|p| matches_window(p, &win)) {
                    self.config.pinned.remove(pos);
                    self.show_toast("Unpinned from wheel");
                } else {
                    if self.config.pinned.len() >= MAX_PINNED_APPS {
                        self.show_toast("Pinned wheel is full");
                        return;
                    }
                    self.config.pinned.push(PinnedApp {
                        name: win.app_name.clone(),
                        exe_path: win.exe_path.clone(),
                        aumid: win.aumid.clone(),
                    });
                    self.show_toast("Pinned to wheel!");
                }
                let _ = save_config(&self.config);
                self.preload_current_icons();
            }
            WheelMode::Pinned => {
                if self.selected_global < self.config.pinned.len() {
                    self.config.pinned.remove(self.selected_global);
                    if self.selected_global >= self.config.pinned.len() && self.selected_global > 0 {
                        self.selected_global -= 1;
                    }
                    let _ = save_config(&self.config);
                    self.show_toast("Unpinned from wheel");
                    self.refresh_selected_preview();
                }
            }
        }
        self.sound.play(SoundKind::Tab);
        self.needs_redraw = true;
    }

    fn close_selected_window(&mut self) {
        if self.mode != WheelMode::Apps {
            return;
        }
        if let Some(win) = self.windows.get(self.selected_global).cloned() {
            if !win.group_members.is_empty() {
                for m in &win.group_members {
                    close_window(m.hwnd);
                    self.preview_cache.invalidate(m.hwnd);
                }
                let closed_hwnds: Vec<isize> = win.group_members.iter().map(|m| m.hwnd).collect();
                self.windows
                    .retain(|w| !w.group_members.is_empty() && w.hwnd != win.hwnd || (w.group_members.is_empty() && !closed_hwnds.contains(&w.hwnd)));
                self.show_toast("Closed snap group");
            } else {
                close_window(win.hwnd);
                self.preview_cache.invalidate(win.hwnd);
                self.windows.remove(self.selected_global);
                self.show_toast("Closed window");
            }
            if self.windows.is_empty() {
                self.hide_wheel();
                return;
            }
            if self.selected_global >= self.windows.len() {
                self.selected_global = self.windows.len() - 1;
            }
            self.refresh_selected_preview();
            self.needs_redraw = true;
        }
    }

    fn show_toast(&mut self, text: &str) {
        self.toast_text = Some(text.to_string());
        self.toast_time = Some(Instant::now());
    }

    fn slot_at_vector(&self, dx: f32, dy: f32) -> usize {
        let angle = dy.atan2(dx); // -PI..PI, 0 = right, -PI/2 = top
        let num_slots = self.config.slots_per_wheel.max(4);
        let slice = TAU / num_slots as f32;

        // Shift so slot 0 is centered at -PI/2 (top)
        let mut rel = angle + FRAC_PI_2 + slice * 0.5;
        while rel < 0.0 {
            rel += TAU;
        }
        while rel >= TAU {
            rel -= TAU;
        }
        ((rel / slice).floor() as usize) % num_slots
    }

    fn update_mouse_aim(&mut self) {
        if !self.config.mouse_aim || self.current_list_len() == 0 {
            return;
        }

        let mut pt = POINT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() {
                return;
            }
        }

        let cx = (self.monitor_rect.left + self.monitor_rect.right) as f32 * 0.5;
        let cy = (self.monitor_rect.top + self.monitor_rect.bottom) as f32 * 0.5;

        let move_dx = (pt.x - self.open_cursor.x) as f32;
        let move_dy = (pt.y - self.open_cursor.y) as f32;
        let move_dist = (move_dx * move_dx + move_dy * move_dy).sqrt();

        if !self.mouse_aim_engaged {
            if move_dist >= self.config.mouse_deadzone * self.dpi_scale {
                self.mouse_aim_engaged = true;
            } else {
                return;
            }
        }

        let dx_center = pt.x as f32 - cx;
        let dy_center = pt.y as f32 - cy;
        let dist_center = (dx_center * dx_center + dy_center * dy_center).sqrt();

        let r_inner_px = self.config.inner_radius * self.dpi_scale;
        let r_outer_px = self.config.outer_radius * self.dpi_scale;

        // If cursor is inside the wheel ring or nearby, aim from wheel center (exact visual hover!).
        // If cursor is far away from center, use flick vector from open_cursor (classic GTA flick!).
        let (aim_dx, aim_dy) = if dist_center <= r_outer_px * 1.45 {
            if dist_center < r_inner_px * 0.45 {
                return; // Inside inner hub deadzone
            }
            (dx_center, dy_center)
        } else {
            (move_dx, move_dy)
        };

        let num_slots = self.config.slots_per_wheel.max(4);
        let slot = self.slot_at_vector(aim_dx, aim_dy);
        let page = self.selected_global / num_slots;
        let candidate = page * num_slots + slot;
        if candidate < self.current_list_len() && candidate != self.selected_global {
            self.selected_global = candidate;
            self.refresh_selected_preview();
            self.needs_redraw = true;
            self.sound.play(SoundKind::Tick);
        }
    }

    fn handle_mouse_click(&mut self, button: u32) {
        if !self.visible {
            return;
        }

        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }

        let cx = (self.monitor_rect.left + self.monitor_rect.right) as f32 * 0.5;
        let cy = (self.monitor_rect.top + self.monitor_rect.bottom) as f32 * 0.5;
        let dx = (pt.x as f32 - cx) / self.dpi_scale;
        let dy = (pt.y as f32 - cy) / self.dpi_scale;
        let dist = (dx * dx + dy * dy).sqrt();

        // Check if clicking APPS / PINNED tab inside center hub
        let tab_y = self.config.inner_radius * 0.52;
        if button == WM_LBUTTONDOWN && dist < self.config.inner_radius && (dy - tab_y).abs() < 18.0 {
            if dx < 0.0 {
                self.switch_mode(WheelMode::Apps);
                return;
            } else {
                self.switch_mode(WheelMode::Pinned);
                return;
            }
        }

        // Clicking outside the wheel cancels
        if dist > self.config.outer_radius + 24.0 {
            if button == WM_LBUTTONDOWN || button == WM_RBUTTONDOWN {
                self.hide_wheel();
            }
            return;
        }

        // Clicking inside a wedge: verify the clicked slot actually holds an item!
        if dist >= self.config.inner_radius * 0.5 {
            let num_slots = self.config.slots_per_wheel.max(4);
            let slot = self.slot_at_vector(dx, dy);
            let page = self.selected_global / num_slots;
            let idx = page * num_slots + slot;
            if idx >= self.current_list_len() {
                return;
            }
            self.selected_global = idx;
            match button {
                WM_LBUTTONDOWN => self.commit(),
                WM_RBUTTONDOWN => {
                    self.refresh_selected_preview();
                    self.toggle_pin_selected();
                }
                WM_MBUTTONDOWN => self.close_selected_window(),
                _ => {}
            }
        } else if button == WM_LBUTTONDOWN {
            // Clicking center hub commits current selection
            self.commit();
        }
    }

    /// Advances 144Hz animations and presents a VSync-locked GPU frame when dirty.
    /// Returns `true` if `Present(1, 0)` was called (which already waited for VSync).
    fn on_frame_tick(&mut self) -> bool {
        while let Some((key, data)) = self.icon_cache.poll() {
            if let Some(data) = data {
                self.renderer.upload_icon(&key, &data);
                self.needs_redraw = true;
            }
        }
        if !self.visible {
            return false;
        }

        // Safety check: if trigger modifier is no longer physically held, commit!
        if is_alt_triggered() && !self.preview_mode && !is_trigger_modifier_held() {
            self.commit();
            return false;
        }

        self.update_mouse_aim();

        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0005, 0.05);
        self.last_frame = now;

        // Open fade/scale animation (first 150ms)
        if (now - self.open_time).as_secs_f32() < 0.17 {
            self.needs_redraw = true;
        }

        // Active toast fade animation
        if let Some(t) = self.toast_time {
            if (now - t).as_secs_f32() < 1.35 {
                self.needs_redraw = true;
            } else {
                self.toast_text = None;
                self.toast_time = None;
                self.needs_redraw = true;
            }
        }

        // Smooth 144Hz exponential glide of highlight wedge & per-slot icon hover swell
        let num_slots = self.config.slots_per_wheel.max(4);
        let selected_slot = if self.current_list_len() > 0 {
            Some(self.selected_global % num_slots)
        } else {
            None
        };

        if let Some(target_slot) = selected_slot {
            let target_angle = self.slot_angle(target_slot);
            let diff = shortest_angle_diff(self.display_angle, target_angle);
            if diff.abs() > 0.0005 {
                let factor = 1.0 - (-28.0 * dt).exp();
                self.display_angle += diff * factor;
                self.needs_redraw = true;
            } else if diff != 0.0 {
                self.display_angle = target_angle;
                self.needs_redraw = true;
            }
        }

        let scale_factor = 1.0 - (-24.0 * dt).exp();
        for i in 0..num_slots.min(self.slot_scales.len()) {
            let target = if selected_slot == Some(i) { 1.0 } else { 0.0 };
            let d = target - self.slot_scales[i];
            if d.abs() > 0.002 {
                self.slot_scales[i] += d * scale_factor;
                self.needs_redraw = true;
            } else if d != 0.0 {
                self.slot_scales[i] = target;
                self.needs_redraw = true;
            }
        }

        if self.renderer.is_preview_animating() {
            self.needs_redraw = true;
        }

        if self.needs_redraw {
            self.needs_redraw = false;
            self.render_now(true);
            return true;
        }
        false
    }

    fn render_now(&mut self, vsync: bool) {
        if !self.visible {
            return;
        }
        let w = (self.monitor_rect.right - self.monitor_rect.left).max(1) as f32;
        let h = (self.monitor_rect.bottom - self.monitor_rect.top).max(1) as f32;
        if self.renderer.ensure_target(self.hwnd, w as u32, h as u32).is_err() {
            return;
        }
        if self.preview_needs_reupload {
            self.preview_needs_reupload = false;
            self.refresh_selected_preview();
        }

        let num_slots = self.config.slots_per_wheel.max(4);
        let total_items = self.current_list_len();
        let total_pages = total_items.div_ceil(num_slots).max(1);
        let current_page = if total_items > 0 {
            self.selected_global / num_slots
        } else {
            0
        };
        let page_start = current_page * num_slots;

        let mut slots: Vec<Option<SlotRenderItem>> = vec![None; num_slots];
        match self.mode {
            WheelMode::Apps => {
                for i in 0..num_slots {
                    if let Some(win) = self.windows.get(page_start + i) {
                        let group_icon_keys: Vec<String> = win
                            .group_members
                            .iter()
                            .take(4)
                            .map(|m| m.icon_key.clone())
                            .collect();
                        slots[i] = Some(SlotRenderItem {
                            title: win.title.clone(),
                            app_name: win.app_name.clone(),
                            icon_key: win.icon_key.clone(),
                            group_icon_keys,
                            global_index: page_start + i + 1,
                            is_minimized: win.is_minimized,
                            is_running: true,
                        });
                    }
                }
            }
            WheelMode::Pinned => {
                for i in 0..num_slots {
                    if let Some(pin) = self.config.pinned.get(page_start + i) {
                        let running_win = self.windows.iter().find(|w| matches_window(pin, w));
                        let title = running_win
                            .map(|w| w.title.clone())
                            .unwrap_or_else(|| pin.name.clone());
                        slots[i] = Some(SlotRenderItem {
                            title,
                            app_name: pin.name.clone(),
                            icon_key: pinned_icon_key(pin),
                            group_icon_keys: Vec::new(),
                            global_index: page_start + i + 1,
                            is_minimized: running_win.map(|w| w.is_minimized).unwrap_or(false),
                            is_running: running_win.is_some(),
                        });
                    }
                }
            }
        }

        let selected_slot = if total_items > 0 {
            Some(self.selected_global % num_slots)
        } else {
            None
        };

        let selected_is_pinned = if self.mode == WheelMode::Apps {
            self.windows
                .get(self.selected_global)
                .map(|w| self.config.pinned.iter().any(|p| matches_window(p, w)))
                .unwrap_or(false)
        } else {
            true
        };

        let open_progress = ((Instant::now() - self.open_time).as_secs_f32() / 0.145).clamp(0.0, 1.0);

        let (toast_text, toast_alpha) = if let (Some(ref txt), Some(t)) = (&self.toast_text, self.toast_time) {
            let elapsed = (Instant::now() - t).as_secs_f32();
            if elapsed < 1.3 {
                let a = if elapsed > 0.9 {
                    (1.3 - elapsed) / 0.4
                } else {
                    1.0
                };
                (Some(txt.as_str()), a.clamp(0.0, 1.0))
            } else {
                (None, 0.0)
            }
        } else {
            (None, 0.0)
        };

        let render_state = RenderState {
            width: w,
            height: h,
            dpi_scale: self.dpi_scale,
            config: &self.config,
            mode: self.mode,
            slots: &slots,
            slot_scales: &self.slot_scales[..num_slots.min(self.slot_scales.len())],
            total_items,
            current_page,
            total_pages,
            selected_slot,
            display_angle: self.display_angle,
            has_selection: total_items > 0,
            open_progress,
            toast_text,
            toast_alpha,
            selected_is_pinned,
            preview_enabled: self.config.preview_enabled,
            preview_size: self.config.preview_size,
            preview_position: &self.config.preview_position,
            preview_hwnd: self.active_preview_hwnd,
            preview_status: self.active_preview_status,
            preview_aspect: self.active_preview_aspect,
            preview_title: &self.active_preview_title,
        };

        if !self.renderer.render(&render_state, vsync) {
            // Re-upload icons and active preview if Direct2D device was recreated
            self.preload_current_icons();
            self.preview_needs_reupload = true;
            self.needs_redraw = true;
        }
    }

    fn reload_config(&mut self) {
        self.config = load_config();
        set_trigger_hotkey(&self.config.trigger_hotkey);
        set_slots_per_wheel(self.config.slots_per_wheel);
        self.sound
            .rebuild(self.config.sound_enabled, self.config.sound_volume);
        if !self.config.preview_enabled {
            self.clear_preview_state();
        }
        if self.visible {
            let blur = if self.config.blur_backdrop {
                self.config.blur_radius
            } else {
                0.0
            };
            self.renderer.reblur_cached_backdrop(blur);
            if self.config.preview_enabled {
                self.refresh_selected_preview();
            }
            self.needs_redraw = true;
        }
        self.preload_current_icons();
    }

    fn show_tray_menu(&mut self) {
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_SHOW_WHEEL, w!("Show Radial Wheel"));
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_SETTINGS, w!("Settings..."));
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_OPEN_CONFIG, w!("Open Config Folder"));
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_RELOAD_CONFIG, w!("Reload Config"));
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

            let autostart_flags = if is_autostart_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let autostart_label = if is_admin_autostart_enabled() {
                w!("Start with Windows (Admin)")
            } else {
                w!("Start with Windows")
            };
            let _ = AppendMenuW(hmenu, autostart_flags, MENU_AUTOSTART, autostart_label);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_EXIT, w!("Exit Wyndial"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);

            let cmd = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);

            match cmd.0 as usize {
                MENU_SHOW_WHEEL => {
                    let sid = start_manual_session();
                    self.open_wheel(false, true, sid);
                }
                MENU_SETTINGS => {
                    settings_ui::open_settings_window(self.hwnd);
                }
                MENU_OPEN_CONFIG => {
                    let dir = config_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let wide = to_wide_null(&dir.to_string_lossy());
                    ShellExecuteW(
                        HWND::default(),
                        w!("open"),
                        PCWSTR(wide.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOW,
                    );
                }
                MENU_RELOAD_CONFIG => {
                    self.reload_config();
                }
                MENU_AUTOSTART => {
                    let enabled = is_autostart_enabled();
                    let _ = set_autostart(!enabled);
                }
                MENU_EXIT => {
                    let _ = DestroyWindow(self.hwnd);
                }
                _ => {}
            }
        }
    }
}

fn pinned_icon_key(pin: &PinnedApp) -> String {
    if let Some(ref id) = pin.aumid {
        format!("aumid:{}", id)
    } else {
        format!("exe:{}", pin.exe_path.to_ascii_lowercase())
    }
}

fn matches_window(pin: &PinnedApp, win: &WindowItem) -> bool {
    if let (Some(a), Some(b)) = (&pin.aumid, &win.aumid) {
        if a.eq_ignore_ascii_case(b) {
            return true;
        }
    }
    !pin.exe_path.is_empty()
        && !win.exe_path.is_empty()
        && pin.exe_path.eq_ignore_ascii_case(&win.exe_path)
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn with_state<F: FnOnce(&mut AppState)>(f: F) {
    STATE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(ref mut state) = *guard {
                f(state);
            }
        }
    });
}

fn add_tray_icon(hwnd: HWND, hicon: windows::Win32::UI::WindowsAndMessaging::HICON) {
    unsafe {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: hicon,
            ..Default::default()
        };
        let tip = "Wyndial (Hold Alt+Tab)";
        for (i, ch) in tip.encode_utf16().enumerate().take(nid.szTip.len() - 1) {
            nid.szTip[i] = ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_tray_icon(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ID,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_RADIAL_TAB => {
            let shift = wparam.0 != 0;
            let sid = lparam.0 as u32;
            with_state(|s| {
                if !s.visible {
                    let cur = current_session_id();
                    if sid == 0 || cur == 0 || sid == cur {
                        s.open_wheel(shift, false, sid);
                    }
                } else {
                    s.cycle(shift);
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_COMMIT => {
            let sid = lparam.0 as u32;
            with_state(|s| {
                if s.visible && (sid == 0 || s.active_session == 0 || sid == s.active_session) {
                    s.commit();
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_CANCEL => {
            let sid = lparam.0 as u32;
            with_state(|s| {
                if s.visible && (sid == 0 || s.active_session == 0 || sid == s.active_session) {
                    s.hide_wheel();
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_SWITCH_MODE => {
            let mode = if wparam.0 == 0 {
                WheelMode::Apps
            } else {
                WheelMode::Pinned
            };
            with_state(|s| {
                if s.visible {
                    s.switch_mode(mode);
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_SELECT_SLOT => {
            let slot = wparam.0;
            with_state(|s| {
                if s.visible {
                    s.select_slot_on_page(slot, true);
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_TOGGLE_PIN => {
            with_state(|s| {
                if s.visible {
                    s.toggle_pin_selected();
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_CLOSE_WINDOW => {
            with_state(|s| {
                if s.visible {
                    s.close_selected_window();
                }
            });
            LRESULT(0)
        }
        WM_RADIAL_RELOAD_CONFIG => {
            with_state(|s| s.reload_config());
            LRESULT(0)
        }
        WM_RADIAL_OPEN_PREVIEW => {
            with_state(|s| {
                let sid = start_manual_session();
                s.open_wheel(false, true, sid);
            });
            LRESULT(0)
        }
        WM_RADIAL_OPEN_SETTINGS => {
            settings_ui::open_settings_window(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_IDLE_TRIM {
                with_state(|s| s.trim_idle_memory());
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            with_state(|s| s.handle_mouse_click(msg));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as u16) as i16;
            with_state(|s| {
                if s.visible {
                    s.cycle(delta > 0);
                }
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            with_state(|s| s.needs_redraw = true);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_RBUTTONUP {
                with_state(|s| s.show_tray_menu());
            } else if ev == WM_LBUTTONUP {
                with_state(|s| {
                    if s.visible {
                        s.hide_wheel();
                    } else {
                        let sid = start_manual_session();
                        s.open_wheel(false, true, sid);
                    }
                });
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            settings_ui::close_settings_window();
            remove_tray_icon(hwnd);
            STATE.with(|cell| {
                if let Some(state) = cell.borrow_mut().take() {
                    let _ = DestroyIcon(state.tray_icon);
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        other => {
            let tb_msg = WM_TASKBAR_CREATED.load(Ordering::Relaxed);
            if tb_msg != 0 && other == tb_msg {
                with_state(|s| add_tray_icon(hwnd, s.tray_icon));
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

pub fn run_app(open_preview_on_start: bool, open_settings_on_start: bool) -> Result<(), String> {
    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)
            .map_err(|e| format!("GetModuleHandleW failed: {e}"))?
            .into();

        let class_name = w!("RadialAltTabOverlayClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            ..Default::default()
        };

        if RegisterClassExW(&wc) == 0 {
            return Err("RegisterClassExW failed".into());
        }

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Wyndial"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let state = AppState::new(hwnd)?;
        let tray_icon = state.tray_icon;
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        let tb_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        WM_TASKBAR_CREATED.store(tb_msg, Ordering::Relaxed);
        add_tray_icon(hwnd, tray_icon);

        let _hook = KeyboardHook::install(hwnd)?;

        if open_preview_on_start {
            with_state(|s| {
                let sid = start_manual_session();
                s.open_wheel(false, true, sid);
            });
        }
        if open_settings_on_start {
            settings_ui::open_settings_window(hwnd);
        }

        let is_visible_now = || -> bool {
            let mut v = false;
            with_state(|s| v = s.visible);
            v
        };

        let mut msg = MSG::default();
        loop {
            if !is_visible_now() {
                let ret = GetMessageW(&mut msg, None, 0, 0);
                if !ret.as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                let mut quit = false;
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if quit {
                    break;
                }

                let mut did_present = false;
                with_state(|s| {
                    if s.visible {
                        did_present = s.on_frame_tick();
                    }
                });

                // If frame was settled (no Present(1, 0) called), sleep cleanly until next
                // native hardware VSync (6.94ms on 144Hz) for instant mouse aim at ~0% CPU.
                if !did_present && is_visible_now() {
                    if DwmFlush().is_err() {
                        std::thread::sleep(std::time::Duration::from_millis(6));
                    }
                }
            }
        }

        let _ = COLORREF(0);
        Ok(())
    }
}
