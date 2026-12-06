#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, SelectObject, HBRUSH, HDC,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_SZ,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect,
    GetCursorPos, GetMessageW, GetWindowThreadProcessId, LoadCursorW, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND, MSG, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SETICON, WNDCLASSEXW, WS_CAPTION,
    WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

const APP_BYTES: &[u8] = include_bytes!(env!("WYNDIAL_APP_PAYLOAD"));
const ICO_BYTES: &[u8] = include_bytes!("../../assets/Wyndial.ico");

const APP_NAME: &str = "Wyndial";
// Keep the installation and registry identity compatible with previous releases.
const APP_ID: &str = "RadialAltTab";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const PUBLISHER: &str = "dei1b";
const REPO_URL: &str = "https://github.com/dei1b/wyndial";

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RadialAltTab";

const WIN_W: f32 = 500.0;
const WIN_H: f32 = 388.0;

const CREATE_NO_WINDOW: u32 = 0x08000000;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn install_dir() -> Result<PathBuf, String> {
    #[cfg(feature = "uiaccess")]
    unsafe {
        use windows::Win32::UI::Shell::{
            SHGetKnownFolderPath, FOLDERID_ProgramFiles, KF_FLAG_DEFAULT,
        };
        use windows::Win32::System::Com::CoTaskMemFree;
        let folder = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("Could not locate Program Files: {e}"))?;
        let path = folder.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(folder.0 as *const c_void));
        return path.map(|p| PathBuf::from(p).join("Wyndial"));
    }
    #[cfg(not(feature = "uiaccess"))]
    {
        let base = std::env::var("LOCALAPPDATA").map_err(|e| e.to_string())?;
        Ok(PathBuf::from(base).join("Programs").join(APP_ID))
    }
}
fn start_menu_shortcut_path() -> PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join(format!("{APP_NAME}.lnk"))
}

fn desktop_shortcut_path() -> PathBuf {
    let base = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    PathBuf::from(base)
        .join("Desktop")
        .join(format!("{APP_NAME}.lnk"))
}

fn stop_window_class(class_name: &str) {
    unsafe {
        let cls = to_wide_null(class_name);
        let hwnd = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()).unwrap_or_default();
        if !hwnd.0.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            if pid != 0 {
                if let Ok(proc) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) {
                    let wait = WaitForSingleObject(proc, 900);
                    if wait.0 != 0 {
                        let _ = TerminateProcess(proc, 0);
                        let _ = WaitForSingleObject(proc, 600);
                    }
                    let _ = CloseHandle(proc);
                }
            }
            std::thread::sleep(Duration::from_millis(180));
        }
    }
}

fn stop_running_app() {
    stop_window_class("RadialAltTabSettingsClass");
    stop_window_class("RadialAltTabOverlayClass");
}

fn create_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    icon_path: &Path,
    description: &str,
) -> Result<(), String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ShellLink) failed: {e}"))?;

        let target_w = to_wide_null(&target_exe.to_string_lossy());
        let dir_w = to_wide_null(&working_dir.to_string_lossy());
        let icon_w = to_wide_null(&icon_path.to_string_lossy());
        let desc_w = to_wide_null(description);

        link.SetPath(PCWSTR(target_w.as_ptr()))
            .map_err(|e| format!("SetPath failed: {e}"))?;
        link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
            .map_err(|e| format!("SetWorkingDirectory failed: {e}"))?;
        link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0)
            .map_err(|e| format!("SetIconLocation failed: {e}"))?;
        link.SetDescription(PCWSTR(desc_w.as_ptr()))
            .map_err(|e| format!("SetDescription failed: {e}"))?;

        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("IPersistFile cast failed: {e}"))?;
        if let Some(parent) = lnk_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let lnk_w = to_wide_null(&lnk_path.to_string_lossy());
        persist
            .Save(PCWSTR(lnk_w.as_ptr()), true)
            .map_err(|e| format!("IPersistFile::Save failed: {e}"))?;
        Ok(())
    }
}

fn reg_set_sz(hkey: HKEY, name: &str, val: &str) -> Result<(), String> {
    unsafe {
        let name_w = to_wide_null(name);
        let val_w = to_wide_null(val);
        let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
    }
}

fn reg_set_dword(hkey: HKEY, name: &str, val: u32) -> Result<(), String> {
    unsafe {
        let name_w = to_wide_null(name);
        let bytes = val.to_le_bytes();
        RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_DWORD, Some(&bytes))
            .ok()
            .map_err(|e| format!("RegSetValueExW({name}) failed: {e}"))
    }
}

fn has_admin_autostart_task() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", APP_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn remove_admin_autostart_task() {
    if !has_admin_autostart_task() {
        return;
    }
    let _ = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", APP_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

fn set_autostart(exe_path: Option<&Path>) {
    unsafe {
        let key_w = to_wide_null(RUN_KEY);
        let name_w = to_wide_null(APP_ID);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_w.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_ok()
        {
            if let Some(exe) = exe_path {
                if has_admin_autostart_task() {
                    let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
                } else {
                    let cmd = format!("\"{}\"", exe.to_string_lossy());
                    let _ = reg_set_sz(hkey, APP_ID, &cmd);
                }
            } else {
                let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            }
            let _ = RegCloseKey(hkey);
        }
    }
}

struct InstallOptions {
    start_menu: bool,
    desktop: bool,
    autostart: bool,
    launch_after: bool,
}

fn perform_install(opts: &InstallOptions) -> Result<PathBuf, String> {
    stop_running_app();

    let dir = install_dir()?;
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create install folder: {e}"))?;

    let target_exe = dir.join("Wyndial.exe");
    let old_exe = dir.join("Wyndial.exe.old");
    let icon_path = dir.join("Wyndial.ico");
    let uninstaller_exe = dir.join("Uninstall.exe");

    let _ = fs::remove_file(&old_exe);

    // Retry briefly in case Windows is still releasing the file handle after closing old app
    let mut last_err = None;
    for _ in 0..12 {
        match fs::write(&target_exe, APP_BYTES) {
            Ok(_) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    if last_err.is_some() && target_exe.exists() {
        // Windows allows renaming a mapped executable aside so the new binary can be written cleanly
        if fs::rename(&target_exe, &old_exe).is_ok() {
            match fs::write(&target_exe, APP_BYTES) {
                Ok(_) => last_err = None,
                Err(e) => last_err = Some(e),
            }
        }
    }
    if let Some(e) = last_err {
        return Err(format!("Could not write Wyndial.exe (is it still running?): {e}"));
    }

    fs::write(&icon_path, ICO_BYTES).map_err(|e| format!("Could not write icon: {e}"))?;

    if let Ok(current_exe) = std::env::current_exe() {
        if current_exe != uninstaller_exe {
            fs::copy(&current_exe, &uninstaller_exe)
                .map_err(|e| format!("Could not install Uninstall.exe: {e}"))?;
        }
    }

    if opts.start_menu {
        create_shortcut(
            &start_menu_shortcut_path(),
            &target_exe,
            &dir,
            &icon_path,
            "GTA-style radial Alt+Tab window switcher",
        )?;
    }

    if opts.desktop {
        create_shortcut(
            &desktop_shortcut_path(),
            &target_exe,
            &dir,
            &icon_path,
            "GTA-style radial Alt+Tab window switcher",
        )?;
    }

    if opts.autostart {
        set_autostart(Some(&target_exe));
    } else {
        set_autostart(None);
    }

    // Register in Windows Settings -> Apps -> Installed apps
    unsafe {
        let key_w = to_wide_null(UNINSTALL_KEY);
        let mut hkey = HKEY::default();
        RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(key_w.as_ptr()), &mut hkey)
            .ok()
            .map_err(|e| format!("Failed to create Uninstall registry key: {e}"))?;

        let size_kb = ((APP_BYTES.len() + ICO_BYTES.len()) / 1024).max(1) as u32;
        let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller_exe.to_string_lossy());
        let quiet_cmd = format!("\"{}\" --uninstall --silent", uninstaller_exe.to_string_lossy());

        let _ = reg_set_sz(hkey, "DisplayName", APP_NAME);
        let _ = reg_set_sz(hkey, "DisplayVersion", APP_VERSION);
        let _ = reg_set_sz(hkey, "Publisher", PUBLISHER);
        let _ = reg_set_sz(hkey, "URLInfoAbout", REPO_URL);
        let _ = reg_set_sz(hkey, "InstallLocation", &dir.to_string_lossy());
        let _ = reg_set_sz(hkey, "DisplayIcon", &icon_path.to_string_lossy());
        let _ = reg_set_sz(hkey, "UninstallString", &uninstall_cmd);
        let _ = reg_set_sz(hkey, "QuietUninstallString", &quiet_cmd);
        let _ = reg_set_dword(hkey, "EstimatedSize", size_kb);
        let _ = reg_set_dword(hkey, "NoModify", 1);
        let _ = reg_set_dword(hkey, "NoRepair", 1);
        let _ = RegCloseKey(hkey);
    }

    // Retire files and shortcuts owned by the previous product name after the
    // replacement and registration have succeeded.
    let _ = fs::remove_file(dir.join("RadialAltTab.exe"));
    let _ = fs::remove_file(dir.join("RadialAltTab.ico"));
    let legacy_shortcut = start_menu_shortcut_path().with_file_name("Radial Alt-Tab.lnk");
    let _ = fs::remove_file(legacy_shortcut);
    let legacy_desktop = desktop_shortcut_path().with_file_name("Radial Alt-Tab.lnk");
    let _ = fs::remove_file(legacy_desktop);

    if opts.launch_after && !cfg!(feature = "uiaccess") {
        unsafe {
            let exe_w = to_wide_null(&target_exe.to_string_lossy());
            let dir_w = to_wide_null(&dir.to_string_lossy());
            ShellExecuteW(
                HWND::default(),
                w!("open"),
                PCWSTR(exe_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR(dir_w.as_ptr()),
                SW_SHOW,
            );
        }
    }

    Ok(target_exe)
}

fn perform_uninstall() -> Result<(), String> {
    stop_running_app();

    let _ = fs::remove_file(start_menu_shortcut_path());
    let _ = fs::remove_file(desktop_shortcut_path());
    set_autostart(None);
    remove_admin_autostart_task();

    unsafe {
        let key_w = to_wide_null(UNINSTALL_KEY);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key_w.as_ptr()));
    }

    let dir = install_dir()?;
    let _ = fs::remove_file(dir.join("Wyndial.exe"));
    let _ = fs::remove_file(dir.join("Wyndial.ico"));

    // Schedule clean removal of install folder (including running Uninstall.exe) after exit
    let dir_str = dir.to_string_lossy().to_string();
    let _ = Command::new("cmd.exe")
        .args([
            "/C",
            &format!("ping 127.0.0.1 -n 2 >nul & rmdir /s /q \"{dir_str}\""),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();

    Ok(())
}

// ---------- Direct2D Dark Installer UI ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    InstallReady,
    InstallDone,
    UninstallConfirm,
    UninstallDone,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    None,
    CheckStartMenu,
    CheckDesktop,
    CheckAutostart,
    CheckLaunch,
    PrimaryBtn,
    SecondaryBtn,
}

struct SetupUi {
    hwnd: HWND,
    dpi_scale: f32,
    factory: ID2D1Factory,
    #[allow(dead_code)]
    dwrite: IDWriteFactory,
    rt: Option<ID2D1DCRenderTarget>,
    fmt_title: IDWriteTextFormat,
    fmt_subtitle: IDWriteTextFormat,
    fmt_label: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_btn: IDWriteTextFormat,

    screen: Screen,
    opts: InstallOptions,
    hovered: HitTarget,
    pressed: HitTarget,
    status_msg: String,
    install_path_display: String,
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

impl SetupUi {
    fn new(hwnd: HWND, uninstall_mode: bool) -> Result<Self, String> {
        unsafe {
            let factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let make_fmt = |size: f32, weight, align, ellipsis: bool| -> Result<IDWriteTextFormat, String> {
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
                if ellipsis {
                    if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                        let trim = DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            delimiter: 0,
                            delimiterCount: 0,
                        };
                        let _ = fmt.SetTrimming(&trim, &sign);
                    }
                }
                Ok(fmt)
            };

            let fmt_title = make_fmt(21.0, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_LEADING, false)?;
            let fmt_subtitle = make_fmt(12.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, false)?;
            let fmt_label = make_fmt(13.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, true)?;
            let fmt_small = make_fmt(11.5, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING, true)?;
            let fmt_btn = make_fmt(13.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, false)?;

            let dpi = GetDpiForWindow(hwnd);
            let dpi_scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

            Ok(Self {
                hwnd,
                dpi_scale,
                factory,
                dwrite,
                rt: None,
                fmt_title,
                fmt_subtitle,
                fmt_label,
                fmt_small,
                fmt_btn,
                screen: if uninstall_mode {
                    Screen::UninstallConfirm
                } else {
                    Screen::InstallReady
                },
                opts: InstallOptions {
                    start_menu: true,
                    desktop: false,
                    autostart: true,
                    launch_after: !cfg!(feature = "uiaccess"),
                },
                hovered: HitTarget::None,
                pressed: HitTarget::None,
                status_msg: String::new(),
                install_path_display: install_dir()?.to_string_lossy().to_string(),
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

    fn checkbox_rect(idx: usize) -> D2D_RECT_F {
        let y = 176.0 + idx as f32 * 34.0;
        rect(28.0, y, WIN_W - 28.0, y + 28.0)
    }

    fn primary_btn_rect(&self) -> D2D_RECT_F {
        rect(WIN_W - 144.0, WIN_H - 54.0, WIN_W - 24.0, WIN_H - 18.0)
    }

    fn secondary_btn_rect(&self) -> D2D_RECT_F {
        rect(WIN_W - 252.0, WIN_H - 54.0, WIN_W - 154.0, WIN_H - 18.0)
    }

    fn hit_test(&self, px: i32, py: i32) -> HitTarget {
        let x = px as f32 / self.dpi_scale;
        let y = py as f32 / self.dpi_scale;

        if pt_in(x, y, self.primary_btn_rect()) {
            return HitTarget::PrimaryBtn;
        }
        if matches!(self.screen, Screen::InstallReady | Screen::UninstallConfirm)
            && pt_in(x, y, self.secondary_btn_rect())
        {
            return HitTarget::SecondaryBtn;
        }
        if self.screen == Screen::InstallReady {
            if pt_in(x, y, Self::checkbox_rect(0)) {
                return HitTarget::CheckStartMenu;
            }
            if pt_in(x, y, Self::checkbox_rect(1)) {
                return HitTarget::CheckDesktop;
            }
            if pt_in(x, y, Self::checkbox_rect(2)) {
                return HitTarget::CheckAutostart;
            }
            if !cfg!(feature = "uiaccess") && pt_in(x, y, Self::checkbox_rect(3)) {
                return HitTarget::CheckLaunch;
            }
        }
        HitTarget::None
    }

    fn on_click(&mut self, target: HitTarget) {
        match target {
            HitTarget::CheckStartMenu => self.opts.start_menu = !self.opts.start_menu,
            HitTarget::CheckDesktop => self.opts.desktop = !self.opts.desktop,
            HitTarget::CheckAutostart => self.opts.autostart = !self.opts.autostart,
            HitTarget::CheckLaunch => self.opts.launch_after = !self.opts.launch_after,
            HitTarget::SecondaryBtn => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            HitTarget::PrimaryBtn => match self.screen {
                Screen::InstallReady => match perform_install(&self.opts) {
                    Ok(_) => {
                        self.screen = Screen::InstallDone;
                        self.status_msg = if cfg!(feature = "uiaccess") {
                            "Open Wyndial from the Start Menu to begin.".into()
                        } else {
                            "Press Alt + Tab anywhere to summon the radial wheel.".into()
                        };
                    }
                    Err(e) => {
                        self.screen = Screen::Error;
                        self.status_msg = e;
                    }
                },
                Screen::UninstallConfirm => match perform_uninstall() {
                    Ok(_) => {
                        self.screen = Screen::UninstallDone;
                        self.status_msg = "Wyndial has been removed from your PC.".into();
                    }
                    Err(e) => {
                        self.screen = Screen::Error;
                        self.status_msg = e;
                    }
                },
                Screen::InstallDone | Screen::UninstallDone | Screen::Error => unsafe {
                    let _ = DestroyWindow(self.hwnd);
                },
            },
            HitTarget::None => {}
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn draw_wheel_emblem(&self, rt: &ID2D1DCRenderTarget, cx: f32, cy: f32, r_out: f32) {
        unsafe {
            let r_in = r_out * 0.47;
            if let Ok(bg) = rt.CreateSolidColorBrush(&col(0.08, 0.10, 0.14, 1.0), None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r_out, radiusY: r_out }, &bg);
            }
            // Dividers
            if let Ok(div) = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.12), None) {
                for i in 0..8 {
                    let a = -FRAC_PI_2 + (i as f32 - 0.5) * (TAU / 8.0);
                    rt.DrawLine(
                        pt(cx + r_in * a.cos(), cy + r_in * a.sin()),
                        pt(cx + r_out * a.cos(), cy + r_out * a.sin()),
                        &div,
                        0.9,
                        None,
                    );
                }
            }
            // Highlighted blue wedge on the right (3 o'clock)
            let a0 = -PI / 8.0;
            let a1 = PI / 8.0;
            if let Ok(geom) = self.factory.CreatePathGeometry() {
                if let Ok(sink) = geom.Open() {
                    sink.BeginFigure(pt(cx + r_in * a0.cos(), cy + r_in * a0.sin()), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(cx + r_out * a0.cos(), cy + r_out * a0.sin()));
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: pt(cx + r_out * a1.cos(), cy + r_out * a1.sin()),
                        size: D2D_SIZE_F { width: r_out, height: r_out },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.AddLine(pt(cx + r_in * a1.cos(), cy + r_in * a1.sin()));
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: pt(cx + r_in * a0.cos(), cy + r_in * a0.sin()),
                        size: D2D_SIZE_F { width: r_in, height: r_in },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    let _ = sink.Close();
                    let stops = [
                        D2D1_GRADIENT_STOP { position: 0.45, color: col(0.24, 0.44, 0.68, 0.55) },
                        D2D1_GRADIENT_STOP { position: 1.0, color: col(0.50, 0.76, 0.98, 0.98) },
                    ];
                    if let Ok(sc) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                        if let Ok(br) = rt.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: pt(cx, cy),
                                gradientOriginOffset: pt(0.0, 0.0),
                                radiusX: r_out,
                                radiusY: r_out,
                            },
                            None,
                            &sc,
                        ) {
                            rt.FillGeometry(&geom, &br, None);
                        }
                    }
                }
            }
            if let Ok(hub) = rt.CreateSolidColorBrush(&col(0.055, 0.062, 0.082, 1.0), None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r_in, radiusY: r_in }, &hub);
            }
            if let Ok(rim) = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.18), None) {
                rt.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r_out, radiusY: r_out }, &rim, 1.1, None);
                rt.DrawEllipse(&D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r_in, radiusY: r_in }, &rim, 1.0, None);
            }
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

            rt.BeginDraw();
            rt.Clear(Some(&col(0.062, 0.070, 0.090, 1.0)));

            // Header gradient banner
            let hdr_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: col(0.095, 0.125, 0.185, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: col(0.062, 0.070, 0.090, 1.0) },
            ];
            if let Ok(sc) = rt.CreateGradientStopCollection(&hdr_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
                if let Ok(br) = rt.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: pt(0.0, 0.0),
                        endPoint: pt(WIN_W, 102.0),
                    },
                    None,
                    &sc,
                ) {
                    rt.FillRectangle(&rect(0.0, 0.0, WIN_W, 102.0), &br);
                }
            }

            let white = rt.CreateSolidColorBrush(&col(0.97, 0.98, 1.0, 1.0), None).ok();
            let muted = rt.CreateSolidColorBrush(&col(0.66, 0.71, 0.80, 1.0), None).ok();
            let border = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.10), None).ok();
            let card_bg = rt.CreateSolidColorBrush(&col(0.095, 0.106, 0.135, 1.0), None).ok();
            let accent = rt.CreateSolidColorBrush(&col(0.41, 0.64, 0.87, 1.0), None).ok();
            let accent_hover = rt.CreateSolidColorBrush(&col(0.49, 0.72, 0.94, 1.0), None).ok();
            let danger = rt.CreateSolidColorBrush(&col(0.80, 0.28, 0.30, 1.0), None).ok();
            let danger_hover = rt.CreateSolidColorBrush(&col(0.88, 0.34, 0.36, 1.0), None).ok();
            let green = rt.CreateSolidColorBrush(&col(0.32, 0.78, 0.52, 1.0), None).ok();

            if let Some(ref b) = border {
                rt.DrawLine(pt(0.0, 102.0), pt(WIN_W, 102.0), b, 1.0, None);
                rt.DrawLine(pt(0.0, WIN_H - 70.0), pt(WIN_W, WIN_H - 70.0), b, 1.0, None);
            }

            self.draw_wheel_emblem(rt, 58.0, 51.0, 27.0);

            if let Some(ref wb) = white {
                let title = to_wide("Wyndial");
                rt.DrawText(&title, &self.fmt_title, &rect(100.0, 24.0, WIN_W - 24.0, 54.0), wb, Default::default(), Default::default());
            }
            if let Some(ref mb) = muted {
                let sub = to_wide(&format!("v{APP_VERSION}  ·  GTA-Style Radial Window Switcher"));
                rt.DrawText(&sub, &self.fmt_subtitle, &rect(100.0, 54.0, WIN_W - 24.0, 76.0), mb, Default::default(), Default::default());
            }

            // Body content by screen
            match self.screen {
                Screen::InstallReady => {
                    if let Some(ref mb) = muted {
                        let lbl = to_wide("INSTALL LOCATION");
                        rt.DrawText(&lbl, &self.fmt_small, &rect(28.0, 114.0, 240.0, 130.0), mb, Default::default(), Default::default());
                    }
                    let path_box = D2D1_ROUNDED_RECT {
                        rect: rect(28.0, 133.0, WIN_W - 28.0, 163.0),
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    if let Some(ref cb) = card_bg {
                        rt.FillRoundedRectangle(&path_box, cb);
                    }
                    if let Some(ref bd) = border {
                        rt.DrawRoundedRectangle(&path_box, bd, 1.0, None);
                    }
                    if let Some(ref wb) = white {
                        let pw = to_wide(&self.install_path_display);
                        rt.DrawText(&pw, &self.fmt_small, &rect(38.0, 133.0, WIN_W - 38.0, 163.0), wb, Default::default(), Default::default());
                    }

                    let rows = [
                        ("Create Start Menu shortcut", self.opts.start_menu, HitTarget::CheckStartMenu),
                        ("Create Desktop shortcut", self.opts.desktop, HitTarget::CheckDesktop),
                        ("Start Wyndial with Windows", self.opts.autostart, HitTarget::CheckAutostart),
                        ("Launch Wyndial after installation", self.opts.launch_after, HitTarget::CheckLaunch),
                    ];

                    let row_count = if cfg!(feature = "uiaccess") { 3 } else { 4 };
                    for (idx, (label, checked, hit)) in rows[..row_count].iter().enumerate() {
                        let r = Self::checkbox_rect(idx);
                        if self.hovered == *hit {
                            if let Ok(hb) = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.045), None) {
                                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 5.0, radiusY: 5.0 }, &hb);
                            }
                        }
                        let bx = r.left + 4.0;
                        let by = r.top + 5.0;
                        let box_rr = D2D1_ROUNDED_RECT {
                            rect: rect(bx, by, bx + 18.0, by + 18.0),
                            radiusX: 4.0,
                            radiusY: 4.0,
                        };
                        if *checked {
                            if let Some(ref ab) = accent {
                                rt.FillRoundedRectangle(&box_rr, ab);
                            }
                            if let Some(ref wb) = white {
                                rt.DrawLine(pt(bx + 4.0, by + 9.5), pt(bx + 7.5, by + 13.0), wb, 2.0, None);
                                rt.DrawLine(pt(bx + 7.5, by + 13.0), pt(bx + 14.0, by + 5.5), wb, 2.0, None);
                            }
                        } else {
                            if let Some(ref cb) = card_bg {
                                rt.FillRoundedRectangle(&box_rr, cb);
                            }
                            if let Some(ref bd) = border {
                                rt.DrawRoundedRectangle(&box_rr, bd, 1.2, None);
                            }
                        }
                        if let Some(ref wb) = white {
                            let lw = to_wide(label);
                            rt.DrawText(&lw, &self.fmt_label, &rect(bx + 28.0, r.top, r.right, r.bottom), wb, Default::default(), Default::default());
                        }
                    }
                }
                Screen::InstallDone => {
                    if let Some(ref gb) = green {
                        rt.FillEllipse(&D2D1_ELLIPSE { point: pt(WIN_W * 0.5, 168.0), radiusX: 24.0, radiusY: 24.0 }, gb);
                    }
                    if let Some(ref wb) = white {
                        rt.DrawLine(pt(WIN_W * 0.5 - 10.0, 168.0), pt(WIN_W * 0.5 - 3.0, 175.0), wb, 3.0, None);
                        rt.DrawLine(pt(WIN_W * 0.5 - 3.0, 175.0), pt(WIN_W * 0.5 + 11.0, 160.0), wb, 3.0, None);

                        let done_t = to_wide("Wyndial is installed!");
                        let _ = self.fmt_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                        rt.DrawText(&done_t, &self.fmt_title, &rect(24.0, 204.0, WIN_W - 24.0, 236.0), wb, Default::default(), Default::default());
                        let _ = self.fmt_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    if let Some(ref mb) = muted {
                        let _ = self.fmt_subtitle.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                        let msg = to_wide(&self.status_msg);
                        rt.DrawText(&msg, &self.fmt_subtitle, &rect(24.0, 240.0, WIN_W - 24.0, 268.0), mb, Default::default(), Default::default());
                        let _ = self.fmt_subtitle.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                }
                Screen::UninstallConfirm => {
                    if let Some(ref wb) = white {
                        let q = to_wide("Uninstall Wyndial from this PC?");
                        rt.DrawText(&q, &self.fmt_label, &rect(28.0, 134.0, WIN_W - 28.0, 164.0), wb, Default::default(), Default::default());
                    }
                    if let Some(ref mb) = muted {
                        let d1 = to_wide("This will stop Wyndial, remove the app files, Start Menu");
                        let d2 = to_wide("shortcut, auto-start entry, and Installed Apps registration.");
                        rt.DrawText(&d1, &self.fmt_subtitle, &rect(28.0, 174.0, WIN_W - 28.0, 198.0), mb, Default::default(), Default::default());
                        rt.DrawText(&d2, &self.fmt_subtitle, &rect(28.0, 196.0, WIN_W - 28.0, 220.0), mb, Default::default(), Default::default());
                    }
                }
                Screen::UninstallDone => {
                    if let Some(ref wb) = white {
                        let _ = self.fmt_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                        let t = to_wide("Uninstalled");
                        rt.DrawText(&t, &self.fmt_title, &rect(24.0, 174.0, WIN_W - 24.0, 206.0), wb, Default::default(), Default::default());
                        let _ = self.fmt_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                    if let Some(ref mb) = muted {
                        let _ = self.fmt_subtitle.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                        let s = to_wide(&self.status_msg);
                        rt.DrawText(&s, &self.fmt_subtitle, &rect(24.0, 212.0, WIN_W - 24.0, 240.0), mb, Default::default(), Default::default());
                        let _ = self.fmt_subtitle.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    }
                }
                Screen::Error => {
                    if let Some(ref db) = danger {
                        let t = to_wide("Installation Error");
                        rt.DrawText(&t, &self.fmt_title, &rect(28.0, 136.0, WIN_W - 28.0, 168.0), db, Default::default(), Default::default());
                    }
                    if let Some(ref wb) = white {
                        let s = to_wide(&self.status_msg);
                        rt.DrawText(&s, &self.fmt_label, &rect(28.0, 176.0, WIN_W - 28.0, 220.0), wb, Default::default(), Default::default());
                    }
                }
            }

            // Footer buttons
            let primary_label = match self.screen {
                Screen::InstallReady => "Install",
                Screen::UninstallConfirm => "Uninstall",
                Screen::InstallDone | Screen::UninstallDone | Screen::Error => "Finish",
            };

            let p_rect = self.primary_btn_rect();
            let p_rr = D2D1_ROUNDED_RECT { rect: p_rect, radiusX: 6.0, radiusY: 6.0 };
            let p_brush = if self.screen == Screen::UninstallConfirm {
                if self.hovered == HitTarget::PrimaryBtn { &danger_hover } else { &danger }
            } else if self.hovered == HitTarget::PrimaryBtn {
                &accent_hover
            } else {
                &accent
            };
            if let Some(ref br) = p_brush {
                rt.FillRoundedRectangle(&p_rr, br);
            }
            if let Some(ref wb) = white {
                let pl = to_wide(primary_label);
                rt.DrawText(&pl, &self.fmt_btn, &p_rect, wb, Default::default(), Default::default());
            }

            if matches!(self.screen, Screen::InstallReady | Screen::UninstallConfirm) {
                let s_rect = self.secondary_btn_rect();
                let s_rr = D2D1_ROUNDED_RECT { rect: s_rect, radiusX: 6.0, radiusY: 6.0 };
                if self.hovered == HitTarget::SecondaryBtn {
                    if let Ok(hb) = rt.CreateSolidColorBrush(&col(1.0, 1.0, 1.0, 0.08), None) {
                        rt.FillRoundedRectangle(&s_rr, &hb);
                    }
                } else if let Some(ref cb) = card_bg {
                    rt.FillRoundedRectangle(&s_rr, cb);
                }
                if let Some(ref bd) = border {
                    rt.DrawRoundedRectangle(&s_rr, bd, 1.0, None);
                }
                if let Some(ref mb) = muted {
                    let cl = to_wide("Cancel");
                    rt.DrawText(&cl, &self.fmt_btn, &s_rect, mb, Default::default(), Default::default());
                }
            }

            // Footer small branding on left
            if let Some(ref mb) = muted {
                let foot = to_wide("No admin rights required");
                rt.DrawText(&foot, &self.fmt_small, &rect(28.0, WIN_H - 48.0, 220.0, WIN_H - 24.0), mb, Default::default(), Default::default());
            }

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

thread_local! {
    static UI: RefCell<Option<SetupUi>> = const { RefCell::new(None) };
}

fn with_ui<F: FnOnce(&mut SetupUi)>(f: F) {
    UI.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(ref mut ui) = *g {
                f(ui);
            }
        }
    });
}

fn lparam_xy(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xFFFF) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            with_ui(|ui| ui.render(hdc));
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = lparam_xy(lparam);
            with_ui(|ui| {
                let hit = ui.hit_test(x, y);
                if hit != ui.hovered {
                    ui.hovered = hit;
                    ui.invalidate();
                }
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            let suggested = lparam.0 as *const RECT;
            with_ui(|ui| {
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
            let mut is_hand = false;
            with_ui(|ui| {
                is_hand = ui.hovered != HitTarget::None;
            });
            if is_hand {
                if let Ok(cur) = LoadCursorW(None, IDC_HAND) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(cur);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = lparam_xy(lparam);
            with_ui(|ui| {
                ui.pressed = ui.hit_test(x, y);
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = lparam_xy(lparam);
            with_ui(|ui| {
                let hit = ui.hit_test(x, y);
                if hit != HitTarget::None && hit == ui.pressed {
                    ui.on_click(hit);
                }
                ui.pressed = HitTarget::None;
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let uninstall = args.iter().any(|a| a.eq_ignore_ascii_case("--uninstall"));
    let silent = args.iter().any(|a| a.eq_ignore_ascii_case("--silent"));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    if silent {
        let res = if uninstall {
            perform_uninstall()
        } else {
            perform_install(&InstallOptions {
                start_menu: true,
                desktop: false,
                autostart: true,
                launch_after: false,
            })
            .map(|_| ())
        };
        unsafe { CoUninitialize(); }
        if res.is_err() {
            std::process::exit(1);
        }
        return;
    }

    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let class_name = w!("RadialAltTabSetupClass");
        let hicon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: hicon,
            hIconSm: hicon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            CoUninitialize();
            return;
        }

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_APPWINDOW;
        let title = if uninstall {
            w!("Uninstall Wyndial")
        } else {
            w!("Wyndial Setup")
        };

        // Initial create to query exact monitor DPI
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            title,
            style,
            0,
            0,
            WIN_W as i32,
            WIN_H as i32,
            None,
            None,
            hinstance,
            None,
        )
        .unwrap();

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
        let sy = work.top + ((work.bottom - work.top) - wh) / 2;
        let _ = SetWindowPos(hwnd, None, sx, sy, ww, wh, SWP_NOZORDER);

        // Dark mode titlebar on Windows 10/11
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if !hicon.0.is_null() {
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(hicon.0 as isize));
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(hicon.0 as isize));
        }

        if let Ok(ui) = SetupUi::new(hwnd, uninstall) {
            UI.with(|cell| {
                *cell.borrow_mut() = Some(ui);
            });
        }

        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        CoUninitialize();
    }
}

#[cfg(test)]
mod installation_tests {
    use super::*;

    #[test]
    fn installation_scope_matches_build_flavor() {
        let path = install_dir().unwrap();
        #[cfg(feature = "uiaccess")]
        assert_eq!(path, PathBuf::from(std::env::var("ProgramFiles").unwrap()).join("Wyndial"));
        #[cfg(not(feature = "uiaccess"))]
        assert_eq!(path, PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Programs").join(APP_ID));
    }
}
