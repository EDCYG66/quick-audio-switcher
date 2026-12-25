use crate::app_filter::{self, RunningApp};
use crate::audio::{AudioDevice, AudioTab, DeviceDetails, DeviceKind, VolumeState};
use crate::bluetooth::{
    BluetoothCandidate, BluetoothSnapshot, BtDeviceAction, BtDeviceCategory, BtPairingPrompt,
    BtRadioStatus,
};
use crate::config::{
    is_autostart_enabled, AccentColorMode, AppConfig, BackgroundMaterial, HotkeyAction,
    HotkeySpec, HotkeyTarget, PanelSize, PopupKind,
};
use crate::display;
use crate::mixer::{MixerRow, ICON_PX};
use crate::theme::{
    create_window_target, hsl_to_rgb, lerp_color, rgb_parts, rgb_to_hsl, rgba,
    supports_window_materials, transparency_enabled, ui_font_family, wallpaper_surface,
    ThemeColors, ThemeSpec, WindowAppearance,
};
use crate::wallpaper::WallpaperTint;
use crate::updater::{self, Status as UpdateStatus};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::{BOOL, E_FAIL, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D_POINT_2F,
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1Layer,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_ALIASED,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LAYER_PARAMETERS, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TEXT_METRICS, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, SystemParametersInfoW, HWND_TOPMOST, SPI_GETCLIENTAREAANIMATION,
    SWP_NOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

pub const PANEL_WIDTH_DIP: f32 = 348.0;
pub const MIN_PANEL_WIDTH_DIP: f32 = 332.0;
pub const MIN_PANEL_HEIGHT_DIP: f32 = 280.0;
pub const MIN_FONT_PERCENT: u32 = 85;
pub const MAX_FONT_PERCENT: u32 = 125;
const HEADER_H: f32 = 48.0;
const TAB_LEFT: f32 = 12.0;
const HOME_BUTTON_INSET: f32 = 114.0;
const TAB_BUTTON_GAP: f32 = 6.0;
const BANNER_H: f32 = 28.0;
const ROW_H: f32 = 50.0;
const DEVICE_SLIDE_SECONDS: f32 = 0.22;
const ROW_GAP: f32 = 4.0;
const LIST_PAD_TOP: f32 = 4.0;
const LIST_PAD_BOTTOM: f32 = 8.0;
const VOLUME_H: f32 = 54.0;
const MAX_VISIBLE_ROWS: usize = 6;
const MIXER_HEADER_H: f32 = 36.0;
const MIXER_ROW_H: f32 = 42.0;
const MIXER_PADDING: f32 = 8.0;
pub(crate) const MAX_MIXER_ROWS: usize = 4;
const GENERAL_SETTINGS_H: f32 = 388.0;
const APPEARANCE_SETTINGS_H: f32 = 434.0;
const ACRYLIC_TRANSPARENCY_ROW_H: f32 = 36.0;
const HOTKEY_ROW_H: f32 = 40.0;
const APP_FILTER_VISIBLE_ROWS: usize = 4;
const APP_FILTER_ROW_H: f32 = 40.0;
const APP_FILTER_ROW_GAP: f32 = 4.0;
const VOLUME_SETTINGS_H: f32 = 86.0;
const FONT_SETTINGS_H: f32 = 44.0;
const MATERIAL_ROW_Y: f32 = HEADER_H + 50.0;
const PRESET_ACCENT_COLORS: [u32; 16] = [
    0x0078D4, 0x0099BC, 0x00B7C3, 0x10893E, 0xFFB900, 0xF7630C, 0xE81123, 0xE3008C,
    0x8764B8, 0xB146C2, 0xEA005E, 0xD13438, 0x498205, 0x515C6B, 0x7A7574, 0x847545,
];
const PAGE_TRANSITION_DURATION: Duration = Duration::from_millis(200);
const PAGE_SLIDE_DIP: f32 = 8.0;
const ADD_DEVICE_BODY_H: f32 = 342.0;
const BT_VISIBLE_ROWS: usize = 4;
const BT_ROW_H: f32 = 54.0;
const BT_ROW_GAP: f32 = 5.0;
const DEVICE_POPUP_CARD_H: f32 = 370.0;
const DEVICE_POPUP_MIN_PANEL_H: f32 = 394.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitTarget {
    None,
    TabPlayback,
    TabCapture,
    BtnHome,
    BtnAddDevice,
    BtnManageHidden,
    BtnSettings,
    BtRescan,
    BtEnableRadio,
    BtToggleAudioFilter,
    BtOpenSettings,
    BtPair(String),
    BtConnect(String),
    BtDisconnect(String),
    BtPairingConfirm,
    BtPairingCancel,
    BtPairingPresetPin(&'static str),
    BtPairingClearPin,
    DeviceRow(String),
    DeviceHideToggle(String),
    DevicePopupBackdrop,
    DevicePopupClose,
    DevicePopupHotkey(String),
    DevicePopupClearHotkey(String),
    DevicePopupToggleCycle(String),
    DevicePopupSwitch(String),
    MuteButton,
    VolumeSlider,
    ToggleMixer,
    MixerArea,
    MixerScroll(bool),
    MixerSlider(String),
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    AccentModeSystem,
    AccentModeCustom,
    AccentSwatch(u32),
    AccentHueSlider,
    AccentLightSlider,
    SettingTintSurface,
    AcrylicTransparencySlider,
    MaterialPicker,
    MaterialChoice(BackgroundMaterial),
    SettingSyncComm,
    SettingSkipUnavailable,
    SettingAutostart,
    SettingShowOsd,
    SettingShowVolumeOsd,
    SettingMoveVolumeOsd,
    PopupDuration(PopupKind, bool),
    SettingPinTray,
    OpenTraySettings,
    SettingsPage(SettingsPage),
    AutoCheckUpdates,
    AutoDownloadUpdates,
    CheckForUpdates,
    DownloadUpdate,
    InstallUpdate,
    FontSize(bool),
    OpenUpdateFolder,
    OpenProject,
    OpenReleases,
    SettingHotkey(HotkeyAction),
    ToggleFullscreenHotkeys,
    OpenAppFilterModal,
    AppFilterClose,
    AppFilterTab(AppFilterTab),
    AppFilterRefreshRunning,
    AppFilterRemove(usize),
    AppFilterToggleRunning(String),
    AppFilterPathInput,
    AppFilterAddTyped,
    AppFilterBrowseExe,
    SettingExitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppFilterTab {
    Rules,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSliderKind {
    Hue,
    Lightness,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Appearance,
    Hotkeys,
    Updates,
    About,
}

impl SettingsPage {
    const TABS: [(Self, &'static str); 5] = [
        (Self::General, "通用"),
        (Self::Appearance, "外观"),
        (Self::Hotkeys, "快捷键"),
        (Self::Updates, "更新"),
        (Self::About, "关于"),
    ];

    fn index(self) -> f32 { self as u8 as f32 }
}

#[derive(Debug, Clone)]
pub(crate) struct HitBox {
    rect: D2D_RECT_F,
    target: HitTarget,
}

pub(crate) fn hit_target(hitboxes: &[HitBox], x: f32, y: f32) -> HitTarget {
    hitboxes.iter().rev().find(|hit| point_in_rect(x, y, hit.rect))
        .map_or(HitTarget::None, |hit| hit.target.clone())
}

pub(crate) struct MixerLayout<'a> {
    pub top: f32,
    pub width: f32,
    pub rows: &'a [MixerRow],
    pub scroll: usize,
    pub visible: usize,
}

impl MixerLayout<'_> {
    pub(crate) fn height(row_count: usize, visible: usize) -> f32 {
        MIXER_HEADER_H + MIXER_PADDING + row_count.clamp(1, visible) as f32 * MIXER_ROW_H
    }

    fn bottom(&self) -> f32 {
        self.top + Self::height(self.rows.len(), self.visible)
    }

    fn track_left(&self) -> f32 { Self::slider_left(self.width) }
    fn track_right(&self) -> f32 { self.width - 64.0 }

    fn slider_left(width: f32) -> f32 { (width * 151.0 / PANEL_WIDTH_DIP).round() }

    pub(crate) fn volume_from_x(width: f32, x: f32) -> f32 {
        let left = Self::slider_left(width);
        ((x - left) / (width - 64.0 - left)).clamp(0.0, 1.0)
    }
}

struct PageTransition {
    visual: Option<(ID2D1Bitmap, ID2D1Layer)>,
    started: Instant,
    from_height: f32,
    progress: f32,
}

pub(crate) struct PanelBrushes {
    surface: ID2D1SolidColorBrush,
    hover: ID2D1SolidColorBrush,
    active: ID2D1SolidColorBrush,
    border: ID2D1SolidColorBrush,
    divider: ID2D1SolidColorBrush,
    text: ID2D1SolidColorBrush,
    sub: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    selection_text: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    thumb_outer: ID2D1SolidColorBrush,
    danger: ID2D1SolidColorBrush,
}

impl PanelBrushes {
    pub(crate) fn new(rt: &ID2D1RenderTarget, theme: ThemeColors) -> windows::core::Result<Self> {
        unsafe {
            Ok(Self {
                surface: rt.CreateSolidColorBrush(&theme.surface, None)?,
                hover: rt.CreateSolidColorBrush(&theme.surface_hover, None)?,
                active: rt.CreateSolidColorBrush(&theme.surface_active, None)?,
                border: rt.CreateSolidColorBrush(&theme.card_border, None)?,
                divider: rt.CreateSolidColorBrush(&theme.divider, None)?,
                text: rt.CreateSolidColorBrush(&theme.text_primary, None)?,
                sub: rt.CreateSolidColorBrush(&theme.text_secondary, None)?,
                muted: rt.CreateSolidColorBrush(&theme.text_muted, None)?,
                accent: rt.CreateSolidColorBrush(&theme.accent, None)?,
                selection_text: rt.CreateSolidColorBrush(&theme.selection_text, None)?,
                track: rt.CreateSolidColorBrush(&theme.slider_track, None)?,
                thumb_outer: rt.CreateSolidColorBrush(&theme.slider_thumb_outer, None)?,
                danger: rt.CreateSolidColorBrush(&theme.danger, None)?,
            })
        }
    }
}

#[derive(Debug, Clone)]
struct DeviceSlide {
    from: f32,
    to: f32,
    start: Instant,
}

#[derive(Debug, Clone)]
struct AnimState {
    /// 0.0 = Playback, 1.0 = Capture
    tab_pill_x: f32,
    /// Smooth Y top position of active device highlight & accent indicator
    active_row_y: Option<f32>,
    device_slide: Option<DeviceSlide>,
    /// Smoothly interpolated displayed volume level (0.0..=1.0)
    vol_display: f32,
    /// Smooth slider thumb hover/drag state (0.0 = idle, 1.0 = hover, 2.0 = drag)
    thumb_hover_t: f32,
    thumb_drag_t: f32,
    /// 0.0 = System, 1.0 = Light, 2.0 = Dark
    theme_pill_x: f32,
    /// 0.0 = System, 1.0 = Custom
    accent_mode_pill_x: f32,
    /// Smooth toggle switch positions (0.0 = OFF, 1.0 = ON)
    toggle_sync_t: f32,
    toggle_skip_unavail_t: f32,
    toggle_auto_t: f32,
    toggle_osd_t: f32,
    toggle_volume_osd_t: f32,
    toggle_pin_t: f32,
    toggle_tint_t: f32,
    /// Real-time microphone level meter (0.0..=1.0)
    mic_level: f32,
    /// Floating peak-hold dot for mic meter (0.0..=1.0)
    mic_peak_hold: f32,
    mic_peak_hold_timer: f32,
    /// Continuous phase clock for Bluetooth radar, progress bar & spinner animations
    bt_phase: f32,
    /// Per-device smooth entrance animation progress (0.0..=1.0)
    bt_row_appear: HashMap<String, f32>,
    last_tick: Option<Instant>,
}

impl Default for AnimState {
    fn default() -> Self {
        Self {
            tab_pill_x: 0.0,
            active_row_y: None,
            device_slide: None,
            vol_display: 0.0,
            thumb_hover_t: 0.0,
            thumb_drag_t: 0.0,
            theme_pill_x: 0.0,
            accent_mode_pill_x: 0.0,
            toggle_sync_t: 1.0,
            toggle_skip_unavail_t: 1.0,
            toggle_auto_t: 0.0,
            toggle_osd_t: 1.0,
            toggle_volume_osd_t: 1.0,
            toggle_pin_t: 1.0,
            toggle_tint_t: 1.0,
            mic_level: 0.0,
            mic_peak_hold: 0.0,
            mic_peak_hold_timer: 0.0,
            bt_phase: 0.0,
            bt_row_appear: HashMap::new(),
            last_tick: None,
        }
    }
}

pub struct PanelView {
    pub hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    has_backdrop: bool,
    supports_materials: bool,
    theme: ThemeColors,
    wallpaper: WallpaperTint,
    wallpaper_background: Option<D2D1_COLOR_F>,
    eye_outline: ID2D1PathGeometry,
    anchor_monitor: HMONITOR,
    dwrite: IDWriteFactory,
    width_dip: f32,
    panel_size: Option<PanelSize>,
    resize_origin: Option<POINT>,
    settings_scroll: f32,
    font_tab: IDWriteTextFormat,
    settings_label_widths: [f32; SettingsPage::TABS.len()],
    font_title: IDWriteTextFormat,
    font_title_bold: IDWriteTextFormat,
    font_sub: IDWriteTextFormat,
    font_sub_center: IDWriteTextFormat,
    font_pct: IDWriteTextFormat,
    font_notes: IDWriteTextFormat,

    pub active_tab: AudioTab,
    pub manage_hidden: bool,
    pub show_add_device: bool,
    pub bt_state: BluetoothSnapshot,
    pub bt_audio_only: bool,
    pub bt_scroll_offset: usize,
    pub bt_pin_input: String,
    pub show_settings: bool,
    pub settings_page: SettingsPage,
    pub update_status: UpdateStatus,
    pub supports_tray_pin: bool,
    pub material_menu_open: bool,
    pub device_popup: Option<DeviceDetails>,
    pub recording_hotkey: Option<HotkeyTarget>,
    pub hotkey_error: Option<&'static str>,
    pub fullscreen_hotkeys_active: bool,
    pub hotkey_registration_failed: bool,
    pub unregistered_hotkeys: Vec<HotkeyAction>,
    pub unregistered_device_hotkeys: HashSet<String>,
    pub hotkey_preview: Option<HotkeySpec>,
    pub hotkeys_suspended_by_filter: bool,
    pub app_filter_modal_open: bool,
    pub app_filter_tab: AppFilterTab,
    pub app_filter_scroll: usize,
    pub app_filter_running: Vec<RunningApp>,
    pub app_filter_path_input: String,
    pub app_filter_input_focused: bool,
    pub app_filter_status: Option<String>,
    pub scroll_offset: usize,
    pub selected_index: Option<usize>,
    pub hover_target: HitTarget,
    pub drag_volume: Option<f32>,
    pub drag_color: Option<ColorSliderKind>,
    pub drag_acrylic: bool,
    pub custom_hue: f32,
    pub hue_rect: D2D_RECT_F,
    pub light_rect: D2D_RECT_F,
    pub acrylic_rect: D2D_RECT_F,
    acrylic_selected: bool,
    pub mixer_open: bool,
    pub mixer_rows: Vec<MixerRow>,
    mixer_scroll: usize,
    mixer_visible_rows: usize,
    pub visible_device_rows: usize,
    pub slider_rect: D2D_RECT_F,
    hitboxes: Vec<HitBox>,
    current_height_dip: f32,
    displayed_height_dip: f32,
    page_transition: Option<PageTransition>,
    anim: AnimState,
}

#[derive(Debug, Clone, Copy)]
pub struct WindowLayout {
    pub x: i32,
    pub y: i32,
    pub w_px: i32,
    pub h_px: i32,
    pub dpi: f32,
}

fn exp_smooth(cur: &mut f32, target: f32, speed: f32, dt: f32, eps: f32) -> bool {
    let diff = target - *cur;
    if diff.abs() <= eps {
        let changed = (*cur - target).abs() > f32::EPSILON;
        *cur = target;
        return changed;
    }
    let alpha = 1.0 - (-speed * dt).exp();
    *cur += diff * alpha;
    true
}

impl PanelView {
    pub fn new(hwnd: HWND, cfg: &AppConfig) -> windows::core::Result<Self> {
        unsafe {
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const _ as *const c_void,
                std::mem::size_of_val(&round) as u32,
            );

            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let eye_outline = create_eye_outline(&d2d_factory)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let family = ui_font_family(&dwrite);
            let font_scale = cfg.font_percent.clamp(MIN_FONT_PERCENT, MAX_FONT_PERCENT) as f32 / 100.0;

            let font_tab = make_font(
                &dwrite,
                family,
                12.5 * font_scale,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
            )?;
            let settings_label_widths = measure_settings_labels(&dwrite, &font_tab);
            let font_title = make_font(
                &dwrite,
                family,
                13.0 * font_scale,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            )?;
            let font_title_bold = make_font(
                &dwrite,
                family,
                13.0 * font_scale,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            )?;
            let font_sub = make_font(
                &dwrite,
                family,
                11.0 * font_scale,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
            )?;
            let font_sub_center = make_font(
                &dwrite,
                family,
                11.5 * font_scale,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                true,
            )?;
            let font_pct = make_font(
                &dwrite,
                family,
                12.0 * font_scale,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                false,
            )?;
            let font_notes = make_notes_font(&dwrite, family, 11.0 * font_scale)?;

            Ok(Self {
                hwnd,
                d2d_factory,
                rt: None,
                has_backdrop: false,
                supports_materials: false,
                theme: ThemeColors::resolve(ThemeSpec::from_config(cfg)),
                wallpaper: WallpaperTint::default(),
                wallpaper_background: None,
                eye_outline,
                anchor_monitor: HMONITOR::default(),
                dwrite,
                width_dip: PANEL_WIDTH_DIP,
                panel_size: cfg.panel_size,
                resize_origin: None,
                settings_scroll: 0.0,
                font_tab,
                settings_label_widths,
                font_title,
                font_title_bold,
                font_sub,
                font_sub_center,
                font_pct,
                font_notes,
                active_tab: AudioTab::Playback,
                manage_hidden: false,
                show_add_device: false,
                bt_state: BluetoothSnapshot::default(),
                bt_audio_only: false,
                bt_scroll_offset: 0,
                bt_pin_input: String::new(),
                show_settings: false,
                settings_page: SettingsPage::General,
                update_status: UpdateStatus::Idle,
                supports_tray_pin: false,
                material_menu_open: false,
                device_popup: None,
                recording_hotkey: None,
                hotkey_error: None,
                fullscreen_hotkeys_active: false,
                hotkey_registration_failed: false,
                unregistered_hotkeys: Vec::new(),
                unregistered_device_hotkeys: HashSet::new(),
                hotkey_preview: None,
                hotkeys_suspended_by_filter: false,
                app_filter_modal_open: false,
                app_filter_tab: AppFilterTab::Rules,
                app_filter_scroll: 0,
                app_filter_running: Vec::new(),
                app_filter_path_input: String::new(),
                app_filter_input_focused: false,
                app_filter_status: None,
                scroll_offset: 0,
                selected_index: None,
                hover_target: HitTarget::None,
                drag_volume: None,
                drag_color: None,
                drag_acrylic: false,
                custom_hue: rgb_to_hsl(cfg.custom_accent_rgb).0,
                hue_rect: D2D_RECT_F::default(),
                light_rect: D2D_RECT_F::default(),
                acrylic_rect: D2D_RECT_F::default(),
                acrylic_selected: cfg.background_material == BackgroundMaterial::Acrylic,
                mixer_open: false,
                mixer_rows: Vec::new(),
                mixer_scroll: 0,
                mixer_visible_rows: MAX_MIXER_ROWS,
                visible_device_rows: MAX_VISIBLE_ROWS,
                slider_rect: D2D_RECT_F::default(),
                hitboxes: Vec::new(),
                current_height_dip: 260.0,
                displayed_height_dip: 260.0,
                page_transition: None,
                anim: AnimState::default(),
            })
        }
    }

    pub fn release_gpu(&mut self) {
        self.rt = None;
        self.page_transition = None;
        self.anim.last_tick = None;
        self.anim.mic_level = 0.0;
        self.anim.mic_peak_hold = 0.0;
        self.anim.mic_peak_hold_timer = 0.0;
    }

    pub fn begin_animation(&mut self) {
        self.anim.last_tick.get_or_insert_with(Instant::now);
    }

    pub fn anchor_on_pointer_display(&mut self) {
        self.anchor_monitor = display::monitor_at_pointer();
        self.resize_origin = None;
    }

    pub fn set_font_percent(&mut self, percent: u32) -> windows::core::Result<()> {
        let scale = percent.clamp(MIN_FONT_PERCENT, MAX_FONT_PERCENT) as f32 / 100.0;
        let family = ui_font_family(&self.dwrite);
        let regular = DWRITE_FONT_WEIGHT_NORMAL;
        let bold = DWRITE_FONT_WEIGHT_SEMI_BOLD;
        let leading = DWRITE_TEXT_ALIGNMENT_LEADING;
        let center = DWRITE_TEXT_ALIGNMENT_CENTER;
        let [tab, title, title_bold, sub, sub_center, pct] = [
            make_font(&self.dwrite, family, 12.5 * scale, bold, center, true)?,
            make_font(&self.dwrite, family, 13.0 * scale, regular, leading, true)?,
            make_font(&self.dwrite, family, 13.0 * scale, bold, leading, true)?,
            make_font(&self.dwrite, family, 11.0 * scale, regular, leading, true)?,
            make_font(&self.dwrite, family, 11.5 * scale, regular, center, true)?,
            make_font(&self.dwrite, family, 12.0 * scale, regular, DWRITE_TEXT_ALIGNMENT_TRAILING, false)?,
        ];
        let notes = make_notes_font(&self.dwrite, family, 11.0 * scale)?;
        self.settings_label_widths = measure_settings_labels(&self.dwrite, &tab);
        (self.font_tab, self.font_title, self.font_title_bold, self.font_sub, self.font_sub_center, self.font_pct, self.font_notes)
            = (tab, title, title_bold, sub, sub_center, pct, notes);
        Ok(())
    }

    pub fn set_settings_page(&mut self, page: SettingsPage) {
        if self.settings_page != page {
            self.settings_page = page;
            self.settings_scroll = 0.0;
        }
    }

    fn settings_height(&self) -> f32 {
        HEADER_H + match self.settings_page {
            SettingsPage::General => GENERAL_SETTINGS_H,
            SettingsPage::Appearance => {
                APPEARANCE_SETTINGS_H
                    + if self.supports_materials && self.acrylic_selected {
                        ACRYLIC_TRANSPARENCY_ROW_H
                    } else {
                        0.0
                    }
            }
            SettingsPage::Hotkeys => {
                10.0 + HotkeyAction::ALL.len() as f32 * HOTKEY_ROW_H
                    + 64.0
                    + 10.0
                    + 46.0
                    + 54.0
            }
            SettingsPage::Updates => {
                254.0
                    + if self.update_status.update_info().is_some_and(|u| !u.notes.is_empty()) {
                        120.0
                    } else {
                        0.0
                    }
            }
            SettingsPage::About => 195.0,
        }
    }

    pub fn scroll_settings(&mut self, delta: f32) {
        let maximum = (self.settings_height() - self.current_height_dip).max(0.0);
        self.settings_scroll = (self.settings_scroll + delta).clamp(0.0, maximum);
        self.material_menu_open = false;
        self.hover_target = HitTarget::None;
    }

    pub fn is_mic_live_active(&self) -> bool {
        !self.show_settings && !self.show_add_device && self.active_tab == AudioTab::Capture
    }

    pub fn is_bt_pin_input_active(&self) -> bool {
        self.show_add_device
            && matches!(self.bt_state.pairing_prompt, Some(BtPairingPrompt::ProvidePin { .. }))
    }

    pub fn is_app_filter_input_active(&self) -> bool {
        self.show_settings && self.app_filter_modal_open && self.app_filter_input_focused
    }

    pub fn scroll_app_filter(&mut self, down: bool, cfg: &AppConfig) -> bool {
        let total = match self.app_filter_tab {
            AppFilterTab::Rules => cfg.hotkey_blacklist.len(),
            AppFilterTab::Running => self.app_filter_running.len(),
        };
        let max_off = total.saturating_sub(APP_FILTER_VISIBLE_ROWS);
        let old = self.app_filter_scroll;
        self.app_filter_scroll = if down {
            (old + 1).min(max_off)
        } else {
            old.saturating_sub(1)
        };
        old != self.app_filter_scroll
    }

    pub fn is_bt_animating(&self) -> bool {
        if !self.show_add_device {
            return false;
        }
        self.bt_state.scanning
            || self.bt_state.radio == BtRadioStatus::Checking
            || matches!(
                self.bt_state.pairing_prompt,
                Some(BtPairingPrompt::DisplayPin { .. } | BtPairingPrompt::ProvidePin { .. })
            )
            || self.bt_state.devices.iter().any(|d| {
                matches!(
                    d.action,
                    BtDeviceAction::Pairing | BtDeviceAction::Connecting | BtDeviceAction::Disconnecting
                )
            })
            || self.anim.bt_row_appear.values().any(|&v| v < 0.995)
    }

    pub fn filtered_bt_devices(&self) -> Vec<&BluetoothCandidate> {
        self.bt_state
            .devices
            .iter()
            .filter(|d| !self.bt_audio_only || d.is_audio)
            .collect()
    }

    pub fn update_bt_state(&mut self, next: BluetoothSnapshot) {
        let prompt_changed = self.bt_state.pairing_prompt != next.pairing_prompt;
        let mut live_ids = HashSet::with_capacity(next.devices.len());
        for dev in &next.devices {
            live_ids.insert(dev.id.clone());
            self.anim.bt_row_appear.entry(dev.id.clone()).or_insert(0.0);
        }
        self.anim.bt_row_appear.retain(|id, _| live_ids.contains(id));
        self.bt_state = next;
        if prompt_changed {
            self.bt_pin_input.clear();
        }
        let total = self.filtered_bt_devices().len();
        self.bt_scroll_offset = self.bt_scroll_offset.min(total.saturating_sub(BT_VISIBLE_ROWS));
    }

    pub fn scroll_bt(&mut self, down: bool) -> bool {
        let total = self.filtered_bt_devices().len();
        let max_off = total.saturating_sub(BT_VISIBLE_ROWS);
        let old = self.bt_scroll_offset;
        self.bt_scroll_offset = if down {
            (old + 1).min(max_off)
        } else {
            old.saturating_sub(1)
        };
        old != self.bt_scroll_offset
    }

    pub fn reset_active_row_anim(&mut self) {
        self.anim.active_row_y = None;
        self.anim.device_slide = None;
    }

    fn selected_tab(&self) -> f32 {
        if self.show_settings {
            self.settings_page.index()
        } else {
            u8::from(self.active_tab == AudioTab::Capture) as f32
        }
    }

    /// Snap animations immediately when opening the panel fresh so values don't jump from 0.
    pub fn snap_animations(&mut self, all_devices: &[AudioDevice], volume: &VolumeState, cfg: &AppConfig) {
        self.anim.tab_pill_x = self.selected_tab();
        self.anim.vol_display = if volume.available {
            volume.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.anim.thumb_hover_t = 0.0;
        self.anim.thumb_drag_t = 0.0;
        self.anim.theme_pill_x = cfg.theme_mode.index() as f32;
        self.anim.accent_mode_pill_x = cfg.accent_color_mode.index() as f32;
        self.anim.toggle_sync_t = if cfg.sync_communications { 1.0 } else { 0.0 };
        self.anim.toggle_skip_unavail_t = u8::from(cfg.skip_unavailable_in_cycle) as f32;
        self.anim.toggle_auto_t = if is_autostart_enabled() { 1.0 } else { 0.0 };
        self.anim.toggle_osd_t = if cfg.show_osd { 1.0 } else { 0.0 };
        self.anim.toggle_volume_osd_t = u8::from(cfg.show_volume_osd) as f32;
        self.anim.toggle_pin_t = u8::from(cfg.pin_tray_icon) as f32;
        self.anim.toggle_tint_t = u8::from(cfg.tint_window_with_accent) as f32;
        self.anim.mic_level = 0.0;
        self.anim.mic_peak_hold = 0.0;
        self.anim.mic_peak_hold_timer = 0.0;
        self.anim.active_row_y = self.target_active_row_y(all_devices, cfg);
        self.anim.device_slide = None;
        self.anim.last_tick = Some(Instant::now());
    }

    fn target_active_row_y(&self, all_devices: &[AudioDevice], cfg: &AppConfig) -> Option<f32> {
        let visible = self.visible_devices(all_devices, cfg);
        let base_y = HEADER_H
            + if self.manage_hidden { BANNER_H } else { 0.0 }
            + LIST_PAD_TOP;
        for (local_i, dev) in visible.iter().skip(self.scroll_offset).take(self.visible_device_rows).enumerate() {
            if dev.is_default {
                return Some(base_y + local_i as f32 * (ROW_H + ROW_GAP));
            }
        }
        None
    }

    /// Advance all damped UI animations and live mic meter.
    /// Returns `(needs_repaint, keep_timer_running)`.
    pub fn tick_animations(
        &mut self,
        all_devices: &[AudioDevice],
        volume: &VolumeState,
        cfg: &AppConfig,
        raw_mic_peak: f32,
    ) -> (bool, bool) {
        let now = Instant::now();
        let dt = self
            .anim
            .last_tick
            .map(|prev| now.duration_since(prev).as_secs_f32().clamp(0.001, 0.05))
            .unwrap_or(1.0 / 60.0);
        self.anim.last_tick = Some(now);

        let mut active = false;

        // 1. Header tab segmented pill
        let tab_target = self.selected_tab();
        active |= exp_smooth(&mut self.anim.tab_pill_x, tab_target, 18.0, dt, 0.002);

        // 2. Active device highlight & left accent indicator slide
        let target_row_y = self.target_active_row_y(all_devices, cfg);
        if let (Some(current), Some(target)) = (self.anim.active_row_y, target_row_y) {
            if self.anim.device_slide.as_ref().is_none_or(|slide| slide.to != target) {
                self.anim.device_slide = (current != target).then_some(DeviceSlide {
                    from: current,
                    to: target,
                    start: now,
                });
            }
            if let Some(slide) = &self.anim.device_slide {
                let progress = (now.duration_since(slide.start).as_secs_f32() / DEVICE_SLIDE_SECONDS).min(1.0);
                let eased = progress * progress * (3.0 - 2.0 * progress);
                self.anim.active_row_y = Some(slide.from + (slide.to - slide.from) * eased);
                if progress == 1.0 {
                    self.anim.active_row_y = Some(target);
                    self.anim.device_slide = None;
                }
                active = true;
            }
        } else {
            active |= self.anim.active_row_y != target_row_y;
            self.anim.active_row_y = target_row_y;
            self.anim.device_slide = None;
        }

        // 3. Volume slider smooth interpolation + thumb scale
        let vol_target = if volume.available {
            volume.level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if let Some(level) = self.drag_volume {
            active |= self.anim.vol_display != level;
            self.anim.vol_display = level;
        } else {
            active |= exp_smooth(&mut self.anim.vol_display, vol_target, 20.0, dt, 0.0015);
        }

        let hover_target = if self.drag_volume.is_some() || self.hover_target == HitTarget::VolumeSlider {
            1.0
        } else {
            0.0
        };
        active |= exp_smooth(&mut self.anim.thumb_hover_t, hover_target, 20.0, dt, 0.005);

        let drag_target = if self.drag_volume.is_some() { 1.0 } else { 0.0 };
        active |= exp_smooth(&mut self.anim.thumb_drag_t, drag_target, 22.0, dt, 0.005);

        // 4. Settings theme/accent pills & toggle switches
        let theme_target = cfg.theme_mode.index() as f32;
        active |= exp_smooth(&mut self.anim.theme_pill_x, theme_target, 18.0, dt, 0.002);
        let accent_mode_target = cfg.accent_color_mode.index() as f32;
        active |= exp_smooth(&mut self.anim.accent_mode_pill_x, accent_mode_target, 18.0, dt, 0.002);

        if self.show_settings && self.settings_page == SettingsPage::General {
            let sync_t = if cfg.sync_communications { 1.0 } else { 0.0 };
            let skip_unavail_t = u8::from(cfg.skip_unavailable_in_cycle) as f32;
            let auto_t = if is_autostart_enabled() { 1.0 } else { 0.0 };
            let osd_t = if cfg.show_osd { 1.0 } else { 0.0 };
            let volume_osd_t = u8::from(cfg.show_volume_osd) as f32;
            let pin_t = u8::from(cfg.pin_tray_icon) as f32;
            active |= exp_smooth(&mut self.anim.toggle_sync_t, sync_t, 20.0, dt, 0.004);
            active |= exp_smooth(&mut self.anim.toggle_skip_unavail_t, skip_unavail_t, 20.0, dt, 0.004);
            active |= exp_smooth(&mut self.anim.toggle_auto_t, auto_t, 20.0, dt, 0.004);
            active |= exp_smooth(&mut self.anim.toggle_osd_t, osd_t, 20.0, dt, 0.004);
            active |= exp_smooth(&mut self.anim.toggle_volume_osd_t, volume_osd_t, 20.0, dt, 0.004);
            active |= exp_smooth(&mut self.anim.toggle_pin_t, pin_t, 20.0, dt, 0.004);
        } else if self.show_settings && self.settings_page == SettingsPage::Appearance {
            let tint_t = u8::from(cfg.tint_window_with_accent) as f32;
            active |= exp_smooth(&mut self.anim.toggle_tint_t, tint_t, 20.0, dt, 0.004);
        }

        // 5. Live microphone level meter (fast attack + smooth decay + peak hold)
        let mic_live = self.is_mic_live_active();
        let mut mic_changed = false;
        if mic_live {
            let target_peak = if volume.muted || !volume.available {
                0.0
            } else {
                raw_mic_peak.clamp(0.0, 1.0)
            };
            let prev_lvl = self.anim.mic_level;
            let prev_hold = self.anim.mic_peak_hold;

            if target_peak >= self.anim.mic_level {
                // Fast responsive attack
                let a = 1.0 - (-34.0 * dt).exp();
                self.anim.mic_level += (target_peak - self.anim.mic_level) * a;
            } else {
                // Smooth natural decay
                let a = 1.0 - (-10.5 * dt).exp();
                self.anim.mic_level += (target_peak - self.anim.mic_level) * a;
                if self.anim.mic_level < 0.003 {
                    self.anim.mic_level = 0.0;
                }
            }

            if self.anim.mic_level >= self.anim.mic_peak_hold {
                self.anim.mic_peak_hold = self.anim.mic_level;
                self.anim.mic_peak_hold_timer = 0.42;
            } else if self.anim.mic_peak_hold_timer > 0.0 {
                self.anim.mic_peak_hold_timer -= dt;
            } else {
                self.anim.mic_peak_hold = (self.anim.mic_peak_hold - 0.55 * dt).max(0.0);
            }

            mic_changed = (self.anim.mic_level - prev_lvl).abs() > 0.001
                || (self.anim.mic_peak_hold - prev_hold).abs() > 0.001;
        }

        // 6. Bluetooth scanning radar, progress comet, spinner & staggered row entrance
        let mut bt_changed = false;
        let bt_continuous = (self.show_add_device
            && (self.bt_state.scanning
                || self.bt_state.radio == BtRadioStatus::Checking
                || matches!(
                    self.bt_state.pairing_prompt,
                    Some(BtPairingPrompt::DisplayPin { .. } | BtPairingPrompt::ProvidePin { .. })
                )
                || self.bt_state.devices.iter().any(|d| {
                    matches!(
                        d.action,
                        BtDeviceAction::Pairing | BtDeviceAction::Connecting | BtDeviceAction::Disconnecting
                    )
                })))
            || self.is_app_filter_input_active();
        if bt_continuous {
            self.anim.bt_phase = (self.anim.bt_phase + dt) % 1000.0;
            bt_changed = true;
        }
        if self.show_add_device {
            for val in self.anim.bt_row_appear.values_mut() {
                if *val < 1.0 {
                    bt_changed |= exp_smooth(val, 1.0, 12.0, dt, 0.004);
                }
            }
        }

        let needs_repaint = active || mic_changed || bt_changed;
        let keep_running = active || mic_live || bt_continuous || bt_changed;
        if !keep_running {
            self.anim.last_tick = None;
        }
        (needs_repaint, keep_running)
    }

    pub fn dpi(&self) -> f32 {
        display::window_dpi(self.hwnd)
    }

    pub fn scale(&self) -> f32 {
        self.dpi() / 96.0
    }

    pub fn visible_devices<'a>(
        &self,
        all: &'a [AudioDevice],
        cfg: &AppConfig,
    ) -> Vec<&'a AudioDevice> {
        if self.manage_hidden {
            all.iter().collect()
        } else {
            all.iter().filter(|d| !cfg.is_hidden(&d.id)).collect()
        }
    }

    fn device_height_dip(&self, rows: usize) -> f32 {
        let banner = if self.manage_hidden { BANNER_H } else { 0.0 };
        HEADER_H + banner + LIST_PAD_TOP + rows as f32 * ROW_H
            + (rows.saturating_sub(1)) as f32 * ROW_GAP + LIST_PAD_BOTTOM + VOLUME_H
    }

    pub fn mixer_visible(&self) -> bool {
        self.mixer_open && !self.show_settings && !self.show_add_device && self.active_tab == AudioTab::Playback
    }

    pub fn replace_mixer_rows(&mut self, rows: Vec<MixerRow>) -> bool {
        if self.mixer_rows == rows { return false }
        self.mixer_rows = rows;
        self.mixer_scroll = self.mixer_scroll.min(self.mixer_rows.len().saturating_sub(self.mixer_visible_rows));
        true
    }

    pub fn scroll_mixer(&mut self, forward: bool) -> bool {
        let old = self.mixer_scroll;
        self.mixer_scroll = if forward {
            (old + 1).min(self.mixer_rows.len().saturating_sub(self.mixer_visible_rows))
        } else { old.saturating_sub(1) };
        old != self.mixer_scroll
    }

    pub fn update_mixer_level(&mut self, id: &str, x: f32) -> f32 {
        let level = MixerLayout::volume_from_x(self.width_dip, x);
        if let Some(row) = self.mixer_rows.iter_mut().find(|row| row.id == id) {
            row.level = level;
        }
        level
    }

    fn mixer_height_dip(&self) -> f32 {
        if self.mixer_visible() {
            MixerLayout::height(self.mixer_rows.len(), self.mixer_visible_rows)
        } else { 0.0 }
    }

    fn compute_height_dip(&self, device_count: usize) -> f32 {
        if self.show_settings {
            return self.settings_height();
        }
        if self.show_add_device {
            return HEADER_H + ADD_DEVICE_BODY_H;
        }
        let base = self.device_height_dip(device_count.clamp(1, self.visible_device_rows)) + self.mixer_height_dip();
        if self.device_popup.is_some() {
            base.max(DEVICE_POPUP_MIN_PANEL_H)
        } else {
            base
        }
    }

    pub fn compute_layout(&mut self, device_count: usize) -> WindowLayout {
        let (work, dpi) = display::work_area(self.hwnd, self.anchor_monitor);
        let available_height = (work.bottom - work.top) as f32 * 96.0 / dpi;
        self.width_dip = self.panel_size.map_or(PANEL_WIDTH_DIP, |size| {
            (size.width as f32).max(MIN_PANEL_WIDTH_DIP)
        }).min(((work.right - work.left) as f32 * 96.0 / dpi).max(MIN_PANEL_WIDTH_DIP));
        let height = self.panel_size.map(|size| (size.height as f32).max(MIN_PANEL_HEIGHT_DIP).min(available_height));
        self.fit_rows(device_count, height.unwrap_or(available_height - 24.0));
        self.current_height_dip = height.unwrap_or_else(|| self.compute_height_dip(device_count).min(available_height));
        if self.device_popup.is_some() {
            self.current_height_dip = self.current_height_dip.max(DEVICE_POPUP_MIN_PANEL_H.min(available_height));
        }
        self.settings_scroll = self.settings_scroll.min((self.settings_height() - self.current_height_dip).max(0.0));
        if self.page_transition.is_none() {
            self.displayed_height_dip = self.current_height_dip;
        }
        self.layout_for_height(self.displayed_height_dip)
    }

    fn fit_rows(&mut self, device_count: usize, available: f32) {
        self.visible_device_rows = MAX_VISIBLE_ROWS;
        let reserved = if self.mixer_visible() { MixerLayout::height(1, 1) } else { 0.0 };
        while self.visible_device_rows > 1
            && self.device_height_dip(device_count.clamp(1, self.visible_device_rows)) + reserved > available
        {
            self.visible_device_rows -= 1;
        }
        if self.mixer_visible() {
            let base = self.device_height_dip(device_count.clamp(1, self.visible_device_rows));
            self.mixer_visible_rows = (((available - base - MIXER_HEADER_H - MIXER_PADDING) / MIXER_ROW_H) as usize)
                .clamp(1, MAX_MIXER_ROWS);
            self.mixer_scroll = self.mixer_scroll.min(self.mixer_rows.len().saturating_sub(self.mixer_visible_rows));
        }
        self.clamp_scroll(device_count);
    }

    pub fn resize_from_window(&mut self, rect: RECT, device_count: usize) -> PanelSize {
        let dpi = self.dpi();
        let to_dip = |px: i32| px as f32 * 96.0 / dpi;
        let width = to_dip(rect.right - rect.left);
        let height = to_dip(rect.bottom - rect.top);
        let size = PanelSize { width: width.round() as u32, height: height.round() as u32 };
        self.panel_size = Some(size);
        self.resize_origin = Some(POINT { x: rect.left, y: rect.top });
        self.anchor_monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
        self.width_dip = width;
        self.current_height_dip = height;
        self.displayed_height_dip = height;
        self.page_transition = None;
        self.fit_rows(device_count, height);
        self.settings_scroll = self.settings_scroll.min((self.settings_height() - height).max(0.0));
        self.sync_rt_size(WindowLayout {
            x: rect.left, y: rect.top, w_px: rect.right - rect.left, h_px: rect.bottom - rect.top, dpi,
        });
        size
    }

    fn layout_for_height(&self, height: f32) -> WindowLayout {
        let (work, dpi) = display::work_area(self.hwnd, self.anchor_monitor);
        let scale = dpi / 96.0;
        let w_px = (self.width_dip * scale).round() as i32;
        let h_px = (height * scale).round() as i32;

        let margin = (12.0 * scale).round() as i32;
        let origin = self.resize_origin.unwrap_or(POINT {
            x: work.right - w_px - margin,
            y: work.bottom - h_px - margin,
        });
        let x = origin.x.clamp(work.left, (work.right - w_px).max(work.left));
        let y = origin.y.clamp(work.top, (work.bottom - h_px).max(work.top));

        WindowLayout {
            x,
            y,
            w_px,
            h_px,
            dpi,
        }
    }

    pub fn prepare_appearance(&mut self, cfg: &AppConfig) -> WindowAppearance {
        self.theme = ThemeColors::resolve(ThemeSpec::from_config(cfg));
        self.supports_materials = supports_window_materials(self.hwnd);
        if !self.supports_materials {
            self.material_menu_open = false;
        }
        let material = if self.supports_materials && transparency_enabled() {
            cfg.background_material
        } else {
            BackgroundMaterial::Solid
        };
        self.acrylic_selected = cfg.background_material == BackgroundMaterial::Acrylic;
        self.wallpaper_background = if !cfg.tint_window_with_accent
            && matches!(material, BackgroundMaterial::Mica | BackgroundMaterial::MicaAlt)
        {
            // Retain a wallpaper-tinted client background when accent surface tinting is off.
            self.wallpaper.color(self.anchor_monitor).map(|rgb| wallpaper_surface(self.theme, material, rgb))
        } else { None };
        WindowAppearance {
            is_dark: self.theme.is_dark,
            border_color: self.theme.window_border_colorref,
            material,
        }
    }

    pub fn set_backdrop(&mut self, material: BackgroundMaterial, has_backdrop: bool) {
        // A material change can replace the compositor surface even when alpha mode is unchanged.
        self.discard_render_target();
        self.has_backdrop = has_backdrop;
        if has_backdrop {
            self.theme = self.theme.with_material(material);
        }
    }

    pub fn refresh_theme_live(&mut self, cfg: &AppConfig) {
        let mut theme = ThemeColors::resolve(ThemeSpec::from_config(cfg));
        if self.has_backdrop {
            theme = theme.with_material(cfg.background_material);
        }
        self.theme = theme;
    }

    pub fn needs_backdrop_refresh(&self) -> bool {
        self.has_backdrop && self.wallpaper_background.is_none()
    }

    pub fn refresh_backdrop_surface(&mut self) {
        if self.page_transition.is_none() { self.discard_render_target(); }
    }

    pub fn sync_rt_size(&mut self, layout: WindowLayout) {
        if let Some(rt) = &self.rt {
            unsafe {
                let size = D2D_SIZE_U {
                    width: layout.w_px.max(1) as u32,
                    height: layout.h_px.max(1) as u32,
                };
                if rt.GetPixelSize() != size && rt.Resize(&size).is_err() {
                    self.discard_render_target();
                    return;
                }
                rt.SetDpi(layout.dpi, layout.dpi);
            }
        }
    }

    fn discard_render_target(&mut self) {
        self.rt = None;
        if let Some(transition) = &mut self.page_transition {
            transition.visual = None;
        }
    }

    pub fn advance_page_transition(&mut self) -> (Option<WindowLayout>, bool) {
        let Some(transition) = &mut self.page_transition else {
            return (None, false);
        };
        let t = (transition.started.elapsed().as_secs_f32()
            / PAGE_TRANSITION_DURATION.as_secs_f32()).min(1.0);
        transition.progress = t * t * (3.0 - 2.0 * t);
        let height = transition.from_height
            + (self.current_height_dip - transition.from_height) * transition.progress;
        let previous_height = std::mem::replace(&mut self.displayed_height_dip, height);
        if t >= 1.0 {
            self.page_transition = None;
        }
        let layout = (height != previous_height).then(|| self.layout_for_height(height))
            .filter(|layout| layout.h_px != (previous_height * layout.dpi / 96.0).round() as i32);
        (layout, true)
    }

}

/// Apply window position without holding the UI state borrow.
pub fn apply_window_layout(hwnd: HWND, layout: WindowLayout, activate_flag: bool) {
    unsafe {
        let flags = if activate_flag {
            windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS(0)
        } else {
            SWP_NOACTIVATE
        };
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            layout.x,
            layout.y,
            layout.w_px,
            layout.h_px,
            flags,
        );
    }
}

impl PanelView {
    pub fn hit_test(&self, x_dip: f32, y_dip: f32) -> HitTarget {
        hit_target(&self.hitboxes, x_dip, y_dip)
    }

    pub fn theme_accent_rgb(&self) -> u32 {
        self.theme.accent_rgb
    }

    pub fn volume_from_x(&self, x_dip: f32) -> f32 {
        let w = (self.slider_rect.right - self.slider_rect.left).max(1.0);
        ((x_dip - self.slider_rect.left) / w).clamp(0.0, 1.0)
    }

    pub fn color_from_slider_x(&mut self, kind: ColorSliderKind, x_dip: f32, current_rgb: u32) -> u32 {
        let (h0, s0, l0) = rgb_to_hsl(current_rgb);
        match kind {
            ColorSliderKind::Hue => {
                let w = (self.hue_rect.right - self.hue_rect.left).max(1.0);
                let t = ((x_dip - self.hue_rect.left) / w).clamp(0.0, 1.0);
                let h = t * 360.0;
                self.custom_hue = h;
                let s = if s0 < 0.2 { 0.80 } else { s0 };
                let l = l0.clamp(0.28, 0.72);
                hsl_to_rgb(h, s, l)
            }
            ColorSliderKind::Lightness => {
                let w = (self.light_rect.right - self.light_rect.left).max(1.0);
                let t = ((x_dip - self.light_rect.left) / w).clamp(0.0, 1.0);
                let l = 0.22 + t * 0.56;
                let h = if s0 < 0.05 { self.custom_hue } else { h0 };
                let s = if s0 < 0.15 { 0.75 } else { s0 };
                hsl_to_rgb(h, s, l)
            }
        }
    }

    pub fn acrylic_transparency_from_x(&self, x_dip: f32) -> u32 {
        let w = (self.acrylic_rect.right - self.acrylic_rect.left).max(1.0);
        (((x_dip - self.acrylic_rect.left) / w).clamp(0.0, 1.0) * 100.0).round() as u32
    }

    pub fn take_drag_volume(&mut self) -> Option<f32> {
        let level = self.drag_volume.take()?;
        self.anim.vol_display = level;
        Some(level)
    }

    pub fn clamp_scroll(&mut self, total: usize) {
        let max_off = total.saturating_sub(self.visible_device_rows);
        if self.scroll_offset > max_off {
            self.scroll_offset = max_off;
        }
    }

    pub fn begin_page_transition(&mut self, devices: &[AudioDevice], volume: &VolumeState, cfg: &AppConfig) {
        let mut enabled = BOOL(1);
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }

        self.page_transition = if enabled.as_bool() {
            self.snapshot_page(devices, volume, cfg).ok().map(|visual| PageTransition {
                visual: Some(visual),
                started: Instant::now(),
                from_height: self.displayed_height_dip,
                progress: 0.0,
            })
        } else {
            None
        };
    }

    fn snapshot_page(
        &mut self,
        devices: &[AudioDevice],
        volume: &VolumeState,
        cfg: &AppConfig,
    ) -> windows::core::Result<(ID2D1Bitmap, ID2D1Layer)> {
        let rt = self.rt.as_ref().ok_or(E_FAIL)?;
        unsafe {
            let layer = rt.CreateLayer(None)?;
            let size = rt.GetSize();
            let mut format = rt.GetPixelFormat();
            format.alphaMode = D2D1_ALPHA_MODE_PREMULTIPLIED;
            let snapshot = rt.CreateCompatibleRenderTarget(
                Some(&size), None, Some(&format), D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let brushes = PanelBrushes::new(&snapshot, self.theme)?;
            let visible = self.visible_devices(devices, cfg);
            let hitboxes = std::mem::take(&mut self.hitboxes);
            let slider_rect = self.slider_rect;
            snapshot.BeginDraw();
            snapshot.Clear(None);
            // Include any unfinished transition so rapid clicks start from the current composition.
            self.draw_page_frame(&snapshot, &visible, volume, cfg, &brushes);
            self.hitboxes = hitboxes;
            self.slider_rect = slider_rect;
            snapshot.EndDraw(None, None)?;
            Ok((snapshot.GetBitmap()?, layer))
        }
    }

    pub fn render(&mut self, devices: &[AudioDevice], volume: &VolumeState, cfg: &AppConfig) -> bool {
        let visible = self.visible_devices(devices, cfg);
        self.clamp_scroll(visible.len());
        let dpi = self.dpi();
        let scale = dpi / 96.0;
        let w_px = (self.width_dip * scale).round() as u32;
        let h_px = (self.displayed_height_dip * scale).round() as u32;

        unsafe {
            if self.rt.is_none() {
                self.rt = create_window_target(&self.d2d_factory, self.hwnd, dpi, w_px, h_px, self.has_backdrop).ok();
            }
            let Some(rt) = self.rt.clone() else { return false };
            let Ok(brushes) = PanelBrushes::new(&rt, self.theme) else { return false };
            self.hitboxes.clear();

            rt.BeginDraw();
            let background = self.wallpaper_background.unwrap_or_else(|| self.theme.clear_color(self.has_backdrop));
            rt.Clear(Some(&background));
            self.draw_page_frame(&rt, &visible, volume, cfg, &brushes);
            self.draw_header(
                &rt,
                cfg,
                &brushes.surface,
                &brushes.hover,
                &brushes.border,
                &brushes.text,
                &brushes.sub,
                &brushes.active,
                &brushes.accent,
                &brushes.selection_text,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y: HEADER_H },
                D2D_POINT_2F { x: self.width_dip, y: HEADER_H },
                &brushes.divider,
                1.0,
                None,
            );
            if self.device_popup.is_some() {
                self.draw_device_popup(&rt, cfg, &brushes);
            } else if self.show_add_device && self.bt_state.pairing_prompt.is_some() {
                self.draw_bt_pairing_modal(&rt, &brushes);
            } else if self.show_settings && self.app_filter_modal_open {
                self.draw_app_filter_modal(&rt, cfg, &brushes);
            }

            if rt.EndDraw(None, None).is_err() {
                self.discard_render_target();
                return false;
            }
            true
        }
    }

    fn draw_page_frame(
        &mut self,
        rt: &ID2D1RenderTarget,
        visible: &[&AudioDevice],
        volume: &VolumeState,
        cfg: &AppConfig,
        brushes: &PanelBrushes,
    ) {
        let clip = D2D_RECT_F {
            left: 0.0,
            top: HEADER_H,
            right: self.width_dip,
            bottom: self.displayed_height_dip,
        };
        let identity = Matrix3x2 { M11: 1.0, M22: 1.0, ..Default::default() };
        let mut offset = 0.0;
        let first_hitbox = self.hitboxes.len();
        unsafe {
            rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
            let blending = if let Some((progress, (outgoing, layer))) = self.page_transition
                .as_ref().and_then(|transition| transition.visual.as_ref().map(|visual| (transition.progress, visual)))
            {
                let D2D_SIZE_F { width, height } = outgoing.GetSize();
                let outgoing_offset = -PAGE_SLIDE_DIP * progress;
                let destination = D2D_RECT_F {
                    left: 0.0,
                    top: outgoing_offset,
                    right: width,
                    bottom: height + outgoing_offset,
                };
                rt.DrawBitmap(outgoing, Some(&destination), 1.0 - progress, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);

                offset = PAGE_SLIDE_DIP * (1.0 - progress);
                rt.PushLayer(&D2D1_LAYER_PARAMETERS {
                    contentBounds: clip,
                    maskTransform: identity,
                    opacity: progress,
                    ..Default::default()
                }, layer);
                true
            } else {
                false
            };

            if self.show_settings { offset -= self.settings_scroll; }
            rt.SetTransform(&Matrix3x2 { M32: offset, ..identity });
            self.draw_page(rt, visible, volume, cfg, brushes);
            rt.SetTransform(&identity);
            if blending {
                rt.PopLayer();
            }
            if self.show_settings {
                let overflow = self.settings_height() - self.displayed_height_dip;
                if overflow > 0.0 {
                    let viewport = self.displayed_height_dip - HEADER_H;
                    let thumb = (viewport * viewport / (viewport + overflow)).max(18.0);
                    let y = HEADER_H + self.settings_scroll.min(overflow) / overflow * (viewport - thumb);
                    let rect = D2D_RECT_F { left: self.width_dip - 9.0, top: y, right: self.width_dip - 6.0, bottom: y + thumb };
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 1.5, radiusY: 1.5 }, &brushes.sub);
                }
            }
            rt.PopAxisAlignedClip();
        }

        for hitbox in &mut self.hitboxes[first_hitbox..] {
            hitbox.rect.top = (hitbox.rect.top + offset).max(clip.top);
            hitbox.rect.bottom = (hitbox.rect.bottom + offset).min(clip.bottom);
        }
    }

    fn draw_page(
        &mut self,
        rt: &ID2D1RenderTarget,
        visible: &[&AudioDevice],
        volume: &VolumeState,
        cfg: &AppConfig,
        b: &PanelBrushes,
    ) {
        let theme = self.theme;
        if self.show_settings {
            if matches!(self.settings_page, SettingsPage::Updates | SettingsPage::About) {
                self.draw_project_settings(rt, cfg, b);
                return;
            }
            self.draw_settings(
                rt, &theme, cfg, &b.surface, &b.hover, &b.border, &b.divider,
                &b.text, &b.sub, &b.active, &b.accent, &b.selection_text, &b.danger,
            );
        } else if self.show_add_device {
            self.draw_add_device_page(rt, b);
        } else {
            self.draw_device_list(
                rt, visible, cfg, &b.surface, &b.hover, &b.active, &b.border,
                &b.text, &b.sub, &b.muted, &b.accent, &b.danger,
            );
            if self.active_tab == AudioTab::Capture {
                self.draw_mic_meter_bar(
                    rt, &theme, volume, &b.divider, &b.hover, &b.text, &b.sub, &b.accent,
                );
            } else {
                self.draw_volume_bar(
                    rt, volume, &b.divider, &b.hover, &b.text, &b.sub, &b.accent,
                    &b.track, &b.thumb_outer,
                );
                if self.mixer_visible() {
                    self.draw_mixer(rt, b);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_header(
        &mut self,
        rt: &ID2D1RenderTarget,
        cfg: &AppConfig,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_active: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_selection_text: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let audio_tabs = [(HitTarget::TabPlayback, "播放设备"), (HitTarget::TabCapture, "麦克风")];
            let settings_tabs = SettingsPage::TABS.map(|(page, label)| (HitTarget::SettingsPage(page), label));
            let settings_widths = settings_tab_widths(self.settings_label_widths, self.width_dip);
            let (tabs, widths): (&[(HitTarget, &str)], &[f32]) = if self.show_settings {
                (&settings_tabs, &settings_widths)
            } else {
                (&audio_tabs, &[90.0, 90.0])
            };
            let mut rects = [D2D_RECT_F::default(); SettingsPage::TABS.len()];
            let mut right = TAB_LEFT;
            for (rect, width) in rects.iter_mut().zip(widths) {
                *rect = D2D_RECT_F { left: right, top: 11.0, right: right + width, bottom: 37.0 };
                right = rect.right;
            }
            // Segmented tab pill container on left
            let seg_rect = D2D_RECT_F {
                left: TAB_LEFT - 2.0,
                top: 9.0,
                right: right + 2.0,
                bottom: 39.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: seg_rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                b_surface,
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: seg_rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                b_border,
                1.0,
                None,
            );

            let selected = self.selected_tab();
            for (index, ((target, _), &rect)) in tabs.iter().zip(&rects).enumerate() {
                self.hitboxes.push(HitBox { rect, target: target.clone() });
                if self.hover_target == *target && index as f32 != selected {
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 4.5, radiusY: 4.5 }, b_hover);
                }
            }
            let position = self.anim.tab_pill_x.clamp(0.0, tabs.len() as f32 - 1.0);
            let from = rects[position.floor() as usize];
            let to = rects[position.ceil() as usize];
            let progress = position.fract();
            let pill = D2D_RECT_F {
                left: from.left + (to.left - from.left) * progress,
                right: from.right + (to.right - from.right) * progress,
                ..from
            };
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT {
                rect: pill, radiusX: 4.5, radiusY: 4.5,
            }, b_active);
            for (index, ((_, label), &rect)) in tabs.iter().zip(&rects).enumerate() {
                let highlighted = index == position.round() as usize;
                draw_text(rt, label, &self.font_tab, rect,
                    if highlighted { b_selection_text } else { b_sub });
            }

            if self.show_settings {
                let home = D2D_RECT_F {
                    left: self.width_dip - HOME_BUTTON_INSET,
                    top: 9.0,
                    right: self.width_dip - 84.0,
                    bottom: 39.0,
                };
                self.hitboxes.push(HitBox { rect: home, target: HitTarget::BtnHome });
                if self.hover_target == HitTarget::BtnHome {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: home, radiusX: 6.0, radiusY: 6.0 },
                        b_hover,
                    );
                }
                draw_home_icon(rt, (home.left + home.right) * 0.5, 24.0, b_text);
            } else {
                let btn_add = D2D_RECT_F {
                    left: self.width_dip - HOME_BUTTON_INSET,
                    top: 9.0,
                    right: self.width_dip - 84.0,
                    bottom: 39.0,
                };
                self.hitboxes.push(HitBox { rect: btn_add, target: HitTarget::BtnAddDevice });
                if self.show_add_device {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: btn_add, radiusX: 6.0, radiusY: 6.0 },
                        b_active,
                    );
                } else if self.hover_target == HitTarget::BtnAddDevice {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: btn_add, radiusX: 6.0, radiusY: 6.0 },
                        b_hover,
                    );
                }
                draw_add_icon(
                    rt,
                    (btn_add.left + btn_add.right) * 0.5,
                    (btn_add.top + btn_add.bottom) * 0.5,
                    if self.show_add_device { b_selection_text } else { b_text },
                );
            }

            // Right icon buttons for hidden devices and settings.
            let btn_eye = D2D_RECT_F {
                left: self.width_dip - 78.0,
                top: 9.0,
                right: self.width_dip - 48.0,
                bottom: 39.0,
            };
            let btn_gear = D2D_RECT_F {
                left: self.width_dip - 42.0,
                top: 9.0,
                right: self.width_dip - 12.0,
                bottom: 39.0,
            };

            self.hitboxes.push(HitBox {
                rect: btn_eye,
                target: HitTarget::BtnManageHidden,
            });
            self.hitboxes.push(HitBox {
                rect: btn_gear,
                target: HitTarget::BtnSettings,
            });

            // Eye button background
            let eye_active = !self.show_settings && !self.show_add_device && self.manage_hidden;
            if eye_active {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: btn_eye,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_active,
                );
            } else if self.hover_target == HitTarget::BtnManageHidden {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: btn_eye,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_hover,
                );
            }
            draw_eye_icon(
                rt,
                &self.eye_outline,
                (btn_eye.left + btn_eye.right) * 0.5,
                (btn_eye.top + btn_eye.bottom) * 0.5,
                false,
                if eye_active { b_selection_text } else { b_text },
            );
            if !cfg.hidden_devices.is_empty() && !eye_active {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: btn_eye.right - 5.5,
                            y: btn_eye.top + 5.5,
                        },
                        radiusX: 2.5,
                        radiusY: 2.5,
                    },
                    b_accent,
                );
            }

            // Gear button background
            if self.show_settings {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: btn_gear,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_active,
                );
            } else if self.hover_target == HitTarget::BtnSettings {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: btn_gear,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_hover,
                );
            }
            draw_gear_icon(
                rt,
                (btn_gear.left + btn_gear.right) * 0.5,
                (btn_gear.top + btn_gear.bottom) * 0.5,
                if self.show_settings {
                    b_selection_text
                } else {
                    b_text
                },
            );
        }
    }

    fn draw_add_device_page(&mut self, rt: &ID2D1RenderTarget, b: &PanelBrushes) {
        unsafe {
            let phase = self.anim.bt_phase;
            let scanning = self.bt_state.scanning;
            let radio = self.bt_state.radio;
            let bar_y = HEADER_H;

            // 1. Sub-header toolbar: Bluetooth emblem + title + filter chip + scan/stop button
            draw_bluetooth_icon(rt, 24.0, bar_y + 22.0, 0.95, &b.accent);
            let title = if radio == BtRadioStatus::Checking {
                "正在检测蓝牙…"
            } else if scanning {
                "正在扫描蓝牙…"
            } else {
                "添加蓝牙设备"
            };
            let scan_btn = D2D_RECT_F {
                left: self.width_dip - 80.0,
                top: bar_y + 10.0,
                right: self.width_dip - 14.0,
                bottom: bar_y + 34.0,
            };
            let filter_btn = D2D_RECT_F {
                left: scan_btn.left - 58.0,
                top: bar_y + 10.0,
                right: scan_btn.left - 6.0,
                bottom: bar_y + 34.0,
            };
            draw_text(
                rt,
                title,
                &self.font_title_bold,
                D2D_RECT_F {
                    left: 38.0,
                    top: bar_y + 4.0,
                    right: filter_btn.left - 6.0,
                    bottom: bar_y + 40.0,
                },
                &b.text,
            );

            // Audio-only / All filter pill
            self.hitboxes.push(HitBox {
                rect: filter_btn,
                target: HitTarget::BtToggleAudioFilter,
            });
            let filter_rounded = D2D1_ROUNDED_RECT {
                rect: filter_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            let filter_hovered = self.hover_target == HitTarget::BtToggleAudioFilter;
            rt.FillRoundedRectangle(
                &filter_rounded,
                if self.bt_audio_only {
                    &b.active
                } else if filter_hovered {
                    &b.hover
                } else {
                    &b.surface
                },
            );
            rt.DrawRoundedRectangle(&filter_rounded, &b.border, 1.0, None);
            draw_text(
                rt,
                if self.bt_audio_only { "仅音频" } else { "全部" },
                &self.font_sub_center,
                filter_btn,
                if self.bt_audio_only { &b.selection_text } else { &b.sub },
            );

            // Scan / Stop pill button
            self.hitboxes.push(HitBox {
                rect: scan_btn,
                target: HitTarget::BtRescan,
            });
            let scan_rounded = D2D1_ROUNDED_RECT {
                rect: scan_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            let scan_hovered = self.hover_target == HitTarget::BtRescan;
            rt.FillRoundedRectangle(
                &scan_rounded,
                if scan_hovered { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(
                &scan_rounded,
                if scanning { &b.accent } else { &b.border },
                1.0,
                None,
            );
            if scanning {
                draw_spinner(rt, scan_btn.left + 13.0, (scan_btn.top + scan_btn.bottom) * 0.5, 5.2, phase, &b.accent);
                draw_text(
                    rt,
                    "停止",
                    &self.font_sub_center,
                    D2D_RECT_F { left: scan_btn.left + 21.0, ..scan_btn },
                    &b.accent,
                );
            } else {
                draw_text(rt, "扫描", &self.font_sub_center, scan_btn, &b.text);
            }

            // 2. Animated Fluent indeterminate progress line / divider
            let prog_y = bar_y + 44.0;
            rt.DrawLine(
                D2D_POINT_2F { x: 14.0, y: prog_y },
                D2D_POINT_2F { x: self.width_dip - 14.0, y: prog_y },
                &b.divider,
                1.0,
                None,
            );
            if scanning || radio == BtRadioStatus::Checking {
                let track_l = 14.0;
                let track_r = self.width_dip - 14.0;
                let track_w = track_r - track_l;
                let t = (phase * 0.78) % 1.0;
                let eased = t * t * (3.0 - 2.0 * t);
                let comet_w = track_w * (0.20 + 0.16 * (t * std::f32::consts::PI).sin());
                let x0 = (track_l - comet_w * 0.4 + eased * (track_w + comet_w * 0.8)).clamp(track_l, track_r);
                let x1 = (x0 + comet_w).clamp(track_l, track_r);
                if x1 > x0 + 1.0 {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x0,
                                top: prog_y - 1.25,
                                right: x1,
                                bottom: prog_y + 1.25,
                            },
                            radiusX: 1.25,
                            radiusY: 1.25,
                        },
                        &b.accent,
                    );
                }
            }

            // 3. Main body area
            let body_top = prog_y + 6.0;
            let footer_y = HEADER_H + ADD_DEVICE_BODY_H - 44.0;
            let body_h = footer_y - body_top;
            let center_x = self.width_dip * 0.5;

            let filtered: Vec<BluetoothCandidate> = self
                .bt_state
                .devices
                .iter()
                .filter(|d| !self.bt_audio_only || d.is_audio)
                .cloned()
                .collect();

            if radio == BtRadioStatus::Checking {
                draw_radar_animation(rt, center_x, body_top + body_h * 0.36, phase, &self.theme, b);
                draw_text(
                    rt,
                    "正在检测蓝牙状态…",
                    &self.font_title,
                    D2D_RECT_F {
                        left: 20.0,
                        top: body_top + body_h * 0.62,
                        right: self.width_dip - 20.0,
                        bottom: body_top + body_h * 0.62 + 24.0,
                    },
                    &b.text,
                );
                draw_text(
                    rt,
                    "请稍候，马上开始搜索附近设备",
                    &self.font_sub_center,
                    D2D_RECT_F {
                        left: 20.0,
                        top: body_top + body_h * 0.62 + 24.0,
                        right: self.width_dip - 20.0,
                        bottom: body_top + body_h * 0.62 + 44.0,
                    },
                    &b.sub,
                );
            } else if radio == BtRadioStatus::Unavailable {
                let cy = body_top + body_h * 0.32;
                rt.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: center_x, y: cy }, radiusX: 24.0, radiusY: 24.0 },
                    &b.surface,
                );
                draw_bluetooth_off_icon(rt, center_x, cy, 1.35, &b.muted);
                draw_text(
                    rt,
                    "未检测到蓝牙适配器",
                    &self.font_tab,
                    D2D_RECT_F { left: 20.0, top: cy + 34.0, right: self.width_dip - 20.0, bottom: cy + 56.0 },
                    &b.text,
                );
                draw_text(
                    rt,
                    "请确认电脑已配备蓝牙模块或驱动已启用",
                    &self.font_sub_center,
                    D2D_RECT_F { left: 20.0, top: cy + 56.0, right: self.width_dip - 20.0, bottom: cy + 76.0 },
                    &b.sub,
                );
                let btn = D2D_RECT_F { left: center_x - 66.0, top: cy + 88.0, right: center_x + 66.0, bottom: cy + 118.0 };
                self.hitboxes.push(HitBox { rect: btn, target: HitTarget::BtOpenSettings });
                let rounded = D2D1_ROUNDED_RECT { rect: btn, radiusX: 6.0, radiusY: 6.0 };
                rt.FillRoundedRectangle(
                    &rounded,
                    if self.hover_target == HitTarget::BtOpenSettings { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&rounded, &b.border, 1.0, None);
                draw_text(rt, "打开系统蓝牙设置", &self.font_sub_center, btn, &b.text);
            } else if radio == BtRadioStatus::Off {
                let cy = body_top + body_h * 0.31;
                rt.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: center_x, y: cy }, radiusX: 24.0, radiusY: 24.0 },
                    &b.surface,
                );
                draw_bluetooth_off_icon(rt, center_x, cy, 1.35, &b.sub);
                draw_text(
                    rt,
                    "蓝牙当前已关闭",
                    &self.font_tab,
                    D2D_RECT_F { left: 20.0, top: cy + 34.0, right: self.width_dip - 20.0, bottom: cy + 56.0 },
                    &b.text,
                );
                draw_text(
                    rt,
                    "开启后即可扫描并添加附近的蓝牙耳机或音箱",
                    &self.font_sub_center,
                    D2D_RECT_F { left: 20.0, top: cy + 56.0, right: self.width_dip - 20.0, bottom: cy + 76.0 },
                    &b.sub,
                );
                let btn = D2D_RECT_F { left: center_x - 58.0, top: cy + 88.0, right: center_x + 58.0, bottom: cy + 118.0 };
                self.hitboxes.push(HitBox { rect: btn, target: HitTarget::BtEnableRadio });
                let rounded = D2D1_ROUNDED_RECT { rect: btn, radiusX: 6.0, radiusY: 6.0 };
                rt.FillRoundedRectangle(
                    &rounded,
                    if self.hover_target == HitTarget::BtEnableRadio { &b.hover } else { &b.active },
                );
                rt.DrawRoundedRectangle(&rounded, &b.accent, 1.0, None);
                draw_text(rt, "立即开启蓝牙", &self.font_sub_center, btn, &b.selection_text);
            } else if filtered.is_empty() {
                let cy = body_top + body_h * 0.35;
                if scanning {
                    draw_radar_animation(rt, center_x, cy, phase, &self.theme, b);
                    draw_text(
                        rt,
                        "正在搜索附近可连接的蓝牙设备…",
                        &self.font_tab,
                        D2D_RECT_F { left: 16.0, top: cy + 52.0, right: self.width_dip - 16.0, bottom: cy + 74.0 },
                        &b.text,
                    );
                    draw_text(
                        rt,
                        "请确保耳机 / 音箱已开机并处于配对模式",
                        &self.font_sub_center,
                        D2D_RECT_F { left: 16.0, top: cy + 74.0, right: self.width_dip - 16.0, bottom: cy + 94.0 },
                        &b.sub,
                    );
                } else {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: center_x, y: cy - 6.0 }, radiusX: 24.0, radiusY: 24.0 },
                        &b.surface,
                    );
                    draw_bluetooth_icon(rt, center_x, cy - 6.0, 1.35, &b.muted);
                    let empty_title = if self.bt_audio_only {
                        "未发现附近的蓝牙音频设备"
                    } else {
                        "未发现可添加的蓝牙设备"
                    };
                    draw_text(
                        rt,
                        empty_title,
                        &self.font_tab,
                        D2D_RECT_F { left: 16.0, top: cy + 28.0, right: self.width_dip - 16.0, bottom: cy + 50.0 },
                        &b.text,
                    );
                    let empty_sub = if self.bt_audio_only && !self.bt_state.devices.is_empty() {
                        "可点击上方「仅音频」切换为「全部」查看其他蓝牙设备"
                    } else {
                        "确认设备处于配对模式后点击重新扫描"
                    };
                    draw_text(
                        rt,
                        empty_sub,
                        &self.font_sub_center,
                        D2D_RECT_F { left: 16.0, top: cy + 50.0, right: self.width_dip - 16.0, bottom: cy + 70.0 },
                        &b.sub,
                    );
                    let btn = D2D_RECT_F { left: center_x - 52.0, top: cy + 82.0, right: center_x + 52.0, bottom: cy + 110.0 };
                    self.hitboxes.push(HitBox { rect: btn, target: HitTarget::BtRescan });
                    let rounded = D2D1_ROUNDED_RECT { rect: btn, radiusX: 6.0, radiusY: 6.0 };
                    rt.FillRoundedRectangle(
                        &rounded,
                        if self.hover_target == HitTarget::BtRescan { &b.hover } else { &b.surface },
                    );
                    rt.DrawRoundedRectangle(&rounded, &b.border, 1.0, None);
                    draw_text(rt, "重新扫描", &self.font_sub_center, btn, &b.text);
                }
            } else {
                let max_off = filtered.len().saturating_sub(BT_VISIBLE_ROWS);
                if self.bt_scroll_offset > max_off {
                    self.bt_scroll_offset = max_off;
                }
                let slice_end = (self.bt_scroll_offset + BT_VISIBLE_ROWS).min(filtered.len());
                let mut row_y = body_top + 2.0;

                for dev in &filtered[self.bt_scroll_offset..slice_end] {
                    let appear = self.anim.bt_row_appear.get(&dev.id).copied().unwrap_or(1.0);
                    let slide = (1.0 - appear) * 10.0;
                    let y = row_y + slide;
                    let row_rect = D2D_RECT_F {
                        left: 10.0,
                        top: y,
                        right: self.width_dip - 10.0,
                        bottom: y + BT_ROW_H,
                    };
                    let card_rounded = D2D1_ROUNDED_RECT {
                        rect: row_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let busy = matches!(
                        dev.action,
                        BtDeviceAction::Pairing | BtDeviceAction::Connecting | BtDeviceAction::Disconnecting
                    );
                    let action_target = if busy {
                        HitTarget::None
                    } else if dev.is_connected {
                        if dev.is_audio {
                            HitTarget::BtDisconnect(dev.id.clone())
                        } else {
                            HitTarget::None
                        }
                    } else if dev.is_paired {
                        HitTarget::BtConnect(dev.id.clone())
                    } else {
                        HitTarget::BtPair(dev.id.clone())
                    };
                    let hovered = action_target != HitTarget::None && self.hover_target == action_target;

                    if dev.is_connected {
                        rt.FillRoundedRectangle(&card_rounded, &b.active);
                        rt.DrawRoundedRectangle(&card_rounded, &b.border, 1.0, None);
                    } else if hovered {
                        rt.FillRoundedRectangle(&card_rounded, &b.hover);
                    } else {
                        rt.FillRoundedRectangle(&card_rounded, &b.surface);
                        rt.DrawRoundedRectangle(&card_rounded, &b.divider, 0.8, None);
                    }

                    // Left icon badge
                    let icon_box = D2D_RECT_F {
                        left: row_rect.left + 9.0,
                        top: y + 10.0,
                        right: row_rect.left + 43.0,
                        bottom: y + 44.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: icon_box, radiusX: 7.0, radiusY: 7.0 },
                        if dev.is_connected { &b.surface } else { &b.hover },
                    );
                    let icx = (icon_box.left + icon_box.right) * 0.5;
                    let icy = (icon_box.top + icon_box.bottom) * 0.5;
                    let icon_brush = if dev.is_connected { &b.selection_text } else { &b.text };
                    draw_bt_category_icon(rt, dev.category, icx, icy, icon_brush);

                    // Right action button
                    let act_btn = D2D_RECT_F {
                        left: row_rect.right - 66.0,
                        top: y + 14.0,
                        right: row_rect.right - 8.0,
                        bottom: y + 40.0,
                    };
                    let mut text_right = act_btn.left - 8.0;
                    if let Some(rssi) = dev.rssi {
                        draw_signal_bars(rt, act_btn.left - 8.0, y + BT_ROW_H * 0.5, rssi, &b.accent, &b.muted);
                        text_right = act_btn.left - 24.0;
                    }

                    // Title & status subtitle
                    let cat_label = dev.category.label();
                    let (sub_text, sub_brush) = match &dev.action {
                        BtDeviceAction::Pairing => ("正在配对…".to_string(), &b.selection_text),
                        BtDeviceAction::Connecting => (
                            if dev.is_audio { "正在连接音频…" } else { "正在连接…" }.to_string(),
                            &b.selection_text,
                        ),
                        BtDeviceAction::Disconnecting => ("正在断开…".to_string(), &b.selection_text),
                        BtDeviceAction::Error(err) => (err.clone(), &b.danger),
                        BtDeviceAction::Idle => {
                            if dev.is_connected {
                                (format!("已连接 · {cat_label}"), &b.selection_text)
                            } else if dev.is_paired {
                                (format!("已配对 · {cat_label}"), &b.sub)
                            } else {
                                (format!("{cat_label} · 可配对"), &b.sub)
                            }
                        }
                    };
                    draw_text(
                        rt,
                        &dev.name,
                        if dev.is_connected { &self.font_title_bold } else { &self.font_title },
                        D2D_RECT_F {
                            left: icon_box.right + 10.0,
                            top: y + 7.0,
                            right: text_right,
                            bottom: y + 27.0,
                        },
                        &b.text,
                    );
                    draw_text(
                        rt,
                        &sub_text,
                        &self.font_sub,
                        D2D_RECT_F {
                            left: icon_box.right + 10.0,
                            top: y + 27.0,
                            right: text_right,
                            bottom: y + 46.0,
                        },
                        sub_brush,
                    );

                    // Action pill button
                    let act_rounded = D2D1_ROUNDED_RECT {
                        rect: act_btn,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    if busy {
                        rt.FillRoundedRectangle(&act_rounded, &b.surface);
                        rt.DrawRoundedRectangle(&act_rounded, &b.accent, 1.1, None);
                        draw_spinner(
                            rt,
                            (act_btn.left + act_btn.right) * 0.5,
                            (act_btn.top + act_btn.bottom) * 0.5,
                            5.8,
                            phase,
                            &b.accent,
                        );
                    } else if dev.is_connected {
                        if dev.is_audio {
                            self.hitboxes.push(HitBox {
                                rect: act_btn,
                                target: action_target.clone(),
                            });
                            rt.FillRoundedRectangle(
                                &act_rounded,
                                if hovered { &b.hover } else { &b.surface },
                            );
                            rt.DrawRoundedRectangle(&act_rounded, &b.border, 1.0, None);
                            draw_text(
                                rt,
                                "断开",
                                &self.font_sub_center,
                                act_btn,
                                if hovered { &b.danger } else { &b.text },
                            );
                        } else {
                            rt.FillRoundedRectangle(&act_rounded, &b.surface);
                            rt.DrawRoundedRectangle(&act_rounded, &b.border, 1.0, None);
                            draw_text(rt, "已连接", &self.font_sub_center, act_btn, &b.selection_text);
                        }
                    } else {
                        self.hitboxes.push(HitBox {
                            rect: act_btn,
                            target: action_target.clone(),
                        });
                        rt.FillRoundedRectangle(
                            &act_rounded,
                            if hovered { &b.hover } else { &b.active },
                        );
                        rt.DrawRoundedRectangle(
                            &act_rounded,
                            if hovered { &b.accent } else { &b.border },
                            1.0,
                            None,
                        );
                        draw_text(
                            rt,
                            if dev.is_paired { "连接" } else { "添加" },
                            &self.font_sub_center,
                            act_btn,
                            &b.selection_text,
                        );
                    }

                    row_y += BT_ROW_H + BT_ROW_GAP;
                }

                // Right scroll pill when >4 Bluetooth devices
                if filtered.len() > BT_VISIBLE_ROWS {
                    let list_top = body_top + 2.0;
                    let list_h = BT_VISIBLE_ROWS as f32 * BT_ROW_H
                        + (BT_VISIBLE_ROWS - 1) as f32 * BT_ROW_GAP;
                    let ratio = BT_VISIBLE_ROWS as f32 / filtered.len() as f32;
                    let thumb_h = (list_h * ratio).max(24.0);
                    let frac = self.bt_scroll_offset as f32 / (filtered.len() - BT_VISIBLE_ROWS) as f32;
                    let thumb_y = list_top + frac * (list_h - thumb_h);
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: self.width_dip - 5.0,
                                top: thumb_y,
                                right: self.width_dip - 2.0,
                                bottom: thumb_y + thumb_h,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        &b.muted,
                    );
                }
            }

            // 4. Footer bar
            rt.DrawLine(
                D2D_POINT_2F { x: 14.0, y: footer_y },
                D2D_POINT_2F { x: self.width_dip - 14.0, y: footer_y },
                &b.divider,
                1.0,
                None,
            );
            let back_btn = D2D_RECT_F {
                left: self.width_dip - 62.0,
                top: footer_y + 8.0,
                right: self.width_dip - 14.0,
                bottom: footer_y + 34.0,
            };
            let sys_btn = D2D_RECT_F {
                left: back_btn.left - 74.0,
                top: footer_y + 8.0,
                right: back_btn.left - 6.0,
                bottom: footer_y + 34.0,
            };
            let (foot_text, foot_brush) = if let Some(err) = &self.bt_state.error_message {
                (err.clone(), &b.danger)
            } else if let Some(msg) = &self.bt_state.status_message {
                (msg.clone(), &b.selection_text)
            } else if scanning {
                (format!("扫描中 · 已发现 {} 个", filtered.len()), &b.sub)
            } else {
                (format!("共 {} 个可操作设备", filtered.len()), &b.sub)
            };
            draw_text(
                rt,
                &foot_text,
                &self.font_sub,
                D2D_RECT_F {
                    left: 14.0,
                    top: footer_y + 6.0,
                    right: sys_btn.left - 6.0,
                    bottom: footer_y + 36.0,
                },
                foot_brush,
            );

            self.hitboxes.push(HitBox { rect: sys_btn, target: HitTarget::BtOpenSettings });
            let sys_rounded = D2D1_ROUNDED_RECT { rect: sys_btn, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(
                &sys_rounded,
                if self.hover_target == HitTarget::BtOpenSettings { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(&sys_rounded, &b.border, 1.0, None);
            draw_text(rt, "系统蓝牙", &self.font_sub_center, sys_btn, &b.sub);

            self.hitboxes.push(HitBox { rect: back_btn, target: HitTarget::BtnHome });
            let back_rounded = D2D1_ROUNDED_RECT { rect: back_btn, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(
                &back_rounded,
                if self.hover_target == HitTarget::BtnHome { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(&back_rounded, &b.border, 1.0, None);
            draw_text(rt, "返回", &self.font_sub_center, back_btn, &b.text);
        }
    }

    fn draw_bt_pairing_modal(&mut self, rt: &ID2D1RenderTarget, b: &PanelBrushes) {
        let Some(prompt) = self.bt_state.pairing_prompt.clone() else {
            return;
        };
        let panel_rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.width_dip,
            bottom: self.displayed_height_dip,
        };
        self.hitboxes.push(HitBox {
            rect: panel_rect,
            target: HitTarget::None,
        });

        let card_h = match &prompt {
            BtPairingPrompt::ProvidePin { .. } => 232.0,
            BtPairingPrompt::ConfirmPinMatch { .. } => 206.0,
            BtPairingPrompt::DisplayPin { .. } => 202.0,
        };
        let card_top = ((self.displayed_height_dip - card_h) * 0.5).max(16.0);
        let card = D2D_RECT_F {
            left: 16.0,
            top: card_top,
            right: self.width_dip - 16.0,
            bottom: card_top + card_h,
        };

        unsafe {
            let scrim_alpha = if self.theme.is_dark { 0.50 } else { 0.28 };
            if let Ok(scrim) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, scrim_alpha), None) {
                rt.FillRectangle(&panel_rect, &scrim);
            }
            for (expand, alpha) in [(3.0f32, 0.09f32), (1.5f32, 0.14f32)] {
                if let Ok(shadow) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, alpha), None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card.left - expand,
                                top: card.top - expand + 1.5,
                                right: card.right + expand,
                                bottom: card.bottom + expand + 2.0,
                            },
                            radiusX: 10.0 + expand * 0.5,
                            radiusY: 10.0 + expand * 0.5,
                        },
                        &shadow,
                    );
                }
            }
            let card_rounded = D2D1_ROUNDED_RECT {
                rect: card,
                radiusX: 10.0,
                radiusY: 10.0,
            };
            if let Ok(card_bg) = rt.CreateSolidColorBrush(&self.theme.popup_surface, None) {
                rt.FillRoundedRectangle(&card_rounded, &card_bg);
            } else {
                rt.FillRoundedRectangle(&card_rounded, &b.surface);
            }
            rt.DrawRoundedRectangle(&card_rounded, &b.border, 1.0, None);

            let pad = 14.0;
            let (title, device_name, category) = match &prompt {
                BtPairingPrompt::ConfirmPinMatch { device_name, category, .. } => {
                    ("确认蓝牙配对码", device_name.as_str(), *category)
                }
                BtPairingPrompt::DisplayPin { device_name, category, .. } => {
                    ("请在设备上输入配对码", device_name.as_str(), *category)
                }
                BtPairingPrompt::ProvidePin { device_name, category } => {
                    ("输入蓝牙配对码", device_name.as_str(), *category)
                }
            };

            let icon_box = D2D_RECT_F {
                left: card.left + pad,
                top: card.top + 12.0,
                right: card.left + pad + 34.0,
                bottom: card.top + 46.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: icon_box, radiusX: 7.0, radiusY: 7.0 },
                &b.active,
            );
            draw_bt_category_icon(
                rt,
                category,
                (icon_box.left + icon_box.right) * 0.5,
                (icon_box.top + icon_box.bottom) * 0.5,
                &b.selection_text,
            );
            draw_text(
                rt,
                title,
                &self.font_title_bold,
                D2D_RECT_F {
                    left: icon_box.right + 10.0,
                    top: card.top + 10.0,
                    right: card.right - pad,
                    bottom: card.top + 29.0,
                },
                &b.text,
            );
            draw_text(
                rt,
                device_name,
                &self.font_sub,
                D2D_RECT_F {
                    left: icon_box.right + 10.0,
                    top: card.top + 29.0,
                    right: card.right - pad,
                    bottom: card.top + 46.0,
                },
                &b.sub,
            );

            let mut y = card.top + 56.0;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            y += 12.0;

            match &prompt {
                BtPairingPrompt::ConfirmPinMatch { pin, .. } => {
                    let pin_box = D2D_RECT_F {
                        left: card.left + pad,
                        top: y,
                        right: card.right - pad,
                        bottom: y + 44.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: pin_box, radiusX: 7.0, radiusY: 7.0 },
                        &b.active,
                    );
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: pin_box, radiusX: 7.0, radiusY: 7.0 },
                        &b.accent,
                        1.0,
                        None,
                    );
                    let spaced = format_pin_display(pin);
                    draw_text(rt, &spaced, &self.font_tab, pin_box, &b.selection_text);
                    y += 50.0;
                    draw_text(
                        rt,
                        "请核对对方设备上显示的配对码是否一致",
                        &self.font_sub_center,
                        D2D_RECT_F { left: card.left + pad, top: y, right: card.right - pad, bottom: y + 20.0 },
                        &b.sub,
                    );
                }
                BtPairingPrompt::DisplayPin { pin, .. } => {
                    let pin_box = D2D_RECT_F {
                        left: card.left + pad,
                        top: y,
                        right: card.right - pad,
                        bottom: y + 44.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: pin_box, radiusX: 7.0, radiusY: 7.0 },
                        &b.active,
                    );
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: pin_box, radiusX: 7.0, radiusY: 7.0 },
                        &b.accent,
                        1.0,
                        None,
                    );
                    let spaced = format_pin_display(pin);
                    draw_text(rt, &spaced, &self.font_tab, pin_box, &b.selection_text);
                    y += 52.0;
                    draw_spinner(rt, card.left + pad + 10.0, y + 9.0, 5.2, self.anim.bt_phase, &b.accent);
                    draw_text(
                        rt,
                        "请在目标设备上输入以上数字并按 Enter 键",
                        &self.font_sub,
                        D2D_RECT_F { left: card.left + pad + 22.0, top: y, right: card.right - pad, bottom: y + 18.0 },
                        &b.sub,
                    );
                }
                BtPairingPrompt::ProvidePin { .. } => {
                    let input_box = D2D_RECT_F {
                        left: card.left + pad,
                        top: y,
                        right: card.right - pad,
                        bottom: y + 36.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: input_box, radiusX: 6.0, radiusY: 6.0 },
                        &b.surface,
                    );
                    rt.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: input_box, radiusX: 6.0, radiusY: 6.0 },
                        &b.accent,
                        1.4,
                        None,
                    );
                    let caret_on = (self.anim.bt_phase * 2.0) as u32 % 2 == 0;
                    let (display, brush) = if self.bt_pin_input.is_empty() {
                        (
                            if caret_on { "| 键盘输入配对码…" } else { "  键盘输入配对码…" }.to_string(),
                            &b.muted,
                        )
                    } else {
                        (
                            if caret_on {
                                format!("{}|", self.bt_pin_input)
                            } else {
                                format!("{} ", self.bt_pin_input)
                            },
                            &b.text,
                        )
                    };
                    draw_text(rt, &display, &self.font_tab, input_box, brush);
                    y += 44.0;

                    draw_text(
                        rt,
                        "常用 PIN",
                        &self.font_sub,
                        D2D_RECT_F { left: card.left + pad, top: y, right: card.left + pad + 56.0, bottom: y + 24.0 },
                        &b.sub,
                    );
                    let mut px = card.left + pad + 58.0;
                    for preset in ["0000", "1234"] {
                        let pill = D2D_RECT_F { left: px, top: y, right: px + 46.0, bottom: y + 24.0 };
                        let target = HitTarget::BtPairingPresetPin(preset);
                        self.hitboxes.push(HitBox { rect: pill, target: target.clone() });
                        let rounded = D2D1_ROUNDED_RECT { rect: pill, radiusX: 4.5, radiusY: 4.5 };
                        rt.FillRoundedRectangle(
                            &rounded,
                            if self.hover_target == target { &b.hover } else { &b.surface },
                        );
                        rt.DrawRoundedRectangle(&rounded, &b.border, 1.0, None);
                        draw_text(rt, preset, &self.font_sub_center, pill, &b.text);
                        px += 52.0;
                    }
                    let clear_pill = D2D_RECT_F {
                        left: card.right - pad - 46.0,
                        top: y,
                        right: card.right - pad,
                        bottom: y + 24.0,
                    };
                    if !self.bt_pin_input.is_empty() {
                        self.hitboxes.push(HitBox { rect: clear_pill, target: HitTarget::BtPairingClearPin });
                    }
                    let clear_r = D2D1_ROUNDED_RECT { rect: clear_pill, radiusX: 4.5, radiusY: 4.5 };
                    rt.FillRoundedRectangle(
                        &clear_r,
                        if !self.bt_pin_input.is_empty() && self.hover_target == HitTarget::BtPairingClearPin {
                            &b.hover
                        } else {
                            &b.surface
                        },
                    );
                    rt.DrawRoundedRectangle(&clear_r, &b.border, 1.0, None);
                    draw_text(
                        rt,
                        "清空",
                        &self.font_sub_center,
                        clear_pill,
                        if self.bt_pin_input.is_empty() { &b.muted } else { &b.sub },
                    );
                    y += 30.0;
                    draw_text(
                        rt,
                        "直接用键盘输入数字 · Enter 确认 · Esc 取消",
                        &self.font_sub_center,
                        D2D_RECT_F { left: card.left + pad, top: y, right: card.right - pad, bottom: y + 18.0 },
                        &b.sub,
                    );
                }
            }

            let btn_bottom = card.bottom - 12.0;
            let btn_top = btn_bottom - 30.0;
            let foot_div_y = btn_top - 10.0;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y: foot_div_y },
                D2D_POINT_2F { x: card.right - pad, y: foot_div_y },
                &b.divider,
                1.0,
                None,
            );

            if matches!(prompt, BtPairingPrompt::DisplayPin { .. }) {
                let cancel_btn = D2D_RECT_F {
                    left: card.left + pad,
                    top: btn_top,
                    right: card.right - pad,
                    bottom: btn_bottom,
                };
                self.hitboxes.push(HitBox { rect: cancel_btn, target: HitTarget::BtPairingCancel });
                let r = D2D1_ROUNDED_RECT { rect: cancel_btn, radiusX: 5.5, radiusY: 5.5 };
                rt.FillRoundedRectangle(
                    &r,
                    if self.hover_target == HitTarget::BtPairingCancel { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&r, &b.border, 1.0, None);
                draw_text(rt, "关闭提示", &self.font_sub_center, cancel_btn, &b.text);
            } else {
                let btn_w = (card.right - card.left - pad * 2.0 - 8.0) * 0.5;
                let cancel_btn = D2D_RECT_F {
                    left: card.left + pad,
                    top: btn_top,
                    right: card.left + pad + btn_w,
                    bottom: btn_bottom,
                };
                let ok_btn = D2D_RECT_F {
                    left: cancel_btn.right + 8.0,
                    top: btn_top,
                    right: card.right - pad,
                    bottom: btn_bottom,
                };
                self.hitboxes.push(HitBox { rect: cancel_btn, target: HitTarget::BtPairingCancel });
                let cr = D2D1_ROUNDED_RECT { rect: cancel_btn, radiusX: 5.5, radiusY: 5.5 };
                rt.FillRoundedRectangle(
                    &cr,
                    if self.hover_target == HitTarget::BtPairingCancel { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&cr, &b.border, 1.0, None);
                draw_text(rt, "取消", &self.font_sub_center, cancel_btn, &b.text);

                let can_confirm = !matches!(prompt, BtPairingPrompt::ProvidePin { .. })
                    || !self.bt_pin_input.is_empty();
                if can_confirm {
                    self.hitboxes.push(HitBox { rect: ok_btn, target: HitTarget::BtPairingConfirm });
                }
                let okr = D2D1_ROUNDED_RECT { rect: ok_btn, radiusX: 5.5, radiusY: 5.5 };
                rt.FillRoundedRectangle(
                    &okr,
                    if !can_confirm {
                        &b.surface
                    } else if self.hover_target == HitTarget::BtPairingConfirm {
                        &b.hover
                    } else {
                        &b.active
                    },
                );
                rt.DrawRoundedRectangle(
                    &okr,
                    if can_confirm { &b.accent } else { &b.border },
                    1.0,
                    None,
                );
                draw_text(
                    rt,
                    "确认配对",
                    &self.font_sub_center,
                    ok_btn,
                    if can_confirm { &b.selection_text } else { &b.muted },
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_device_list(
        &mut self,
        rt: &ID2D1RenderTarget,
        devices: &[&AudioDevice],
        cfg: &AppConfig,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_active: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_muted: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_danger: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let mut y = HEADER_H;
            if self.manage_hidden {
                draw_text(
                    rt,
                    "隐藏管理：点击右侧眼睛图标隐藏或恢复设备",
                    &self.font_sub_center,
                    D2D_RECT_F {
                        left: 12.0,
                        top: y + 2.0,
                        right: self.width_dip - 12.0,
                        bottom: y + BANNER_H,
                    },
                    b_accent,
                );
                y += BANNER_H;
            }
            y += LIST_PAD_TOP;

            if devices.is_empty() {
                let msg = if self.active_tab == AudioTab::Playback {
                    "没有可显示的播放设备（可点右上角眼睛管理隐藏项）"
                } else {
                    "没有可显示的麦克风设备"
                };
                draw_text(
                    rt,
                    msg,
                    &self.font_sub_center,
                    D2D_RECT_F {
                        left: 16.0,
                        top: y,
                        right: self.width_dip - 16.0,
                        bottom: y + ROW_H,
                    },
                    b_sub,
                );
                return;
            }

            let slice_end = (self.scroll_offset + self.visible_device_rows).min(devices.len());

            // 1. Draw hover/keyboard backgrounds on rows first
            let mut row_y = y;
            for (local_i, dev) in devices[self.scroll_offset..slice_end].iter().enumerate() {
                let global_i = self.scroll_offset + local_i;
                let row_rect = D2D_RECT_F {
                    left: 10.0,
                    top: row_y,
                    right: self.width_dip - 10.0,
                    bottom: row_y + ROW_H,
                };
                let is_hovered = self.hover_target == HitTarget::DeviceRow(dev.id.clone());
                let is_kbd = self.selected_index == Some(global_i);
                if (is_hovered || is_kbd) && !dev.is_default {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: row_rect,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        b_hover,
                    );
                }
                row_y += ROW_H + ROW_GAP;
            }

            // 2. Draw smoothly sliding active device card + left Fluent accent pill!
            if let Some(ay) = self.anim.active_row_y {
                let active_rect = D2D_RECT_F {
                    left: 10.0,
                    top: ay,
                    right: self.width_dip - 10.0,
                    bottom: ay + ROW_H,
                };
                let active_hovered = devices[self.scroll_offset..slice_end]
                    .iter()
                    .any(|d| d.is_default && self.hover_target == HitTarget::DeviceRow(d.id.clone()));
                let active_card = D2D1_ROUNDED_RECT {
                    rect: active_rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                rt.FillRoundedRectangle(&active_card, b_active);
                if active_hovered {
                    b_hover.SetOpacity(0.45);
                    rt.FillRoundedRectangle(&active_card, b_hover);
                    b_hover.SetOpacity(1.0);
                }
                rt.DrawRoundedRectangle(
                    &active_card,
                    b_border,
                    1.0,
                    None,
                );
                // Smoothly gliding left accent pill
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: active_rect.left + 2.5,
                            top: active_rect.top + 13.0,
                            right: active_rect.left + 5.5,
                            bottom: active_rect.bottom - 13.0,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    },
                    b_accent,
                );
            }

            // 3. Draw row contents (icons, labels, checkmarks / hide toggles)
            for dev in devices[self.scroll_offset..slice_end].iter() {
                let row_rect = D2D_RECT_F {
                    left: 10.0,
                    top: y,
                    right: self.width_dip - 10.0,
                    bottom: y + ROW_H,
                };
                let is_hidden = cfg.is_hidden(&dev.id);

                self.hitboxes.push(HitBox {
                    rect: row_rect,
                    target: HitTarget::DeviceRow(dev.id.clone()),
                });

                let icon_brush = if is_hidden {
                    b_muted
                } else if dev.is_default {
                    b_accent
                } else {
                    b_text
                };
                draw_device_icon(rt, dev.kind, row_rect.left + 26.0, y + ROW_H * 0.5, icon_brush);

                let dev_hotkey = cfg.device_hotkey(&dev.id);
                let mut badge_rect: Option<(D2D_RECT_F, String, bool)> = None;
                let mut text_right = if self.manage_hidden {
                    row_rect.right - 44.0
                } else if dev.is_default {
                    row_rect.right - 34.0
                } else {
                    row_rect.right - 14.0
                };
                if !self.manage_hidden && dev_hotkey.is_valid() {
                    let compact = dev_hotkey.format_compact();
                    let measured = measure_text_width(&self.dwrite, &self.font_sub, &compact);
                    let badge_w = (measured + 12.0).clamp(30.0, 96.0);
                    let badge_right = if dev.is_default {
                        row_rect.right - 30.0
                    } else {
                        row_rect.right - 10.0
                    };
                    let badge_left = badge_right - badge_w;
                    let badge_top = y + (ROW_H - 20.0) * 0.5;
                    let rect = D2D_RECT_F {
                        left: badge_left,
                        top: badge_top,
                        right: badge_right,
                        bottom: badge_top + 20.0,
                    };
                    let unregistered = self.unregistered_device_hotkeys.contains(&dev.id);
                    text_right = badge_left - 8.0;
                    badge_rect = Some((rect, compact, unregistered));
                }
                let title_brush = if is_hidden { b_muted } else { b_text };
                let sub_brush = if is_hidden { b_muted } else { b_sub };

                let mut tags = Vec::new();
                if is_hidden {
                    tags.push("已隐藏");
                }
                if dev.is_default {
                    tags.push("默认");
                }
                if dev.is_default_comm {
                    tags.push("通信");
                }
                if !is_hidden && cfg.is_cycle_excluded(&dev.id) {
                    tags.push("跳过轮换");
                }
                let sub_text = match (tags.is_empty(), dev.subtitle.is_empty()) {
                    (true, true) => String::new(),
                    (true, false) => dev.subtitle.clone(),
                    (false, true) => tags.join(" · "),
                    (false, false) => format!("{} · {}", tags.join(" · "), dev.subtitle),
                };

                if sub_text.is_empty() {
                    draw_text(
                        rt,
                        &dev.name,
                        if dev.is_default {
                            &self.font_title_bold
                        } else {
                            &self.font_title
                        },
                        D2D_RECT_F {
                            left: row_rect.left + 48.0,
                            top: y + 4.0,
                            right: text_right,
                            bottom: y + ROW_H - 4.0,
                        },
                        title_brush,
                    );
                } else {
                    draw_text(
                        rt,
                        &dev.name,
                        if dev.is_default {
                            &self.font_title_bold
                        } else {
                            &self.font_title
                        },
                        D2D_RECT_F {
                            left: row_rect.left + 48.0,
                            top: y + 6.0,
                            right: text_right,
                            bottom: y + 26.0,
                        },
                        title_brush,
                    );
                    draw_text(
                        rt,
                        &sub_text,
                        &self.font_sub,
                        D2D_RECT_F {
                            left: row_rect.left + 48.0,
                            top: y + 26.0,
                            right: text_right,
                            bottom: y + 44.0,
                        },
                        sub_brush,
                    );
                }

                if self.manage_hidden {
                    let eye_btn = D2D_RECT_F {
                        left: row_rect.right - 36.0,
                        top: y + 10.0,
                        right: row_rect.right - 6.0,
                        bottom: y + ROW_H - 10.0,
                    };
                    let eye_target = HitTarget::DeviceHideToggle(dev.id.clone());
                    let eye_hovered = self.hover_target == eye_target;
                    self.hitboxes.push(HitBox {
                        rect: eye_btn,
                        target: eye_target,
                    });
                    if eye_hovered {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: eye_btn,
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            b_surface,
                        );
                    }
                    draw_eye_icon(
                        rt,
                        &self.eye_outline,
                        (eye_btn.left + eye_btn.right) * 0.5,
                        (eye_btn.top + eye_btn.bottom) * 0.5,
                        is_hidden,
                        if is_hidden { b_muted } else { b_accent },
                    );
                } else {
                    if let Some((rect, compact, unregistered)) = badge_rect {
                        let pill = D2D1_ROUNDED_RECT {
                            rect,
                            radiusX: 4.5,
                            radiusY: 4.5,
                        };
                        rt.FillRoundedRectangle(&pill, b_surface);
                        rt.DrawRoundedRectangle(
                            &pill,
                            if unregistered { b_danger } else { b_border },
                            1.0,
                            None,
                        );
                        draw_text(
                            rt,
                            &compact,
                            &self.font_sub_center,
                            rect,
                            if unregistered { b_danger } else { b_sub },
                        );
                    }
                    if dev.is_default {
                        draw_checkmark(rt, row_rect.right - 18.0, y + ROW_H * 0.5, b_accent);
                    }
                }

                y += ROW_H + ROW_GAP;
            }

            // Scroll indicator pill on right edge if overflowing
            if devices.len() > self.visible_device_rows {
                let list_top = HEADER_H
                    + if self.manage_hidden { BANNER_H } else { 0.0 }
                    + LIST_PAD_TOP;
                let list_h = self.visible_device_rows as f32 * ROW_H
                    + (self.visible_device_rows - 1) as f32 * ROW_GAP;
                let ratio = self.visible_device_rows as f32 / devices.len() as f32;
                let thumb_h = (list_h * ratio).max(24.0);
                let max_off = (devices.len() - self.visible_device_rows) as f32;
                let frac = self.scroll_offset as f32 / max_off;
                let thumb_y = list_top + frac * (list_h - thumb_h);
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: self.width_dip - 5.0,
                            top: thumb_y,
                            right: self.width_dip - 2.0,
                            bottom: thumb_y + thumb_h,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    },
                    b_muted,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_volume_bar(
        &mut self,
        rt: &ID2D1RenderTarget,
        volume: &VolumeState,
        b_divider: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_track: &ID2D1SolidColorBrush,
        b_thumb_outer: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let bottom = self.current_height_dip - self.mixer_height_dip();
            let top = bottom - VOLUME_H;
            let cy = top + VOLUME_H * 0.5;

            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y: top },
                D2D_POINT_2F {
                    x: self.width_dip,
                    y: top,
                },
                b_divider,
                1.0,
                None,
            );

            // Mute button
            let mute_rect = D2D_RECT_F {
                left: 12.0,
                top: cy - 16.0,
                right: 44.0,
                bottom: cy + 16.0,
            };
            self.hitboxes.push(HitBox {
                rect: mute_rect,
                target: HitTarget::MuteButton,
            });
            if self.hover_target == HitTarget::MuteButton {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: mute_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_hover,
                );
            }
            let mute_brush = if volume.muted || !volume.available {
                b_sub
            } else {
                b_text
            };
            draw_device_icon(rt, DeviceKind::Speaker, 28.0, cy, mute_brush);
            if volume.muted {
                rt.DrawLine(
                    D2D_POINT_2F { x: 20.0, y: cy + 8.0 },
                    D2D_POINT_2F { x: 36.0, y: cy - 8.0 },
                    b_accent,
                    1.8,
                    None,
                );
            }

            // Slider track + hit area
            let s_left = 54.0;
            let s_right = self.width_dip - 92.0;
            self.slider_rect = D2D_RECT_F {
                left: s_left,
                top: cy - 14.0,
                right: s_right,
                bottom: cy + 14.0,
            };
            self.hitboxes.push(HitBox {
                rect: self.slider_rect,
                target: HitTarget::VolumeSlider,
            });

            let level = if volume.available {
                self.drag_volume.unwrap_or(self.anim.vol_display).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let fill_x = s_left + (s_right - s_left) * level;

            // Background track
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: s_left,
                        top: cy - 2.0,
                        right: s_right,
                        bottom: cy + 2.0,
                    },
                    radiusX: 2.0,
                    radiusY: 2.0,
                },
                b_track,
            );
            // Smoothly animated active fill
            if fill_x > s_left + 1.0 {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: s_left,
                            top: cy - 2.0,
                            right: fill_x,
                            bottom: cy + 2.0,
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    if volume.muted { b_sub } else { b_accent },
                );
            }

            // Smoothly animated Win11 Fluent circular slider thumb
            let ht = self.anim.thumb_hover_t.clamp(0.0, 1.0);
            let dt = self.anim.thumb_drag_t.clamp(0.0, 1.0);
            let outer_r = 8.4 + 1.2 * ht;
            let inner_r = 5.0 + 1.4 * ht - 1.8 * dt;
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: outer_r,
                    radiusY: outer_r,
                },
                b_thumb_outer,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: fill_x, y: cy },
                    radiusX: inner_r.max(3.6),
                    radiusY: inner_r.max(3.6),
                },
                if volume.muted { b_sub } else { b_accent },
            );

            // Percentage text (follows smooth displayed level during motion)
            let pct_str = if !volume.available {
                "--".to_string()
            } else if volume.muted {
                "静音".to_string()
            } else {
                format!("{}%", (level * 100.0).round() as i32)
            };
            draw_text(
                rt,
                &pct_str,
                &self.font_pct,
                D2D_RECT_F {
                    left: s_right + 4.0,
                    top: top,
                    right: self.width_dip - 52.0,
                    bottom,
                },
                b_text,
            );
            let button = D2D_RECT_F { left: self.width_dip - 44.0, top: cy - 15.0, right: self.width_dip - 14.0, bottom: cy + 15.0 };
            self.hitboxes.push(HitBox { rect: button, target: HitTarget::ToggleMixer });
            if self.hover_target == HitTarget::ToggleMixer || self.mixer_open {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: button, radiusX: 6.0, radiusY: 6.0 }, b_hover);
            }
            draw_chevron(rt, self.width_dip - 29.0, cy, self.mixer_open, b_text);
        }
    }

    fn draw_mixer(&mut self, rt: &ID2D1RenderTarget, brushes: &PanelBrushes) {
        let layout = MixerLayout {
            top: self.current_height_dip - self.mixer_height_dip(),
            width: self.width_dip,
            rows: &self.mixer_rows,
            scroll: self.mixer_scroll,
            visible: self.mixer_visible_rows,
        };
        draw_mixer_contents(rt, brushes, &layout, [&self.font_title_bold, &self.font_title, &self.font_sub, &self.font_pct], &self.hover_target, &mut self.hitboxes);
    }

    /// Real-time live microphone peak meter bar for the Capture tab.
    #[allow(clippy::too_many_arguments)]
    fn draw_mic_meter_bar(
        &mut self,
        rt: &ID2D1RenderTarget,
        theme: &ThemeColors,
        volume: &VolumeState,
        b_divider: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let top = self.current_height_dip - VOLUME_H;
            let cy = top + VOLUME_H * 0.5;

            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y: top },
                D2D_POINT_2F {
                    x: self.width_dip,
                    y: top,
                },
                b_divider,
                1.0,
                None,
            );

            // Left clickable microphone mute button
            let mute_rect = D2D_RECT_F {
                left: 12.0,
                top: cy - 16.0,
                right: 44.0,
                bottom: cy + 16.0,
            };
            self.hitboxes.push(HitBox {
                rect: mute_rect,
                target: HitTarget::MuteButton,
            });
            if self.hover_target == HitTarget::MuteButton {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: mute_rect,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_hover,
                );
            }

            let Ok(b_meter_bg) = rt.CreateSolidColorBrush(&theme.meter_bg, None) else {
                return;
            };
            let Ok(b_meter_ok) = rt.CreateSolidColorBrush(&theme.meter_ok, None) else {
                return;
            };
            let Ok(b_meter_warn) = rt.CreateSolidColorBrush(&theme.meter_warn, None) else {
                return;
            };
            let Ok(b_meter_clip) = rt.CreateSolidColorBrush(&theme.meter_clip, None) else {
                return;
            };

            let mic_icon_brush = if volume.muted || !volume.available {
                b_sub
            } else if self.anim.mic_level > 0.04 {
                &b_meter_ok
            } else {
                b_text
            };
            draw_device_icon(rt, DeviceKind::Microphone, 28.0, cy, mic_icon_brush);
            if volume.muted {
                rt.DrawLine(
                    D2D_POINT_2F { x: 20.0, y: cy + 8.0 },
                    D2D_POINT_2F { x: 36.0, y: cy - 8.0 },
                    b_accent,
                    1.8,
                    None,
                );
            }

            // Center: 28-segment crisp Win11 real-time peak meter + Peak-Hold capsule
            let m_left = 54.0;
            let m_right = self.width_dip - 52.0;
            let total_w = m_right - m_left;
            const SEGMENTS: usize = 28;
            let gap = 2.6;
            let seg_w = (total_w - gap * (SEGMENTS - 1) as f32) / SEGMENTS as f32;

            let level = if volume.muted || !volume.available {
                0.0
            } else {
                self.anim.mic_level.clamp(0.0, 1.0)
            };
            let peak_hold = if volume.muted || !volume.available {
                0.0
            } else {
                self.anim.mic_peak_hold.clamp(0.0, 1.0)
            };

            let lit_float = level * SEGMENTS as f32;
            let peak_idx = if peak_hold > 0.02 {
                Some(((peak_hold * SEGMENTS as f32).ceil() as usize).clamp(1, SEGMENTS) - 1)
            } else {
                None
            };

            for i in 0..SEGMENTS {
                let x = m_left + i as f32 * (seg_w + gap);
                let frac = (i as f32 + 1.0) / SEGMENTS as f32;
                let is_lit = (i as f32) < lit_float;
                let is_peak = peak_idx == Some(i) && !is_lit;

                // Subtle height wave: lit bars stand slightly taller for organic feel
                let half_h = if is_lit || is_peak { 7.5 } else { 5.0 };
                let seg_rect = D2D_RECT_F {
                    left: x,
                    top: cy - half_h,
                    right: x + seg_w,
                    bottom: cy + half_h,
                };

                let brush = if is_lit || is_peak {
                    if frac > 0.86 {
                        &b_meter_clip
                    } else if frac > 0.64 {
                        &b_meter_warn
                    } else {
                        &b_meter_ok
                    }
                } else {
                    &b_meter_bg
                };

                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: seg_rect,
                        radiusX: 1.8,
                        radiusY: 1.8,
                    },
                    brush,
                );
            }

            // Right label: live percentage or "静音"
            let label = if !volume.available {
                "--".to_string()
            } else if volume.muted {
                "静音".to_string()
            } else {
                format!("{}%", (level * 100.0).round() as i32)
            };
            draw_text(
                rt,
                &label,
                &self.font_pct,
                D2D_RECT_F {
                    left: m_right + 4.0,
                    top: top,
                    right: self.width_dip - 14.0,
                    bottom: self.current_height_dip,
                },
                if volume.muted { b_sub } else { b_text },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings(
        &mut self,
        rt: &ID2D1RenderTarget,
        theme: &ThemeColors,
        cfg: &AppConfig,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_divider: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_active: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_selection_text: &ID2D1SolidColorBrush,
        b_danger: &ID2D1SolidColorBrush,
    ) {
        if self.settings_page == SettingsPage::Hotkeys {
            let mut y = HEADER_H + 10.0;
            for action in HotkeyAction::ALL {
                let label = if self.unregistered_hotkeys.contains(&action) {
                    format!("{}（注册失败）", action.label())
                } else {
                    action.label().to_owned()
                };
                self.draw_hotkey_row(
                    rt, y, &label, &cfg.hotkey(action),
                    self.recording_hotkey == Some(HotkeyTarget::Action(action)), HitTarget::SettingHotkey(action),
                    b_surface, b_hover, b_border, b_text, b_accent,
                );
                y += HOTKEY_ROW_H;
            }
            self.draw_toggle_row(rt, theme, y, "全屏自动兼容", "以防止在全屏时快捷键失效，",
                f32::from(cfg.fullscreen_hotkeys), HitTarget::ToggleFullscreenHotkeys, b_hover, b_text, b_sub);
            draw_text(rt, "退出全屏后，直接切到原来的音频路由", &self.font_sub,
                D2D_RECT_F { left: 18.0, right: self.width_dip - 18.0, top: y + 39.0, bottom: y + 57.0 },
                b_sub);
            y += 64.0;

            unsafe {
                rt.DrawLine(
                    D2D_POINT_2F { x: 14.0, y },
                    D2D_POINT_2F { x: self.width_dip - 14.0, y },
                    b_divider,
                    1.0,
                    None,
                );
                y += 10.0;

                // Global scope excluding blacklist
                let count = cfg.hotkey_blacklist.len();
                let row_sub = if count == 0 {
                    "全部程序生效 · 暂未添加黑名单".to_string()
                } else {
                    format!("已排除 {count} 个黑名单程序 · 前台时让出快捷键")
                };
                let btn = D2D_RECT_F {
                    left: self.width_dip - 104.0,
                    top: y + 6.0,
                    right: self.width_dip - 14.0,
                    bottom: y + 34.0,
                };
                draw_text(
                    rt,
                    "全部范围（排除黑名单）",
                    &self.font_title,
                    D2D_RECT_F { left: 18.0, top: y + 1.0, right: btn.left - 8.0, bottom: y + 21.0 },
                    b_text,
                );
                draw_text(
                    rt,
                    &row_sub,
                    &self.font_sub,
                    D2D_RECT_F { left: 18.0, top: y + 21.0, right: btn.left - 8.0, bottom: y + 39.0 },
                    b_sub,
                );
                self.hitboxes.push(HitBox { rect: btn, target: HitTarget::OpenAppFilterModal });
                let br = D2D1_ROUNDED_RECT { rect: btn, radiusX: 5.0, radiusY: 5.0 };
                let btn_fill = if self.hover_target == HitTarget::OpenAppFilterModal {
                    b_hover
                } else if count > 0 {
                    b_active
                } else {
                    b_surface
                };
                rt.FillRoundedRectangle(&br, btn_fill);
                rt.DrawRoundedRectangle(&br, b_border, 1.0, None);
                draw_text(
                    rt,
                    "管理黑名单",
                    &self.font_sub_center,
                    btn,
                    if count > 0 { b_selection_text } else { b_text },
                );
                y += 46.0;
            }
            self.draw_settings_footer(rt, y, b_surface, b_hover, b_border, b_divider, b_sub, b_accent, b_danger);
            return;
        }

        if self.settings_page == SettingsPage::Appearance {
            self.draw_appearance_settings(
                rt, theme, cfg, b_surface, b_hover, b_border, b_divider,
                b_text, b_sub, b_active, b_accent, b_selection_text, b_danger,
            );
            return;
        }

        let mut y = HEADER_H + 10.0;

        // Toggle 1: Sync Communications
        self.draw_toggle_row(
            rt,
            theme,
            y,
            "同步切换默认通信设备",
            "语音/会议软件跟随切换",
            self.anim.toggle_sync_t,
            HitTarget::SettingSyncComm,
            b_hover,
            b_text,
            b_sub,
        );
        y += 46.0;

        // Toggle 2: Skip unavailable endpoints in hotkey cycle
        self.draw_toggle_row(
            rt,
            theme,
            y,
            "轮换时跳过不可用设备",
            "自动跳过断开插孔或无法播放的端点",
            self.anim.toggle_skip_unavail_t,
            HitTarget::SettingSkipUnavailable,
            b_hover,
            b_text,
            b_sub,
        );
        y += 46.0;

        // Toggle 2: Autostart
        self.draw_toggle_row(
            rt,
            theme,
            y,
            "开机自动启动",
            "登录 Windows 时静默驻留托盘",
            self.anim.toggle_auto_t,
            HitTarget::SettingAutostart,
            b_hover,
            b_text,
            b_sub,
        );
        y += 46.0;

        // Toggle 3: Corner OSD
        self.draw_toggle_row(
            rt,
            theme,
            y,
            "设备切换提示",
            "轮换时弹出 · 停留时间",
            self.anim.toggle_osd_t,
            HitTarget::SettingShowOsd,
            b_hover,
            b_text,
            b_sub,
        );
        self.draw_popup_duration(rt, y, cfg, PopupKind::Device, b_surface, b_hover, b_border, b_text, b_sub);
        y += 50.0;

        if self.supports_tray_pin {
            self.draw_toggle_row(
                rt,
                theme,
                y,
                "固定到任务栏托盘",
                "图标始终显示在任务栏可见区",
                self.anim.toggle_pin_t,
                HitTarget::SettingPinTray,
                b_hover,
                b_text,
                b_sub,
            );
        } else {
            self.draw_setting_button(
                rt, y + 3.0, "任务栏托盘图标", "打开 Windows 设置", HitTarget::OpenTraySettings,
                b_surface, b_hover, b_border, b_text, b_accent, false,
            );
        }
        y += 50.0;

        self.draw_toggle_row(
            rt,
            theme,
            y,
            "音量浮窗",
            "快捷键弹出 · 停留时间",
            self.anim.toggle_volume_osd_t,
            HitTarget::SettingShowVolumeOsd,
            b_hover,
            b_text,
            b_sub,
        );
        self.draw_popup_duration(rt, y, cfg, PopupKind::Volume, b_surface, b_hover, b_border, b_text, b_sub);
        y += 46.0;

        self.draw_aligned_setting_button(
            rt,
            y,
            "音量浮窗位置",
            "预览并拖动",
            HitTarget::SettingMoveVolumeOsd,
            b_surface,
            b_hover,
            b_border,
            b_text,
        );
        y += VOLUME_SETTINGS_H - 46.0;

        self.draw_settings_footer(rt, y, b_surface, b_hover, b_border, b_divider, b_sub, b_accent, b_danger);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_appearance_settings(
        &mut self,
        rt: &ID2D1RenderTarget,
        theme: &ThemeColors,
        cfg: &AppConfig,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_divider: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_active: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_selection_text: &ID2D1SolidColorBrush,
        b_danger: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let mut y = HEADER_H + 10.0;

            // 1. Theme 3-mode selector: 跟随系统 | 浅色 | 深色
            draw_text(
                rt,
                "外观主题",
                &self.font_title,
                D2D_RECT_F {
                    left: 18.0,
                    top: y + 1.0,
                    right: 118.0,
                    bottom: y + 35.0,
                },
                b_text,
            );

            let seg_box = D2D_RECT_F {
                left: 120.0,
                top: y + 3.0,
                right: self.width_dip - 14.0,
                bottom: y + 33.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: seg_box, radiusX: 6.0, radiusY: 6.0 },
                b_surface,
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: seg_box, radiusX: 6.0, radiusY: 6.0 },
                b_border,
                1.0,
                None,
            );

            let inner_l = seg_box.left + 2.0;
            let inner_w = (seg_box.right - seg_box.left - 4.0) / 3.0;
            let targets = [
                (HitTarget::ThemeSystem, "跟随系统"),
                (HitTarget::ThemeLight, "浅色"),
                (HitTarget::ThemeDark, "深色"),
            ];
            for (i, (tgt, _)) in targets.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: inner_l + i as f32 * inner_w,
                    top: seg_box.top + 2.0,
                    right: inner_l + (i + 1) as f32 * inner_w,
                    bottom: seg_box.bottom - 2.0,
                };
                if self.hover_target == *tgt && cfg.theme_mode.index() != i {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: r, radiusX: 4.5, radiusY: 4.5 },
                        b_hover,
                    );
                }
                self.hitboxes.push(HitBox { rect: r, target: tgt.clone() });
            }
            let pill_x = inner_l + self.anim.theme_pill_x.clamp(0.0, 2.0) * inner_w;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill_x,
                        top: seg_box.top + 2.0,
                        right: pill_x + inner_w,
                        bottom: seg_box.bottom - 2.0,
                    },
                    radiusX: 4.5,
                    radiusY: 4.5,
                },
                b_active,
            );
            let active_idx = self.anim.theme_pill_x.round() as usize;
            for (i, (_, label)) in targets.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: inner_l + i as f32 * inner_w,
                    top: seg_box.top + 2.0,
                    right: inner_l + (i + 1) as f32 * inner_w,
                    bottom: seg_box.bottom - 2.0,
                };
                draw_text(
                    rt,
                    label,
                    &self.font_sub_center,
                    r,
                    if i == active_idx { b_selection_text } else { b_sub },
                );
            }

            // 2. Background material row is rendered at MATERIAL_ROW_Y (= HEADER_H + 50) at the end
            // so its dropdown menu floats above the controls below.
            y += 84.0;
            if self.supports_materials && cfg.background_material == BackgroundMaterial::Acrylic {
                let pct = cfg.acrylic_transparency.min(100);
                let frac = pct as f32 / 100.0;
                draw_text(
                    rt,
                    "背景透明度",
                    &self.font_title,
                    D2D_RECT_F { left: 18.0, top: y, right: 118.0, bottom: y + 32.0 },
                    b_text,
                );
                let track = D2D_RECT_F {
                    left: 124.0,
                    top: y + 14.0,
                    right: self.width_dip - 56.0,
                    bottom: y + 18.0,
                };
                self.acrylic_rect = track;
                self.hitboxes.push(HitBox {
                    rect: D2D_RECT_F {
                        left: track.left - 6.0,
                        top: y + 2.0,
                        right: track.right + 6.0,
                        bottom: y + 30.0,
                    },
                    target: HitTarget::AcrylicTransparencySlider,
                });
                if let Ok(track_brush) = rt.CreateSolidColorBrush(&theme.slider_track, None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: track, radiusX: 2.0, radiusY: 2.0 },
                        &track_brush,
                    );
                }
                let thumb_x = track.left + frac * (track.right - track.left);
                let thumb_y = (track.top + track.bottom) * 0.5;
                if thumb_x > track.left + 1.0 {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { right: thumb_x, ..track },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        b_accent,
                    );
                }
                let active_thumb = self.drag_acrylic || self.hover_target == HitTarget::AcrylicTransparencySlider;
                let outer_r = if active_thumb { 7.5 } else { 6.8 };
                let inner_r = if self.drag_acrylic { 4.2 } else if active_thumb { 4.8 } else { 4.3 };
                if let Ok(outer_b) = rt.CreateSolidColorBrush(&theme.slider_thumb_outer, None) {
                    rt.FillEllipse(
                        &D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: thumb_y }, radiusX: outer_r, radiusY: outer_r },
                        &outer_b,
                    );
                }
                rt.DrawEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: thumb_y }, radiusX: outer_r, radiusY: outer_r },
                    b_border,
                    1.0,
                    None,
                );
                rt.FillEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: thumb_y }, radiusX: inner_r, radiusY: inner_r },
                    b_accent,
                );
                draw_text(
                    rt,
                    &format!("{pct}%"),
                    &self.font_pct,
                    D2D_RECT_F { left: self.width_dip - 52.0, top: y, right: self.width_dip - 14.0, bottom: y + 32.0 },
                    b_sub,
                );
                y += ACRYLIC_TRANSPARENCY_ROW_H;
            }
            rt.DrawLine(
                D2D_POINT_2F { x: 14.0, y },
                D2D_POINT_2F { x: self.width_dip - 14.0, y },
                b_divider,
                1.0,
                None,
            );
            y += 8.0;

            // 3. Theme accent color mode: 跟随系统 | 自定义
            draw_text(
                rt,
                "主题颜色",
                &self.font_title,
                D2D_RECT_F { left: 18.0, top: y + 1.0, right: 118.0, bottom: y + 35.0 },
                b_text,
            );
            let mode_box = D2D_RECT_F {
                left: 120.0,
                top: y + 3.0,
                right: self.width_dip - 14.0,
                bottom: y + 33.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: mode_box, radiusX: 6.0, radiusY: 6.0 },
                b_surface,
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: mode_box, radiusX: 6.0, radiusY: 6.0 },
                b_border,
                1.0,
                None,
            );
            let m_l = mode_box.left + 2.0;
            let m_w = (mode_box.right - mode_box.left - 4.0) * 0.5;
            let accent_modes = [
                (HitTarget::AccentModeSystem, "跟随系统"),
                (HitTarget::AccentModeCustom, "自定义"),
            ];
            for (i, (tgt, _)) in accent_modes.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: m_l + i as f32 * m_w,
                    top: mode_box.top + 2.0,
                    right: m_l + (i + 1) as f32 * m_w,
                    bottom: mode_box.bottom - 2.0,
                };
                if self.hover_target == *tgt && cfg.accent_color_mode.index() != i {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: r, radiusX: 4.5, radiusY: 4.5 },
                        b_hover,
                    );
                }
                self.hitboxes.push(HitBox { rect: r, target: tgt.clone() });
            }
            let apill_x = m_l + self.anim.accent_mode_pill_x.clamp(0.0, 1.0) * m_w;
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: apill_x,
                        top: mode_box.top + 2.0,
                        right: apill_x + m_w,
                        bottom: mode_box.bottom - 2.0,
                    },
                    radiusX: 4.5,
                    radiusY: 4.5,
                },
                b_active,
            );
            let amode_idx = self.anim.accent_mode_pill_x.round() as usize;
            for (i, (_, label)) in accent_modes.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: m_l + i as f32 * m_w,
                    top: mode_box.top + 2.0,
                    right: m_l + (i + 1) as f32 * m_w,
                    bottom: mode_box.bottom - 2.0,
                };
                draw_text(
                    rt,
                    label,
                    &self.font_sub_center,
                    r,
                    if i == amode_idx { b_selection_text } else { b_sub },
                );
            }
            y += 38.0;

            // 4. Current color caption + hex preview badge
            let active_rgb = theme.accent_rgb;
            let hex_label = format!("#{:06X}", active_rgb);
            let caption = if cfg.accent_color_mode == AccentColorMode::System {
                "系统主题色（点选下方即可自定义）"
            } else {
                "自定义主题色（点选色块或拖滑块）"
            };
            draw_text(
                rt,
                caption,
                &self.font_sub,
                D2D_RECT_F { left: 18.0, top: y, right: self.width_dip - 92.0, bottom: y + 18.0 },
                b_sub,
            );
            let dot = D2D_RECT_F {
                left: self.width_dip - 88.0,
                top: y + 3.5,
                right: self.width_dip - 77.0,
                bottom: y + 14.5,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: dot, radiusX: 3.0, radiusY: 3.0 },
                b_accent,
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: dot, radiusX: 3.0, radiusY: 3.0 },
                b_border,
                1.0,
                None,
            );
            draw_text(
                rt,
                &hex_label,
                &self.font_pct,
                D2D_RECT_F { left: self.width_dip - 75.0, top: y, right: self.width_dip - 14.0, bottom: y + 18.0 },
                b_sub,
            );
            y += 22.0;

            // 5. 2x8 Windows 11 color preset swatch grid
            let cols = 8usize;
            let sw_gap = 6.0;
            let grid_l = 18.0;
            let grid_r = self.width_dip - 16.0;
            let sw_w = ((grid_r - grid_l) - sw_gap * (cols as f32 - 1.0)) / cols as f32;
            let sw_h = 24.0;
            for (idx, &rgb) in PRESET_ACCENT_COLORS.iter().enumerate() {
                let row = idx / cols;
                let col = idx % cols;
                let left = grid_l + col as f32 * (sw_w + sw_gap);
                let top = y + row as f32 * (sw_h + sw_gap);
                let rect = D2D_RECT_F { left, top, right: left + sw_w, bottom: top + sw_h };
                let target = HitTarget::AccentSwatch(rgb);
                let hovered = self.hover_target == target;
                let selected = cfg.accent_color_mode == AccentColorMode::Custom
                    && (cfg.custom_accent_rgb & 0x00FF_FFFF) == rgb;
                self.hitboxes.push(HitBox { rect, target });

                let (r, g, b) = rgb_parts(rgb);
                if let Ok(sw_brush) = rt.CreateSolidColorBrush(&rgba(r, g, b, 1.0), None) {
                    let rounded = D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 };
                    rt.FillRoundedRectangle(&rounded, &sw_brush);
                    if selected {
                        let inner = D2D_RECT_F {
                            left: rect.left + 2.0,
                            top: rect.top + 2.0,
                            right: rect.right - 2.0,
                            bottom: rect.bottom - 2.0,
                        };
                        if let Ok(ring) = rt.CreateSolidColorBrush(&rgba(255, 255, 255, 0.92), None) {
                            rt.DrawRoundedRectangle(
                                &D2D1_ROUNDED_RECT { rect: inner, radiusX: 3.5, radiusY: 3.5 },
                                &ring,
                                1.6,
                                None,
                            );
                        }
                        rt.DrawRoundedRectangle(&rounded, b_text, 1.2, None);
                    } else if hovered {
                        rt.DrawRoundedRectangle(&rounded, b_text, 1.4, None);
                    } else {
                        rt.DrawRoundedRectangle(&rounded, b_border, 0.8, None);
                    }
                }
            }
            y += sw_h * 2.0 + sw_gap + 10.0;

            // 6. Live custom color sliders (Hue & Lightness)
            let slider_rgb = if cfg.accent_color_mode == AccentColorMode::Custom {
                cfg.custom_accent_rgb
            } else {
                active_rgb
            };
            let (cur_h, cur_s, cur_l) = rgb_to_hsl(slider_rgb);
            let display_h = if cur_s < 0.05 { self.custom_hue } else { cur_h };

            // Hue rainbow bar
            let track_l = 58.0;
            let track_r = self.width_dip - 16.0;
            draw_text(
                rt,
                "色相",
                &self.font_sub,
                D2D_RECT_F { left: 18.0, top: y, right: 54.0, bottom: y + 22.0 },
                b_sub,
            );
            let hue_track = D2D_RECT_F { left: track_l, top: y + 6.0, right: track_r, bottom: y + 16.0 };
            self.hue_rect = hue_track;
            self.hitboxes.push(HitBox {
                rect: D2D_RECT_F { left: track_l - 4.0, top: y, right: track_r + 4.0, bottom: y + 22.0 },
                target: HitTarget::AccentHueSlider,
            });
            let segs = 36usize;
            let seg_w = (hue_track.right - hue_track.left) / segs as f32;
            for i in 0..segs {
                let h = (i as f32 + 0.5) / segs as f32 * 360.0;
                let (r, g, b) = rgb_parts(hsl_to_rgb(h, 0.85, 0.52));
                if let Ok(sb) = rt.CreateSolidColorBrush(&rgba(r, g, b, 1.0), None) {
                    let sr = D2D_RECT_F {
                        left: hue_track.left + i as f32 * seg_w,
                        top: hue_track.top,
                        right: (hue_track.left + (i + 1) as f32 * seg_w + 0.6).min(hue_track.right),
                        bottom: hue_track.bottom,
                    };
                    rt.FillRectangle(&sr, &sb);
                }
            }
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: hue_track, radiusX: 3.0, radiusY: 3.0 },
                b_border,
                1.0,
                None,
            );
            let hx = hue_track.left + (display_h / 360.0).clamp(0.0, 1.0) * (hue_track.right - hue_track.left);
            let hy = (hue_track.top + hue_track.bottom) * 0.5;
            if let Ok(white_b) = rt.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: hx, y: hy }, radiusX: 7.0, radiusY: 7.0 }, &white_b);
            }
            rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: hx, y: hy }, radiusX: 7.0, radiusY: 7.0 }, b_border, 1.0, None);
            let (hr, hg, hb) = rgb_parts(hsl_to_rgb(display_h, 0.85, 0.50));
            if let Ok(hb_brush) = rt.CreateSolidColorBrush(&rgba(hr, hg, hb, 1.0), None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: hx, y: hy }, radiusX: 4.5, radiusY: 4.5 }, &hb_brush);
            }
            y += 26.0;

            // Lightness bar
            draw_text(
                rt,
                "明度",
                &self.font_sub,
                D2D_RECT_F { left: 18.0, top: y, right: 54.0, bottom: y + 22.0 },
                b_sub,
            );
            let light_track = D2D_RECT_F { left: track_l, top: y + 6.0, right: track_r, bottom: y + 16.0 };
            self.light_rect = light_track;
            self.hitboxes.push(HitBox {
                rect: D2D_RECT_F { left: track_l - 4.0, top: y, right: track_r + 4.0, bottom: y + 22.0 },
                target: HitTarget::AccentLightSlider,
            });
            let l_segs = 24usize;
            let l_seg_w = (light_track.right - light_track.left) / l_segs as f32;
            let l_sat = if cur_s < 0.15 { 0.75 } else { cur_s };
            for i in 0..l_segs {
                let l = 0.22 + (i as f32 + 0.5) / l_segs as f32 * 0.56;
                let (r, g, b) = rgb_parts(hsl_to_rgb(display_h, l_sat, l));
                if let Ok(sb) = rt.CreateSolidColorBrush(&rgba(r, g, b, 1.0), None) {
                    let sr = D2D_RECT_F {
                        left: light_track.left + i as f32 * l_seg_w,
                        top: light_track.top,
                        right: (light_track.left + (i + 1) as f32 * l_seg_w + 0.6).min(light_track.right),
                        bottom: light_track.bottom,
                    };
                    rt.FillRectangle(&sr, &sb);
                }
            }
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: light_track, radiusX: 3.0, radiusY: 3.0 },
                b_border,
                1.0,
                None,
            );
            let lt = ((cur_l - 0.22) / 0.56).clamp(0.0, 1.0);
            let lx = light_track.left + lt * (light_track.right - light_track.left);
            let ly = (light_track.top + light_track.bottom) * 0.5;
            if let Ok(white_b) = rt.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) {
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: lx, y: ly }, radiusX: 7.0, radiusY: 7.0 }, &white_b);
            }
            rt.DrawEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: lx, y: ly }, radiusX: 7.0, radiusY: 7.0 }, b_border, 1.0, None);
            rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: lx, y: ly }, radiusX: 4.5, radiusY: 4.5 }, b_accent);
            y += 28.0;

            // 7. Surface tint toggle
            self.draw_toggle_row(
                rt,
                theme,
                y,
                "主题色渲染界面背景",
                "整体背景与卡片柔和融入主题色",
                self.anim.toggle_tint_t,
                HitTarget::SettingTintSurface,
                b_hover,
                b_text,
                b_sub,
            );
            y += 46.0;

            rt.DrawLine(
                D2D_POINT_2F { x: 14.0, y },
                D2D_POINT_2F { x: self.width_dip - 14.0, y },
                b_divider,
                1.0,
                None,
            );
            y += 4.0;

            // 8. Font size stepper
            draw_text(rt, "字体大小", &self.font_title, D2D_RECT_F {
                left: 18.0, top: y, right: 156.0, bottom: y + 40.0,
            }, b_text);
            let font_percent = cfg.font_percent.clamp(MIN_FONT_PERCENT, MAX_FONT_PERCENT);
            let text = format!("{font_percent}%");
            self.draw_stepper(rt, y, &text, [
                (font_percent > MIN_FONT_PERCENT, HitTarget::FontSize(false)),
                (font_percent < MAX_FONT_PERCENT, HitTarget::FontSize(true)),
            ], b_surface, b_hover, b_border, b_text, b_sub);
            y += FONT_SETTINGS_H;

            self.draw_settings_footer(rt, y, b_surface, b_hover, b_border, b_divider, b_sub, b_accent, b_danger);
            self.draw_material_picker(rt, cfg.background_material, b_surface, b_hover, b_border, b_text, b_accent);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_popup_duration(
        &mut self,
        rt: &ID2D1RenderTarget,
        y: f32,
        cfg: &AppConfig,
        kind: PopupKind,
        surface: &ID2D1SolidColorBrush,
        hover: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
        text: &ID2D1SolidColorBrush,
        sub: &ID2D1SolidColorBrush,
    ) {
        let duration = cfg.popup_hold_ms(kind);
        self.draw_stepper(rt, y, &format!("{:.1} 秒", f64::from(duration) / 1000.0), [
            (PopupKind::step(duration, false) != duration, HitTarget::PopupDuration(kind, false)),
            (PopupKind::step(duration, true) != duration, HitTarget::PopupDuration(kind, true)),
        ], surface, hover, border, text, sub);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_stepper(&mut self, rt: &ID2D1RenderTarget, y: f32, value: &str, buttons: [(bool, HitTarget); 2],
        surface: &ID2D1SolidColorBrush, hover: &ID2D1SolidColorBrush, border: &ID2D1SolidColorBrush,
        text: &ID2D1SolidColorBrush, sub: &ID2D1SolidColorBrush,
    ) {
        let rect = D2D_RECT_F { left: self.width_dip - 183.0, top: y + 7.0, right: self.width_dip - 71.0, bottom: y + 35.0 };
        self.hitboxes.push(HitBox { rect, target: HitTarget::None });
        let rounded = D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 };
        unsafe {
            rt.FillRoundedRectangle(&rounded, surface);
            rt.DrawRoundedRectangle(&rounded, border, 1.0, None);
            for ((enabled, target), (left, symbol)) in buttons.into_iter().zip([(rect.left, "−"), (rect.right - 27.0, "+")]) {
                let button = D2D_RECT_F { left, right: left + 27.0, ..rect };
                if enabled {
                    if self.hover_target == target {
                        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: button, ..rounded }, hover);
                    }
                    self.hitboxes.push(HitBox { rect: button, target });
                }
                draw_text(rt, symbol, &self.font_tab, button, if enabled { text } else { sub });
            }
            draw_text(rt, value, &self.font_sub_center,
                D2D_RECT_F { left: rect.left + 27.0, right: rect.right - 27.0, ..rect }, text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_settings_footer(
        &mut self,
        rt: &ID2D1RenderTarget,
        mut y: f32,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_divider: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        b_danger: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            rt.DrawLine(
                D2D_POINT_2F { x: 14.0, y },
                D2D_POINT_2F {
                    x: self.width_dip - 14.0,
                    y,
                },
                b_divider,
                1.0,
                None,
            );
            y += 12.0;

            let (hint, hint_brush) = if let Some(error) = self.hotkey_error {
                (error, b_danger)
            } else if self.recording_hotkey.is_some() {
                ("组合键或 F1–F24 · 退格清除 · Esc 取消", b_accent)
            } else if self.settings_page == SettingsPage::Hotkeys && self.hotkey_registration_failed {
                ("兼容模式启动失败，当前使用系统快捷键", b_danger)
            } else if self.settings_page == SettingsPage::Hotkeys {
                ("点击录制 · 右键设备可设专属快捷键", b_sub)
            } else {
                ("中键点击托盘可一键轮换", b_sub)
            };
            draw_text(
                rt,
                hint,
                &self.font_sub,
                D2D_RECT_F {
                    left: 14.0,
                    top: y,
                    right: self.width_dip - 94.0,
                    bottom: y + 32.0,
                },
                hint_brush,
            );

            let exit_rect = D2D_RECT_F {
                left: self.width_dip - 88.0,
                top: y + 2.0,
                right: self.width_dip - 14.0,
                bottom: y + 30.0,
            };
            self.hitboxes.push(HitBox {
                rect: exit_rect,
                target: HitTarget::SettingExitApp,
            });
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: exit_rect,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                if self.hover_target == HitTarget::SettingExitApp {
                    b_hover
                } else {
                    b_surface
                },
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: exit_rect,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                b_border,
                1.0,
                None,
            );
            draw_text(rt, "退出程序", &self.font_tab, exit_rect, b_danger);
        }
    }

    fn draw_project_settings(&mut self, rt: &ID2D1RenderTarget, cfg: &AppConfig, b: &PanelBrushes) {
        let right = self.width_dip - 18.0;
        let text = |label: &str, y, font, brush| {
            draw_text(rt, label, font, D2D_RECT_F { left: 18.0, top: y, right, bottom: y + 25.0 }, brush);
        };
        if self.settings_page == SettingsPage::About {
            text("QuickAudioSwitcher", HEADER_H + 12.0, &self.font_title_bold, &b.text);
            text(&format!("版本 {} · Windows x64", updater::VERSION), HEADER_H + 38.0, &self.font_sub, &b.sub);
            text(&format!("作者 {}", updater::AUTHOR), HEADER_H + 61.0, &self.font_title, &b.text);
            self.draw_project_button(rt, b, HEADER_H + 94.0, "项目主页", "打开 GitHub", HitTarget::OpenProject);
            self.draw_project_button(rt, b, HEADER_H + 139.0, "发布记录", "查看 Releases", HitTarget::OpenReleases);
            return;
        }

        let theme = self.theme;
        self.draw_toggle_row(rt, &theme, HEADER_H + 9.0, "自动检查更新", "启用后在后台定期检查", f32::from(cfg.auto_check_updates),
            HitTarget::AutoCheckUpdates, &b.hover, &b.text, &b.sub);
        self.draw_toggle_row(rt, &theme, HEADER_H + 55.0, "自动下载更新包", "发现新版本后下载到本机", f32::from(cfg.auto_download_updates),
            HitTarget::AutoDownloadUpdates, &b.hover, &b.text, &b.sub);
        text(&format!("当前版本 {}", updater::VERSION), HEADER_H + 104.0, &self.font_sub, &b.sub);
        text(&self.update_status.text(), HEADER_H + 128.0, &self.font_title, &b.text);

        let mut btn_y = HEADER_H + 159.0;
        if let Some(update) = self.update_status.update_info().filter(|u| !u.notes.is_empty()) {
            let card = D2D_RECT_F {
                left: 14.0,
                top: HEADER_H + 156.0,
                right: self.width_dip - 14.0,
                bottom: HEADER_H + 268.0,
            };
            unsafe {
                let card_r = D2D1_ROUNDED_RECT { rect: card, radiusX: 7.0, radiusY: 7.0 };
                rt.FillRoundedRectangle(&card_r, &b.surface);
                rt.DrawRoundedRectangle(&card_r, &b.border, 1.0, None);
            }
            draw_text(
                rt,
                &format!("更新说明（{}）", update.tag),
                &self.font_sub,
                D2D_RECT_F {
                    left: card.left + 10.0,
                    top: card.top + 5.0,
                    right: card.right - 10.0,
                    bottom: card.top + 22.0,
                },
                &b.accent,
            );
            draw_text(
                rt,
                &update.notes,
                &self.font_notes,
                D2D_RECT_F {
                    left: card.left + 10.0,
                    top: card.top + 23.0,
                    right: card.right - 10.0,
                    bottom: card.bottom - 7.0,
                },
                &b.sub,
            );
            btn_y = HEADER_H + 279.0;
        }

        if self.update_status.install_package().is_some() {
            self.draw_project_button(rt, b, btn_y, "安装更新", "安装并重启", HitTarget::InstallUpdate);
        } else if !self.update_status.busy() {
            self.draw_project_button(rt, b, btn_y, "手动检查", "检查更新", HitTarget::CheckForUpdates);
        }
        let (label, button, target) = if self.update_status.install_package().is_some() {
            ("本机更新包", "打开下载目录", HitTarget::OpenUpdateFolder)
        } else if self.update_status.can_download() {
            ("新版本", "下载更新包", HitTarget::DownloadUpdate)
        } else {
            ("更新来源", "查看 Releases", HitTarget::OpenReleases)
        };
        self.draw_project_button(rt, b, btn_y + 45.0, label, button, target);
    }

    fn draw_project_button(&mut self, rt: &ID2D1RenderTarget, brushes: &PanelBrushes, y: f32, label: &str, button: &str, target: HitTarget) {
        self.draw_setting_button(rt, y, label, button, target, &brushes.surface, &brushes.hover,
            &brushes.border, &brushes.text, &brushes.accent, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_material_picker(
        &mut self,
        rt: &ID2D1RenderTarget,
        selected: BackgroundMaterial,
        surface: &ID2D1SolidColorBrush,
        hover: &ID2D1SolidColorBrush,
        border: &ID2D1SolidColorBrush,
        text: &ID2D1SolidColorBrush,
        accent: &ID2D1SolidColorBrush,
    ) {
        let button = D2D_RECT_F {
            left: 120.0, top: MATERIAL_ROW_Y + 3.0,
            right: self.width_dip - 14.0, bottom: MATERIAL_ROW_Y + 33.0,
        };
        if !self.supports_materials {
            draw_text(rt, "背景材质", &self.font_title, D2D_RECT_F {
                left: 18.0, right: 118.0, top: button.top, bottom: button.bottom,
            }, text);
            draw_text(rt, "纯色（当前系统支持）", &self.font_title, button, text);
            return;
        }
        let rounded = D2D1_ROUNDED_RECT { rect: button, radiusX: 6.0, radiusY: 6.0 };
        self.hitboxes.push(HitBox { rect: button, target: HitTarget::MaterialPicker });
        draw_text(rt, "背景材质", &self.font_title, D2D_RECT_F {
            left: 18.0, right: 118.0, top: button.top, bottom: button.bottom,
        }, text);
        unsafe {
            let focused = self.material_menu_open || self.hover_target == HitTarget::MaterialPicker;
            rt.FillRoundedRectangle(&rounded, if focused { hover } else { surface });
            rt.DrawRoundedRectangle(&rounded, border, 1.0, None);
            let cx = button.right - 15.0;
            let cy = (button.top + button.bottom) * 0.5;
            rt.DrawLine(D2D_POINT_2F { x: cx - 3.5, y: cy - 1.5 }, D2D_POINT_2F { x: cx, y: cy + 2.0 }, text, 1.25, None);
            rt.DrawLine(D2D_POINT_2F { x: cx, y: cy + 2.0 }, D2D_POINT_2F { x: cx + 3.5, y: cy - 1.5 }, text, 1.25, None);
        }
        draw_text(rt, selected.label(), &self.font_title, D2D_RECT_F {
            left: button.left + 11.0, right: button.right - 29.0, ..button
        }, text);

        if !self.material_menu_open {
            return;
        }
        let row_height = 32.0;
        let menu = D2D_RECT_F {
            top: button.bottom + 4.0,
            bottom: button.bottom + 12.0 + BackgroundMaterial::OPTIONS.len() as f32 * row_height,
            ..button
        };
        let rounded = D2D1_ROUNDED_RECT { rect: menu, radiusX: 8.0, radiusY: 8.0 };
        // Cover the settings controls underneath, including the gaps between options.
        self.hitboxes.push(HitBox { rect: menu, target: HitTarget::None });
        unsafe {
            let Ok(menu_surface) = rt.CreateSolidColorBrush(&self.theme.popup_surface, None) else {
                return;
            };
            rt.FillRoundedRectangle(&rounded, &menu_surface);
            rt.DrawRoundedRectangle(&rounded, border, 1.0, None);
        }
        for (index, material) in BackgroundMaterial::OPTIONS.into_iter().enumerate() {
            let top = menu.top + 4.0 + index as f32 * row_height;
            let row = D2D_RECT_F { left: menu.left + 4.0, right: menu.right - 4.0, top, bottom: top + row_height };
            let target = HitTarget::MaterialChoice(material);
            if self.hover_target == target {
                unsafe {
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: row, radiusX: 5.0, radiusY: 5.0 }, hover);
                }
            }
            self.hitboxes.push(HitBox { rect: row, target });
            if material == selected {
                draw_checkmark(rt, row.left + 12.0, top + row_height * 0.5, accent);
            }
            draw_text(rt, material.label(), &self.font_title, D2D_RECT_F { left: row.left + 25.0, ..row }, text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_toggle_row(
        &mut self,
        rt: &ID2D1RenderTarget,
        theme: &ThemeColors,
        y: f32,
        title: &str,
        sub: &str,
        t: f32,
        target: HitTarget,
        b_hover: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_sub: &ID2D1SolidColorBrush,
    ) {
        unsafe {
            let row = D2D_RECT_F {
                left: 10.0,
                top: y,
                right: self.width_dip - 10.0,
                bottom: y + 42.0,
            };
            if self.hover_target == target {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    b_hover,
                );
            }
            self.hitboxes.push(HitBox { rect: row, target });

            draw_text(
                rt,
                title,
                &self.font_title,
                D2D_RECT_F {
                    left: 18.0,
                    top: y + 3.0,
                    right: row.right - 56.0,
                    bottom: y + 22.0,
                },
                b_text,
            );
            draw_text(
                rt,
                sub,
                &self.font_sub,
                D2D_RECT_F {
                    left: 18.0,
                    top: y + 22.0,
                    right: row.right - 56.0,
                    bottom: y + 38.0,
                },
                b_sub,
            );

            // Smoothly interpolated Win11 Fluent Toggle Switch (40x20)
            let t = t.clamp(0.0, 1.0);
            let sw = D2D_RECT_F {
                left: row.right - 48.0,
                top: y + 11.0,
                right: row.right - 8.0,
                bottom: y + 31.0,
            };

            let bg_col = lerp_color(theme.toggle_off_bg, theme.accent, t);
            let border_col = lerp_color(theme.toggle_off_border, theme.accent, t);
            let knob_col = lerp_color(theme.toggle_off_border, theme.accent_text, t);

            if let (Ok(b_bg), Ok(b_bd), Ok(b_kn)) = (
                rt.CreateSolidColorBrush(&bg_col, None),
                rt.CreateSolidColorBrush(&border_col, None),
                rt.CreateSolidColorBrush(&knob_col, None),
            ) {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: sw,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    &b_bg,
                );
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: sw,
                        radiusX: 10.0,
                        radiusY: 10.0,
                    },
                    &b_bd,
                    1.2,
                    None,
                );
                let knob_x = (sw.left + 10.0) + t * 20.0;
                let knob_r = 5.5 + 0.5 * t;
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: knob_x,
                            y: (sw.top + sw.bottom) * 0.5,
                        },
                        radiusX: knob_r,
                        radiusY: knob_r,
                    },
                    &b_kn,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hotkey_row(
        &mut self,
        rt: &ID2D1RenderTarget,
        y: f32,
        label: &str,
        hotkey: &HotkeySpec,
        recording: bool,
        target: HitTarget,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
    ) {
        let display = if recording {
            match self.hotkey_preview {
                Some(spec) if spec.is_valid() => spec.format_keys(),
                Some(spec) => format!("{} + …", spec.format_keys()),
                None => "按下组合键…".to_string(),
            }
        } else {
            hotkey.format_display()
        };
        self.draw_setting_button(rt, y, label, &display, target, b_surface, b_hover, b_border, b_text, b_accent, recording);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_aligned_setting_button(
        &mut self,
        rt: &ID2D1RenderTarget,
        y: f32,
        label: &str,
        display: &str,
        target: HitTarget,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
    ) {
        let btn = D2D_RECT_F {
            left: self.width_dip - 183.0,
            top: y + 7.0,
            right: self.width_dip - 71.0,
            bottom: y + 35.0,
        };
        let hovered = self.hover_target == target;
        self.hitboxes.push(HitBox { rect: btn, target });
        unsafe {
            draw_text(
                rt,
                label,
                &self.font_title,
                D2D_RECT_F {
                    left: 18.0,
                    top: y,
                    right: btn.left - 8.0,
                    bottom: y + 40.0,
                },
                b_text,
            );
            let rounded = D2D1_ROUNDED_RECT {
                rect: btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            rt.FillRoundedRectangle(&rounded, if hovered { b_hover } else { b_surface });
            rt.DrawRoundedRectangle(&rounded, b_border, 1.0, None);
            draw_text(rt, display, &self.font_sub_center, btn, b_text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_setting_button(
        &mut self,
        rt: &ID2D1RenderTarget,
        y: f32,
        label: &str,
        display: &str,
        target: HitTarget,
        b_surface: &ID2D1SolidColorBrush,
        b_hover: &ID2D1SolidColorBrush,
        b_border: &ID2D1SolidColorBrush,
        b_text: &ID2D1SolidColorBrush,
        b_accent: &ID2D1SolidColorBrush,
        recording: bool,
    ) {
        unsafe {
            draw_text(
                rt,
                label,
                &self.font_title,
                D2D_RECT_F {
                    left: 18.0,
                    top: y,
                    right: self.width_dip - 148.0,
                    bottom: y + 36.0,
                },
                b_text,
            );

            let btn = D2D_RECT_F {
                left: self.width_dip - 146.0,
                top: y + 3.0,
                right: self.width_dip - 14.0,
                bottom: y + 33.0,
            };
            let hovered = self.hover_target == target;
            self.hitboxes.push(HitBox { rect: btn, target });

            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: btn,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                if hovered { b_hover } else { b_surface },
            );
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: btn,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                if recording { b_accent } else { b_border },
                if recording { 1.6 } else { 1.0 },
                None,
            );

            draw_text(
                rt,
                display,
                &self.font_sub_center,
                btn,
                if recording { b_accent } else { b_text },
            );
        }
    }

    fn draw_device_popup(
        &mut self,
        rt: &ID2D1RenderTarget,
        cfg: &AppConfig,
        b: &PanelBrushes,
    ) {
        let Some(details) = self.device_popup.clone() else {
            return;
        };
        let panel_rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.width_dip,
            bottom: self.displayed_height_dip,
        };
        self.hitboxes.push(HitBox {
            rect: panel_rect,
            target: HitTarget::DevicePopupBackdrop,
        });

        let card_h = DEVICE_POPUP_CARD_H.min((self.displayed_height_dip - 16.0).max(260.0));
        let card_top = ((self.displayed_height_dip - card_h) * 0.5).max(8.0);
        let card = D2D_RECT_F {
            left: 12.0,
            top: card_top,
            right: self.width_dip - 12.0,
            bottom: card_top + card_h,
        };
        // Absorb clicks on dead space inside the card so they don't dismiss via backdrop.
        self.hitboxes.push(HitBox {
            rect: card,
            target: HitTarget::None,
        });

        unsafe {
            let scrim_alpha = if self.theme.is_dark { 0.44 } else { 0.24 };
            if let Ok(scrim) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, scrim_alpha), None) {
                rt.FillRectangle(&panel_rect, &scrim);
            }

            // Subtle Fluent elevation shadow around the modal card
            for (expand, alpha) in [(3.0f32, 0.08f32), (1.5f32, 0.12f32)] {
                if let Ok(shadow) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, alpha), None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card.left - expand,
                                top: card.top - expand + 1.5,
                                right: card.right + expand,
                                bottom: card.bottom + expand + 2.0,
                            },
                            radiusX: 10.0 + expand * 0.6,
                            radiusY: 10.0 + expand * 0.6,
                        },
                        &shadow,
                    );
                }
            }

            let card_rounded = D2D1_ROUNDED_RECT {
                rect: card,
                radiusX: 10.0,
                radiusY: 10.0,
            };
            if let Ok(card_bg) = rt.CreateSolidColorBrush(&self.theme.popup_surface, None) {
                rt.FillRoundedRectangle(&card_rounded, &card_bg);
            } else {
                rt.FillRoundedRectangle(&card_rounded, &b.surface);
            }
            rt.DrawRoundedRectangle(&card_rounded, &b.border, 1.0, None);

            // 1. Header: icon badge + primary title + subtitle + close X
            let pad = 14.0;
            let header_h = 54.0;
            let icon_box = D2D_RECT_F {
                left: card.left + pad,
                top: card.top + 9.0,
                right: card.left + pad + 36.0,
                bottom: card.top + 45.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: icon_box,
                    radiusX: 8.0,
                    radiusY: 8.0,
                },
                if details.is_default { &b.active } else { &b.surface },
            );
            draw_device_icon(
                rt,
                details.kind,
                (icon_box.left + icon_box.right) * 0.5,
                (icon_box.top + icon_box.bottom) * 0.5,
                if details.is_default { &b.accent } else { &b.text },
            );

            let close_rect = D2D_RECT_F {
                left: card.right - pad - 26.0,
                top: card.top + 13.0,
                right: card.right - pad,
                bottom: card.top + 39.0,
            };
            self.hitboxes.push(HitBox {
                rect: close_rect,
                target: HitTarget::DevicePopupClose,
            });
            if self.hover_target == HitTarget::DevicePopupClose {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: close_rect,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    &b.hover,
                );
            }
            let cx = (close_rect.left + close_rect.right) * 0.5;
            let cy = (close_rect.top + close_rect.bottom) * 0.5;
            rt.DrawLine(
                D2D_POINT_2F { x: cx - 4.2, y: cy - 4.2 },
                D2D_POINT_2F { x: cx + 4.2, y: cy + 4.2 },
                &b.sub,
                1.4,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F { x: cx + 4.2, y: cy - 4.2 },
                D2D_POINT_2F { x: cx - 4.2, y: cy + 4.2 },
                &b.sub,
                1.4,
                None,
            );

            let tab_label = match details.tab {
                AudioTab::Playback => "播放设备",
                AudioTab::Capture => "麦克风",
            };
            let title_text = if !details.subtitle.is_empty() {
                details.subtitle.as_str()
            } else {
                details.name.as_str()
            };
            let subtitle_text = if !details.subtitle.is_empty() {
                format!("{} · {}", details.name, tab_label)
            } else {
                tab_label.to_string()
            };
            draw_text(
                rt,
                title_text,
                &self.font_title_bold,
                D2D_RECT_F {
                    left: icon_box.right + 10.0,
                    top: card.top + 8.0,
                    right: close_rect.left - 6.0,
                    bottom: card.top + 28.0,
                },
                &b.text,
            );
            draw_text(
                rt,
                &subtitle_text,
                &self.font_sub,
                D2D_RECT_F {
                    left: icon_box.right + 10.0,
                    top: card.top + 28.0,
                    right: close_rect.left - 6.0,
                    bottom: card.top + 46.0,
                },
                &b.sub,
            );

            let mut y = card.top + header_h;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            y += 8.0;

            // 2. Device info key-value rows
            let mut status_parts = Vec::new();
            if details.is_default {
                status_parts.push("默认设备");
            }
            if details.is_default_comm {
                status_parts.push("默认通信");
            }
            if status_parts.is_empty() {
                status_parts.push("就绪");
            }
            if cfg.is_hidden(&details.id) {
                status_parts.push("已隐藏");
            }
            if cfg.is_cycle_excluded(&details.id) {
                status_parts.push("跳过轮换");
            }
            let status_text = status_parts.join(" · ");
            let type_text = format!("{} · {}", details.kind.label(), tab_label);
            let vol_text = match details.volume_percent {
                Some(v) if details.muted => format!("{v}%（已静音）"),
                Some(v) => format!("{v}%"),
                None => "—".to_string(),
            };
            let fmt_text = details.format_summary.as_deref().unwrap_or("—");

            let info_rows = [
                ("完整名称", details.friendly_name.as_str()),
                ("设备类型", type_text.as_str()),
                ("当前状态", status_text.as_str()),
                ("当前音量", vol_text.as_str()),
                ("音频格式", fmt_text),
            ];
            let label_w = 62.0;
            let info_row_h = 22.0;
            for (label, value) in info_rows {
                draw_text(
                    rt,
                    label,
                    &self.font_sub,
                    D2D_RECT_F {
                        left: card.left + pad,
                        top: y,
                        right: card.left + pad + label_w,
                        bottom: y + info_row_h,
                    },
                    &b.sub,
                );
                draw_text(
                    rt,
                    value,
                    &self.font_sub,
                    D2D_RECT_F {
                        left: card.left + pad + label_w + 6.0,
                        top: y,
                        right: card.right - pad,
                        bottom: y + info_row_h,
                    },
                    &b.text,
                );
                y += info_row_h;
            }

            y += 6.0;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            y += 6.0;

            // 2.5 Participate in hotkey cycling toggle
            let in_cycle = !cfg.is_cycle_excluded(&details.id);
            let cycle_row = D2D_RECT_F {
                left: card.left + pad - 4.0,
                top: y,
                right: card.right - pad + 4.0,
                bottom: y + 36.0,
            };
            let cycle_target = HitTarget::DevicePopupToggleCycle(details.id.clone());
            if self.hover_target == cycle_target {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: cycle_row,
                        radiusX: 6.0,
                        radiusY: 6.0,
                    },
                    &b.hover,
                );
            }
            self.hitboxes.push(HitBox {
                rect: cycle_row,
                target: cycle_target,
            });
            draw_text(
                rt,
                "参与快捷键轮换",
                &self.font_title,
                D2D_RECT_F {
                    left: card.left + pad,
                    top: y + 1.0,
                    right: card.right - pad - 48.0,
                    bottom: y + 19.0,
                },
                &b.text,
            );
            draw_text(
                rt,
                if in_cycle {
                    "按轮换快捷键时会切到此设备"
                } else {
                    "轮换时自动跳过 · 仍可手动点选"
                },
                &self.font_sub,
                D2D_RECT_F {
                    left: card.left + pad,
                    top: y + 19.0,
                    right: card.right - pad - 48.0,
                    bottom: y + 35.0,
                },
                &b.sub,
            );
            let sw = D2D_RECT_F {
                left: card.right - pad - 40.0,
                top: y + 8.0,
                right: card.right - pad,
                bottom: y + 28.0,
            };
            let t = if in_cycle { 1.0f32 } else { 0.0f32 };
            let bg_col = lerp_color(self.theme.toggle_off_bg, self.theme.accent, t);
            let bd_col = lerp_color(self.theme.toggle_off_border, self.theme.accent, t);
            let kn_col = lerp_color(self.theme.toggle_off_border, self.theme.accent_text, t);
            if let (Ok(b_bg), Ok(b_bd), Ok(b_kn)) = (
                rt.CreateSolidColorBrush(&bg_col, None),
                rt.CreateSolidColorBrush(&bd_col, None),
                rt.CreateSolidColorBrush(&kn_col, None),
            ) {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sw, radiusX: 10.0, radiusY: 10.0 },
                    &b_bg,
                );
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sw, radiusX: 10.0, radiusY: 10.0 },
                    &b_bd,
                    1.2,
                    None,
                );
                let knob_x = (sw.left + 10.0) + t * 20.0;
                let knob_r = 5.5 + 0.5 * t;
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: knob_x, y: (sw.top + sw.bottom) * 0.5 },
                        radiusX: knob_r,
                        radiusY: knob_r,
                    },
                    &b_kn,
                );
            }
            y += 42.0;

            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            y += 7.0;

            // 3. Per-device quick-switch hotkey section
            let hotkey = cfg.device_hotkey(&details.id);
            let recording = self.recording_hotkey.as_ref() == Some(&HotkeyTarget::Device(details.id.clone()));
            let unregistered = self.unregistered_device_hotkeys.contains(&details.id);

            draw_text(
                rt,
                "快速切换快捷键",
                &self.font_title,
                D2D_RECT_F {
                    left: card.left + pad,
                    top: y,
                    right: card.right - pad - 68.0,
                    bottom: y + 20.0,
                },
                &b.text,
            );
            if recording || unregistered {
                let (tag, tag_brush) = if recording {
                    ("录制中…", &b.accent)
                } else {
                    ("注册失败", &b.danger)
                };
                draw_text(
                    rt,
                    tag,
                    &self.font_pct,
                    D2D_RECT_F {
                        left: card.right - pad - 74.0,
                        top: y,
                        right: card.right - pad,
                        bottom: y + 20.0,
                    },
                    tag_brush,
                );
            }
            y += 24.0;

            let clear_w = 50.0;
            let gap = 6.0;
            let key_btn = D2D_RECT_F {
                left: card.left + pad,
                top: y,
                right: card.right - pad - clear_w - gap,
                bottom: y + 30.0,
            };
            let key_target = HitTarget::DevicePopupHotkey(details.id.clone());
            let key_hovered = self.hover_target == key_target;
            self.hitboxes.push(HitBox {
                rect: key_btn,
                target: key_target,
            });
            let key_rounded = D2D1_ROUNDED_RECT {
                rect: key_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            rt.FillRoundedRectangle(
                &key_rounded,
                if key_hovered { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(
                &key_rounded,
                if recording {
                    &b.accent
                } else if unregistered {
                    &b.danger
                } else {
                    &b.border
                },
                if recording { 1.5 } else { 1.0 },
                None,
            );
            let key_display = if recording {
                match self.hotkey_preview {
                    Some(spec) if spec.is_valid() => spec.format_keys(),
                    Some(spec) => format!("{} + …", spec.format_keys()),
                    None => "按下组合键…".to_string(),
                }
            } else {
                hotkey.format_display()
            };
            draw_text(
                rt,
                &key_display,
                &self.font_sub_center,
                key_btn,
                if recording {
                    &b.accent
                } else if hotkey.is_valid() {
                    &b.text
                } else {
                    &b.sub
                },
            );

            let clear_btn = D2D_RECT_F {
                left: key_btn.right + gap,
                top: y,
                right: card.right - pad,
                bottom: y + 30.0,
            };
            let clear_rounded = D2D1_ROUNDED_RECT {
                rect: clear_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            if hotkey.is_valid() {
                let clear_target = HitTarget::DevicePopupClearHotkey(details.id.clone());
                let clear_hovered = self.hover_target == clear_target;
                self.hitboxes.push(HitBox {
                    rect: clear_btn,
                    target: clear_target,
                });
                rt.FillRoundedRectangle(
                    &clear_rounded,
                    if clear_hovered { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&clear_rounded, &b.border, 1.0, None);
                draw_text(
                    rt,
                    "清除",
                    &self.font_sub_center,
                    clear_btn,
                    if clear_hovered { &b.danger } else { &b.text },
                );
            } else {
                rt.FillRoundedRectangle(&clear_rounded, &b.surface);
                rt.DrawRoundedRectangle(&clear_rounded, &b.divider, 1.0, None);
                draw_text(rt, "清除", &self.font_sub_center, clear_btn, &b.muted);
            }
            y += 33.0;

            let (hint_text, hint_brush) = if let Some(err) = self.hotkey_error {
                (err, &b.danger)
            } else if recording {
                ("组合键或 F1–F24 · 退格清除 · Esc 取消", &b.accent)
            } else {
                ("点击上方按钮录制 · 按下后将直接切换至此设备", &b.sub)
            };
            draw_text(
                rt,
                hint_text,
                &self.font_sub,
                D2D_RECT_F {
                    left: card.left + pad,
                    top: y,
                    right: card.right - pad,
                    bottom: y + 18.0,
                },
                hint_brush,
            );
            y += 23.0;

            // 4. Footer action buttons
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            let btn_top = y + 9.0;
            let btn_bottom = (btn_top + 28.0).min(card.bottom - 9.0);
            let btn_w = (card.right - card.left - pad * 2.0 - 8.0) * 0.5;
            let left_btn = D2D_RECT_F {
                left: card.left + pad,
                top: btn_top,
                right: card.left + pad + btn_w,
                bottom: btn_bottom,
            };
            let right_btn = D2D_RECT_F {
                left: left_btn.right + 8.0,
                top: btn_top,
                right: card.right - pad,
                bottom: btn_bottom,
            };

            let left_rounded = D2D1_ROUNDED_RECT {
                rect: left_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            if details.is_default {
                rt.FillRoundedRectangle(&left_rounded, &b.active);
                rt.DrawRoundedRectangle(&left_rounded, &b.border, 1.0, None);
                draw_text(rt, "当前默认设备", &self.font_sub_center, left_btn, &b.selection_text);
            } else {
                let switch_target = HitTarget::DevicePopupSwitch(details.id.clone());
                let switch_hovered = self.hover_target == switch_target;
                self.hitboxes.push(HitBox {
                    rect: left_btn,
                    target: switch_target,
                });
                rt.FillRoundedRectangle(
                    &left_rounded,
                    if switch_hovered { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&left_rounded, &b.border, 1.0, None);
                draw_text(rt, "设为默认设备", &self.font_sub_center, left_btn, &b.text);
            }

            let right_rounded = D2D1_ROUNDED_RECT {
                rect: right_btn,
                radiusX: 5.0,
                radiusY: 5.0,
            };
            let done_hovered = self.hover_target == HitTarget::DevicePopupClose;
            self.hitboxes.push(HitBox {
                rect: right_btn,
                target: HitTarget::DevicePopupClose,
            });
            rt.FillRoundedRectangle(
                &right_rounded,
                if done_hovered { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(&right_rounded, &b.border, 1.0, None);
            draw_text(rt, "完成", &self.font_sub_center, right_btn, &b.text);
        }
    }

    fn draw_app_filter_modal(&mut self, rt: &ID2D1RenderTarget, cfg: &AppConfig, b: &PanelBrushes) {
        let panel_rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.width_dip,
            bottom: self.displayed_height_dip,
        };
        self.hitboxes.push(HitBox {
            rect: panel_rect,
            target: HitTarget::AppFilterClose,
        });

        let card_h = 376.0f32.min((self.displayed_height_dip - 16.0).max(310.0));
        let card_top = ((self.displayed_height_dip - card_h) * 0.5).max(8.0);
        let card = D2D_RECT_F {
            left: 10.0,
            top: card_top,
            right: self.width_dip - 10.0,
            bottom: card_top + card_h,
        };
        self.hitboxes.push(HitBox {
            rect: card,
            target: HitTarget::None,
        });

        unsafe {
            let scrim_alpha = if self.theme.is_dark { 0.48 } else { 0.26 };
            if let Ok(scrim) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, scrim_alpha), None) {
                rt.FillRectangle(&panel_rect, &scrim);
            }
            for (expand, alpha) in [(3.0f32, 0.09f32), (1.5f32, 0.14f32)] {
                if let Ok(shadow) = rt.CreateSolidColorBrush(&rgba(0, 0, 0, alpha), None) {
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card.left - expand,
                                top: card.top - expand + 1.5,
                                right: card.right + expand,
                                bottom: card.bottom + expand + 2.0,
                            },
                            radiusX: 10.0 + expand * 0.5,
                            radiusY: 10.0 + expand * 0.5,
                        },
                        &shadow,
                    );
                }
            }
            let card_r = D2D1_ROUNDED_RECT { rect: card, radiusX: 10.0, radiusY: 10.0 };
            if let Ok(bg) = rt.CreateSolidColorBrush(&self.theme.popup_surface, None) {
                rt.FillRoundedRectangle(&card_r, &bg);
            } else {
                rt.FillRoundedRectangle(&card_r, &b.surface);
            }
            rt.DrawRoundedRectangle(&card_r, &b.border, 1.0, None);

            let pad = 12.0;
            let title = "快捷键黑名单管理";
            let subtitle = "全部范围生效，列表内程序在前台时让出快捷键";

            // 1. Header
            let close_rect = D2D_RECT_F {
                left: card.right - pad - 24.0,
                top: card.top + 11.0,
                right: card.right - pad,
                bottom: card.top + 35.0,
            };
            self.hitboxes.push(HitBox { rect: close_rect, target: HitTarget::AppFilterClose });
            if self.hover_target == HitTarget::AppFilterClose {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: close_rect, radiusX: 5.0, radiusY: 5.0 }, &b.hover);
            }
            let cx = (close_rect.left + close_rect.right) * 0.5;
            let cy = (close_rect.top + close_rect.bottom) * 0.5;
            rt.DrawLine(D2D_POINT_2F { x: cx - 4.0, y: cy - 4.0 }, D2D_POINT_2F { x: cx + 4.0, y: cy + 4.0 }, &b.sub, 1.4, None);
            rt.DrawLine(D2D_POINT_2F { x: cx + 4.0, y: cy - 4.0 }, D2D_POINT_2F { x: cx - 4.0, y: cy + 4.0 }, &b.sub, 1.4, None);

            draw_text(
                rt,
                title,
                &self.font_title_bold,
                D2D_RECT_F { left: card.left + pad, top: card.top + 8.0, right: close_rect.left - 6.0, bottom: card.top + 27.0 },
                &b.text,
            );
            draw_text(
                rt,
                subtitle,
                &self.font_sub,
                D2D_RECT_F { left: card.left + pad, top: card.top + 27.0, right: close_rect.left - 6.0, bottom: card.top + 43.0 },
                &b.sub,
            );

            let mut y = card.top + 48.0;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y },
                D2D_POINT_2F { x: card.right - pad, y },
                &b.divider,
                1.0,
                None,
            );
            y += 7.0;

            // 2. Sub-tab switcher: 已添加 (N) | 运行中程序 (M) + Refresh button
            let rules = &cfg.hotkey_blacklist;
            let show_refresh = self.app_filter_tab == AppFilterTab::Running;
            let refresh_w = if show_refresh { 46.0 } else { 0.0 };
            let tab_bar = D2D_RECT_F {
                left: card.left + pad,
                top: y,
                right: card.right - pad - if show_refresh { refresh_w + 6.0 } else { 0.0 },
                bottom: y + 26.0,
            };
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tab_bar, radiusX: 5.5, radiusY: 5.5 }, &b.surface);
            rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: tab_bar, radiusX: 5.5, radiusY: 5.5 }, &b.border, 1.0, None);
            let half_w = (tab_bar.right - tab_bar.left - 4.0) * 0.5;
            let tab_defs = [
                (AppFilterTab::Rules, format!("已添加 ({})", rules.len())),
                (AppFilterTab::Running, format!("运行中 ({})", self.app_filter_running.len())),
            ];
            for (i, (tab, label)) in tab_defs.iter().enumerate() {
                let r = D2D_RECT_F {
                    left: tab_bar.left + 2.0 + i as f32 * half_w,
                    top: tab_bar.top + 2.0,
                    right: tab_bar.left + 2.0 + (i + 1) as f32 * half_w,
                    bottom: tab_bar.bottom - 2.0,
                };
                let target = HitTarget::AppFilterTab(*tab);
                self.hitboxes.push(HitBox { rect: r, target: target.clone() });
                let active = self.app_filter_tab == *tab;
                if active {
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 4.0, radiusY: 4.0 }, &b.active);
                } else if self.hover_target == target {
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 4.0, radiusY: 4.0 }, &b.hover);
                }
                draw_text(
                    rt,
                    label,
                    &self.font_sub_center,
                    r,
                    if active { &b.selection_text } else { &b.sub },
                );
            }
            if show_refresh {
                let rbtn = D2D_RECT_F {
                    left: card.right - pad - refresh_w,
                    top: y,
                    right: card.right - pad,
                    bottom: y + 26.0,
                };
                self.hitboxes.push(HitBox { rect: rbtn, target: HitTarget::AppFilterRefreshRunning });
                let rr = D2D1_ROUNDED_RECT { rect: rbtn, radiusX: 5.0, radiusY: 5.0 };
                rt.FillRoundedRectangle(
                    &rr,
                    if self.hover_target == HitTarget::AppFilterRefreshRunning { &b.hover } else { &b.surface },
                );
                rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);
                draw_text(rt, "刷新", &self.font_sub_center, rbtn, &b.text);
            }
            y += 32.0;

            // 3. Scrollable list area (4 rows)
            let list_top = y;
            let list_h = APP_FILTER_VISIBLE_ROWS as f32 * APP_FILTER_ROW_H
                + (APP_FILTER_VISIBLE_ROWS - 1) as f32 * APP_FILTER_ROW_GAP;
            let total = match self.app_filter_tab {
                AppFilterTab::Rules => rules.len(),
                AppFilterTab::Running => self.app_filter_running.len(),
            };
            let max_off = total.saturating_sub(APP_FILTER_VISIBLE_ROWS);
            if self.app_filter_scroll > max_off {
                self.app_filter_scroll = max_off;
            }
            let slice_end = (self.app_filter_scroll + APP_FILTER_VISIBLE_ROWS).min(total);

            if total == 0 {
                let (line1, line2) = match self.app_filter_tab {
                    AppFilterTab::Rules => ("尚未添加任何应用", "可在「运行中」一键选择，或在下方浏览/输入路径"),
                    AppFilterTab::Running => ("未检测到其他桌面窗口", "可点击下方「浏览」选择任意 .exe 程序"),
                };
                draw_text(
                    rt,
                    line1,
                    &self.font_tab,
                    D2D_RECT_F { left: card.left + pad, top: list_top + 48.0, right: card.right - pad, bottom: list_top + 70.0 },
                    &b.sub,
                );
                draw_text(
                    rt,
                    line2,
                    &self.font_sub_center,
                    D2D_RECT_F { left: card.left + pad, top: list_top + 72.0, right: card.right - pad, bottom: list_top + 92.0 },
                    &b.muted,
                );
            } else {
                let mut ry = list_top;
                let right_pad = if total > APP_FILTER_VISIBLE_ROWS { 16.0 } else { pad };
                match self.app_filter_tab {
                    AppFilterTab::Rules => {
                        for idx in self.app_filter_scroll..slice_end {
                            let rule = &rules[idx];
                            let (name, detail) = app_filter::display_parts(rule);
                            let row_rect = D2D_RECT_F {
                                left: card.left + pad,
                                top: ry,
                                right: card.right - right_pad,
                                bottom: ry + APP_FILTER_ROW_H,
                            };
                            let rr = D2D1_ROUNDED_RECT { rect: row_rect, radiusX: 5.5, radiusY: 5.5 };
                            rt.FillRoundedRectangle(&rr, &b.surface);
                            rt.DrawRoundedRectangle(&rr, &b.divider, 0.8, None);

                            let del_btn = D2D_RECT_F {
                                left: row_rect.right - 50.0,
                                top: ry + 8.0,
                                right: row_rect.right - 6.0,
                                bottom: ry + APP_FILTER_ROW_H - 8.0,
                            };
                            let target = HitTarget::AppFilterRemove(idx);
                            let hov = self.hover_target == target;
                            self.hitboxes.push(HitBox { rect: del_btn, target });
                            let dr = D2D1_ROUNDED_RECT { rect: del_btn, radiusX: 4.5, radiusY: 4.5 };
                            rt.FillRoundedRectangle(&dr, if hov { &b.hover } else { &b.surface });
                            rt.DrawRoundedRectangle(&dr, &b.border, 1.0, None);
                            draw_text(rt, "移除", &self.font_sub_center, del_btn, if hov { &b.danger } else { &b.sub });

                            draw_text(
                                rt,
                                &name,
                                &self.font_title,
                                D2D_RECT_F { left: row_rect.left + 8.0, top: ry + 2.0, right: del_btn.left - 6.0, bottom: ry + 21.0 },
                                &b.text,
                            );
                            draw_text(
                                rt,
                                &detail,
                                &self.font_sub,
                                D2D_RECT_F { left: row_rect.left + 8.0, top: ry + 20.0, right: del_btn.left - 6.0, bottom: ry + 37.0 },
                                &b.sub,
                            );
                            ry += APP_FILTER_ROW_H + APP_FILTER_ROW_GAP;
                        }
                    }
                    AppFilterTab::Running => {
                        let running_slice: Vec<RunningApp> =
                            self.app_filter_running[self.app_filter_scroll..slice_end].to_vec();
                        for app in running_slice {
                            let exists = rules.iter().any(|r| app_filter::matches_rule(r, &app.exe_path));
                            let row_rect = D2D_RECT_F {
                                left: card.left + pad,
                                top: ry,
                                right: card.right - right_pad,
                                bottom: ry + APP_FILTER_ROW_H,
                            };
                            let rr = D2D1_ROUNDED_RECT { rect: row_rect, radiusX: 5.5, radiusY: 5.5 };
                            rt.FillRoundedRectangle(&rr, if exists { &b.active } else { &b.surface });
                            rt.DrawRoundedRectangle(&rr, if exists { &b.border } else { &b.divider }, 0.8, None);

                            let act_btn = D2D_RECT_F {
                                left: row_rect.right - 56.0,
                                top: ry + 8.0,
                                right: row_rect.right - 6.0,
                                bottom: ry + APP_FILTER_ROW_H - 8.0,
                            };
                            let target = HitTarget::AppFilterToggleRunning(app.exe_path.clone());
                            let hov = self.hover_target == target;
                            self.hitboxes.push(HitBox { rect: act_btn, target });
                            let ar = D2D1_ROUNDED_RECT { rect: act_btn, radiusX: 4.5, radiusY: 4.5 };
                            rt.FillRoundedRectangle(
                                &ar,
                                if hov {
                                    &b.hover
                                } else if exists {
                                    &b.surface
                                } else {
                                    &b.active
                                },
                            );
                            rt.DrawRoundedRectangle(&ar, if hov { &b.accent } else { &b.border }, 1.0, None);
                            draw_text(
                                rt,
                                if exists { "已添加" } else { "添加" },
                                &self.font_sub_center,
                                act_btn,
                                if exists && hov { &b.danger } else { &b.selection_text },
                            );

                            let headline = format!("{} · {}", app.exe_name, app.title);
                            draw_text(
                                rt,
                                &headline,
                                &self.font_title,
                                D2D_RECT_F { left: row_rect.left + 8.0, top: ry + 2.0, right: act_btn.left - 6.0, bottom: ry + 21.0 },
                                &b.text,
                            );
                            draw_text(
                                rt,
                                &app.exe_path,
                                &self.font_sub,
                                D2D_RECT_F { left: row_rect.left + 8.0, top: ry + 20.0, right: act_btn.left - 6.0, bottom: ry + 37.0 },
                                &b.sub,
                            );
                            ry += APP_FILTER_ROW_H + APP_FILTER_ROW_GAP;
                        }
                    }
                }

                if total > APP_FILTER_VISIBLE_ROWS {
                    let ratio = APP_FILTER_VISIBLE_ROWS as f32 / total as f32;
                    let thumb_h = (list_h * ratio).max(20.0);
                    let frac = self.app_filter_scroll as f32 / (total - APP_FILTER_VISIBLE_ROWS) as f32;
                    let thumb_y = list_top + frac * (list_h - thumb_h);
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card.right - 9.0,
                                top: thumb_y,
                                right: card.right - 6.0,
                                bottom: thumb_y + thumb_h,
                            },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        },
                        &b.muted,
                    );
                }
            }

            // 4. Custom path input + Browse .exe row
            let path_top = list_top + list_h + 7.0;
            rt.DrawLine(
                D2D_POINT_2F { x: card.left + pad, y: path_top },
                D2D_POINT_2F { x: card.right - pad, y: path_top },
                &b.divider,
                1.0,
                None,
            );
            draw_text(
                rt,
                "自定义路径或程序名（支持 Ctrl+V 粘贴）",
                &self.font_sub,
                D2D_RECT_F { left: card.left + pad, top: path_top + 4.0, right: card.right - pad, bottom: path_top + 20.0 },
                &b.sub,
            );
            let input_y = path_top + 22.0;
            let browse_btn = D2D_RECT_F {
                left: card.right - pad - 50.0,
                top: input_y,
                right: card.right - pad,
                bottom: input_y + 28.0,
            };
            let add_btn = D2D_RECT_F {
                left: browse_btn.left - 50.0,
                top: input_y,
                right: browse_btn.left - 5.0,
                bottom: input_y + 28.0,
            };
            let input_rect = D2D_RECT_F {
                left: card.left + pad,
                top: input_y,
                right: add_btn.left - 5.0,
                bottom: input_y + 28.0,
            };
            self.hitboxes.push(HitBox { rect: input_rect, target: HitTarget::AppFilterPathInput });
            let ir = D2D1_ROUNDED_RECT { rect: input_rect, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(&ir, &b.surface);
            rt.DrawRoundedRectangle(
                &ir,
                if self.app_filter_input_focused { &b.accent } else { &b.border },
                if self.app_filter_input_focused { 1.4 } else { 1.0 },
                None,
            );
            let caret_on = self.app_filter_input_focused && ((self.anim.bt_phase * 2.0) as u32 % 2 == 0);
            let (in_text, in_brush) = if self.app_filter_path_input.is_empty() {
                (
                    if self.app_filter_input_focused {
                        if caret_on { "| 输入路径或 exe 名…".to_string() } else { "  输入路径或 exe 名…".to_string() }
                    } else {
                        "点击输入或粘贴路径…".to_string()
                    },
                    &b.muted,
                )
            } else {
                let tail = tail_preview(&self.app_filter_path_input, 28);
                (if caret_on { format!("{tail}|") } else { tail }, &b.text)
            };
            draw_text(
                rt,
                &in_text,
                &self.font_sub,
                D2D_RECT_F { left: input_rect.left + 7.0, top: input_rect.top, right: input_rect.right - 5.0, bottom: input_rect.bottom },
                in_brush,
            );

            let has_text = !self.app_filter_path_input.trim().is_empty();
            if has_text {
                self.hitboxes.push(HitBox { rect: add_btn, target: HitTarget::AppFilterAddTyped });
            }
            let adr = D2D1_ROUNDED_RECT { rect: add_btn, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(
                &adr,
                if !has_text {
                    &b.surface
                } else if self.hover_target == HitTarget::AppFilterAddTyped {
                    &b.hover
                } else {
                    &b.active
                },
            );
            rt.DrawRoundedRectangle(&adr, if has_text { &b.accent } else { &b.border }, 1.0, None);
            draw_text(rt, "添加", &self.font_sub_center, add_btn, if has_text { &b.selection_text } else { &b.muted });

            self.hitboxes.push(HitBox { rect: browse_btn, target: HitTarget::AppFilterBrowseExe });
            let brr = D2D1_ROUNDED_RECT { rect: browse_btn, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(
                &brr,
                if self.hover_target == HitTarget::AppFilterBrowseExe { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(&brr, &b.border, 1.0, None);
            draw_text(rt, "浏览…", &self.font_sub_center, browse_btn, &b.text);

            // 5. Footer
            let foot_bottom = card.bottom - 9.0;
            let foot_top = foot_bottom - 26.0;
            let done_btn = D2D_RECT_F {
                left: card.right - pad - 56.0,
                top: foot_top,
                right: card.right - pad,
                bottom: foot_bottom,
            };
            self.hitboxes.push(HitBox { rect: done_btn, target: HitTarget::AppFilterClose });
            let dnr = D2D1_ROUNDED_RECT { rect: done_btn, radiusX: 5.0, radiusY: 5.0 };
            rt.FillRoundedRectangle(
                &dnr,
                if self.hover_target == HitTarget::AppFilterClose { &b.hover } else { &b.surface },
            );
            rt.DrawRoundedRectangle(&dnr, &b.border, 1.0, None);
            draw_text(rt, "完成", &self.font_sub_center, done_btn, &b.text);

            let foot_hint = self
                .app_filter_status
                .as_deref()
                .unwrap_or("支持完整路径或仅程序名（如 Code.exe）");
            draw_text(
                rt,
                foot_hint,
                &self.font_sub,
                D2D_RECT_F { left: card.left + pad, top: foot_top, right: done_btn.left - 6.0, bottom: foot_bottom },
                if self.app_filter_status.is_some() { &b.selection_text } else { &b.sub },
            );
        }
    }
}

fn measure_text_width(dwrite: &IDWriteFactory, font: &IDWriteTextFormat, label: &str) -> f32 {
    let text: Vec<u16> = label.encode_utf16().collect();
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        let measured = dwrite
            .CreateTextLayout(&text, font, 1024.0, 24.0)
            .and_then(|layout| layout.GetMetrics(&mut metrics));
        if measured.is_ok() {
            metrics.widthIncludingTrailingWhitespace.ceil()
        } else {
            (font.GetFontSize() * text.len() as f32 * 0.6).ceil()
        }
    }
}

fn measure_settings_labels(dwrite: &IDWriteFactory, font: &IDWriteTextFormat) -> [f32; SettingsPage::TABS.len()] {
    SettingsPage::TABS.map(|(_, label)| {
        let text: Vec<u16> = label.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let measured = dwrite.CreateTextLayout(&text, font, 1024.0, HEADER_H)
                .and_then(|layout| layout.GetMetrics(&mut metrics));
            if measured.is_ok() {
                metrics.widthIncludingTrailingWhitespace.ceil()
            } else {
                (font.GetFontSize() * text.len() as f32).ceil()
            }
        }
    })
}

fn settings_tab_widths(labels: [f32; SettingsPage::TABS.len()], panel_width: f32) -> [f32; SettingsPage::TABS.len()] {
    let preferred = labels.map(|label| (label + 12.0).max(38.0));
    let minimum = labels.map(|label| label + 4.0);
    let available = panel_width - HOME_BUTTON_INSET - TAB_BUTTON_GAP - TAB_LEFT - 2.0;
    let minimum_total = minimum.iter().sum::<f32>();
    let preferred_total = preferred.iter().sum::<f32>();
    // Trim padding first when the header is close to its minimum width.
    let padding = ((available - minimum_total) / (preferred_total - minimum_total)).clamp(0.0, 1.0);
    std::array::from_fn(|index| minimum[index] + (preferred[index] - minimum[index]) * padding)
}

#[cfg(test)]
mod header_layout_tests {
    use super::*;

    #[test]
    fn enlarged_settings_labels_fit_beside_the_home_button() -> windows::core::Result<()> {
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        for percent in [MIN_FONT_PERCENT, 110, MAX_FONT_PERCENT] {
            let font = make_font(
                &dwrite, ui_font_family(&dwrite), 12.5 * percent as f32 / 100.0,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, true,
            )?;
            let labels = measure_settings_labels(&dwrite, &font);
            for panel_width in [MIN_PANEL_WIDTH_DIP, 375.0] {
                let widths = settings_tab_widths(labels, panel_width);
                for (width, label) in widths.into_iter().zip(labels) {
                    assert!(width >= label + 4.0, "{percent}% at {panel_width} DIP");
                }
                let right = TAB_LEFT + widths.iter().sum::<f32>() + 2.0;
                assert!(right <= panel_width - HOME_BUTTON_INSET - TAB_BUTTON_GAP + 0.01);
                if percent == MAX_FONT_PERCENT {
                    assert!(widths[SettingsPage::Hotkeys as usize] > 45.0);
                }
            }
        }
        Ok(())
    }
}

fn make_notes_font(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    size: f32,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )?;
        let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trimming, &sign);
        }
        Ok(fmt)
    }
}

fn make_font(
    dwrite: &IDWriteFactory,
    family: PCWSTR,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    ellipsis: bool,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        if ellipsis {
            if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = fmt.SetTrimming(&trimming, &sign);
            }
        }
        Ok(fmt)
    }
}

fn draw_text(
    rt: &ID2D1RenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        rt.DrawText(
            &wide,
            fmt,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

fn point_in_rect(x: f32, y: f32, r: D2D_RECT_F) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

/// Crisp vector icons drawn natively in Direct2D (no external fonts/assets needed).
pub fn draw_device_icon(
    rt: &ID2D1RenderTarget,
    kind: DeviceKind,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    unsafe {
        match kind {
            DeviceKind::Speaker => {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 7.5,
                            top: cy - 3.0,
                            right: cx - 3.5,
                            bottom: cy + 3.0,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 3.5, y: cy - 3.0 },
                    D2D_POINT_2F { x: cx + 1.5, y: cy - 6.5 },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 1.5, y: cy - 6.5 },
                    D2D_POINT_2F { x: cx + 1.5, y: cy + 6.5 },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 1.5, y: cy + 6.5 },
                    D2D_POINT_2F { x: cx - 3.5, y: cy + 3.0 },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 4.5, y: cy - 3.0 },
                    D2D_POINT_2F { x: cx + 5.5, y: cy },
                    brush,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 5.5, y: cy },
                    D2D_POINT_2F { x: cx + 4.5, y: cy + 3.0 },
                    brush,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 7.2, y: cy - 5.2 },
                    D2D_POINT_2F { x: cx + 8.6, y: cy },
                    brush,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx + 8.6, y: cy },
                    D2D_POINT_2F { x: cx + 7.2, y: cy + 5.2 },
                    brush,
                    1.4,
                    None,
                );
            }
            DeviceKind::Headphones | DeviceKind::Headset => {
                let pts = [
                    D2D_POINT_2F { x: cx - 7.0, y: cy + 1.0 },
                    D2D_POINT_2F { x: cx - 6.5, y: cy - 4.5 },
                    D2D_POINT_2F { x: cx - 3.0, y: cy - 7.5 },
                    D2D_POINT_2F { x: cx + 3.0, y: cy - 7.5 },
                    D2D_POINT_2F { x: cx + 6.5, y: cy - 4.5 },
                    D2D_POINT_2F { x: cx + 7.0, y: cy + 1.0 },
                ];
                for pair in pts.windows(2) {
                    rt.DrawLine(pair[0], pair[1], brush, 1.6, None);
                }
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 8.2,
                            top: cy - 0.5,
                            right: cx - 4.8,
                            bottom: cy + 6.0,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    },
                    brush,
                );
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + 4.8,
                            top: cy - 0.5,
                            right: cx + 8.2,
                            bottom: cy + 6.0,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    },
                    brush,
                );
                if kind == DeviceKind::Headset {
                    rt.DrawLine(
                        D2D_POINT_2F { x: cx + 6.5, y: cy + 5.5 },
                        D2D_POINT_2F { x: cx + 2.0, y: cy + 8.2 },
                        brush,
                        1.4,
                        None,
                    );
                }
            }
            DeviceKind::Monitor => {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 8.5,
                            top: cy - 6.5,
                            right: cx + 8.5,
                            bottom: cy + 3.5,
                        },
                        radiusX: 1.8,
                        radiusY: 1.8,
                    },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 3.5 },
                    D2D_POINT_2F { x: cx, y: cy + 6.8 },
                    brush,
                    1.5,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 4.5, y: cy + 6.8 },
                    D2D_POINT_2F { x: cx + 4.5, y: cy + 6.8 },
                    brush,
                    1.5,
                    None,
                );
            }
            DeviceKind::Microphone => {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 3.0,
                            top: cy - 7.5,
                            right: cx + 3.0,
                            bottom: cy + 1.5,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    brush,
                    1.5,
                    None,
                );
                let cradle = [
                    D2D_POINT_2F { x: cx - 5.5, y: cy - 1.5 },
                    D2D_POINT_2F { x: cx - 5.0, y: cy + 2.5 },
                    D2D_POINT_2F { x: cx, y: cy + 4.8 },
                    D2D_POINT_2F { x: cx + 5.0, y: cy + 2.5 },
                    D2D_POINT_2F { x: cx + 5.5, y: cy - 1.5 },
                ];
                for pair in cradle.windows(2) {
                    rt.DrawLine(pair[0], pair[1], brush, 1.4, None);
                }
                rt.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy + 4.8 },
                    D2D_POINT_2F { x: cx, y: cy + 8.0 },
                    brush,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 3.5, y: cy + 8.0 },
                    D2D_POINT_2F { x: cx + 3.5, y: cy + 8.0 },
                    brush,
                    1.4,
                    None,
                );
            }
        }
    }
}

fn create_eye_outline(factory: &ID2D1Factory) -> windows::core::Result<ID2D1PathGeometry> {
    let point = |x, y| D2D_POINT_2F { x, y };
    let curve = |point1, point2, point3| D2D1_BEZIER_SEGMENT { point1, point2, point3 };
    unsafe {
        let outline = factory.CreatePathGeometry()?;
        let sink = outline.Open()?;
        sink.BeginFigure(point(-7.4, 0.0), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBeziers(&[
            curve(point(-7.4, -1.3), point(-4.1, -4.35), point(0.0, -4.35)),
            curve(point(4.1, -4.35), point(7.4, -1.3), point(7.4, 0.0)),
            curve(point(7.4, 1.3), point(4.1, 4.35), point(0.0, 4.35)),
            curve(point(-4.1, 4.35), point(-7.4, 1.3), point(-7.4, 0.0)),
        ]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(outline)
    }
}

fn draw_eye_icon(
    rt: &ID2D1RenderTarget,
    outline: &ID2D1PathGeometry,
    cx: f32,
    cy: f32,
    slashed: bool,
    brush: &ID2D1SolidColorBrush,
) {
    unsafe {
        let mut previous = Matrix3x2::default();
        rt.GetTransform(&mut previous);
        let mut translated = previous;
        translated.M31 += cx * previous.M11 + cy * previous.M21;
        translated.M32 += cx * previous.M12 + cy * previous.M22;
        rt.SetTransform(&translated);
        rt.DrawGeometry(outline, brush, 1.4, None);
        rt.SetTransform(&previous);
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 2.2,
                radiusY: 2.2,
            },
            brush,
        );
        if slashed {
            let start = D2D_POINT_2F { x: cx - 6.3, y: cy + 5.2 };
            let end = D2D_POINT_2F { x: cx + 6.3, y: cy - 5.2 };
            rt.DrawLine(start, end, brush, 1.5, None);
            for point in [start, end] {
                rt.FillEllipse(&D2D1_ELLIPSE { point, radiusX: 0.75, radiusY: 0.75 }, brush);
            }
        }
    }
}

pub(crate) fn draw_mixer_contents(
    rt: &ID2D1RenderTarget,
    b: &PanelBrushes,
    layout: &MixerLayout<'_>,
    fonts: [&IDWriteTextFormat; 4],
    hover: &HitTarget,
    hitboxes: &mut Vec<HitBox>,
) {
    let top = layout.top;
    hitboxes.push(HitBox {
        rect: D2D_RECT_F { left: 0.0, top, right: layout.width, bottom: layout.bottom() },
        target: HitTarget::MixerArea,
    });
    unsafe {
        rt.DrawLine(D2D_POINT_2F { x: 0.0, y: top }, D2D_POINT_2F { x: layout.width, y: top }, &b.divider, 1.0, None);
        draw_text(rt, "音量合成器", fonts[0], D2D_RECT_F {
            left: 18.0, top, right: layout.width - 95.0, bottom: top + MIXER_HEADER_H,
        }, &b.text);
        if layout.rows.len() > layout.visible {
            for (forward, x) in [(false, layout.width - 61.0), (true, layout.width - 29.0)] {
                let enabled = if forward {
                    layout.scroll + layout.visible < layout.rows.len()
                } else { layout.scroll != 0 };
                let rect = D2D_RECT_F { left: x - 13.0, top: top + 5.0, right: x + 13.0, bottom: top + 31.0 };
                let target = HitTarget::MixerScroll(forward);
                if enabled {
                    if *hover == target {
                        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 }, &b.hover);
                    }
                    hitboxes.push(HitBox { rect, target });
                }
                draw_chevron(rt, x, top + 18.0, !forward, if enabled { &b.text } else { &b.muted });
            }
        }
        if layout.rows.is_empty() {
            draw_text(rt, "当前播放设备没有应用音频会话", fonts[2], D2D_RECT_F {
                left: 18.0, top: top + MIXER_HEADER_H, right: layout.width - 18.0,
                bottom: layout.bottom() - MIXER_PADDING,
            }, &b.sub);
        }
        for (index, row) in layout.rows.iter().skip(layout.scroll).take(layout.visible).enumerate() {
            let y = top + MIXER_HEADER_H + index as f32 * MIXER_ROW_H;
            let cy = y + MIXER_ROW_H * 0.5;
            let target = HitTarget::MixerSlider(row.id.clone());
            if *hover == target {
                rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 10.0, top: y, right: layout.width - 10.0, bottom: y + MIXER_ROW_H },
                    radiusX: 6.0, radiusY: 6.0,
                }, &b.hover);
            }
            let icon_bounds = D2D_RECT_F { left: 17.0, right: 37.0, top: cy - 10.0, bottom: cy + 10.0 };
            let icon = row.icon.as_ref().and_then(|pixels| {
                let mut properties = D2D1_BITMAP_PROPERTIES { dpiX: 96.0, dpiY: 96.0, ..Default::default() };
                properties.pixelFormat.format = DXGI_FORMAT_B8G8R8A8_UNORM;
                properties.pixelFormat.alphaMode = D2D1_ALPHA_MODE_PREMULTIPLIED;
                rt.CreateBitmap(D2D_SIZE_U { width: ICON_PX, height: ICON_PX }, Some(pixels.as_ptr().cast()), ICON_PX * 4, &properties).ok()
            });
            if let Some(icon) = icon {
                rt.DrawBitmap(&icon, Some(&icon_bounds), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            } else {
                draw_device_icon(rt, if row.id == "system" { DeviceKind::Speaker } else { DeviceKind::Monitor }, 27.0, cy, &b.sub);
            }
            draw_text(rt, &row.name, fonts[1], D2D_RECT_F { left: 46.0, top: y, right: layout.track_left() - 13.0, bottom: y + MIXER_ROW_H }, &b.text);
            hitboxes.push(HitBox {
                rect: D2D_RECT_F { left: layout.track_left() - 8.0, top: cy - 14.0, right: layout.track_right() + 8.0, bottom: cy + 14.0 },
                target,
            });
            let fill = layout.track_left() + (layout.track_right() - layout.track_left()) * row.level;
            let color = if row.muted { &b.sub } else { &b.accent };
            for (end, brush) in [(layout.track_right(), &b.track), (fill, color)] {
                if end > layout.track_left() {
                    rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: layout.track_left(), top: cy - 2.0, right: end, bottom: cy + 2.0 },
                        radiusX: 2.0, radiusY: 2.0,
                    }, brush);
                }
            }
            for (radius, brush) in [(7.4, &b.thumb_outer), (4.6, color)] {
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: fill, y: cy }, radiusX: radius, radiusY: radius }, brush);
            }
            let value = if row.muted { "静音".to_string() } else { format!("{:.0}%", row.level * 100.0) };
            draw_text(rt, &value, fonts[3], D2D_RECT_F { left: layout.width - 53.0, top: y, right: layout.width - 14.0, bottom: y + MIXER_ROW_H }, &b.text);
        }
    }
}

pub(crate) fn draw_chevron(rt: &ID2D1RenderTarget, x: f32, y: f32, up: bool, brush: &ID2D1SolidColorBrush) {
    let direction = if up { -1.0 } else { 1.0 };
    let tip = D2D_POINT_2F { x, y: y + 2.5 * direction };
    unsafe {
        for dx in [-4.5, 4.5] {
            rt.DrawLine(D2D_POINT_2F { x: x + dx, y: y - 2.0 * direction }, tip, brush, 1.4, None);
        }
    }
}

fn tail_preview(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        let start = chars.len() - max_chars + 1;
        let tail: String = chars[start..].iter().collect();
        format!("…{tail}")
    }
}

fn format_pin_display(pin: &str) -> String {
    let chars: Vec<char> = pin.trim().chars().collect();
    if chars.len() == 6 {
        format!(
            "{} {} {}   {} {} {}",
            chars[0], chars[1], chars[2], chars[3], chars[4], chars[5]
        )
    } else {
        chars.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")
    }
}

fn draw_bt_category_icon(
    rt: &ID2D1RenderTarget,
    category: BtDeviceCategory,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    if let Some(audio_kind) = category.audio_kind() {
        draw_device_icon(rt, audio_kind, cx, cy, brush);
        return;
    }
    unsafe {
        match category {
            BtDeviceCategory::Keyboard => {
                let body = D2D_RECT_F { left: cx - 8.5, top: cy - 5.2, right: cx + 8.5, bottom: cy + 5.2 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: body, radiusX: 2.0, radiusY: 2.0 },
                    brush,
                    1.4,
                    None,
                );
                for row_y in [cy - 2.3, cy + 0.1] {
                    for col in -2..=2 {
                        let kx = cx + col as f32 * 2.8;
                        rt.FillRectangle(
                            &D2D_RECT_F { left: kx - 0.8, top: row_y - 0.7, right: kx + 0.8, bottom: row_y + 0.7 },
                            brush,
                        );
                    }
                }
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 4.2, y: cy + 2.8 },
                    D2D_POINT_2F { x: cx + 4.2, y: cy + 2.8 },
                    brush,
                    1.4,
                    None,
                );
            }
            BtDeviceCategory::Mouse => {
                let body = D2D_RECT_F { left: cx - 5.2, top: cy - 7.5, right: cx + 5.2, bottom: cy + 7.5 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: body, radiusX: 5.0, radiusY: 5.0 },
                    brush,
                    1.45,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - 7.2 },
                    D2D_POINT_2F { x: cx, y: cy - 1.5 },
                    brush,
                    1.2,
                    None,
                );
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: cx - 1.1, top: cy - 4.6, right: cx + 1.1, bottom: cy - 1.4 },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    },
                    brush,
                );
            }
            BtDeviceCategory::Gamepad => {
                let body = D2D_RECT_F { left: cx - 8.5, top: cy - 4.8, right: cx + 8.5, bottom: cy + 5.2 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: body, radiusX: 4.5, radiusY: 4.5 },
                    brush,
                    1.45,
                    None,
                );
                rt.DrawLine(D2D_POINT_2F { x: cx - 5.8, y: cy + 0.2 }, D2D_POINT_2F { x: cx - 2.2, y: cy + 0.2 }, brush, 1.35, None);
                rt.DrawLine(D2D_POINT_2F { x: cx - 4.0, y: cy - 1.6 }, D2D_POINT_2F { x: cx - 4.0, y: cy + 2.0 }, brush, 1.35, None);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 3.2, y: cy + 1.2 }, radiusX: 1.1, radiusY: 1.1 }, brush);
                rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx + 5.4, y: cy - 1.0 }, radiusX: 1.1, radiusY: 1.1 }, brush);
            }
            BtDeviceCategory::Phone => {
                let body = D2D_RECT_F { left: cx - 4.8, top: cy - 7.8, right: cx + 4.8, bottom: cy + 7.8 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: body, radiusX: 2.0, radiusY: 2.0 },
                    brush,
                    1.45,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 1.8, y: cy - 5.5 },
                    D2D_POINT_2F { x: cx + 1.8, y: cy - 5.5 },
                    brush,
                    1.2,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 2.0, y: cy + 5.4 },
                    D2D_POINT_2F { x: cx + 2.0, y: cy + 5.4 },
                    brush,
                    1.3,
                    None,
                );
            }
            BtDeviceCategory::Computer => {
                let screen = D2D_RECT_F { left: cx - 7.0, top: cy - 5.8, right: cx + 7.0, bottom: cy + 3.2 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: screen, radiusX: 1.6, radiusY: 1.6 },
                    brush,
                    1.4,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 8.8, y: cy + 5.5 },
                    D2D_POINT_2F { x: cx + 8.8, y: cy + 5.5 },
                    brush,
                    1.6,
                    None,
                );
            }
            BtDeviceCategory::Wearable => {
                let case = D2D_RECT_F { left: cx - 4.8, top: cy - 4.8, right: cx + 4.8, bottom: cy + 4.8 };
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: case, radiusX: 2.4, radiusY: 2.4 },
                    brush,
                    1.45,
                    None,
                );
                rt.DrawLine(D2D_POINT_2F { x: cx - 2.6, y: cy - 4.8 }, D2D_POINT_2F { x: cx - 2.6, y: cy - 7.6 }, brush, 1.35, None);
                rt.DrawLine(D2D_POINT_2F { x: cx + 2.6, y: cy - 4.8 }, D2D_POINT_2F { x: cx + 2.6, y: cy - 7.6 }, brush, 1.35, None);
                rt.DrawLine(D2D_POINT_2F { x: cx - 2.6, y: cy + 4.8 }, D2D_POINT_2F { x: cx - 2.6, y: cy + 7.6 }, brush, 1.35, None);
                rt.DrawLine(D2D_POINT_2F { x: cx + 2.6, y: cy + 4.8 }, D2D_POINT_2F { x: cx + 2.6, y: cy + 7.6 }, brush, 1.35, None);
                rt.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx, y: cy - 2.5 }, brush, 1.2, None);
                rt.DrawLine(D2D_POINT_2F { x: cx, y: cy }, D2D_POINT_2F { x: cx + 2.2, y: cy + 0.8 }, brush, 1.2, None);
            }
            _ => draw_bluetooth_icon(rt, cx, cy, 0.95, brush),
        }
    }
}

fn draw_add_icon(rt: &ID2D1RenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    unsafe {
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 5.5, y: cy },
            D2D_POINT_2F { x: cx + 5.5, y: cy },
            brush,
            1.6,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: cx, y: cy - 5.5 },
            D2D_POINT_2F { x: cx, y: cy + 5.5 },
            brush,
            1.6,
            None,
        );
    }
}

fn draw_bluetooth_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    scale: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let pt = |x: f32, y: f32| D2D_POINT_2F { x: cx + x * scale, y: cy + y * scale };
    let stroke = (1.55 * scale).max(1.2);
    let segments = [
        (pt(0.0, -7.2), pt(0.0, 7.2)),
        (pt(0.0, -7.2), pt(4.4, -3.4)),
        (pt(4.4, -3.4), pt(-4.2, 3.6)),
        (pt(0.0, 7.2), pt(4.4, 3.4)),
        (pt(4.4, 3.4), pt(-4.2, -3.6)),
    ];
    unsafe {
        for (a, b) in segments {
            rt.DrawLine(a, b, brush, stroke, None);
        }
    }
}

fn draw_bluetooth_off_icon(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    scale: f32,
    brush: &ID2D1SolidColorBrush,
) {
    draw_bluetooth_icon(rt, cx, cy, scale, brush);
    unsafe {
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 7.5 * scale, y: cy - 7.0 * scale },
            D2D_POINT_2F { x: cx + 7.5 * scale, y: cy + 7.0 * scale },
            brush,
            (1.6 * scale).max(1.3),
            None,
        );
    }
}

fn draw_radar_animation(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    phase: f32,
    theme: &ThemeColors,
    b: &PanelBrushes,
) {
    unsafe {
        for ring in 0..3 {
            let p = (phase * 0.52 + ring as f32 / 3.0) % 1.0;
            let radius = 16.0 + p * 34.0;
            let alpha = (1.0 - p).powf(1.35) * 0.55;
            let ring_col = D2D1_COLOR_F { a: alpha, ..theme.accent };
            if let Ok(rb) = rt.CreateSolidColorBrush(&ring_col, None) {
                rt.DrawEllipse(
                    &D2D1_ELLIPSE { point: D2D_POINT_2F { x: cx, y: cy }, radiusX: radius, radiusY: radius },
                    &rb,
                    1.6 - p * 0.6,
                    None,
                );
            }
        }
        let pulse = 1.0 + 0.06 * (phase * 4.2).sin();
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 19.0 * pulse,
                radiusY: 19.0 * pulse,
            },
            &b.active,
        );
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 19.0 * pulse,
                radiusY: 19.0 * pulse,
            },
            &b.accent,
            1.2,
            None,
        );
        draw_bluetooth_icon(rt, cx, cy, 1.2, &b.accent);
    }
}

fn draw_spinner(
    rt: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    phase: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let base_angle = phase * 5.2;
    let arc_span = std::f32::consts::PI * 1.35;
    let steps = 12usize;
    unsafe {
        for i in 0..steps {
            let a0 = base_angle + arc_span * (i as f32 / steps as f32);
            let a1 = base_angle + arc_span * ((i + 1) as f32 / steps as f32);
            let (s0, c0) = a0.sin_cos();
            let (s1, c1) = a1.sin_cos();
            rt.DrawLine(
                D2D_POINT_2F { x: cx + c0 * radius, y: cy + s0 * radius },
                D2D_POINT_2F { x: cx + c1 * radius, y: cy + s1 * radius },
                brush,
                1.6,
                None,
            );
        }
    }
}

fn draw_signal_bars(
    rt: &ID2D1RenderTarget,
    right: f32,
    cy: f32,
    rssi: i32,
    active_brush: &ID2D1SolidColorBrush,
    muted_brush: &ID2D1SolidColorBrush,
) {
    let level = if rssi >= -58 {
        3
    } else if rssi >= -74 {
        2
    } else if rssi >= -88 {
        1
    } else {
        0
    };
    let heights = [4.0f32, 7.5, 11.0];
    let bottom = cy + 5.5;
    unsafe {
        for (i, &h) in heights.iter().enumerate() {
            let x = right - (3 - i) as f32 * 4.2;
            let brush = if i < level { active_brush } else { muted_brush };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: x, top: bottom - h, right: x + 2.4, bottom },
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                brush,
            );
        }
    }
}

fn draw_home_icon(rt: &ID2D1RenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    let point = |x, y| D2D_POINT_2F { x: cx + x, y: cy + y };
    let segments = [
        (point(-7.0, -0.5), point(0.0, -6.5)),
        (point(0.0, -6.5), point(7.0, -0.5)),
        (point(-5.0, -2.2), point(-5.0, 6.0)),
        (point(-5.0, 6.0), point(5.0, 6.0)),
        (point(5.0, 6.0), point(5.0, -2.2)),
        (point(-1.6, 6.0), point(-1.6, 1.4)),
        (point(-1.6, 1.4), point(1.6, 1.4)),
        (point(1.6, 1.4), point(1.6, 6.0)),
    ];
    unsafe {
        for (start, end) in segments {
            rt.DrawLine(start, end, brush, 1.4, None);
        }
    }
}

fn draw_gear_icon(rt: &ID2D1RenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    unsafe {
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 4.5,
                radiusY: 4.5,
            },
            brush,
            1.6,
            None,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 1.6,
                radiusY: 1.6,
            },
            brush,
        );
        for i in 0..8 {
            let angle = i as f32 * std::f32::consts::FRAC_PI_4;
            let (s, c) = angle.sin_cos();
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + c * 5.0,
                    y: cy + s * 5.0,
                },
                D2D_POINT_2F {
                    x: cx + c * 7.2,
                    y: cy + s * 7.2,
                },
                brush,
                1.7,
                None,
            );
        }
    }
}

fn draw_checkmark(rt: &ID2D1RenderTarget, cx: f32, cy: f32, brush: &ID2D1SolidColorBrush) {
    unsafe {
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 5.0, y: cy + 0.5 },
            D2D_POINT_2F { x: cx - 1.5, y: cy + 4.0 },
            brush,
            1.9,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: cx - 1.5, y: cy + 4.0 },
            D2D_POINT_2F { x: cx + 5.5, y: cy - 3.8 },
            brush,
            1.9,
            None,
        );
    }
}
