#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod hook;
mod icons;
mod overlay;
mod preview;
mod renderer;
mod settings_ui;
mod windows_enum;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(idx) = args.iter().position(|a| a == "--set-admin-autostart") {
        let enable = args
            .get(idx + 1)
            .map(|v| v.eq_ignore_ascii_case("on") || v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if config::apply_admin_autostart_elevated_sync(enable, None).is_err() {
            std::process::exit(1);
        }
        return;
    }

    let preview = args.iter().any(|a| a == "--preview");
    let open_settings = args.iter().any(|a| a == "--settings");
    let settings_only = args.iter().any(|a| a == "--settings-only");

    unsafe {
        // Ensure crisp rendering on high-DPI / multi-monitor setups
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        if settings_only {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            settings_ui::run_settings_standalone();
            CoUninitialize();
            return;
        }

        // Enforce single instance; if already running, surface Settings or Preview in existing instance
        let mutex = CreateMutexW(None, false, w!("Local\\RadialAltTabSingleInstanceMutex"));
        if let Ok(handle) = mutex {
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                if let Ok(existing) =
                    FindWindowW(w!("RadialAltTabOverlayClass"), PCWSTR::null())
                {
                    if !existing.0.is_null() {
                        let msg = if preview {
                            hook::WM_RADIAL_OPEN_PREVIEW
                        } else {
                            hook::WM_RADIAL_OPEN_SETTINGS
                        };
                        let _ = PostMessageW(existing, msg, WPARAM(0), LPARAM(0));
                    }
                }
                return;
            }
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

            if let Err(e) = overlay::run_app(preview, open_settings) {
                eprintln!("Wyndial error: {e}");
            }

            CoUninitialize();
            let _ = CloseHandle(handle);
        }
    }
}
