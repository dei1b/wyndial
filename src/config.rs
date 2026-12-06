use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_VALUE_NAME: &str = "RadialAltTab";
const ADMIN_TASK_NAME: &str = "Wyndial";
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PinnedApp {
    pub name: String,
    pub exe_path: String,
    #[serde(default)]
    pub aumid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_slots")]
    pub slots_per_wheel: usize,
    #[serde(default = "default_outer_radius")]
    pub outer_radius: f32,
    #[serde(default = "default_inner_radius")]
    pub inner_radius: f32,
    #[serde(default = "default_accent_color")]
    pub accent_color: [u8; 3],
    #[serde(default = "default_backdrop_opacity")]
    pub backdrop_opacity: f32,
    #[serde(default = "default_true")]
    pub blur_backdrop: bool,
    /// Subtlety of desktop blur in pixels (0 = no blur, 8 = light/subtle, 20 = strong)
    #[serde(default = "default_blur_radius")]
    pub blur_radius: f32,
    #[serde(default = "default_true")]
    pub mouse_aim: bool,
    #[serde(default = "default_deadzone")]
    pub mouse_deadzone: f32,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_sound_volume")]
    pub sound_volume: f32,
    #[serde(default = "default_hotkey")]
    pub trigger_hotkey: String,
    #[serde(default = "default_true")]
    pub preview_enabled: bool,
    #[serde(default = "default_preview_size")]
    pub preview_size: f32,
    #[serde(default = "default_preview_position")]
    pub preview_position: String,
    #[serde(default)]
    pub pinned: Vec<PinnedApp>,
}

fn default_slots() -> usize {
    8
}
fn default_outer_radius() -> f32 {
    264.0
}
fn default_inner_radius() -> f32 {
    136.0
}
fn default_accent_color() -> [u8; 3] {
    [104, 162, 220]
}
fn default_backdrop_opacity() -> f32 {
    0.46
}
fn default_blur_radius() -> f32 {
    8.0
}
fn default_true() -> bool {
    true
}
fn default_deadzone() -> f32 {
    28.0
}
fn default_sound_volume() -> f32 {
    0.45
}
fn default_hotkey() -> String {
    "alt_tab".to_string()
}
fn default_preview_size() -> f32 {
    320.0
}
fn default_preview_position() -> String {
    "follow".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            slots_per_wheel: default_slots(),
            outer_radius: default_outer_radius(),
            inner_radius: default_inner_radius(),
            accent_color: default_accent_color(),
            backdrop_opacity: default_backdrop_opacity(),
            blur_backdrop: true,
            blur_radius: default_blur_radius(),
            mouse_aim: true,
            mouse_deadzone: default_deadzone(),
            sound_enabled: true,
            sound_volume: default_sound_volume(),
            trigger_hotkey: default_hotkey(),
            preview_enabled: true,
            preview_size: default_preview_size(),
            preview_position: default_preview_position(),
            pinned: Vec::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("RadialAltTab")
    } else {
        PathBuf::from(".")
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn clamp_config(cfg: &mut AppConfig) {
    cfg.slots_per_wheel = cfg.slots_per_wheel.clamp(4, 12);
    cfg.outer_radius = cfg.outer_radius.clamp(200.0, 340.0);
    cfg.inner_radius = cfg.inner_radius.clamp(105.0, cfg.outer_radius - 65.0);
    cfg.backdrop_opacity = cfg.backdrop_opacity.clamp(0.10, 0.90);
    cfg.blur_radius = cfg.blur_radius.clamp(0.0, 36.0);
    cfg.sound_volume = cfg.sound_volume.clamp(0.0, 1.0);
    if !cfg.preview_size.is_finite() {
        cfg.preview_size = default_preview_size();
    }
    cfg.preview_size = cfg.preview_size.clamp(180.0, 560.0);
    let pos = cfg.preview_position.trim().to_ascii_lowercase();
    cfg.preview_position = match pos.as_str() {
        "follow" | "right" | "left" | "top" | "bottom" => pos,
        _ => default_preview_position(),
    };
}

pub fn load_config_from(path: &std::path::Path) -> AppConfig {
    match fs::read(path) {
        Ok(data) => {
            if let Ok(mut cfg) = serde_json::from_slice::<AppConfig>(&data) {
                clamp_config(&mut cfg);
                return cfg;
            }
            // Corrupt config: back up instead of silently overwriting pinned apps
            let bak = path.with_extension("json.bak");
            let _ = fs::copy(path, bak);
            AppConfig::default()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let cfg = AppConfig::default();
            let _ = save_config_to(path, &cfg);
            cfg
        }
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config_to(path: &std::path::Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SAVE_ID: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let id = SAVE_ID.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.{}.{}.tmp", std::process::id(), id));
        match fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let result = file.write_all(json.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

pub fn load_config() -> AppConfig {
    load_config_from(&config_path())
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    save_config_to(&config_path(), cfg)
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_run_key_autostart_enabled() -> bool {
    unsafe {
        let key_path = to_wide(RUN_KEY_PATH);
        let value_name = to_wide(APP_VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_path.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut val_type = REG_VALUE_TYPE::default();
        let mut cb_data = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut cb_data),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn is_admin_autostart_enabled() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", ADMIN_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn is_autostart_enabled() -> bool {
    is_run_key_autostart_enabled() || is_admin_autostart_enabled()
}

pub fn is_current_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut TOKEN_ELEVATION as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn current_windows_user_id() -> Option<String> {
    let user = std::env::var("USERNAME").ok()?;
    if user.trim().is_empty() {
        return None;
    }
    match std::env::var("USERDOMAIN") {
        Ok(dom) if !dom.trim().is_empty() => Some(format!("{dom}\\{user}")),
        _ => Some(user),
    }
}

pub fn build_admin_task_xml(exe_path: &Path, user_id: Option<&str>) -> String {
    let exe_esc = xml_escape(&exe_path.to_string_lossy());
    let trigger_user = user_id
        .map(|u| format!("\n      <UserId>{}</UserId>", xml_escape(u)))
        .unwrap_or_default();
    let principal_user = user_id
        .map(|u| format!("\n      <UserId>{}</UserId>", xml_escape(u)))
        .unwrap_or_default();

    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Start Wyndial at Windows logon with administrator privileges.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>{trigger_user}
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">{principal_user}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe_esc}</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn set_run_key_autostart(enabled: bool) -> Result<(), String> {
    unsafe {
        let key_path = to_wide(RUN_KEY_PATH);
        let value_name = to_wide(APP_VALUE_NAME);
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_path.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("RegOpenKeyExW failed: {e}"))?;

        let result = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\"", exe.to_string_lossy());
            let wide = to_wide(&cmd);
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("RegSetValueExW failed: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

pub fn apply_admin_autostart_elevated_sync(
    enabled: bool,
    exe_override: Option<&Path>,
) -> Result<(), String> {
    if enabled {
        let exe = match exe_override {
            Some(p) => p.to_path_buf(),
            None => std::env::current_exe().map_err(|e| e.to_string())?,
        };
        let user_id = current_windows_user_id();
        let xml = build_admin_task_xml(&exe, user_id.as_deref());
        let tmp_xml = std::env::temp_dir().join(format!("wyndial-task-{}.xml", std::process::id()));
        // Task Scheduler XML parser expects UTF-16 LE with BOM.
        let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
        utf16_bytes.extend_from_slice(&[0xFF, 0xFE]);
        for unit in xml.encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&tmp_xml, &utf16_bytes)
            .map_err(|e| format!("Failed writing task XML: {e}"))?;

        let out = Command::new("schtasks.exe")
            .args(["/Create", "/TN", ADMIN_TASK_NAME, "/XML"])
            .arg(&tmp_xml)
            .arg("/F")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("schtasks failed: {e}"));
        let _ = fs::remove_file(&tmp_xml);
        let out = out?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            return Err(format!(
                "schtasks /Create failed: {} {}",
                stdout.trim(),
                stderr.trim()
            ));
        }
        // Prevent duplicate non-admin launch from HKCU Run key.
        let _ = set_run_key_autostart(false);
        Ok(())
    } else {
        if !is_admin_autostart_enabled() {
            return Ok(());
        }
        let out = Command::new("schtasks.exe")
            .args(["/Delete", "/TN", ADMIN_TASK_NAME, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("schtasks failed: {e}"))?;
        if !out.status.success() && is_admin_autostart_enabled() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("schtasks /Delete failed: {}", stderr.trim()));
        }
        Ok(())
    }
}

pub fn set_admin_autostart(enabled: bool) -> Result<(), String> {
    if is_current_process_elevated() {
        return apply_admin_autostart_elevated_sync(enabled, None);
    }
    if !enabled && !is_admin_autostart_enabled() {
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_w = to_wide(&exe.to_string_lossy());
    let arg_str = if enabled {
        "--set-admin-autostart on"
    } else {
        "--set-admin-autostart off"
    };
    let args_w = to_wide(arg_str);

    unsafe {
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe_w.as_ptr()),
            lpParameters: PCWSTR(args_w.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut sei).map_err(|e| format!("Elevation canceled or failed: {e}"))?;
        if sei.hProcess.is_invalid() {
            return Err("Elevated helper process handle unavailable".into());
        }
        let _ = WaitForSingleObject(sei.hProcess, INFINITE);
        let mut exit_code = 1u32;
        let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
        let _ = CloseHandle(sei.hProcess);
        if exit_code == 0 {
            Ok(())
        } else {
            Err(format!("Elevated helper exited with code {exit_code}"))
        }
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    if enabled {
        if is_admin_autostart_enabled() {
            return Ok(());
        }
        set_run_key_autostart(true)
    } else {
        let run_res = set_run_key_autostart(false);
        if is_admin_autostart_enabled() {
            set_admin_autostart(false)?;
        }
        run_res
    }
}

#[allow(dead_code)]
pub fn pwstr_to_string(ptr: PWSTR) -> String {
    unsafe {
        if ptr.0.is_null() {
            return String::new();
        }
        let mut len = 0;
        while *ptr.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_config_is_backed_up_and_not_overwritten() {
        let dir = std::env::temp_dir().join(format!(
            "radial_alt_tab_cfg_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        fs::write(&cfg_path, "{ not valid json !!!").unwrap();

        let loaded = load_config_from(&cfg_path);
        assert_eq!(loaded.slots_per_wheel, 8);
        assert!(dir.join("config.json.bak").exists());
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), "{ not valid json !!!");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_save_and_radius_clamp_work() {
        let dir = std::env::temp_dir().join(format!(
            "radial_alt_tab_save_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        cfg.outer_radius = 120.0;
        cfg.inner_radius = 40.0;
        save_config_to(&cfg_path, &cfg).unwrap();
        assert!(!dir.join("config.json.tmp").exists());

        let loaded = load_config_from(&cfg_path);
        assert!((loaded.outer_radius - 200.0).abs() < 0.01);
        assert!((loaded.inner_radius - 105.0).abs() < 0.01);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preview_config_defaults_and_clamping() {
        let def = AppConfig::default();
        assert!(def.preview_enabled);
        assert!((def.preview_size - 320.0).abs() < 0.01);
        assert_eq!(def.preview_position, "follow");

        let mut low = AppConfig::default();
        low.preview_size = 50.0;
        low.preview_position = "bogus".to_string();
        clamp_config(&mut low);
        assert!((low.preview_size - 180.0).abs() < 0.01);
        assert_eq!(low.preview_position, "follow");

        let mut high = AppConfig::default();
        high.preview_size = 999.0;
        high.preview_position = "RIGHT".to_string();
        clamp_config(&mut high);
        assert!((high.preview_size - 560.0).abs() < 0.01);
        assert_eq!(high.preview_position, "right");

        for valid in ["follow", "right", "left", "top", "bottom"] {
            let mut c = AppConfig::default();
            c.preview_position = valid.to_string();
            clamp_config(&mut c);
            assert_eq!(c.preview_position, valid);
        }

        let mut nan_cfg = AppConfig::default();
        nan_cfg.preview_size = f32::NAN;
        clamp_config(&mut nan_cfg);
        assert!((nan_cfg.preview_size - 320.0).abs() < 0.01);
    }

    #[test]
    fn legacy_json_without_preview_fields_deserializes_with_defaults() {
        let legacy = r#"{
            "slots_per_wheel": 8,
            "outer_radius": 264.0,
            "inner_radius": 136.0,
            "accent_color": [104, 162, 220],
            "backdrop_opacity": 0.46,
            "blur_backdrop": true,
            "blur_radius": 8.0,
            "mouse_aim": true,
            "mouse_deadzone": 28.0,
            "sound_enabled": true,
            "sound_volume": 0.45,
            "trigger_hotkey": "alt_tab",
            "pinned": []
        }"#;
        let mut cfg: AppConfig = serde_json::from_str(legacy).unwrap();
        clamp_config(&mut cfg);
        assert!(cfg.preview_enabled);
        assert!((cfg.preview_size - 320.0).abs() < 0.01);
        assert_eq!(cfg.preview_position, "follow");
    }
}

#[cfg(test)]
mod persistence_regressions {
    use super::*;

    #[test]
    fn invalid_utf8_is_backed_up_byte_for_byte() {
        let dir = std::env::temp_dir().join(format!("radial_utf8_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let bytes = [0xff, 0xfe, b'{'];
        fs::write(&path, bytes).unwrap();
        load_config_from(&path);
        assert_eq!(fs::read(path.with_extension("json.bak")).unwrap(), bytes);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_replacement_preserves_destination_and_cleans_staging() {
        let dir = std::env::temp_dir().join(format!("radial_locked_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, b"original").unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        let locked = fs::OpenOptions::new().read(true).share_mode(3).open(&path).unwrap();
        assert!(save_config_to(&path, &AppConfig::default()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        drop(locked);
        save_config_to(&path, &AppConfig::default()).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_saves_leave_complete_json() {
        let dir = std::env::temp_dir().join(format!("radial_concurrent_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8).map(|i| {
            let path = path.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let mut cfg = AppConfig::default();
                cfg.pinned.push(PinnedApp { name: i.to_string(), exe_path: "test.exe".into(), aumid: None });
                barrier.wait();
                save_config_to(&path, &cfg)
            })
        }).collect();
        for thread in threads { thread.join().unwrap().unwrap(); }
        let cfg: AppConfig = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(cfg.pinned.len(), 1);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn admin_task_xml_escapes_and_sets_highest_run_level() {
        let xml = build_admin_task_xml(
            Path::new(r"C:\Apps\Tom & Jerry\Wyndial.exe"),
            Some(r"PC\Dave"),
        );
        assert!(xml.contains("encoding=\"UTF-16\""));
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<UserId>PC\\Dave</UserId>"));
        assert!(xml.contains("<Command>C:\\Apps\\Tom &amp; Jerry\\Wyndial.exe</Command>"));
    }
}