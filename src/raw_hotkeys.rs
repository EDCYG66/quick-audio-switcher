use crate::config::{AppConfig, HotkeyAction, HotkeyTarget};
use std::collections::HashSet;
use std::mem::size_of;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RAWKEYBOARD, RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEKEYBOARD,
};
use windows::Win32::UI::WindowsAndMessaging::RI_KEY_BREAK;

#[derive(Default)]
pub struct RawHotkeys {
    pressed: [bool; HotkeyAction::AUDIO_SHORTCUTS.len()],
    pressed_devices: HashSet<String>,
}

pub fn register(hwnd: HWND, enable: bool) -> windows::core::Result<()> {
    // Only request background keyboard input. Leave the foreground application's input intact.
    let keyboard = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x06,
        dwFlags: if enable { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if enable { hwnd } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32) }
}

impl RawHotkeys {
    pub fn event(&mut self, input: LPARAM, config: &AppConfig) -> Option<HotkeyTarget> {
        let key = read_key(input)?;
        self.match_key(config, u32::from(key.VKey), u32::from(key.Flags) & RI_KEY_BREAK == 0, modifiers())
    }

    fn match_key(&mut self, config: &AppConfig, key: u32, down: bool, modifiers: u32) -> Option<HotkeyTarget> {
        let mut result = None;
        for (action, pressed) in HotkeyAction::AUDIO_SHORTCUTS.into_iter().zip(&mut self.pressed) {
            let spec = config.hotkey(action);
            if !spec.is_valid() || spec.vk != key {
                continue;
            }
            let repeat_event = std::mem::replace(pressed, down);
            if down && spec.modifiers == modifiers && (!repeat_event || action.repeat()) {
                result = result.or(Some(HotkeyTarget::Action(action)));
            }
        }
        for (device_id, &spec) in &config.device_hotkeys {
            if !spec.is_valid() || spec.vk != key {
                continue;
            }
            let was_pressed = if down {
                !self.pressed_devices.insert(device_id.clone())
            } else {
                self.pressed_devices.remove(device_id);
                false
            };
            if down && spec.modifiers == modifiers && !was_pressed {
                result = result.or_else(|| Some(HotkeyTarget::Device(device_id.clone())));
            }
        }
        result
    }
}

fn read_key(input: LPARAM) -> Option<RAWKEYBOARD> {
    let mut data = RAWINPUT::default();
    let header_size = size_of::<RAWINPUTHEADER>() as u32;
    let mut size = size_of::<RAWINPUT>() as u32;
    let bytes = unsafe {
        GetRawInputData(HRAWINPUT(input.0 as _), RID_INPUT, Some((&mut data as *mut RAWINPUT).cast()), &mut size, header_size)
    };
    // A keyboard packet may be shorter than RAWINPUT because its union also holds mouse data.
    if bytes == u32::MAX || bytes < header_size + size_of::<RAWKEYBOARD>() as u32
        || data.header.dwType != RIM_TYPEKEYBOARD.0
    {
        return None;
    }
    Some(unsafe { data.data.keyboard })
}

fn modifiers() -> u32 {
    let down = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
    u32::from(down(VK_MENU.0))
        | (u32::from(down(VK_CONTROL.0)) << 1)
        | (u32::from(down(VK_SHIFT.0)) << 2)
        | (u32::from(down(VK_LWIN.0) || down(VK_RWIN.0)) << 3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::HotkeySpec;

    #[test]
    fn only_configured_audio_shortcuts_match_and_cycle_does_not_repeat() {
        let mut config = AppConfig::default();
        config.volume_up_hotkey = HotkeySpec { modifiers: 6, vk: 0x26 };
        config.volume_down_hotkey = HotkeySpec { modifiers: 6, vk: 0x28 };
        config.cycle_capture_hotkey = HotkeySpec { modifiers: 3, vk: 0x4d };
        config.play_pause_hotkey = HotkeySpec { modifiers: 6, vk: 0x50 };
        config.previous_track_hotkey = HotkeySpec { modifiers: 6, vk: 0x25 };
        config.next_track_hotkey = HotkeySpec { modifiers: 6, vk: 0x27 };
        config.set_device_hotkey("dev-1", HotkeySpec { modifiers: 3, vk: 0x31 });
        let mut keys = RawHotkeys::default();
        assert_eq!(keys.match_key(&config, 0x41, true, 3), None);
        assert_eq!(keys.match_key(&config, 0x53, true, 3), Some(HotkeyTarget::Action(HotkeyAction::Cycle)));
        assert_eq!(keys.match_key(&config, 0x53, true, 3), None);
        assert_eq!(keys.match_key(&config, 0x53, false, 0), None);
        assert_eq!(keys.match_key(&config, 0x53, true, 3), Some(HotkeyTarget::Action(HotkeyAction::Cycle)));
        assert_eq!(keys.match_key(&config, 0x26, true, 2), None);
        assert_eq!(keys.match_key(&config, 0x26, true, 6), Some(HotkeyTarget::Action(HotkeyAction::VolumeUp)));
        assert_eq!(keys.match_key(&config, 0x28, true, 6), Some(HotkeyTarget::Action(HotkeyAction::VolumeDown)));
        for (key, modifiers, action) in [
            (0x4d, 3, HotkeyAction::CycleCapture),
            (0x50, 6, HotkeyAction::PlayPause),
            (0x25, 6, HotkeyAction::PreviousTrack),
            (0x27, 6, HotkeyAction::NextTrack),
        ] {
            assert_eq!(keys.match_key(&config, key, true, modifiers), Some(HotkeyTarget::Action(action)));
            assert_eq!(keys.match_key(&config, key, true, modifiers), None);
        }
        assert_eq!(keys.match_key(&config, 0x26, true, 6), Some(HotkeyTarget::Action(HotkeyAction::VolumeUp)));
        // Per-device quick-switch hotkey triggers once per press and respects modifiers
        assert_eq!(keys.match_key(&config, 0x31, true, 2), None);
        assert_eq!(keys.match_key(&config, 0x31, false, 0), None);
        assert_eq!(keys.match_key(&config, 0x31, true, 3), Some(HotkeyTarget::Device("dev-1".to_string())));
        assert_eq!(keys.match_key(&config, 0x31, true, 3), None);
        assert_eq!(keys.match_key(&config, 0x31, false, 0), None);
        assert_eq!(keys.match_key(&config, 0x31, true, 3), Some(HotkeyTarget::Device("dev-1".to_string())));
    }
}
