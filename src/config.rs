use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VALUE_NAME: &str = "QuickAudioSwitcher";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySpec {
    /// Bitmask: 1=Alt, 2=Ctrl, 4=Shift, 8=Win
    pub modifiers: u32,
    /// Win32 Virtual-Key code (e.g. 0x53 = 'S')
    pub vk: u32,
}

impl HotkeySpec {
    pub fn none() -> Self {
        Self { modifiers: 0, vk: 0 }
    }

    pub fn is_valid(&self) -> bool {
        self.vk != 0
    }

    pub fn win32_modifiers(&self, repeat: bool) -> HOT_KEY_MODIFIERS {
        let mut m = if repeat { HOT_KEY_MODIFIERS(0) } else { MOD_NOREPEAT };
        if self.modifiers & 1 != 0 {
            m |= MOD_ALT;
        }
        if self.modifiers & 2 != 0 {
            m |= MOD_CONTROL;
        }
        if self.modifiers & 4 != 0 {
            m |= MOD_SHIFT;
        }
        if self.modifiers & 8 != 0 {
            m |= MOD_WIN;
        }
        m
    }

    pub fn format_display(&self) -> String {
        if !self.is_valid() {
            return "未设置".to_string();
        }
        self.format_keys()
    }

    pub fn format_keys(&self) -> String {
        self.format_keys_with(" + ")
    }

    pub fn format_compact(&self) -> String {
        self.format_keys_with("+")
    }

    fn format_keys_with(&self, sep: &str) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.modifiers & 2 != 0 {
            parts.push("Ctrl".to_string());
        }
        if self.modifiers & 1 != 0 {
            parts.push("Alt".to_string());
        }
        if self.modifiers & 4 != 0 {
            parts.push("Shift".to_string());
        }
        if self.modifiers & 8 != 0 {
            parts.push("Win".to_string());
        }
        if self.is_valid() {
            parts.push(vk_to_name(self.vk));
        }
        parts.join(sep)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum HotkeyAction {
    Cycle = 101,
    Panel = 102,
    VolumeUp = 103,
    VolumeDown = 104,
    PreviousTrack = 105,
    NextTrack = 106,
    CycleCapture = 107,
    PlayPause = 108,
}

impl HotkeyAction {
    pub const ALL: [Self; 8] = [
        Self::Cycle,
        Self::CycleCapture,
        Self::Panel,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::PlayPause,
        Self::PreviousTrack,
        Self::NextTrack,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cycle => "轮换播放设备",
            Self::CycleCapture => "轮换麦克风设备",
            Self::Panel => "呼出面板",
            Self::VolumeUp => "提高系统音量",
            Self::VolumeDown => "降低系统音量",
            Self::PlayPause => "播放 / 暂停",
            Self::PreviousTrack => "上一曲",
            Self::NextTrack => "下一曲",
        }
    }

    pub fn repeat(self) -> bool {
        matches!(self, Self::VolumeUp | Self::VolumeDown)
    }

    pub const AUDIO_SHORTCUTS: [Self; 7] = [
        Self::Cycle,
        Self::CycleCapture,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::PlayPause,
        Self::PreviousTrack,
        Self::NextTrack,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyTarget {
    Action(HotkeyAction),
    Device(String),
}

pub fn vk_to_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x20 => "Space".to_string(),
        0x08 => "Backspace".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x1B => "Esc".to_string(),
        0xC0 => "`".to_string(),
        0xBD => "-".to_string(),
        0xBB => "=".to_string(),
        0xDB => "[".to_string(),
        0xDD => "]".to_string(),
        0xDC => "\\".to_string(),
        0xBA => ";".to_string(),
        0xDE => "'".to_string(),
        0xBC => ",".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0x26 => "Up".to_string(),
        0x28 => "Down".to_string(),
        0x25 => "Left".to_string(),
        0x27 => "Right".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x24 => "Home".to_string(),
        0x23 => "End".to_string(),
        0x21 => "PgUp".to_string(),
        0x22 => "PgDn".to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x6A => "Num*".to_string(),
        0x6B => "Num+".to_string(),
        0x6D => "Num-".to_string(),
        0x6E => "Num.".to_string(),
        0x6F => "Num/".to_string(),
        _ => format!("VK_{:02X}", vk),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn next(self) -> Self {
        match self {
            ThemeMode::System => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "跟随系统",
            ThemeMode::Light => "浅色",
            ThemeMode::Dark => "深色",
        }
    }

    pub fn index(self) -> usize {
        match self {
            ThemeMode::System => 0,
            ThemeMode::Light => 1,
            ThemeMode::Dark => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AccentColorMode {
    #[default]
    System,
    Custom,
}

impl AccentColorMode {
    pub fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Custom => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BackgroundMaterial {
    Mica,
    MicaAlt,
    Acrylic,
    #[default]
    Solid,
}

impl BackgroundMaterial {
    pub const OPTIONS: [Self; 4] = [Self::Mica, Self::MicaAlt, Self::Acrylic, Self::Solid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mica => "Mica",
            Self::MicaAlt => "Mica Alt",
            Self::Acrylic => "亚克力（半透明）",
            Self::Solid => "纯色",
        }
    }
}

const POPUP_DURATIONS_MS: [u32; 13] = [500, 800, 1000, 1200, 1500, 1600, 2000, 2500, 3000, 4000, 5000, 8000, 10_000];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupKind {
    Device,
    Volume,
}

impl PopupKind {
    fn default_hold_ms(self) -> u32 {
        match self {
            Self::Device => 1600,
            Self::Volume => 1200,
        }
    }

    pub fn step(current: u32, increase: bool) -> u32 {
        if increase {
            POPUP_DURATIONS_MS.into_iter().find(|&ms| ms > current).unwrap_or(current)
        } else {
            POPUP_DURATIONS_MS.into_iter().rev().find(|&ms| ms < current).unwrap_or(current)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// UI Theme: System / Light / Dark
    pub theme_mode: ThemeMode,
    pub background_material: BackgroundMaterial,
    /// Custom Acrylic backdrop transparency percentage (0 = opaque, 100 = clearest frost)
    pub acrylic_transparency: u32,
    /// Accent color source: follow Windows personalization or use custom RGB
    pub accent_color_mode: AccentColorMode,
    /// Custom accent color packed as 0xRRGGBB
    pub custom_accent_rgb: u32,
    /// Tint the overall window background, cards, and borders with the active theme color
    pub tint_window_with_accent: bool,
    pub pin_tray_icon: bool,
    /// Also switch Default Communications device when switching Default device
    pub sync_communications: bool,
    /// Show lightweight corner OSD when switching via hotkey or middle-click
    pub show_osd: bool,
    pub show_volume_osd: bool,
    pub auto_check_updates: bool,
    pub auto_download_updates: bool,
    pub fullscreen_hotkeys: bool,
    /// Automatically skip endpoints reporting disconnected jacks or unavailable audio streams during hotkey cycling
    pub skip_unavailable_in_cycle: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deferred_update_tag: Option<String>,
    pub panel_size: Option<PanelSize>,
    pub font_percent: u32,
    device_osd_hold_ms: u32,
    volume_osd_hold_ms: u32,
    pub volume_osd_position: Option<VolumeOsdPosition>,
    /// Global hotkey to cycle to next non-hidden playback device (default: Ctrl+Alt+S)
    pub cycle_hotkey: HotkeySpec,
    pub cycle_capture_hotkey: HotkeySpec,
    /// Global hotkey to toggle the floating panel (default: Ctrl+Alt+A)
    pub panel_hotkey: HotkeySpec,
    pub volume_up_hotkey: HotkeySpec,
    pub volume_down_hotkey: HotkeySpec,
    pub play_pause_hotkey: HotkeySpec,
    pub previous_track_hotkey: HotkeySpec,
    pub next_track_hotkey: HotkeySpec,
    /// Apps excluded from global hotkey interception (global scope minus blacklist)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hotkey_blacklist: Vec<String>,
    /// Per-device quick-switch global hotkeys (device endpoint ID -> HotkeySpec)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub device_hotkeys: BTreeMap<String, HotkeySpec>,
    /// Device endpoint IDs kept visible in the panel but skipped during hotkey cycling
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub cycle_excluded_devices: HashSet<String>,
    /// Hidden device endpoint IDs
    pub hidden_devices: HashSet<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            background_material: BackgroundMaterial::Solid,
            acrylic_transparency: 45,
            accent_color_mode: AccentColorMode::System,
            custom_accent_rgb: 0x0078D4,
            tint_window_with_accent: true,
            pin_tray_icon: true,
            sync_communications: true,
            show_osd: true,
            show_volume_osd: true,
            auto_check_updates: false,
            auto_download_updates: false,
            fullscreen_hotkeys: false,
            skip_unavailable_in_cycle: true,
            deferred_update_tag: None,
            panel_size: None,
            font_percent: 100,
            device_osd_hold_ms: PopupKind::Device.default_hold_ms(),
            volume_osd_hold_ms: PopupKind::Volume.default_hold_ms(),
            volume_osd_position: None,
            cycle_hotkey: HotkeySpec {
                modifiers: 2 | 1, // Ctrl + Alt
                vk: 0x53,         // 'S'
            },
            cycle_capture_hotkey: HotkeySpec::none(),
            panel_hotkey: HotkeySpec {
                modifiers: 2 | 1, // Ctrl + Alt
                vk: 0x41,         // 'A'
            },
            volume_up_hotkey: HotkeySpec::none(),
            volume_down_hotkey: HotkeySpec::none(),
            play_pause_hotkey: HotkeySpec::none(),
            previous_track_hotkey: HotkeySpec::none(),
            next_track_hotkey: HotkeySpec::none(),
            hotkey_blacklist: Vec::new(),
            device_hotkeys: BTreeMap::new(),
            cycle_excluded_devices: HashSet::new(),
            hidden_devices: HashSet::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeOsdPosition {
    pub x: i32,
    pub y: i32,
}

impl AppConfig {
    pub fn popup_hold_ms(&self, kind: PopupKind) -> u32 {
        let stored = match kind {
            PopupKind::Device => self.device_osd_hold_ms,
            PopupKind::Volume => self.volume_osd_hold_ms,
        };
        stored.clamp(POPUP_DURATIONS_MS[0], POPUP_DURATIONS_MS[POPUP_DURATIONS_MS.len() - 1])
    }

    pub fn adjust_popup_hold(&mut self, kind: PopupKind, increase: bool) {
        let duration = PopupKind::step(self.popup_hold_ms(kind), increase);
        match kind {
            PopupKind::Device => self.device_osd_hold_ms = duration,
            PopupKind::Volume => self.volume_osd_hold_ms = duration,
        }
    }

    pub fn hotkey(&self, action: HotkeyAction) -> HotkeySpec {
        match action {
            HotkeyAction::Cycle => self.cycle_hotkey,
            HotkeyAction::CycleCapture => self.cycle_capture_hotkey,
            HotkeyAction::Panel => self.panel_hotkey,
            HotkeyAction::VolumeUp => self.volume_up_hotkey,
            HotkeyAction::VolumeDown => self.volume_down_hotkey,
            HotkeyAction::PlayPause => self.play_pause_hotkey,
            HotkeyAction::PreviousTrack => self.previous_track_hotkey,
            HotkeyAction::NextTrack => self.next_track_hotkey,
        }
    }

    pub fn set_hotkey(&mut self, action: HotkeyAction, spec: HotkeySpec) {
        let slot = match action {
            HotkeyAction::Cycle => &mut self.cycle_hotkey,
            HotkeyAction::CycleCapture => &mut self.cycle_capture_hotkey,
            HotkeyAction::Panel => &mut self.panel_hotkey,
            HotkeyAction::VolumeUp => &mut self.volume_up_hotkey,
            HotkeyAction::VolumeDown => &mut self.volume_down_hotkey,
            HotkeyAction::PlayPause => &mut self.play_pause_hotkey,
            HotkeyAction::PreviousTrack => &mut self.previous_track_hotkey,
            HotkeyAction::NextTrack => &mut self.next_track_hotkey,
        };
        *slot = spec;
    }

    pub fn device_hotkey(&self, id: &str) -> HotkeySpec {
        self.device_hotkeys.get(id).copied().unwrap_or_else(HotkeySpec::none)
    }

    pub fn set_device_hotkey(&mut self, id: &str, spec: HotkeySpec) {
        if spec.is_valid() {
            self.device_hotkeys.insert(id.to_string(), spec);
        } else {
            self.device_hotkeys.remove(id);
        }
    }

    pub fn set_hotkey_target(&mut self, target: &HotkeyTarget, spec: HotkeySpec) {
        match target {
            HotkeyTarget::Action(action) => self.set_hotkey(*action, spec),
            HotkeyTarget::Device(id) => self.set_device_hotkey(id, spec),
        }
    }

    pub fn has_hotkey_conflict(&self, target: &HotkeyTarget, spec: HotkeySpec) -> bool {
        if !spec.is_valid() {
            return false;
        }
        let conflicts_action = HotkeyAction::ALL.into_iter().any(|other| {
            !matches!(target, HotkeyTarget::Action(cur) if *cur == other)
                && self.hotkey(other) == spec
        });
        if conflicts_action {
            return true;
        }
        self.device_hotkeys.iter().any(|(id, &existing)| {
            !matches!(target, HotkeyTarget::Device(cur) if cur == id) && existing == spec
        })
    }

    pub fn config_path() -> PathBuf {
        // Portable-first: keep config.json beside the .exe if writable; otherwise use %APPDATA%
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join("config.json");
                if candidate.exists() || is_dir_writable(dir) {
                    return candidate;
                }
            }
        }
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("QuickAudioSwitcher").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(cfg) = serde_json::from_str::<AppConfig>(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, json);
        }
    }

    pub fn is_cycle_excluded(&self, id: &str) -> bool {
        self.cycle_excluded_devices.contains(id)
    }

    pub fn toggle_cycle_excluded(&mut self, id: &str) -> bool {
        let now_excluded = if self.cycle_excluded_devices.contains(id) {
            self.cycle_excluded_devices.remove(id);
            false
        } else {
            self.cycle_excluded_devices.insert(id.to_string());
            true
        };
        self.save();
        now_excluded
    }

    pub fn is_hidden(&self, id: &str) -> bool {
        self.hidden_devices.contains(id)
    }

    pub fn toggle_hidden(&mut self, id: &str) -> bool {
        let now_hidden = if self.hidden_devices.contains(id) {
            self.hidden_devices.remove(id);
            false
        } else {
            self.hidden_devices.insert(id.to_string());
            true
        };
        self.save();
        now_hidden
    }
}

fn is_dir_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".qas_write_probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(RUN_KEY_PATH);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = to_wide_null(STARTUP_VALUE_NAME);
        let mut buf_size: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            None,
            None,
            Some(&mut buf_size),
        )
        .is_ok()
            && buf_size > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart_enabled(enable: bool) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide_null(RUN_KEY_PATH);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = to_wide_null(STARTUP_VALUE_NAME);
        let ok = if enable {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let wide = to_wide_null(&cmd);
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes)).is_ok()
            } else {
                false
            }
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            true
        };
        let _ = RegCloseKey(hkey);
        let _ = PWSTR::null();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_hotkeys_conflict_detection_and_serialization() {
        let mut cfg = AppConfig::default();
        let spec_a = HotkeySpec { modifiers: 3, vk: 0x31 }; // Ctrl + Alt + 1
        let spec_b = HotkeySpec { modifiers: 3, vk: 0x32 }; // Ctrl + Alt + 2
        assert_eq!(spec_a.format_display(), "Ctrl + Alt + 1");
        assert_eq!(spec_a.format_compact(), "Ctrl+Alt+1");

        // Conflicts with default cycle hotkey (Ctrl + Alt + S)
        assert!(cfg.has_hotkey_conflict(
            &HotkeyTarget::Device("dev-1".to_string()),
            cfg.cycle_hotkey
        ));

        cfg.set_device_hotkey("dev-1", spec_a);
        assert_eq!(cfg.device_hotkey("dev-1"), spec_a);
        // Same device re-recording same key is NOT a conflict
        assert!(!cfg.has_hotkey_conflict(&HotkeyTarget::Device("dev-1".to_string()), spec_a));
        // Another device or global action using spec_a IS a conflict
        assert!(cfg.has_hotkey_conflict(&HotkeyTarget::Device("dev-2".to_string()), spec_a));
        assert!(cfg.has_hotkey_conflict(&HotkeyTarget::Action(HotkeyAction::VolumeUp), spec_a));
        assert!(!cfg.has_hotkey_conflict(&HotkeyTarget::Device("dev-2".to_string()), spec_b));

        let json = serde_json::to_string(&cfg).expect("serialize");
        let parsed: AppConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.device_hotkey("dev-1"), spec_a);

        // Clearing removes the key from the map
        cfg.set_device_hotkey("dev-1", HotkeySpec::none());
        assert!(!cfg.device_hotkey("dev-1").is_valid());
        assert!(cfg.device_hotkeys.is_empty());

        // Backward compatibility: JSON without device_hotkeys or accent fields deserializes cleanly
        let legacy: AppConfig = serde_json::from_str("{}").expect("legacy deserialize");
        assert!(legacy.device_hotkeys.is_empty());
        assert_eq!(legacy.accent_color_mode, AccentColorMode::System);
        assert_eq!(legacy.custom_accent_rgb, 0x0078D4);
        assert!(legacy.tint_window_with_accent);
        assert_eq!(legacy.acrylic_transparency, 45);
        assert!(legacy.skip_unavailable_in_cycle);
        assert!(legacy.cycle_excluded_devices.is_empty());
        assert!(legacy.hotkey_blacklist.is_empty());
        assert!(!legacy.play_pause_hotkey.is_valid());
    }
}
