use std::time::{Duration, Instant};
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, LPARAM, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CreateMutexW, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW,
    SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT,
};

pub const WM_APP_SHOW_PANEL: u32 = 0x8000 + 21;

pub enum Instance {
    Primary(InstanceLock),
    ActivatedExisting,
    Busy,
}

pub struct InstanceLock(HANDLE);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn acquire(panel_class: PCWSTR) -> Result<Instance> {
    unsafe {
        let station = object_name(HANDLE(GetProcessWindowStation()?.0))?;
        // Global hotkeys (RegisterHotKey) are shared across the whole window station,
        // so single-instance locking must be scoped per station rather than per desktop.
        let name = HSTRING::from(mutex_name(&station));
        let mutex = CreateMutexW(None, false, &name)?;
        let deadline = Instant::now() + Duration::from_secs(4);

        let outcome = loop {
            match WaitForSingleObject(mutex, 75) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => return Ok(Instance::Primary(InstanceLock(mutex))),
                WAIT_TIMEOUT => {}
                _ => break Err(Error::from_win32()),
            }

            // The other process may still be initializing, or may be about to exit.
            if let Ok(window) = FindWindowW(panel_class, PCWSTR::null()) {
                let mut process_id = 0;
                if GetWindowThreadProcessId(window, Some(&mut process_id)) != 0 {
                    let _ = AllowSetForegroundWindow(process_id);
                    let mut acknowledged = 0;
                    let delivered = SendMessageTimeoutW(
                        window,
                        WM_APP_SHOW_PANEL,
                        WPARAM(0),
                        LPARAM(0),
                        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                        400,
                        Some(&mut acknowledged),
                    );
                    if delivered.0 != 0 && acknowledged == 1 {
                        break Ok(Instance::ActivatedExisting);
                    }
                }
            }

            if Instant::now() >= deadline {
                break Ok(Instance::Busy);
            }
        };

        let _ = CloseHandle(mutex);
        outcome
    }
}

unsafe fn object_name(handle: HANDLE) -> Result<String> {
    let mut name = [0u16; 256];
    GetUserObjectInformationW(
        handle,
        UOI_NAME,
        Some(name.as_mut_ptr().cast()),
        std::mem::size_of_val(&name) as u32,
        None,
    )?;
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..end]))
}

fn mutex_name(station: &str) -> String {
    format!("Local\\QuickAudioSwitcher.v2.{station}")
}

#[cfg(test)]
mod tests {
    use super::mutex_name;

    #[test]
    fn mutex_is_scoped_by_window_station() {
        assert_eq!(mutex_name("WinSta0"), "Local\\QuickAudioSwitcher.v2.WinSta0");
    }
}
