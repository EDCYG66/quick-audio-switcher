use crate::config::{AccentColorMode, AppConfig, BackgroundMaterial, ThemeMode};
use windows::core::{w, IInspectable, PCWSTR};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
    D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Factory, ID2D1HwndRenderTarget, D2D1_HWND_RENDER_TARGET_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
};
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DWM_SYSTEMBACKDROP_TYPE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
    REG_VALUE_TYPE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
};

pub const WM_APP_THEME_CHANGED: u32 = 0x8000 + 24;

pub fn ui_font_family(factory: &IDWriteFactory) -> PCWSTR {
    let variable_font = w!("Segoe UI Variable Text");
    unsafe {
        let mut collection = None;
        if factory.GetSystemFontCollection(&mut collection, false).is_ok() {
            if let Some(collection) = collection {
                let mut index = 0;
                let mut found = BOOL::default();
                if collection.FindFamilyName(variable_font, &mut index, &mut found).is_ok()
                    && found.as_bool()
                {
                    return variable_font;
                }
            }
        }
    }
    w!("Segoe UI")
}

pub struct ThemeWatcher {
    settings: UISettings,
    registration: EventRegistrationToken,
}

impl ThemeWatcher {
    pub fn new(hwnd: HWND) -> windows::core::Result<Self> {
        let settings = UISettings::new()?;
        let window = hwnd.0 as usize;
        let handler = TypedEventHandler::<UISettings, IInspectable>::new(move |_, _| {
            unsafe {
                let _ = PostMessageW(HWND(window as _), WM_APP_THEME_CHANGED, WPARAM(0), LPARAM(0));
            }
            Ok(())
        });
        let registration = settings.ColorValuesChanged(&handler)?;
        Ok(Self { settings, registration })
    }
}

impl Drop for ThemeWatcher {
    fn drop(&mut self) {
        let _ = self.settings.RemoveColorValuesChanged(self.registration);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeSpec {
    pub mode: ThemeMode,
    pub accent_mode: AccentColorMode,
    pub custom_accent_rgb: u32,
    pub tint_surface: bool,
    pub acrylic_transparency: u32,
}

impl ThemeSpec {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            mode: cfg.theme_mode,
            accent_mode: cfg.accent_color_mode,
            custom_accent_rgb: cfg.custom_accent_rgb,
            tint_surface: cfg.tint_window_with_accent,
            acrylic_transparency: cfg.acrylic_transparency.min(100),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub is_dark: bool,
    pub tint_surface: bool,
    pub acrylic_transparency: u32,
    pub accent_rgb: u32,
    pub bg: D2D1_COLOR_F,
    backdrop_tint: f32,
    pub surface: D2D1_COLOR_F,
    pub popup_surface: D2D1_COLOR_F,
    pub surface_hover: D2D1_COLOR_F,
    pub surface_active: D2D1_COLOR_F,
    pub card_border: D2D1_COLOR_F,
    pub divider: D2D1_COLOR_F,
    pub text_primary: D2D1_COLOR_F,
    pub text_secondary: D2D1_COLOR_F,
    pub text_muted: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub accent_text: D2D1_COLOR_F,
    pub selection_text: D2D1_COLOR_F,
    pub slider_track: D2D1_COLOR_F,
    pub slider_thumb_outer: D2D1_COLOR_F,
    pub toggle_off_bg: D2D1_COLOR_F,
    pub toggle_off_border: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    pub meter_bg: D2D1_COLOR_F,
    pub meter_ok: D2D1_COLOR_F,
    pub meter_warn: D2D1_COLOR_F,
    pub meter_clip: D2D1_COLOR_F,
    pub window_border_colorref: u32,
}

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_hkcu_dword(subkey: &str, value: &str) -> Option<u32> {
    unsafe {
        let mut hkey = HKEY::default();
        let sk = to_wide_null(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let vn = to_wide_null(value);
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE(0);
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok()
            && kind == REG_DWORD;
        let _ = RegCloseKey(hkey);
        if ok {
            Some(data)
        } else {
            None
        }
    }
}

pub fn transparency_enabled() -> bool {
    read_hkcu_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "EnableTransparency") != Some(0)
}

pub fn is_apps_dark_mode() -> bool {
    // 0 = Dark, 1 = Light
    read_hkcu_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    )
    .map(|v| v == 0)
    .unwrap_or(true)
}

pub fn is_taskbar_dark_mode() -> bool {
    read_hkcu_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "SystemUsesLightTheme",
    )
    .map(|v| v == 0)
    .unwrap_or(true)
}

fn read_accent_rgb(is_dark: bool) -> (u8, u8, u8) {
    let color = if is_dark { UIColorType::AccentLight2 } else { UIColorType::Accent };
    if let Ok(accent) = UISettings::new().and_then(|settings| settings.GetColorValue(color)) {
        return (accent.R, accent.G, accent.B);
    }

    // Windows DWM AccentColor is stored as ABGR
    if let Some(abgr) = read_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor") {
        let r = (abgr & 0xFF) as u8;
        let g = ((abgr >> 8) & 0xFF) as u8;
        let b = ((abgr >> 16) & 0xFF) as u8;
        if is_dark {
            // Lighten slightly for dark mode Win11 Fluent AccentLight2 feel
            let lr = (r as f32 + (255.0 - r as f32) * 0.30).min(255.0) as u8;
            let lg = (g as f32 + (255.0 - g as f32) * 0.30).min(255.0) as u8;
            let lb = (b as f32 + (255.0 - b as f32) * 0.30).min(255.0) as u8;
            return (lr, lg, lb);
        } else {
            return (r, g, b);
        }
    }
    if is_dark {
        (96, 205, 255) // Win11 Default Dark Accent (#60CDFF)
    } else {
        (0, 103, 192) // Win11 Default Light Accent (#0067C0)
    }
}

pub fn rgb_parts(rgb: u32) -> (u8, u8, u8) {
    (((rgb >> 16) & 0xFF) as u8, ((rgb >> 8) & 0xFF) as u8, (rgb & 0xFF) as u8)
}

pub fn rgb_to_hsl(rgb: u32) -> (f32, f32, f32) {
    let (r, g, b) = rgb_parts(rgb);
    let r = r as f32 / 255.0;
    let g = g as f32 / 255.0;
    let b = b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let mut h = if (max - r).abs() < 1e-5 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-5 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> u32 {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c * 0.5;
    let (r1, g1, b1) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let r = ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u32;
    (r << 16) | (g << 8) | b
}

fn color_to_colorref(c: D2D1_COLOR_F) -> u32 {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (b << 16) | (g << 8) | r
}

impl ThemeColors {
    pub fn clear_color(&self, has_backdrop: bool) -> D2D1_COLOR_F {
        if has_backdrop { with_opacity(self.bg, self.backdrop_tint) } else { self.bg }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        Self::resolve(ThemeSpec {
            mode,
            accent_mode: AccentColorMode::System,
            custom_accent_rgb: 0x0078D4,
            tint_surface: true,
            acrylic_transparency: 45,
        })
    }

    pub fn resolve(spec: ThemeSpec) -> Self {
        let is_dark = match spec.mode {
            ThemeMode::System => is_apps_dark_mode(),
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        };
        let (ar, ag, ab) = match spec.accent_mode {
            AccentColorMode::System => read_accent_rgb(is_dark),
            AccentColorMode::Custom => {
                let (r, g, b) = rgb_parts(spec.custom_accent_rgb);
                if is_dark {
                    let raw = rgba(r, g, b, 1.0);
                    // Keep dark-mode accents visible when a very dark custom color is chosen.
                    if relative_luminance(raw) < 0.08 {
                        let lifted = lerp_color(raw, rgba(255, 255, 255, 1.0), 0.34);
                        (
                            (lifted.r * 255.0).round() as u8,
                            (lifted.g * 255.0).round() as u8,
                            (lifted.b * 255.0).round() as u8,
                        )
                    } else {
                        (r, g, b)
                    }
                } else {
                    (r, g, b)
                }
            }
        };
        let accent_rgb = match spec.accent_mode {
            AccentColorMode::System => ((ar as u32) << 16) | ((ag as u32) << 8) | (ab as u32),
            AccentColorMode::Custom => spec.custom_accent_rgb & 0x00FF_FFFF,
        };
        let accent = rgba(ar, ag, ab, 1.0);
        let (tr, tg, tb) = match spec.accent_mode {
            AccentColorMode::System => read_accent_rgb(false),
            AccentColorMode::Custom => rgb_parts(spec.custom_accent_rgb),
        };
        let tint_base = rgba(tr, tg, tb, 1.0);
        let light = rgba(255, 255, 255, 1.0);
        let dark = rgba(0, 0, 0, 1.0);
        // Prefer crisp white toggle knobs on standard vivid accents (e.g. Win11 Blue #0078D4),
        // switching to dark ink only on bright yellow/pastel colors.
        let accent_text = if contrast_ratio(accent, light) >= 3.2
            || contrast_ratio(accent, light) >= contrast_ratio(accent, dark)
        {
            light
        } else {
            dark
        };

        let mut colors = if is_dark {
            Self {
                is_dark: true,
                tint_surface: spec.tint_surface,
                acrylic_transparency: spec.acrylic_transparency.min(100),
                accent_rgb,
                bg: rgba(32, 32, 32, 1.0),              // #202020 Win11 Flyout Dark
                backdrop_tint: 0.0,
                surface: rgba(43, 43, 43, 1.0),         // #2B2B2B Elevated card
                popup_surface: rgba(43, 43, 43, 1.0),
                surface_hover: rgba(56, 56, 56, 1.0),   // #383838 Hover row
                surface_active: rgba(52, 52, 52, 1.0),  // #343434 Active row
                card_border: rgba(255, 255, 255, 0.08),
                divider: rgba(255, 255, 255, 0.08),
                text_primary: rgba(245, 245, 245, 1.0),
                text_secondary: rgba(175, 175, 175, 1.0),
                text_muted: rgba(128, 128, 128, 1.0),
                accent,
                accent_text,
                selection_text: accent,
                slider_track: rgba(255, 255, 255, 0.22),
                slider_thumb_outer: rgba(68, 68, 68, 1.0),
                toggle_off_bg: rgba(45, 45, 45, 1.0),
                toggle_off_border: rgba(160, 160, 160, 0.8),
                danger: rgba(255, 110, 110, 1.0),
                meter_bg: rgba(255, 255, 255, 0.12),
                meter_ok: rgba(76, 209, 110, 1.0),
                meter_warn: rgba(255, 196, 46, 1.0),
                meter_clip: rgba(255, 92, 92, 1.0),
                window_border_colorref: 0x00444444, // COLORREF 0x00BBGGRR
            }
        } else {
            Self {
                is_dark: false,
                tint_surface: spec.tint_surface,
                acrylic_transparency: spec.acrylic_transparency.min(100),
                accent_rgb,
                bg: rgba(243, 243, 243, 1.0),           // #F3F3F3 Win11 Flyout Light
                backdrop_tint: 0.0,
                surface: rgba(251, 251, 251, 1.0),      // #FBFBFB Elevated card
                popup_surface: rgba(251, 251, 251, 1.0),
                surface_hover: rgba(234, 234, 234, 1.0),
                surface_active: rgba(255, 255, 255, 1.0),
                card_border: rgba(0, 0, 0, 0.07),
                divider: rgba(0, 0, 0, 0.08),
                text_primary: rgba(26, 26, 26, 1.0),
                text_secondary: rgba(96, 96, 96, 1.0),
                text_muted: rgba(145, 145, 145, 1.0),
                accent,
                accent_text,
                selection_text: accent,
                slider_track: rgba(0, 0, 0, 0.20),
                slider_thumb_outer: rgba(255, 255, 255, 1.0),
                toggle_off_bg: rgba(245, 245, 245, 1.0),
                toggle_off_border: rgba(110, 110, 110, 0.85),
                danger: rgba(196, 43, 28, 1.0),
                meter_bg: rgba(0, 0, 0, 0.10),
                meter_ok: rgba(16, 152, 72, 1.0),
                meter_warn: rgba(224, 145, 0, 1.0),
                meter_clip: rgba(214, 52, 56, 1.0),
                window_border_colorref: 0x00D0D0D0,
            }
        };

        if spec.tint_surface {
            if is_dark {
                colors.bg = lerp_color(rgba(28, 28, 30, 1.0), tint_base, 0.14);
                colors.surface = lerp_color(rgba(40, 40, 44, 1.0), tint_base, 0.12);
                colors.popup_surface = lerp_color(rgba(36, 36, 40, 1.0), tint_base, 0.13);
                colors.surface_hover = lerp_color(rgba(52, 52, 56, 1.0), tint_base, 0.16);
                colors.card_border = with_opacity(lerp_color(rgba(255, 255, 255, 1.0), accent, 0.35), 0.14);
                colors.divider = with_opacity(lerp_color(rgba(255, 255, 255, 1.0), accent, 0.30), 0.11);
                colors.window_border_colorref = color_to_colorref(lerp_color(rgba(68, 68, 68, 1.0), tint_base, 0.36));
            } else {
                colors.bg = lerp_color(rgba(246, 246, 248, 1.0), tint_base, 0.11);
                colors.surface = lerp_color(rgba(255, 255, 255, 1.0), tint_base, 0.045);
                colors.popup_surface = lerp_color(rgba(255, 255, 255, 1.0), tint_base, 0.06);
                colors.surface_hover = lerp_color(colors.bg, tint_base, 0.12);
                colors.card_border = with_opacity(lerp_color(rgba(0, 0, 0, 1.0), tint_base, 0.45), 0.13);
                colors.divider = with_opacity(lerp_color(rgba(0, 0, 0, 1.0), tint_base, 0.40), 0.10);
                colors.window_border_colorref = color_to_colorref(lerp_color(rgba(205, 205, 205, 1.0), tint_base, 0.36));
            }
        }

        let selection_strength = if is_dark { 0.19 } else { 0.14 };
        colors.surface_active = lerp_color(colors.bg, colors.accent, selection_strength);
        colors.selection_text = lerp_color(colors.accent, colors.text_primary, 0.34);
        if contrast_ratio(colors.selection_text, colors.surface_active) < 4.5 {
            colors.selection_text = colors.text_primary;
        }
        colors
    }

    pub fn with_material(mut self, material: BackgroundMaterial) -> Self {
        let acrylic_t = self.acrylic_transparency.min(100) as f32 / 100.0;
        let acrylic_alpha = (1.0 - acrylic_t) * 0.92;
        self.backdrop_tint = match material {
            BackgroundMaterial::Mica => if self.tint_surface { 0.38 } else { 0.24 },
            BackgroundMaterial::MicaAlt => if self.tint_surface { 0.50 } else { 0.40 },
            BackgroundMaterial::Acrylic => acrylic_alpha,
            BackgroundMaterial::Solid => return self,
        };

        // Let the DWM backdrop supply depth while preserving the chosen accent tint.
        let white = rgba(255, 255, 255, 1.0);
        let ink = if self.is_dark { white } else { rgba(19, 24, 28, 1.0) };
        let surface_scale = if material == BackgroundMaterial::Acrylic {
            1.0 - acrylic_t * 0.42
        } else {
            1.0
        };
        self.popup_surface = lerp_color(self.popup_surface, self.accent, if self.is_dark { 0.045 } else { 0.025 });
        self.surface = if self.tint_surface {
            with_opacity(
                lerp_color(white, self.accent, if self.is_dark { 0.16 } else { 0.08 }),
                (if self.is_dark { 0.10 } else { 0.42 }) * surface_scale,
            )
        } else {
            with_opacity(white, (if self.is_dark { 0.075 } else { 0.30 }) * surface_scale)
        };
        self.surface_hover = with_opacity(ink, if self.is_dark { 0.105 } else { 0.07 });
        self.surface_active = with_opacity(self.accent, if self.is_dark { 0.20 } else { 0.15 });
        self.card_border = with_opacity(ink, 0.13);
        self.divider = with_opacity(ink, 0.09);
        self.slider_track = with_opacity(ink, 0.24);
        self.toggle_off_bg = with_opacity(ink, 0.07);
        self.text_secondary = if self.is_dark { rgba(191, 197, 201, 1.0) } else { rgba(67, 74, 78, 1.0) };
        self
    }
}

fn with_opacity(color: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { a, ..color }
}

pub fn wallpaper_surface(theme: ThemeColors, material: BackgroundMaterial, rgb: [u8; 3]) -> D2D1_COLOR_F {
    let channels = rgb.map(|channel| f32::from(channel) / 255.0);
    let mean = channels.iter().sum::<f32>() / 3.0;
    let base = if theme.is_dark { 0.125 } else { 0.949 };
    let gain = if material == BackgroundMaterial::MicaAlt { 0.32 } else { 0.22 };
    let [r, g, b] = channels.map(|channel| (base + (channel - mean) * gain).clamp(0.0, 1.0));
    D2D1_COLOR_F { r, g, b, a: 1.0 }
}

fn relative_luminance(color: D2D1_COLOR_F) -> f32 {
    fn linear(channel: f32) -> f32 {
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    }
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast_ratio(first: D2D1_COLOR_F, second: D2D1_COLOR_F) -> f32 {
    let first = relative_luminance(first);
    let second = relative_luminance(second);
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WindowAppearance {
    pub is_dark: bool,
    pub border_color: u32,
    pub material: BackgroundMaterial,
}

pub fn supports_window_materials(hwnd: HWND) -> bool {
    let mut backdrop = DWM_SYSTEMBACKDROP_TYPE::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&mut backdrop as *mut DWM_SYSTEMBACKDROP_TYPE).cast(),
            std::mem::size_of_val(&backdrop) as u32,
        ).is_ok()
    }
}

pub fn apply_window_appearance(hwnd: HWND, appearance: WindowAppearance) -> bool {
    let backdrop = match appearance.material {
        BackgroundMaterial::Mica => DWMSBT_MAINWINDOW,
        BackgroundMaterial::MicaAlt => DWMSBT_TABBEDWINDOW,
        BackgroundMaterial::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackgroundMaterial::Solid => DWMSBT_NONE,
    };
    unsafe {
        let _ = set_window_attribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &(appearance.is_dark as u32));
        let has_backdrop = appearance.material != BackgroundMaterial::Solid
            && DwmExtendFrameIntoClientArea(hwnd, &MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            }).is_ok()
            && set_window_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop).is_ok();
        if !has_backdrop {
            let _ = set_window_attribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &DWMSBT_NONE);
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        }
        let border_color = if has_backdrop { u32::MAX } else { appearance.border_color };
        let _ = set_window_attribute(hwnd, DWMWA_BORDER_COLOR, &border_color);
        // Notify DWM even when the popup's size and position do not change.
        let _ = SetWindowPos(
            hwnd, None, 0, 0, 0, 0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
        );
        has_backdrop
    }
}

unsafe fn set_window_attribute<T>(
    hwnd: HWND,
    attribute: DWMWINDOWATTRIBUTE,
    value: &T,
) -> windows::core::Result<()> {
    DwmSetWindowAttribute(hwnd, attribute, (value as *const T).cast(), std::mem::size_of::<T>() as u32)
}

pub fn create_window_target(
    factory: &ID2D1Factory,
    hwnd: HWND,
    dpi: f32,
    width: u32,
    height: u32,
    has_backdrop: bool,
) -> windows::core::Result<ID2D1HwndRenderTarget> {
    let mut properties = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: if has_backdrop { D2D1_ALPHA_MODE_PREMULTIPLIED } else { D2D1_ALPHA_MODE_IGNORE },
        },
        dpiX: dpi,
        dpiY: dpi,
        ..Default::default()
    };
    let window = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd,
        pixelSize: D2D_SIZE_U { width: width.max(1), height: height.max(1) },
        presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    };
    unsafe {
        factory.CreateHwndRenderTarget(&properties, &window).or_else(|_| {
            properties.r#type = D2D1_RENDER_TARGET_TYPE_SOFTWARE;
            factory.CreateHwndRenderTarget(&properties, &window)
        })
    }
}

pub fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_roundtrip_and_custom_theme_tinting() {
        for rgb in [0x0078D4, 0xE3008C, 0x10893E, 0xFFB900, 0x8764B8] {
            let (h, s, l) = rgb_to_hsl(rgb);
            let back = hsl_to_rgb(h, s, l);
            let (r1, g1, b1) = rgb_parts(rgb);
            let (r2, g2, b2) = rgb_parts(back);
            assert!(r1.abs_diff(r2) <= 2 && g1.abs_diff(g2) <= 2 && b1.abs_diff(b2) <= 2);
        }

        let tinted = ThemeColors::resolve(ThemeSpec {
            mode: ThemeMode::Light,
            accent_mode: AccentColorMode::Custom,
            custom_accent_rgb: 0xE3008C,
            tint_surface: true,
            acrylic_transparency: 45,
        });
        let neutral = ThemeColors::resolve(ThemeSpec {
            mode: ThemeMode::Light,
            accent_mode: AccentColorMode::Custom,
            custom_accent_rgb: 0xE3008C,
            tint_surface: false,
            acrylic_transparency: 45,
        });
        // Tinted light pink background has noticeably higher R than G compared to neutral gray.
        assert!(tinted.bg.r - tinted.bg.g > 0.05);
        assert!((neutral.bg.r - neutral.bg.g).abs() < 0.001);
        // Win11 blue accent keeps crisp white toggle knob.
        let blue = ThemeColors::resolve(ThemeSpec {
            mode: ThemeMode::Light,
            accent_mode: AccentColorMode::Custom,
            custom_accent_rgb: 0x0078D4,
            tint_surface: true,
            acrylic_transparency: 45,
        });
        assert!(blue.accent_text.r > 0.9);
        // Higher Acrylic transparency lowers backdrop clear alpha monotonically.
        let opaque_acrylic = ThemeColors::resolve(ThemeSpec {
            mode: ThemeMode::Light,
            accent_mode: AccentColorMode::Custom,
            custom_accent_rgb: 0x0078D4,
            tint_surface: true,
            acrylic_transparency: 10,
        }).with_material(BackgroundMaterial::Acrylic);
        let clear_acrylic = ThemeColors::resolve(ThemeSpec {
            mode: ThemeMode::Light,
            accent_mode: AccentColorMode::Custom,
            custom_accent_rgb: 0x0078D4,
            tint_surface: true,
            acrylic_transparency: 90,
        }).with_material(BackgroundMaterial::Acrylic);
        assert!(opaque_acrylic.clear_color(true).a > clear_acrylic.clear_color(true).a + 0.6);
    }
}
