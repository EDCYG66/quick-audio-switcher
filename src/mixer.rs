use crate::audio::device_id;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::Media::Audio::{
    AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    ISimpleAudioVolume,
};
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON};

pub const ICON_PX: u32 = 32;

#[derive(Clone, PartialEq)]
pub struct MixerRow {
    pub id: String,
    pub name: String,
    pub icon: Option<Arc<[u8]>>,
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone)]
struct SessionApp {
    key: String,
    name: String,
    icon: Option<Arc<[u8]>>,
}

struct Group {
    row: MixerRow,
    controls: Vec<ISimpleAudioVolume>,
}

#[derive(Default)]
pub struct SessionMixer {
    endpoint: Option<(String, IAudioSessionManager2)>,
    apps: HashMap<String, SessionApp>,
    groups: HashMap<String, Group>,
}

impl SessionMixer {
    pub fn refresh(&mut self, device: Option<IMMDevice>) -> Vec<MixerRow> {
        let Some((device, id)) = device.and_then(|device| device_id(&device).map(|id| (device, id))) else {
            *self = Self::default();
            return Vec::new();
        };
        if self.endpoint.as_ref().is_none_or(|(current, _)| *current != id) {
            *self = Self::default();
            self.endpoint = unsafe { device.Activate(CLSCTX_ALL, None) }.ok().map(|manager| (id, manager));
        }
        let Some((_, manager)) = &self.endpoint else { return Vec::new() };
        let Some((sessions, count)) = (unsafe {
            manager.GetSessionEnumerator().ok().and_then(|sessions| {
                sessions.GetCount().ok().map(|count| (sessions, count))
            })
        }) else {
            *self = Self::default();
            return Vec::new();
        };

        let mut apps = HashMap::new();
        let mut groups: HashMap<String, Group> = HashMap::new();
        for index in 0..count {
            unsafe {
                let Ok(control) = sessions.GetSession(index) else { continue };
                if control.GetState().map_or(true, |state| state == AudioSessionStateExpired) {
                    continue;
                }
                let Ok(session) = control.cast::<IAudioSessionControl2>() else { continue };
                let system = session.IsSystemSoundsSession().0 == 0;
                let pid = session.GetProcessId().unwrap_or_default();
                if !system && pid == std::process::id() { continue }
                let Some(id) = session.GetSessionInstanceIdentifier().ok().and_then(take_string) else { continue };
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { continue };
                let Ok(level) = volume.GetMasterVolume() else { continue };
                let muted = volume.GetMute().is_ok_and(|value| value.as_bool());
                let app = self.apps.remove(&id).unwrap_or_else(|| session_app(&session, &id, pid, system));
                let group = groups.entry(app.key.clone()).or_insert_with(|| Group {
                    row: MixerRow {
                        id: app.key.clone(), name: app.name.clone(), icon: app.icon.clone(), level: 0.0, muted: true,
                    },
                    controls: Vec::new(),
                });
                group.row.level = group.row.level.max(level.clamp(0.0, 1.0));
                group.row.muted &= muted;
                group.controls.push(volume);
                apps.insert(id, app);
            }
        }
        self.apps = apps;
        self.groups = groups;
        let mut rows: Vec<_> = self.groups.values().map(|group| group.row.clone()).collect();
        rows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        rows
    }

    pub fn set_level(&self, id: &str, level: f32) {
        if let Some(group) = self.groups.get(id) {
            for volume in &group.controls {
                unsafe { let _ = volume.SetMasterVolume(level, std::ptr::null()); }
            }
        }
    }
}

fn take_string(value: PWSTR) -> Option<String> {
    if value.is_null() { return None }
    unsafe {
        let string = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        string.filter(|value| !value.trim().is_empty())
    }
}

unsafe fn session_app(session: &IAudioSessionControl2, id: &str, pid: u32, system: bool) -> SessionApp {
    if system {
        return SessionApp { key: "system".into(), name: "系统声音".into(), icon: None };
    }
    let display = session.GetDisplayName().ok().and_then(take_string).filter(|name| !name.starts_with('@'));
    if let Some(path) = process_path(pid) {
        let name = display.or_else(|| Path::new(&path).file_stem().map(|name| name.to_string_lossy().into_owned()));
        return SessionApp {
            key: path.to_lowercase(), name: name.unwrap_or(path.clone()), icon: app_icon(&path),
        };
    }
    SessionApp {
        key: if pid == 0 { id.into() } else { format!("pid:{pid}") },
        name: display.unwrap_or_else(|| {
            if pid == 0 { "音频会话".into() } else { format!("应用程序 ({pid})") }
        }),
        icon: None,
    }
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..length as usize]))
    }
}

fn app_icon(path: &str) -> Option<Arc<[u8]>> {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut icon = HICON::default();
    unsafe {
        if ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut icon), None, 1) != 1 || icon.is_invalid() {
            return None;
        }
        let pixels = icon_pixels(icon);
        let _ = DestroyIcon(icon);
        pixels
    }
}

unsafe fn icon_pixels(icon: HICON) -> Option<Arc<[u8]>> {
    let size = ICON_PX as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size, biHeight: -size, biPlanes: 1, biBitCount: 32, ..Default::default()
        },
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    if dc.is_invalid() { return None }
    let mut data = std::ptr::null_mut();
    let result = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, HANDLE::default(), 0).ok().and_then(|bitmap| {
        let length = (ICON_PX * ICON_PX * 4) as usize;
        data.cast::<u8>().write_bytes(0, length);
        let previous = SelectObject(dc, bitmap);
        let drawn = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL).is_ok();
        let buffer = std::slice::from_raw_parts(data.cast::<u8>(), length);
        let pixels = (drawn && buffer.chunks_exact(4).any(|pixel| pixel[3] != 0)).then(|| Arc::from(buffer));
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap);
        pixels
    });
    let _ = DeleteDC(dc);
    result
}
