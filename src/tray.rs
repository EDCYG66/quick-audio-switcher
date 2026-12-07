use crate::audio::AudioDevice;
use crate::config::ThemeMode;
use crate::theme::is_taskbar_dark_mode;
use crate::tray_pin::{set_icon_promoted, supports_icon_promotion};
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NOSOUND, NIIF_WARNING,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    KillTimer, SetForegroundWindow, SetTimer, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON,
};

pub const WM_APP_TRAY: u32 = 0x8000 + 1;
const TRAY_UID: u32 = 1001;
pub const TRAY_PIN_TIMER: usize = 7002;

// Context menu command IDs
pub const CMD_OPEN_PANEL: usize = 2001;
pub const CMD_CYCLE_NEXT: usize = 2002;
pub const CMD_TOGGLE_SYNC_COMM: usize = 2003;
pub const CMD_TOGGLE_AUTOSTART: usize = 2004;
pub const CMD_CYCLE_THEME: usize = 2006;
pub const CMD_EXIT: usize = 2005;
pub const CMD_DEVICE_BASE: usize = 3000;

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    dark_mode: bool,
    added: bool,
    pinned: bool,
    pin_retries: u8,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, tooltip: &str, pinned: bool) -> Self {
        let dark = is_taskbar_dark_mode();
        let hicon = create_speaker_icon(dark);
        let mut tray = Self {
            hwnd,
            hicon,
            dark_mode: dark,
            added: false,
            pinned,
            pin_retries: 0,
        };
        tray.add(tooltip);
        tray
    }

    fn build_nid(&self, tooltip: &str) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.hicon,
            ..Default::default()
        };
        let wide: Vec<u16> = tooltip.encode_utf16().take(127).collect();
        for (i, ch) in wide.into_iter().enumerate() {
            nid.szTip[i] = ch;
        }
        nid
    }

    pub fn add(&mut self, tooltip: &str) {
        let nid = self.build_nid(tooltip);
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
        if self.added && supports_icon_promotion() {
            self.set_pinned(self.pinned);
        }
    }

    pub fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
        self.pin_retries = 20;
        self.retry_pin();
        if self.pin_retries != 0 {
            // Explorer can publish the new icon record shortly after NIM_ADD returns.
            unsafe { let _ = SetTimer(self.hwnd, TRAY_PIN_TIMER, 150, None); }
        }
    }

    pub fn retry_pin(&mut self) {
        if self.pin_retries > 0 {
            self.pin_retries -= 1;
            if set_icon_promoted(TRAY_UID, self.pinned) {
                self.pin_retries = 0;
            }
        }
        if self.pin_retries == 0 {
            unsafe { let _ = KillTimer(self.hwnd, TRAY_PIN_TIMER); }
        }
    }

    pub fn update(&mut self, tooltip: &str) {
        let dark = is_taskbar_dark_mode();
        if dark != self.dark_mode {
            self.dark_mode = dark;
            let new_icon = create_speaker_icon(dark);
            unsafe {
                if !self.hicon.is_invalid() {
                    let _ = DestroyIcon(self.hicon);
                }
            }
            self.hicon = new_icon;
        }
        if self.added {
            unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &self.build_nid(tooltip)); }
        } else {
            self.add(tooltip);
        }
    }

    pub fn show_output_failure(&self, device_name: &str, reason: &str) {
        let mut notice = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_WARNING | NIIF_NOSOUND,
            ..Default::default()
        };
        let title = "播放设备检测失败";
        for (target, ch) in notice.szInfoTitle.iter_mut().zip(title.encode_utf16()) {
            *target = ch;
        }
        let message = format!("{reason}\n{device_name}");
        let message_capacity = notice.szInfo.len() - 1;
        for (target, ch) in notice.szInfo[..message_capacity].iter_mut().zip(message.encode_utf16()) {
            *target = ch;
        }
        unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &notice); }
    }
}

pub fn show_context_menu(
    hwnd: HWND,
    devices: &[AudioDevice],
    sync_comm: bool,
    autostart: bool,
    theme_mode: ThemeMode,
) {
    unsafe {
        let Ok(hmenu) = CreatePopupMenu() else {
            return;
        };
        append_item(hmenu, CMD_OPEN_PANEL, "打开快速切换面板", false);
        append_item(hmenu, CMD_CYCLE_NEXT, "轮换下一个播放设备", false);
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());

        for (idx, dev) in devices.iter().take(12).enumerate() {
            let label = if dev.subtitle.is_empty() {
                dev.name.clone()
            } else {
                format!("{} ({})", dev.name, dev.subtitle)
            };
            append_item(hmenu, CMD_DEVICE_BASE + idx, &label, dev.is_default);
        }

        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        append_item(
            hmenu,
            CMD_CYCLE_THEME,
            &format!("外观主题：{}（点击切换）", theme_mode.label()),
            false,
        );
        append_item(hmenu, CMD_TOGGLE_SYNC_COMM, "同步切换默认通信设备", sync_comm);
        append_item(hmenu, CMD_TOGGLE_AUTOSTART, "开机自动启动", autostart);
        let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        append_item(hmenu, CMD_EXIT, "退出 QuickAudioSwitcher", false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(hmenu);
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TRAY_PIN_TIMER);
            if self.added {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: TRAY_UID,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.hicon.is_invalid() {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

fn append_item(
    hmenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    id: usize,
    text: &str,
    checked: bool,
) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = if checked {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    };
    unsafe {
        let _ = AppendMenuW(hmenu, flags, id, PCWSTR(wide.as_ptr()));
    }
}

/// Programmatically render a crisp, anti-aliased 32x32 ARGB Win11-style speaker + quick-bolt icon.
pub fn create_speaker_icon(dark_taskbar: bool) -> HICON {
    const SIZE: i32 = 32;
    let mut pixels = vec![0u32; (SIZE * SIZE) as usize];

    let (fg_r, fg_g, fg_b): (f32, f32, f32) = if dark_taskbar {
        (246.0, 246.0, 246.0)
    } else {
        (28.0, 28.0, 28.0)
    };
    let (acc_r, acc_g, acc_b): (f32, f32, f32) = if dark_taskbar {
        (96.0, 205.0, 255.0)
    } else {
        (0.0, 103.0, 192.0)
    };

    // 4x4 supersampling for razor-sharp edges at 100%–200% DPI
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut fg_cov = 0.0f32;
            let mut acc_cov = 0.0f32;

            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;

                    // Speaker body (left rectangle + trapezoid cone)
                    let in_rect = (3.0..=9.0).contains(&px) && (11.5..=20.5).contains(&py);
                    let in_cone = if (9.0..=17.5).contains(&px) {
                        let t = (px - 9.0) / 8.5;
                        let half_h = 4.5 + t * 6.5;
                        (py - 16.0).abs() <= half_h
                    } else {
                        false
                    };

                    // Inner sound arc (accent color)
                    let dx = px - 17.5;
                    let dy = py - 16.0;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let in_arc1 = dx > 1.2 && dy.abs() <= dx * 1.15 && (dist - 5.2).abs() <= 1.25;
                    let in_arc2 = dx > 2.0 && dy.abs() <= dx * 1.25 && (dist - 9.8).abs() <= 1.25;

                    if in_rect || in_cone {
                        fg_cov += 1.0 / 16.0;
                    } else if in_arc1 || in_arc2 {
                        acc_cov += 1.0 / 16.0;
                    }
                }
            }

            let total_a = (fg_cov + acc_cov).clamp(0.0, 1.0);
            if total_a > 0.001 {
                let r = (fg_r * fg_cov + acc_r * acc_cov) / (fg_cov + acc_cov);
                let g = (fg_g * fg_cov + acc_g * acc_cov) / (fg_cov + acc_cov);
                let b = (fg_b * fg_cov + acc_b * acc_cov) / (fg_cov + acc_cov);
                // BGRA premultiplied (standard for Windows 32-bit HICON)
                let a8 = (total_a * 255.0).round() as u32;
                let r8 = ((r * total_a).round() as u32).min(255);
                let g8 = ((g * total_a).round() as u32).min(255);
                let b8 = ((b * total_a).round() as u32).min(255);
                pixels[(y * SIZE + x) as usize] = (a8 << 24) | (r8 << 16) | (g8 << 8) | b8;
            }
        }
    }

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(hbm_color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        if !bits.is_null() {
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr(),
                bits as *mut u32,
                (SIZE * SIZE) as usize,
            );
        }
        let hbm_mask: HBITMAP = CreateBitmap(SIZE, SIZE, 1, 1, None);
        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        hicon
    }
}
