use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HotkeyPreset {
    CtrlShiftS,
    PrintScreen,
    AltShiftS,
    F9,
}

impl HotkeyPreset {
    pub fn all() -> &'static [HotkeyPreset] {
        &[
            Self::CtrlShiftS,
            Self::PrintScreen,
            Self::AltShiftS,
            Self::F9,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::CtrlShiftS => "Ctrl + Shift + S",
            Self::PrintScreen => "PrintScreen",
            Self::AltShiftS => "Alt + Shift + S",
            Self::F9 => "F9",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Png,
    Jpeg,
    Webp,
}

impl ExportFormat {
    pub fn ext(&self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub region_hotkey: HotkeyPreset,
    pub default_export_format: ExportFormat,
    pub auto_start_windows: bool,
    pub auto_expand_canvas: bool,
    pub video_fps: u32,
    pub video_countdown_321: bool,
    pub video_cursor_highlight: bool,
    pub video_click_ripples: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            region_hotkey: HotkeyPreset::CtrlShiftS,
            default_export_format: ExportFormat::Png,
            auto_start_windows: false,
            auto_expand_canvas: true,
            video_fps: 30,
            video_countdown_321: true,
            video_cursor_highlight: true,
            video_click_ripples: true,
        }
    }
}

impl AppSettings {
    fn path() -> PathBuf {
        if let Some(proj) = ProjectDirs::from("com", "SnagShot", "SnagShot") {
            proj.data_local_dir().join("settings.json")
        } else {
            PathBuf::from("snagshot_settings.json")
        }
    }

    pub fn load() -> Self {
        let path = Self::path();
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}
