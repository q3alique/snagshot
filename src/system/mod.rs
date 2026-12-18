pub mod jumplist;

use anyhow::{anyhow, Context, Result};
use arboard::{Clipboard, ImageData};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use image::RgbaImage;
use std::borrow::Cow;
use std::sync::mpsc::Receiver;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    CaptureRegion,
    CaptureFullscreen,
    CaptureDelayed3s,
    RecordRegion,
    RecordScreen,
    ShowEditor,
    ShowLibrary,
    Quit,
}

/// Copy an RGBA image to the Windows clipboard.
pub fn copy_image_to_clipboard(img: &RgbaImage) -> Result<()> {
    let mut clipboard = Clipboard::new().context("Failed to access clipboard")?;
    let data = ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: Cow::Borrowed(img.as_raw()),
    };
    clipboard
        .set_image(data)
        .context("Failed to copy image to clipboard")?;
    Ok(())
}

/// Copy plain text (e.g. OCR result) to the Windows clipboard.
pub fn copy_text_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard = Clipboard::new().context("Failed to access clipboard")?;
    clipboard
        .set_text(text.to_string())
        .context("Failed to copy text to clipboard")?;
    Ok(())
}

/// Paste an image from the Windows clipboard if one is present.
pub fn paste_image_from_clipboard() -> Result<RgbaImage> {
    let mut clipboard = Clipboard::new().context("Failed to access clipboard")?;
    let data = clipboard
        .get_image()
        .context("No image available on clipboard")?;
    RgbaImage::from_raw(
        data.width as u32,
        data.height as u32,
        data.bytes.into_owned(),
    )
    .ok_or_else(|| anyhow!("Clipboard image buffer size mismatch"))
}

/// Get the title of the currently active foreground window on Windows.
#[cfg(windows)]
pub fn active_window_title() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return "Desktop".to_string();
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            "Desktop".to_string()
        }
    }
}

#[cfg(not(windows))]
pub fn active_window_title() -> String {
    "Desktop".to_string()
}

/// Immediately un-minimize and bring the SnagShot window to the foreground via Win32.
#[cfg(windows)]
pub fn restore_snagshot_window() {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    unsafe {
        if let Ok(hwnd) = FindWindowW(None, w!("SnagShot")) {
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn restore_snagshot_window() {}

#[derive(Debug, Clone)]
pub struct WindowRectInfo {
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Enumerate top-level visible Windows in Z-order (front to back) for Capture Overlay window-snapping.
#[cfg(windows)]
pub fn enumerate_visible_windows() -> Vec<WindowRectInfo> {
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowRect, GetWindowTextW, IsIconic, IsWindowVisible,
    };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<WindowRectInfo>);
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len == 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        if title.starts_with("SnagShot") || title == "Program Manager" {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w > 40 && h > 40 {
                list.push(WindowRectInfo {
                    title,
                    x: rect.left,
                    y: rect.top,
                    width: w,
                    height: h,
                });
            }
        }
        BOOL(1)
    }

    let mut windows = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut windows as *mut _ as isize));
    }
    windows
}

#[cfg(not(windows))]
pub fn enumerate_visible_windows() -> Vec<WindowRectInfo> {
    Vec::new()
}

/// Sample current screen cursor position (physical pixels) and left mouse button pressed state.
#[cfg(windows)]
pub fn cursor_position_and_click() -> Option<(i32, i32, bool)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let ldown = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
            Some((pt.x, pt.y, ldown))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
pub fn cursor_position_and_click() -> Option<(i32, i32, bool)> {
    None
}

/// Enable or disable launching SnagShot automatically on Windows login (HKCU\...\Run).
#[cfg(windows)]
pub fn set_windows_autostart(enable: bool) -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "SnagShot\0".encode_utf16().collect();

    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if status.is_err() {
            return Err(anyhow!("Failed to open Windows Run registry key"));
        }

        let res = if enable {
            let exe = std::env::current_exe().context("Cannot resolve executable path")?;
            let exe_str = format!("\"{}\"\0", exe.display());
            let wide: Vec<u16> = exe_str.encode_utf16().collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()))
        };

        let _ = RegCloseKey(hkey);
        if enable && res.is_err() {
            return Err(anyhow!("Failed to write Windows autostart entry"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_windows_autostart(_enable: bool) -> Result<()> {
    Ok(())
}

/// Manages global hotkeys, Windows system tray icon, and Jump List IPC.
pub struct SystemIntegration {
    _hotkey_manager: Option<GlobalHotKeyManager>,
    region_hotkey_id: Option<u32>,
    fullscreen_hotkey_id: Option<u32>,
    _tray_icon: Option<TrayIcon>,
    menu_region_id: tray_icon::menu::MenuId,
    menu_fullscreen_id: tray_icon::menu::MenuId,
    menu_delayed_id: tray_icon::menu::MenuId,
    menu_rec_region_id: tray_icon::menu::MenuId,
    menu_rec_screen_id: tray_icon::menu::MenuId,
    menu_editor_id: tray_icon::menu::MenuId,
    menu_library_id: tray_icon::menu::MenuId,
    menu_quit_id: tray_icon::menu::MenuId,
    ipc_rx: Receiver<SystemAction>,
}

impl SystemIntegration {
    pub fn init(
        region_preset: crate::settings::HotkeyPreset,
        ctx: Option<egui::Context>,
    ) -> Self {
        let mut hotkey_manager = GlobalHotKeyManager::new().ok();
        let mut region_hotkey_id = None;
        let mut fullscreen_hotkey_id = None;

        if let Some(ref mut mgr) = hotkey_manager {
            let hk_region = match region_preset {
                crate::settings::HotkeyPreset::CtrlShiftS => {
                    HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS)
                }
                crate::settings::HotkeyPreset::PrintScreen => HotKey::new(None, Code::PrintScreen),
                crate::settings::HotkeyPreset::AltShiftS => {
                    HotKey::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyS)
                }
                crate::settings::HotkeyPreset::F9 => HotKey::new(None, Code::F9),
            };
            if mgr.register(hk_region).is_ok() {
                region_hotkey_id = Some(hk_region.id());
            }

            let hk_full = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyF);
            if mgr.register(hk_full).is_ok() {
                fullscreen_hotkey_id = Some(hk_full.id());
            }
        }

        let menu = Menu::new();
        let item_region = MenuItem::new("Capture Region", true, None);
        let item_full = MenuItem::new("Capture Fullscreen", true, None);
        let item_delayed = MenuItem::new("Delayed Capture (3s)", true, None);
        let item_rec_region = MenuItem::new("Record Video Region", true, None);
        let item_rec_screen = MenuItem::new("Record Video Screen", true, None);
        let item_editor = MenuItem::new("Open Image Editor", true, None);
        let item_library = MenuItem::new("Open Library", true, None);
        let item_quit = MenuItem::new("Quit SnagShot", true, None);

        let _ = menu.append(&item_region);
        let _ = menu.append(&item_full);
        let _ = menu.append(&item_delayed);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_rec_region);
        let _ = menu.append(&item_rec_screen);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_editor);
        let _ = menu.append(&item_library);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&item_quit);

        let icon = build_app_icon_rgba(32);
        let tray_icon = Icon::from_rgba(icon, 32, 32).ok().and_then(|ic| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("SnagShot")
                .with_icon(ic)
                .build()
                .ok()
        });

        let ipc_rx = jumplist::start_ipc_listener(ctx);

        Self {
            _hotkey_manager: hotkey_manager,
            region_hotkey_id,
            fullscreen_hotkey_id,
            _tray_icon: tray_icon,
            menu_region_id: item_region.id().clone(),
            menu_fullscreen_id: item_full.id().clone(),
            menu_delayed_id: item_delayed.id().clone(),
            menu_rec_region_id: item_rec_region.id().clone(),
            menu_rec_screen_id: item_rec_screen.id().clone(),
            menu_editor_id: item_editor.id().clone(),
            menu_library_id: item_library.id().clone(),
            menu_quit_id: item_quit.id().clone(),
            ipc_rx,
        }
    }

    /// Poll pending global hotkey, system tray, or taskbar Jump List IPC events (non-blocking).
    pub fn poll_actions(&self) -> Vec<SystemAction> {
        let mut actions = Vec::new();

        while let Ok(act) = self.ipc_rx.try_recv() {
            actions.push(act);
        }

        while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
            if ev.state == global_hotkey::HotKeyState::Pressed {
                if Some(ev.id) == self.region_hotkey_id {
                    actions.push(SystemAction::CaptureRegion);
                } else if Some(ev.id) == self.fullscreen_hotkey_id {
                    actions.push(SystemAction::CaptureFullscreen);
                }
            }
        }

        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == self.menu_region_id {
                actions.push(SystemAction::CaptureRegion);
            } else if ev.id == self.menu_fullscreen_id {
                actions.push(SystemAction::CaptureFullscreen);
            } else if ev.id == self.menu_delayed_id {
                actions.push(SystemAction::CaptureDelayed3s);
            } else if ev.id == self.menu_rec_region_id {
                actions.push(SystemAction::RecordRegion);
            } else if ev.id == self.menu_rec_screen_id {
                actions.push(SystemAction::RecordScreen);
            } else if ev.id == self.menu_editor_id {
                actions.push(SystemAction::ShowEditor);
            } else if ev.id == self.menu_library_id {
                actions.push(SystemAction::ShowLibrary);
            } else if ev.id == self.menu_quit_id {
                actions.push(SystemAction::Quit);
            }
        }

        actions
    }
}

/// Generate a crisp procedural RGBA icon (rounded blue/orange camera aperture) for tray & window.
pub fn build_app_icon_rgba(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let cx = size as f32 / 2.0;
    let cy = size as f32 / 2.0;
    let r_outer = size as f32 * 0.45;
    let r_inner = size as f32 * 0.20;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;

            if dist <= r_outer {
                if dist <= r_inner {
                    // Warm Snagit-like amber/coral core
                    buf[idx] = 249;
                    buf[idx + 1] = 115;
                    buf[idx + 2] = 22;
                    buf[idx + 3] = 255;
                } else {
                    // Deep indigo-blue ring
                    buf[idx] = 37;
                    buf[idx + 1] = 99;
                    buf[idx + 2] = 235;
                    buf[idx + 3] = 255;
                }
            }
        }
    }
    buf
}
