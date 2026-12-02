use std::os::windows::ffi::OsStrExt;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SAM_FLAGS, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};

const ICON_SETTINGS: PCWSTR = w!("Control Panel\\NotifyIconSettings");

pub fn supports_icon_promotion() -> bool {
    Key::open(HKEY_CURRENT_USER, ICON_SETTINGS, KEY_READ).is_some()
}

struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, name: PCWSTR, rights: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(parent, name, 0, rights, &mut key).ok().ok()? };
        Some(Self(key))
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { let _ = RegCloseKey(self.0); }
    }
}

pub fn set_icon_promoted(uid: u32, promoted: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe_path: Vec<u16> = exe.as_os_str().encode_wide().collect();
    // The shell may record the long spelling even when the process was opened through an 8.3 path.
    let canonical_path = exe.canonicalize().ok()
        .map(|path| path.as_os_str().encode_wide().collect::<Vec<_>>());
    let Some(settings) = Key::open(HKEY_CURRENT_USER, ICON_SETTINGS, KEY_READ) else {
        return false;
    };

    // Explorer creates these records. Match both the executable and icon UID before writing.
    for index in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let enumerated = unsafe {
            RegEnumKeyExW(settings.0, index, PWSTR(name.as_mut_ptr()), &mut length,
                None, PWSTR::null(), None, None)
        };
        if enumerated.0 != 0 {
            break;
        }
        let name = PCWSTR(name.as_ptr());
        if read_dword(settings.0, name, w!("UID")) != Some(uid) {
            continue;
        }
        let Some(path) = read_path(settings.0, name) else { continue };
        if !same_executable(&exe_path, &path)
            && !canonical_path.as_ref().is_some_and(|canonical| same_executable(canonical, &path))
        {
            continue;
        }

        let value = u32::from(promoted);
        if read_dword(settings.0, name, w!("IsPromoted")) == Some(value) {
            return true;
        }
        let Some(icon) = Key::open(settings.0, name, KEY_SET_VALUE) else { return false };
        return unsafe {
            RegSetValueExW(icon.0, w!("IsPromoted"), 0, REG_DWORD, Some(&value.to_le_bytes())).is_ok()
        };
    }
    false
}

fn read_dword(key: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        RegGetValueW(key, subkey, name, RRF_RT_REG_DWORD, None,
            Some((&mut value as *mut u32).cast()), Some(&mut size)).ok().ok()?;
    }
    Some(value)
}

fn read_path(key: HKEY, subkey: PCWSTR) -> Option<Vec<u16>> {
    let mut size = 0;
    let name = w!("ExecutablePath");
    unsafe { RegGetValueW(key, subkey, name, RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().ok()?; }
    let mut path = vec![0u16; (size as usize).div_ceil(2)];
    unsafe {
        RegGetValueW(key, subkey, name, RRF_RT_REG_SZ, None,
            Some(path.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
    }
    let end = path.iter().position(|&unit| unit == 0).unwrap_or(path.len());
    path.truncate(end);
    Some(path)
}

fn same_executable(left: &[u16], right: &[u16]) -> bool {
    const LONG_PATH_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    let left = left.strip_prefix(&LONG_PATH_PREFIX).unwrap_or(left);
    let right = right.strip_prefix(&LONG_PATH_PREFIX).unwrap_or(right);
    left == right || match (String::from_utf16(left), String::from_utf16(right)) {
        (Ok(left), Ok(right)) => left.to_lowercase() == right.to_lowercase(),
        _ => false,
    }
}
