//! Platform integration uses FreeDrive identities and never changes NetMount registration.
use crate::config::WindowState;
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "org.freedrive.desktop";

static POWER_EVENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub struct PowerMonitor {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
}
impl PowerMonitor {
    pub fn new() -> Result<Self> {
        #[cfg(windows)]
        {
            unsafe extern "system" fn callback(
                _: *const std::ffi::c_void,
                kind: u32,
                _: *const std::ffi::c_void,
            ) -> u32 {
                // Suspend, automatic resume and user resume all require a fresh unlock.
                if matches!(kind, 4 | 7 | 18) {
                    POWER_EVENT.store(true, std::sync::atomic::Ordering::Release);
                }
                0
            }
            let mut params =
                windows_sys::Win32::System::Power::DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                    Callback: Some(callback),
                    Context: std::ptr::null_mut(),
                };
            let mut handle = std::ptr::null_mut();
            // SAFETY: the callback has static lifetime, context is unused, and the API copies parameters.
            let result = unsafe {
                windows_sys::Win32::System::Power::PowerRegisterSuspendResumeNotification(
                    2,
                    &mut params as *mut _ as _,
                    &mut handle,
                )
            };
            ensure!(result == 0, "无法订阅休眠通知：{result}");
            Ok(Self { handle })
        }
        #[cfg(not(windows))]
        Ok(Self {})
    }
    pub fn take_event(&self) -> bool {
        POWER_EVENT.swap(false, std::sync::atomic::Ordering::AcqRel)
    }
}
impl Drop for PowerMonitor {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: handle came from PowerRegisterSuspendResumeNotification and is owned here.
        unsafe {
            windows_sys::Win32::System::Power::PowerUnregisterSuspendResumeNotification(
                self.handle as isize,
            );
        }
    }
}

pub fn initialize() -> Result<()> {
    #[cfg(windows)]
    {
        let wide: Vec<u16> = APP_ID.encode_utf16().chain(Some(0)).collect();
        // SAFETY: the terminated UTF-16 identifier stays alive for this call.
        let result = unsafe {
            windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(wide.as_ptr())
        };
        ensure!(result >= 0, "无法设置 FreeDrive 应用标识：{result}");
    }
    Ok(())
}

pub fn open_path(path: &Path) -> Result<()> {
    #[cfg(windows)]
    let mut command = crate::process::command("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = crate::process::command("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = crate::process::command("xdg-open");
    command.arg(path).spawn().context("无法打开路径")?;
    Ok(())
}

pub fn autostart_mode() -> String {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let run = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if run.is_ok_and(|key| key.get_value::<String, _>("FreeDrive").is_ok()) {
            return "registry".into();
        }
        if crate::process::command("schtasks.exe")
            .args(["/Query", "/TN", "FreeDrive"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return "task_scheduler".into();
        }
    }
    "none".into()
}

pub fn set_autostart(mode: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        let (run, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")?;
        let exe = std::env::current_exe()?;
        let invocation = format!("\"{}\" --service", exe.display());
        match mode {
            "registry" => {
                run.set_value("FreeDrive", &invocation)?;
            }
            "task_scheduler" => {
                let status = crate::process::command("schtasks.exe")
                    .args([
                        "/Create",
                        "/F",
                        "/SC",
                        "ONLOGON",
                        "/TN",
                        "FreeDrive",
                        "/TR",
                        &invocation,
                    ])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()?;
                ensure!(status.success(), "系统未允许创建登录任务");
            }
            "none" => {}
            _ => bail!("未知开机启动方式"),
        }
        if mode != "registry" {
            match run.delete_value("FreeDrive") {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        if mode != "task_scheduler" && autostart_task_exists() {
            let status = crate::process::command("schtasks.exe")
                .args(["/Delete", "/F", "/TN", "FreeDrive"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()?;
            ensure!(status.success(), "无法移除 FreeDrive 登录任务");
        }
        return Ok(());
    }
    #[allow(unreachable_code)]
    {
        bail!("此系统暂不支持开机启动设置")
    }
}

#[cfg(windows)]
fn autostart_task_exists() -> bool {
    crate::process::command("schtasks.exe")
        .args(["/Query", "/TN", "FreeDrive"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn winfsp_available() -> bool {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::*};
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags("SOFTWARE\\WOW6432Node\\WinFsp", KEY_READ)
            .is_ok()
            || RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey_with_flags("SOFTWARE\\WinFsp", KEY_READ)
                .is_ok()
    }
    #[cfg(not(windows))]
    true
}

/// Logical pixel rectangle representing a screen work area or virtual desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedWindowGeometry {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

/// Resolves initial or restored window geometry: restores valid user bounds, otherwise centers.
pub fn resolve_window_geometry(
    saved: &WindowState,
    default_size: (f32, f32),
    min_size: (f32, f32),
) -> ResolvedWindowGeometry {
    resolve_window_geometry_in_bounds(
        saved,
        default_size,
        min_size,
        primary_work_area_logical(),
        virtual_screen_bounds_logical(),
    )
}

/// Pure geometry solver tested independently of host display metrics.
pub fn resolve_window_geometry_in_bounds(
    saved: &WindowState,
    default_size: (f32, f32),
    min_size: (f32, f32),
    work_area: Option<ScreenRect>,
    virtual_bounds: Option<ScreenRect>,
) -> ResolvedWindowGeometry {
    let mut width = saved
        .width
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(default_size.0);
    let mut height = saved
        .height
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(default_size.1);
    width = width.max(min_size.0);
    height = height.max(min_size.1);
    if let Some(area) = work_area {
        let max_width = area.width.max(min_size.0);
        let max_height = (area.height - 32.0).max(min_size.1);
        width = width.min(max_width);
        height = height.min(max_height);
    }

    let visible_area = virtual_bounds.or(work_area);
    if let (Some(saved_x), Some(saved_y)) = (saved.x, saved.y)
        && saved_x.is_finite()
        && saved_y.is_finite()
    {
        let visible = match visible_area {
            Some(bounds) => {
                // Keep at least a 120x64 window header slice reachable on a connected display.
                let min_overlap_x =
                    (saved_x + width).min(bounds.x + bounds.width) - saved_x.max(bounds.x);
                let min_overlap_y =
                    (saved_y + height).min(bounds.y + bounds.height) - saved_y.max(bounds.y);
                min_overlap_x >= 120.0
                    && min_overlap_y >= 64.0
                    && saved_y >= bounds.y - 8.0
                    && saved_y < bounds.y + bounds.height - 48.0
            }
            None => true,
        };
        if visible {
            return ResolvedWindowGeometry {
                x: Some(saved_x.round()),
                y: Some(saved_y.round()),
                width: width.round(),
                height: height.round(),
                maximized: saved.maximized,
            };
        }
    }

    let (x, y) = match work_area {
        Some(area) => {
            // Account for standard Windows title bar height (~32 logical px) for visual centering.
            let centered_x = area.x + ((area.width - width) * 0.5).max(0.0);
            let centered_y = area.y + ((area.height - (height + 32.0)) * 0.5).max(0.0);
            (Some(centered_x.round()), Some(centered_y.round()))
        }
        None => (None, None),
    };
    ResolvedWindowGeometry {
        x,
        y,
        width: width.round(),
        height: height.round(),
        maximized: saved.maximized,
    }
}

#[cfg(windows)]
fn system_scale_factor() -> f32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForSystem() -> u32;
    }
    // SAFETY: GetDpiForSystem takes no arguments and returns standard 96-based system DPI.
    let dpi = unsafe { GetDpiForSystem() };
    if dpi >= 48 { dpi as f32 / 96.0 } else { 1.0 }
}

pub fn primary_work_area_logical() -> Option<ScreenRect> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: rect is initialized and matches the RECT out-parameter required by SPI_GETWORKAREA.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut rect as *mut RECT).cast(), 0)
        };
        if ok != 0 && rect.right > rect.left && rect.bottom > rect.top {
            let scale = system_scale_factor();
            return Some(ScreenRect {
                x: rect.left as f32 / scale,
                y: rect.top as f32 / scale,
                width: (rect.right - rect.left) as f32 / scale,
                height: (rect.bottom - rect.top) as f32 / scale,
            });
        }
    }
    None
}

pub fn virtual_screen_bounds_logical() -> Option<ScreenRect> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        // SAFETY: GetSystemMetrics with standard virtual screen indices is side-effect free.
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        if width > 0 && height > 0 {
            let scale = system_scale_factor();
            return Some(ScreenRect {
                x: left as f32 / scale,
                y: top as f32 / scale,
                width: width as f32 / scale,
                height: height as f32 / scale,
            });
        }
    }
    None
}

/// Lists unused Windows drive letters (Z: down to D:), excluding active system and configured mounts.
pub fn available_drive_letters(used_mount_paths: &[String]) -> Vec<String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        // SAFETY: GetLogicalDrives takes no parameters and returns a 26-bit mask of A..Z.
        let mask = unsafe { GetLogicalDrives() };
        let mut configured = std::collections::BTreeSet::new();
        for path in used_mount_paths {
            let trimmed = path.trim();
            let bytes = trimmed.as_bytes();
            if bytes.len() >= 2 && bytes[1] == b':' {
                configured.insert((bytes[0] as char).to_ascii_uppercase());
            }
        }
        let mut letters = Vec::new();
        for bit in (3u32..26u32).rev() {
            let letter = (b'A' + bit as u8) as char;
            let in_use = (mask & (1u32 << bit)) != 0;
            if !in_use && !configured.contains(&letter) {
                letters.push(format!("{letter}:"));
            }
        }
        letters
    }
    #[cfg(not(windows))]
    {
        let _ = used_mount_paths;
        Vec::new()
    }
}

pub fn desktop_dir() -> Option<PathBuf> {
    directories::UserDirs::new().and_then(|dirs| dirs.desktop_dir().map(Path::to_path_buf))
}
