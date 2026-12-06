use crate::audio::play_preview_tick;
use crate::config::{
    is_admin_autostart_enabled, is_autostart_enabled, load_config, save_config,
    set_admin_autostart, set_autostart, AppConfig,
};
use crate::hook::{WM_RADIAL_OPEN_PREVIEW, WM_RADIAL_RELOAD_CONFIG};
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SelectObject, HBRUSH, HDC,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetClientRect, GetCursorPos, GetMessageW, LoadCursorW, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowPos,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, ICON_BIG, ICON_SMALL, IDC_ARROW,
    IDC_HAND, MSG, SWP_NOACTIVATE, SWP_NOZORDER, SW_RESTORE, SW_SHOW, WM_CAPTURECHANGED, WM_CLOSE,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETICON, WNDCLASSEXW, WS_CAPTION, WS_EX_APPWINDOW,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

const WIN_W: f32 = 540.0;
const WIN_H: f32 = 672.0;

// Vertical layout geometry (DIPs)
const HEADER_H: f32 = 58.0;
const Y_SWATCH: f32 = 98.0;
const Y_SLIDER_BLUR: f32 = 130.0;
const Y_SLIDER_DIM: f32 = 162.0;
const Y_SLIDER_SIZE: f32 = 194.0;
const Y_SLOTS_TOP: f32 = 214.0;
const Y_SLOTS_BOT: f32 = 240.0;
const Y_DIV_1: f32 = 252.0;

const Y_TOGGLE_PREVIEW: f32 = 292.0;
const Y_SLIDER_PREVIEW_SIZE: f32 = 324.0;
const Y_PREVIEW_POS_TOP: f32 = 344.0;
const Y_PREVIEW_POS_BOT: f32 = 370.0;
const Y_DIV_2: f32 = 382.0;

const Y_HOTKEY_TOP: f32 = 410.0;
const Y_HOTKEY_BOT: f32 = 436.0;
const Y_TOGGLE_MOUSE_AIM: f32 = 458.0;
const Y_TOGGLE_SOUND: f32 = 490.0;
const Y_SLIDER_VOLUME: f32 = 522.0;
const Y_TOGGLE_AUTOSTART: f32 = 554.0;
const Y_TOGGLE_ADMIN_AUTOSTART: f32 = 586.0;

const SWATCHES: [([u8; 3], &str); 8] = [
    ([104, 162, 220], "GTA Blue"),
    ([232, 184, 75], "Los Santos Gold"),
    ([232, 93, 156], "Vice Pink"),
    ([62, 201, 130], "Emerald"),
    ([224, 82, 88], "Crimson"),
    ([155, 114, 242], "Violet"),
    ([60, 200, 216], "Cyan"),
    ([216, 222, 233], "Silver"),
];

const SLOT_COUNTS: [usize; 4] = [6, 8, 10, 12];
const PREVIEW_POSITIONS: [(&str, &str); 5] = [
    ("follow", "Follow"),
    ("right", "Right"),
    ("left", "Left"),
    ("top", "Top"),
    ("bottom", "Bottom"),
];
const HOTKEYS: [(&str, &str); 4] = [
    ("alt_tab", "Alt + Tab"),
    ("alt_grave", "Alt + `"),
    ("caps_lock", "Caps Lock"),
    ("alt_space", "Alt + Space"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    None,
    Swatch(usize),
    SliderBlur,
    SliderDim,
    SliderSize,
    SlotCount(usize),
    TogglePreview,
    SliderPreviewSize,
    PreviewPos(usize),
    Hotkey(usize),
    ToggleMouseAim,
    ToggleSound,
    SliderVolume,
    ToggleAutostart,
    ToggleAdminAutostart,
    BtnReset,
    BtnPreview,
    BtnDone,
}

struct SettingsUi {
    hwnd: HWND,
    overlay_hwnd: HWND,
    dpi_scale: f32,
    factory: ID2D1Factory,
    #[allow(dead_code)]
    dwrite: IDWriteFactory,
    rt: Option<ID2D1DCRenderTarget>,

    fmt_title: IDWriteTextFormat,
    fmt_sub: IDWriteTextFormat,
    fmt_section: IDWriteTextFormat,
    fmt_label: IDWriteTextFormat,
    fmt_value: IDWriteTextFormat,
    fmt_pill: IDWriteTextFormat,
    fmt_btn: IDWriteTextFormat,

    config: AppConfig,
    autostart: bool,
    start_admin: bool,
    hovered: HitTarget,
    dragging: Option<HitTarget>,
    pressed: HitTarget,
    last_save: Instant,
}

thread_local! {
    static SETTINGS_STATE: RefCell<Option<SettingsUi>> = const { RefCell::new(None) };
    static SETTINGS_HWND: RefCell<HWND> = const { RefCell::new(HWND(std::ptr::null_mut())) };
    static CLASS_REGISTERED: RefCell<bool> = const { RefCell::new(false) };
    static STANDALONE: RefCell<bool> = const { RefCell::new(false) };
}

fn col(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

fn pt_in(x: f32, y: f32, r: D2D_RECT_F) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl SettingsUi {
    fn new(hwnd: HWND, overlay_hwnd: HWND) -> Result<Self, String> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let make_fmt = |size: f32, weight, align| -> Result<IDWriteTextFormat, String> {
                let fmt = dwrite
                    .CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        size,
                        w!("en-us"),
                    )
                    .map_err(|e| format!("CreateTextFormat failed: {e}"))?;
                let _ = fmt.SetTextAlignment(align);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                Ok(fmt)
            };

            let fmt_title = make_fmt(20.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_sub = make_fmt(12.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_section = make_fmt(11.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_label = make_fmt(13.0, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING)?;
            let fmt_value = make_fmt(12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            let fmt_pill = make_fmt(12.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;
            let fmt_btn = make_fmt(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER)?;

            let dpi = GetDpiForWindow(hwnd);
            let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

            Ok(Self {
                hwnd,
                overlay_hwnd,
                dpi_scale,
                factory,
                dwrite,
                rt: None,
                fmt_title,
                fmt_sub,
                fmt_section,
                fmt_label,
                fmt_value,
                fmt_pill,
                fmt_btn,
                config: load_config(),
                autostart: is_autostart_enabled(),
                start_admin: is_admin_autostart_enabled(),
                hovered: HitTarget::None,
                dragging: None,
                pressed: HitTarget::None,
                last_save: Instant::now() - Duration::from_secs(1),
            })
        }
    }

    fn ensure_rt(&mut self) {
        if self.rt.is_some() {
            return;
        }
        unsafe {
            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0 * self.dpi_scale,
                dpiY: 96.0 * self.dpi_scale,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                ..Default::default()
            };
            if let Ok(rt) = self.factory.CreateDCRenderTarget(&rt_props) {
                self.rt = Some(rt);
            }
        }
    }

    // Layout geometry constants (DIPs)
    fn swatch_center(idx: usize) -> (f32, f32) {
        (224.0 + idx as f32 * 36.0, Y_SWATCH)
    }

    fn slider_track_rect(y: f32) -> D2D_RECT_F {
        rect(208.0, y - 10.0, 448.0, y + 10.0)
    }

    fn slot_pill_rect(idx: usize) -> D2D_RECT_F {
        let x0 = 208.0 + idx as f32 * 78.0;
        rect(x0, Y_SLOTS_TOP, x0 + 70.0, Y_SLOTS_BOT)
    }

    fn preview_pos_pill_rect(idx: usize) -> D2D_RECT_F {
        let x0 = 168.0 + idx as f32 * 70.0;
        rect(x0, Y_PREVIEW_POS_TOP, x0 + 64.0, Y_PREVIEW_POS_BOT)
    }

    fn hotkey_pill_rect(idx: usize) -> D2D_RECT_F {
        let x0 = 168.0 + idx as f32 * 88.0;
        rect(x0, Y_HOTKEY_TOP, x0 + 80.0, Y_HOTKEY_BOT)
    }

    fn toggle_rect(y: f32) -> D2D_RECT_F {
        rect(WIN_W - 76.0, y - 11.0, WIN_W - 28.0, y + 11.0)
    }

    fn btn_reset_rect() -> D2D_RECT_F {
        rect(28.0, WIN_H - 48.0, 146.0, WIN_H - 16.0)
    }

    fn btn_preview_rect() -> D2D_RECT_F {
        rect(WIN_W - 256.0, WIN_H - 48.0, WIN_W - 130.0, WIN_H - 16.0)
    }

    fn btn_done_rect() -> D2D_RECT_F {
        rect(WIN_W - 118.0, WIN_H - 48.0, WIN_W - 28.0, WIN_H - 16.0)
    }

    fn hit_test(&self, px: i32, py: i32) -> HitTarget {
        let x = px as f32 / self.dpi_scale;
        let y = py as f32 / self.dpi_scale;

        for i in 0..SWATCHES.len() {
            let (cx, cy) = Self::swatch_center(i);
            let dx = x - cx;
            let dy = y - cy;
            if dx * dx + dy * dy <= 15.0 * 15.0 {
                return HitTarget::Swatch(i);
            }
        }
        if pt_in(x, y, Self::slider_track_rect(Y_SLIDER_BLUR)) {
            return HitTarget::SliderBlur;
        }
        if pt_in(x, y, Self::slider_track_rect(Y_SLIDER_DIM)) {
            return HitTarget::SliderDim;
        }
        if pt_in(x, y, Self::slider_track_rect(Y_SLIDER_SIZE)) {
            return HitTarget::SliderSize;
        }
        for i in 0..SLOT_COUNTS.len() {
            if pt_in(x, y, Self::slot_pill_rect(i)) {
                return HitTarget::SlotCount(i);
            }
        }
        if pt_in(x, y, Self::toggle_rect(Y_TOGGLE_PREVIEW)) {
            return HitTarget::TogglePreview;
        }
        if self.config.preview_enabled {
            if pt_in(x, y, Self::slider_track_rect(Y_SLIDER_PREVIEW_SIZE)) {
                return HitTarget::SliderPreviewSize;
            }
            for i in 0..PREVIEW_POSITIONS.len() {
                if pt_in(x, y, Self::preview_pos_pill_rect(i)) {
                    return HitTarget::PreviewPos(i);
                }
            }
        }
        for i in 0..HOTKEYS.len() {
            if pt_in(x, y, Self::hotkey_pill_rect(i)) {
                return HitTarget::Hotkey(i);
            }
        }
        if pt_in(x, y, Self::toggle_rect(Y_TOGGLE_MOUSE_AIM)) {
            return HitTarget::ToggleMouseAim;
        }
        if pt_in(x, y, Self::toggle_rect(Y_TOGGLE_SOUND)) {
            return HitTarget::ToggleSound;
        }
        if self.config.sound_enabled && pt_in(x, y, Self::slider_track_rect(Y_SLIDER_VOLUME)) {
            return HitTarget::SliderVolume;
        }
        if pt_in(x, y, Self::toggle_rect(Y_TOGGLE_AUTOSTART)) {
            return HitTarget::ToggleAutostart;
        }
        if pt_in(x, y, Self::toggle_rect(Y_TOGGLE_ADMIN_AUTOSTART)) {
            return HitTarget::ToggleAdminAutostart;
        }
        if pt_in(x, y, Self::btn_reset_rect()) {
            return HitTarget::BtnReset;
        }
        if pt_in(x, y, Self::btn_preview_rect()) {
            return HitTarget::BtnPreview;
        }
        if pt_in(x, y, Self::btn_done_rect()) {
            return HitTarget::BtnDone;
        }
        HitTarget::None
    }

    fn apply_slider_at(&mut self, target: HitTarget, px: i32, flush_save: bool) {
        let x = px as f32 / self.dpi_scale;
        let track = Self::slider_track_rect(0.0);
        let t = ((x - track.left) / (track.right - track.left)).clamp(0.0, 1.0);
        match target {
            HitTarget::SliderBlur => {
                let val = (t * 28.0).round();
                self.config.blur_radius = val;
                self.config.blur_backdrop = val > 0.5;
            }
            HitTarget::SliderDim => {
                self.config.backdrop_opacity = (0.10 + t * 0.75).clamp(0.10, 0.85);
            }
            HitTarget::SliderSize => {
                let outer = (200.0 + t * 140.0).round();
                self.config.outer_radius = outer;
                self.config.inner_radius = (outer * 0.515).round().clamp(105.0, outer - 65.0);
            }
            HitTarget::SliderPreviewSize => {
                self.config.preview_size = (180.0 + t * 380.0).round().clamp(180.0, 560.0);
            }
            HitTarget::SliderVolume => {
                self.config.sound_volume = (0.10 + t * 0.90).clamp(0.10, 1.0);
            }
            _ => return,
        }
        if flush_save || self.last_save.elapsed() >= Duration::from_millis(80) {
            self.last_save = Instant::now();
            self.persist_and_notify();
        }
        self.invalidate();
    }

    fn resolve_overlay_hwnd(&mut self) -> HWND {
        if self.overlay_hwnd.0.is_null() {
            unsafe {
                if let Ok(found) = FindWindowW(w!("RadialAltTabOverlayClass"), PCWSTR::null()) {
                    if !found.0.is_null() {
                        self.overlay_hwnd = found;
                    }
                }
            }
        }
        self.overlay_hwnd
    }

    fn persist_and_notify(&mut self) {
        let _ = save_config(&self.config);
        let target = self.resolve_overlay_hwnd();
        unsafe {
            if !target.0.is_null() {
                let _ = PostMessageW(target, WM_RADIAL_RELOAD_CONFIG, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn on_click(&mut self, target: HitTarget) {
        match target {
            HitTarget::Swatch(i) => {
                self.config.accent_color = SWATCHES[i].0;
                self.persist_and_notify();
            }
            HitTarget::SlotCount(i) => {
                self.config.slots_per_wheel = SLOT_COUNTS[i];
                self.persist_and_notify();
            }
            HitTarget::TogglePreview => {
                self.config.preview_enabled = !self.config.preview_enabled;
                self.persist_and_notify();
            }
            HitTarget::PreviewPos(i) => {
                if self.config.preview_enabled {
                    self.config.preview_position = PREVIEW_POSITIONS[i].0.to_string();
                    self.persist_and_notify();
                }
            }
            HitTarget::Hotkey(i) => {
                self.config.trigger_hotkey = HOTKEYS[i].0.to_string();
                self.persist_and_notify();
            }
            HitTarget::ToggleMouseAim => {
                self.config.mouse_aim = !self.config.mouse_aim;
                self.persist_and_notify();
            }
            HitTarget::ToggleSound => {
                self.config.sound_enabled = !self.config.sound_enabled;
                self.persist_and_notify();
                if self.config.sound_enabled {
                    play_preview_tick(self.config.sound_volume);
                }
            }
            HitTarget::ToggleAutostart => {
                let next = !self.autostart;
                if set_autostart(next).is_ok() {
                    self.autostart = is_autostart_enabled();
                    self.start_admin = is_admin_autostart_enabled();
                }
            }
            HitTarget::ToggleAdminAutostart => {
                let next = !self.start_admin;
                if set_admin_autostart(next).is_ok() {
                    self.start_admin = is_admin_autostart_enabled();
                    self.autostart = is_autostart_enabled();
                }
            }
            HitTarget::BtnReset => {
                let pinned = self.config.pinned.clone();
                self.config = AppConfig::default();
                self.config.pinned = pinned;
                self.persist_and_notify();
            }
            HitTarget::BtnPreview => {
                let target = self.resolve_overlay_hwnd();
                unsafe {
                    if !target.0.is_null() {
                        let _ = PostMessageW(target, WM_RADIAL_OPEN_PREVIEW, WPARAM(0), LPARAM(0));
                    }
                }
            }
            HitTarget::BtnDone => unsafe {
                // Post WM_CLOSE asynchronously so `with_settings` releases its RefCell borrow
                // before `DestroyWindow` synchronously dispatches `WM_DESTROY`.
                let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return;
            },
            _ => {}
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn render(&mut self, paint_hdc: HDC) {
        self.ensure_rt();
        let Some(ref rt) = self.rt else {
            return;
        };

        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let w = (rc.right - rc.left).max(1);
            let h = (rc.bottom - rc.top).max(1);

            let mem_dc = CreateCompatibleDC(paint_hdc);
            if mem_dc.is_invalid() {
                return;
            }
            let bmp = CreateCompatibleBitmap(paint_hdc, w, h);
            let old = SelectObject(mem_dc, bmp);

            if rt.BindDC(mem_dc, &rc).is_err() {
                SelectObject(mem_dc, old);
                let _ = DeleteObject(bmp);
                let _ = DeleteDC(mem_dc);
                return;
            }

            let ar = self.config.accent_color[0] as f32 / 255.0;
            let ag = self.config.accent_color[1] as f32 / 255.0;
            let ab = self.config.accent_color[2] as f32 / 255.0;

            rt.BeginDraw();
            rt.Clear(Some(&col(0.062, 0.070, 0.090, 1.0)));

            // Header gradient tinted subtly with active accent color
            let hdr_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: col(0.07 + ar * 0.08, 0.08 + ag * 0.08, 0.10 + ab * 0.09, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: col(0.062, 0.070, 0.090, 1.0),
                },
            ];
            if let Ok(sc) =
                rt.CreateGradientStopCollection(&hdr_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            {
                if let Ok(br) = rt.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: pt(0.0, 0.0),
                        endPoint: pt(WIN_W, HEADER_H),
                    },
                    None,
                    &sc,
                ) {
                    rt.FillRectangle(&rect(0.0, 0.0, WIN_W, HEADER_H), &br);
                }
            }

            let white = rt.CreateSolidColorBrush(&col(0.97, 0.98, 1.0, 1.0), None).ok();
            let muted = rt.CreateSolidColorBrush(&col(0.64, 0.69, 0.78, 1.0), None).ok();
            let dim_txt = rt.CreateSolidColorBrush(&col(0.45, 0.50, 0.58, 1.0), None).ok();
            let border = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.10), None).ok();
            let border_dim = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.06), None).ok();
            let card = rt.CreateSolidColorBrush(&col(0.095, 0.106, 0.135, 1.0), None).ok();
            let card_hover = rt.CreateSolidColorBrush(&col(0.135, 0.150, 0.190, 1.0), None).ok();
            let track_bg = rt.CreateSolidColorBrush(&col(0.14, 0.16, 0.21, 1.0), None).ok();
            let accent = rt.CreateSolidColorBrush(&col(ar, ag, ab, 1.0), None).ok();
            let accent_bright = rt
                .CreateSolidColorBrush(
                    &col((ar * 1.15).min(1.0), (ag * 1.15).min(1.0), (ab * 1.12).min(1.0), 1.0),
                    None,
                )
                .ok();
            let pill_active_bg = rt.CreateSolidColorBrush(&col(ar, ag, ab, 0.24), None).ok();
            let pill_dim_sel_bg = rt.CreateSolidColorBrush(&col(ar, ag, ab, 0.08), None).ok();
            let pill_dim_sel_bd = rt.CreateSolidColorBrush(&col(ar, ag, ab, 0.28), None).ok();

            if let Some(ref bd) = border {
                rt.DrawLine(pt(0.0, HEADER_H), pt(WIN_W, HEADER_H), bd, 1.0, None);
                rt.DrawLine(pt(0.0, WIN_H - 62.0), pt(WIN_W, WIN_H - 62.0), bd, 1.0, None);
            }

            if let Some(ref wb) = white {
                let t = to_wide("Settings");
                rt.DrawText(
                    &t,
                    &self.fmt_title,
                    &rect(28.0, 10.0, WIN_W - 28.0, 35.0),
                    wb,
                    Default::default(),
                    Default::default(),
                );
            }
            if let Some(ref mb) = muted {
                let s = to_wide("Changes apply immediately and save automatically.");
                rt.DrawText(
                    &s,
                    &self.fmt_sub,
                    &rect(28.0, 35.0, WIN_W - 28.0, 52.0),
                    mb,
                    Default::default(),
                    Default::default(),
                );
            }

            // Section 1: APPEARANCE
            if let Some(ref ab) = accent {
                let sec1 = to_wide("APPEARANCE");
                rt.DrawText(
                    &sec1,
                    &self.fmt_section,
                    &rect(28.0, HEADER_H + 8.0, 220.0, HEADER_H + 24.0),
                    ab,
                    Default::default(),
                    Default::default(),
                );
            }

            // Row: Accent Color
            if let Some(ref wb) = white {
                let lbl = to_wide("Accent Color");
                rt.DrawText(
                    &lbl,
                    &self.fmt_label,
                    &rect(28.0, Y_SWATCH - 12.0, 190.0, Y_SWATCH + 12.0),
                    wb,
                    Default::default(),
                    Default::default(),
                );
            }
            for (i, (rgb, _)) in SWATCHES.iter().enumerate() {
                let (cx, cy) = Self::swatch_center(i);
                let is_sel = self.config.accent_color == *rgb;
                let is_hov = self.hovered == HitTarget::Swatch(i);
                let r = if is_sel || is_hov { 11.5 } else { 10.0 };
                if let Ok(sb) = rt.CreateSolidColorBrush(
                    &col(
                        rgb[0] as f32 / 255.0,
                        rgb[1] as f32 / 255.0,
                        rgb[2] as f32 / 255.0,
                        1.0,
                    ),
                    None,
                ) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(cx, cy),
                            radiusX: r,
                            radiusY: r,
                        },
                        &sb,
                    );
                }
                if is_sel {
                    if let Some(ref wb) = white {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: pt(cx, cy),
                                radiusX: 14.5,
                                radiusY: 14.5,
                            },
                            wb,
                            1.8,
                            None,
                        );
                    }
                } else if is_hov {
                    if let Some(ref mb) = muted {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: pt(cx, cy),
                                radiusX: 14.0,
                                radiusY: 14.0,
                            },
                            mb,
                            1.1,
                            None,
                        );
                    }
                }
            }

            // Helper closure for sliders
            let draw_slider = |y: f32,
                               label: &str,
                               val_text: &str,
                               t: f32,
                               enabled: bool,
                               hit: HitTarget| {
                let lbl_brush = if enabled { &white } else { &dim_txt };
                let val_brush = if enabled { &muted } else { &dim_txt };
                if let Some(ref b) = lbl_brush {
                    let lw = to_wide(label);
                    rt.DrawText(
                        &lw,
                        &self.fmt_label,
                        &rect(28.0, y - 12.0, 196.0, y + 12.0),
                        b,
                        Default::default(),
                        Default::default(),
                    );
                }
                if let Some(ref b) = val_brush {
                    let vw = to_wide(val_text);
                    rt.DrawText(
                        &vw,
                        &self.fmt_value,
                        &rect(456.0, y - 12.0, WIN_W - 28.0, y + 12.0),
                        b,
                        Default::default(),
                        Default::default(),
                    );
                }

                let tr = Self::slider_track_rect(y);
                let fill_w = (tr.right - tr.left) * t.clamp(0.0, 1.0);
                let bar_rr = D2D1_ROUNDED_RECT {
                    rect: rect(tr.left, y - 2.5, tr.right, y + 2.5),
                    radiusX: 2.5,
                    radiusY: 2.5,
                };
                if let Some(ref tb) = track_bg {
                    rt.FillRoundedRectangle(&bar_rr, tb);
                }
                if enabled && fill_w > 1.0 {
                    let fill_rr = D2D1_ROUNDED_RECT {
                        rect: rect(tr.left, y - 2.5, tr.left + fill_w, y + 2.5),
                        radiusX: 2.5,
                        radiusY: 2.5,
                    };
                    if let Some(ref ab) = accent {
                        rt.FillRoundedRectangle(&fill_rr, ab);
                    }
                }
                let kx = tr.left + fill_w;
                let k_rad = if enabled && (self.hovered == hit || self.dragging == Some(hit)) {
                    8.0
                } else {
                    6.8
                };
                if let Some(ref kb) = if enabled { &white } else { &dim_txt } {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(kx, y),
                            radiusX: k_rad,
                            radiusY: k_rad,
                        },
                        kb,
                    );
                }
                if enabled {
                    if let Some(ref ab) = accent {
                        rt.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: pt(kx, y),
                                radiusX: k_rad,
                                radiusY: k_rad,
                            },
                            ab,
                            1.5,
                            None,
                        );
                    }
                }
            };

            // Helper closure for switch toggles
            let draw_toggle = |y: f32, label: &str, on: bool, hit: HitTarget| {
                if let Some(ref wb) = white {
                    let lw = to_wide(label);
                    rt.DrawText(
                        &lw,
                        &self.fmt_label,
                        &rect(28.0, y - 12.0, 380.0, y + 12.0),
                        wb,
                        Default::default(),
                        Default::default(),
                    );
                }
                let tr = Self::toggle_rect(y);
                let rr = D2D1_ROUNDED_RECT {
                    rect: tr,
                    radiusX: 11.0,
                    radiusY: 11.0,
                };
                if on {
                    if let Some(ref ab) = if self.hovered == hit { &accent_bright } else { &accent }
                    {
                        rt.FillRoundedRectangle(&rr, ab);
                    }
                } else {
                    if let Some(ref tb) = track_bg {
                        rt.FillRoundedRectangle(&rr, tb);
                    }
                    if let Some(ref bd) = border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                }
                let kx = if on { tr.right - 11.0 } else { tr.left + 11.0 };
                if let Some(ref wb) = white {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(kx, y),
                            radiusX: 8.0,
                            radiusY: 8.0,
                        },
                        wb,
                    );
                }
            };

            let blur_val = if self.config.blur_backdrop {
                self.config.blur_radius
            } else {
                0.0
            };
            let blur_lbl = if blur_val <= 0.5 {
                "Off".to_string()
            } else {
                format!("{} px", blur_val.round() as i32)
            };
            draw_slider(
                Y_SLIDER_BLUR,
                "Blur Radius",
                &blur_lbl,
                (blur_val / 28.0).clamp(0.0, 1.0),
                true,
                HitTarget::SliderBlur,
            );

            let dim_pct = (self.config.backdrop_opacity * 100.0).round() as i32;
            draw_slider(
                Y_SLIDER_DIM,
                "Backdrop Dim",
                &format!("{dim_pct}%"),
                ((self.config.backdrop_opacity - 0.10) / 0.75).clamp(0.0, 1.0),
                true,
                HitTarget::SliderDim,
            );

            let size_px = self.config.outer_radius.round() as i32;
            draw_slider(
                Y_SLIDER_SIZE,
                "Wheel Size",
                &format!("{size_px} px"),
                ((self.config.outer_radius - 200.0) / 140.0).clamp(0.0, 1.0),
                true,
                HitTarget::SliderSize,
            );

            // Row: Slots per Wheel
            if let Some(ref wb) = white {
                let lbl = to_wide("Slots per Wheel");
                rt.DrawText(
                    &lbl,
                    &self.fmt_label,
                    &rect(28.0, Y_SLOTS_TOP, 196.0, Y_SLOTS_BOT),
                    wb,
                    Default::default(),
                    Default::default(),
                );
            }
            for (i, &cnt) in SLOT_COUNTS.iter().enumerate() {
                let r = Self::slot_pill_rect(i);
                let rr = D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let is_sel = self.config.slots_per_wheel == cnt;
                let is_hov = self.hovered == HitTarget::SlotCount(i);
                if is_sel {
                    if let Some(ref pb) = pill_active_bg {
                        rt.FillRoundedRectangle(&rr, pb);
                    }
                    if let Some(ref ab) = accent {
                        rt.DrawRoundedRectangle(&rr, ab, 1.4, None);
                    }
                } else {
                    if let Some(ref bg) = if is_hov { &card_hover } else { &card } {
                        rt.FillRoundedRectangle(&rr, bg);
                    }
                    if let Some(ref bd) = border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                }
                if let Some(ref tb) = if is_sel { &white } else { &muted } {
                    let tw = to_wide(&cnt.to_string());
                    rt.DrawText(&tw, &self.fmt_pill, &r, tb, Default::default(), Default::default());
                }
            }

            if let Some(ref bd) = border {
                rt.DrawLine(pt(28.0, Y_DIV_1), pt(WIN_W - 28.0, Y_DIV_1), bd, 1.0, None);
            }

            // Section 2: WINDOW PREVIEW
            if let Some(ref ab) = accent {
                let sec_prev = to_wide("WINDOW PREVIEW");
                rt.DrawText(
                    &sec_prev,
                    &self.fmt_section,
                    &rect(28.0, Y_DIV_1 + 8.0, 240.0, Y_DIV_1 + 24.0),
                    ab,
                    Default::default(),
                    Default::default(),
                );
            }

            draw_toggle(
                Y_TOGGLE_PREVIEW,
                "Window Preview",
                self.config.preview_enabled,
                HitTarget::TogglePreview,
            );

            let prev_size_px = self.config.preview_size.round() as i32;
            draw_slider(
                Y_SLIDER_PREVIEW_SIZE,
                "Preview Size",
                &format!("{prev_size_px} px"),
                ((self.config.preview_size - 180.0) / 380.0).clamp(0.0, 1.0),
                self.config.preview_enabled,
                HitTarget::SliderPreviewSize,
            );

            // Row: Preview Position
            let prev_on = self.config.preview_enabled;
            if let Some(ref lb) = if prev_on { &white } else { &dim_txt } {
                let lbl = to_wide("Preview Position");
                rt.DrawText(
                    &lbl,
                    &self.fmt_label,
                    &rect(28.0, Y_PREVIEW_POS_TOP, 160.0, Y_PREVIEW_POS_BOT),
                    lb,
                    Default::default(),
                    Default::default(),
                );
            }
            for (i, (key, title)) in PREVIEW_POSITIONS.iter().enumerate() {
                let r = Self::preview_pos_pill_rect(i);
                let rr = D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let is_sel = self.config.preview_position.eq_ignore_ascii_case(key);
                let is_hov = prev_on && self.hovered == HitTarget::PreviewPos(i);
                if prev_on {
                    if is_sel {
                        if let Some(ref pb) = pill_active_bg {
                            rt.FillRoundedRectangle(&rr, pb);
                        }
                        if let Some(ref ab) = accent {
                            rt.DrawRoundedRectangle(&rr, ab, 1.4, None);
                        }
                    } else {
                        if let Some(ref bg) = if is_hov { &card_hover } else { &card } {
                            rt.FillRoundedRectangle(&rr, bg);
                        }
                        if let Some(ref bd) = border {
                            rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                        }
                    }
                    if let Some(ref tb) = if is_sel { &white } else { &muted } {
                        let tw = to_wide(title);
                        rt.DrawText(&tw, &self.fmt_pill, &r, tb, Default::default(), Default::default());
                    }
                } else {
                    if is_sel {
                        if let Some(ref bg) = pill_dim_sel_bg {
                            rt.FillRoundedRectangle(&rr, bg);
                        }
                        if let Some(ref bd) = pill_dim_sel_bd {
                            rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                        }
                    } else {
                        if let Some(ref bg) = card {
                            rt.FillRoundedRectangle(&rr, bg);
                        }
                        if let Some(ref bd) = border_dim {
                            rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                        }
                    }
                    if let Some(ref tb) = dim_txt {
                        let tw = to_wide(title);
                        rt.DrawText(&tw, &self.fmt_pill, &r, tb, Default::default(), Default::default());
                    }
                }
            }

            if let Some(ref bd) = border {
                rt.DrawLine(pt(28.0, Y_DIV_2), pt(WIN_W - 28.0, Y_DIV_2), bd, 1.0, None);
            }

            // Section 3: CONTROLS & AUDIO
            if let Some(ref ab) = accent {
                let sec2 = to_wide("CONTROLS & AUDIO");
                rt.DrawText(
                    &sec2,
                    &self.fmt_section,
                    &rect(28.0, Y_DIV_2 + 8.0, 240.0, Y_DIV_2 + 24.0),
                    ab,
                    Default::default(),
                    Default::default(),
                );
            }

            // Row: Trigger Hotkey
            if let Some(ref wb) = white {
                let lbl = to_wide("Trigger Hotkey");
                rt.DrawText(
                    &lbl,
                    &self.fmt_label,
                    &rect(28.0, Y_HOTKEY_TOP, 160.0, Y_HOTKEY_BOT),
                    wb,
                    Default::default(),
                    Default::default(),
                );
            }
            for (i, (key, title)) in HOTKEYS.iter().enumerate() {
                let r = Self::hotkey_pill_rect(i);
                let rr = D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let is_sel = self.config.trigger_hotkey == *key;
                let is_hov = self.hovered == HitTarget::Hotkey(i);
                if is_sel {
                    if let Some(ref pb) = pill_active_bg {
                        rt.FillRoundedRectangle(&rr, pb);
                    }
                    if let Some(ref ab) = accent {
                        rt.DrawRoundedRectangle(&rr, ab, 1.4, None);
                    }
                } else {
                    if let Some(ref bg) = if is_hov { &card_hover } else { &card } {
                        rt.FillRoundedRectangle(&rr, bg);
                    }
                    if let Some(ref bd) = border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                }
                if let Some(ref tb) = if is_sel { &white } else { &muted } {
                    let tw = to_wide(title);
                    rt.DrawText(&tw, &self.fmt_pill, &r, tb, Default::default(), Default::default());
                }
            }

            draw_toggle(
                Y_TOGGLE_MOUSE_AIM,
                "Mouse Radial Aim (GTA flick)",
                self.config.mouse_aim,
                HitTarget::ToggleMouseAim,
            );
            draw_toggle(
                Y_TOGGLE_SOUND,
                "GTA Wheel Sound Effects",
                self.config.sound_enabled,
                HitTarget::ToggleSound,
            );

            let vol_pct = (self.config.sound_volume * 100.0).round() as i32;
            let vol_lbl = if self.config.sound_enabled {
                format!("{vol_pct}%")
            } else {
                "Muted".to_string()
            };
            draw_slider(
                Y_SLIDER_VOLUME,
                "Sound Volume",
                &vol_lbl,
                ((self.config.sound_volume - 0.10) / 0.90).clamp(0.0, 1.0),
                self.config.sound_enabled,
                HitTarget::SliderVolume,
            );

            draw_toggle(
                Y_TOGGLE_AUTOSTART,
                "Start with Windows",
                self.autostart,
                HitTarget::ToggleAutostart,
            );

            draw_toggle(
                Y_TOGGLE_ADMIN_AUTOSTART,
                "Start with Admin Permission (No UAC)",
                self.start_admin,
                HitTarget::ToggleAdminAutostart,
            );

            // Footer buttons
            let draw_btn = |r: D2D_RECT_F, text: &str, primary: bool, hit: HitTarget| {
                let rr = D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let hov = self.hovered == hit;
                if primary {
                    if let Some(ref br) = if hov { &accent_bright } else { &accent } {
                        rt.FillRoundedRectangle(&rr, br);
                    }
                    if let Some(ref wb) = white {
                        let tw = to_wide(text);
                        rt.DrawText(&tw, &self.fmt_btn, &r, wb, Default::default(), Default::default());
                    }
                } else {
                    if let Some(ref br) = if hov { &card_hover } else { &card } {
                        rt.FillRoundedRectangle(&rr, br);
                    }
                    if let Some(ref bd) = border {
                        rt.DrawRoundedRectangle(&rr, bd, 1.0, None);
                    }
                    if let Some(ref tb) = if hov { &white } else { &muted } {
                        let tw = to_wide(text);
                        rt.DrawText(&tw, &self.fmt_btn, &r, tb, Default::default(), Default::default());
                    }
                }
            };

            draw_btn(Self::btn_reset_rect(), "Reset Defaults", false, HitTarget::BtnReset);
            draw_btn(Self::btn_preview_rect(), "Preview Wheel", false, HitTarget::BtnPreview);
            draw_btn(Self::btn_done_rect(), "Done", true, HitTarget::BtnDone);

            let end_ok = rt.EndDraw(None, None).is_ok();
            if end_ok {
                let _ = BitBlt(paint_hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
            } else {
                self.rt = None;
            }
            SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
        }
    }
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn with_settings<F: FnOnce(&mut SettingsUi)>(f: F) {
    SETTINGS_STATE.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(ref mut ui) = *g {
                f(ui);
            }
        }
    });
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_settings(|ui| ui.render(hdc));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            with_settings(|ui| {
                if let Some(drag) = ui.dragging {
                    ui.apply_slider_at(drag, x, false);
                } else {
                    let hit = ui.hit_test(x, y);
                    if hit != ui.hovered {
                        ui.hovered = hit;
                        ui.invalidate();
                    }
                }
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let suggested = lparam.0 as *const RECT;
            with_settings(|ui| {
                if new_dpi > 0.0 {
                    ui.dpi_scale = new_dpi / 96.0;
                }
                ui.rt = None;
                if !suggested.is_null() {
                    let r = &*suggested;
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                ui.invalidate();
            });
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut hand = false;
            with_settings(|ui| {
                hand = ui.hovered != HitTarget::None || ui.dragging.is_some();
            });
            if hand {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(cur);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            with_settings(|ui| {
                let hit = ui.hit_test(x, y);
                match hit {
                    HitTarget::SliderBlur
                    | HitTarget::SliderDim
                    | HitTarget::SliderSize
                    | HitTarget::SliderPreviewSize
                    | HitTarget::SliderVolume => {
                        ui.dragging = Some(hit);
                        SetCapture(hwnd);
                        ui.apply_slider_at(hit, x, false);
                    }
                    _ => {
                        ui.pressed = hit;
                    }
                }
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            let mut released_drag = false;
            with_settings(|ui| {
                if let Some(drag) = ui.dragging.take() {
                    released_drag = true;
                    ui.apply_slider_at(drag, x, true);
                    if drag == HitTarget::SliderVolume && ui.config.sound_enabled {
                        play_preview_tick(ui.config.sound_volume);
                    }
                } else {
                    let hit = ui.hit_test(x, y);
                    if hit != HitTarget::None && hit == ui.pressed {
                        ui.on_click(hit);
                    }
                }
                ui.pressed = HitTarget::None;
            });
            if released_drag {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            with_settings(|ui| {
                ui.dragging = None;
                ui.pressed = HitTarget::None;
                ui.invalidate();
            });
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            SETTINGS_STATE.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = None;
                }
            });
            SETTINGS_HWND.with(|c| {
                if let Ok(mut g) = c.try_borrow_mut() {
                    *g = HWND::default();
                }
            });
            let is_standalone = STANDALONE.with(|c| *c.borrow());
            if is_standalone {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

pub fn open_settings_window(overlay_hwnd: HWND) {
    unsafe {
        let mut existing = HWND::default();
        SETTINGS_HWND.with(|c| {
            existing = *c.borrow();
        });
        if !existing.0.is_null() {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return;
        }

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = w!("RadialAltTabSettingsClass");

        let mut registered = false;
        CLASS_REGISTERED.with(|c| {
            registered = *c.borrow();
        });
        if !registered {
            let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance,
                hIcon: hicon,
                hIconSm: hicon,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH::default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                return;
            }
            CLASS_REGISTERED.with(|c| {
                *c.borrow_mut() = true;
            });
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_APPWINDOW;
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            class_name,
            w!("Wyndial Settings"),
            style,
            0,
            0,
            WIN_W as i32,
            WIN_H as i32,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let hmon = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        };

        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: (WIN_W * scale).round() as i32,
            bottom: (WIN_H * scale).round() as i32,
        };
        let _ = AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, dpi);
        let ww = wr.right - wr.left;
        let wh = wr.bottom - wr.top;
        let sx = work.left + ((work.right - work.left) - ww) / 2;
        let sy = (work.top + ((work.bottom - work.top) - wh) / 2).max(work.top);
        let _ = SetWindowPos(hwnd, None, sx, sy, ww, wh, SWP_NOZORDER);

        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );

        let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
        if !hicon.0.is_null() {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_BIG as usize),
                LPARAM(hicon.0 as isize),
            );
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_SMALL as usize),
                LPARAM(hicon.0 as isize),
            );
        }

        if let Ok(ui) = SettingsUi::new(hwnd, overlay_hwnd) {
            SETTINGS_STATE.with(|c| {
                *c.borrow_mut() = Some(ui);
            });
            SETTINGS_HWND.with(|c| {
                *c.borrow_mut() = hwnd;
            });
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        } else {
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn close_settings_window() {
    unsafe {
        let mut existing = HWND::default();
        SETTINGS_HWND.with(|c| {
            existing = *c.borrow();
        });
        if !existing.0.is_null() {
            let _ = DestroyWindow(existing);
        }
    }
}

pub fn run_settings_standalone() {
    STANDALONE.with(|c| {
        *c.borrow_mut() = true;
    });
    open_settings_window(HWND::default());
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
