use crate::config::AppConfig;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use windows::core::{s, w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub exe_name: String,
    pub exe_path: String,
    pub title: String,
}

pub fn normalize_rule(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.replace('/', "\\"))
}

pub fn rule_key(rule: &str) -> String {
    rule.trim().replace('/', "\\").to_ascii_lowercase()
}

pub fn display_parts(rule: &str) -> (String, String) {
    let normalized = rule.trim().replace('/', "\\");
    if normalized.contains('\\') {
        let name = Path::new(&normalized)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&normalized)
            .to_string();
        (name, normalized)
    } else {
        (normalized, "按程序名称匹配".to_string())
    }
}

pub fn matches_rule(rule: &str, exe_path: &str) -> bool {
    let rule_norm = rule_key(rule);
    if rule_norm.is_empty() {
        return false;
    }
    let path_norm = rule_key(exe_path);
    if rule_norm.contains('\\') {
        return path_norm == rule_norm;
    }
    let file_name = Path::new(&path_norm)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&path_norm);
    if file_name == rule_norm {
        return true;
    }
    let file_stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    file_stem == rule_norm
}

pub fn is_path_allowed(blacklist: &[String], exe_path: Option<&str>) -> bool {
    !exe_path.is_some_and(|path| blacklist.iter().any(|rule| matches_rule(rule, path)))
}

pub fn foreground_process_allowed(cfg: &AppConfig) -> bool {
    if cfg.hotkey_blacklist.is_empty() {
        return true;
    }
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return true;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(fg, Some(&mut pid));
    }
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return true;
    }
    let path = process_path(pid);
    is_path_allowed(&cfg.hotkey_blacklist, path.as_deref())
}

pub fn running_apps() -> Vec<RunningApp> {
    struct Collector {
        self_pid: u32,
        map: HashMap<String, RunningApp>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let collector = &mut *(lparam.0 as *mut Collector);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return BOOL(1);
        }
        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == collector.self_pid {
            return BOOL(1);
        }
        let Some(path) = process_path(pid) else {
            return BOOL(1);
        };
        let key = rule_key(&path);
        if collector.map.contains_key(&key) {
            return BOOL(1);
        }
        let mut title_buf = vec![0u16; (title_len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut title_buf) as usize;
        let title = String::from_utf16_lossy(&title_buf[..copied]).trim().to_string();
        if title.is_empty() {
            return BOOL(1);
        }
        let exe_name = Path::new(&path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&path)
            .to_string();
        // Skip Windows shell host windows that are not user applications.
        let lower_name = exe_name.to_ascii_lowercase();
        if matches!(
            lower_name.as_str(),
            "applicationframehost.exe" | "textinputhost.exe" | "shellexperiencehost.exe" | "searchhost.exe"
        ) {
            return BOOL(1);
        }
        collector.map.insert(
            key,
            RunningApp {
                exe_name,
                exe_path: path,
                title,
            },
        );
        BOOL(1)
    }

    let mut collector = Collector {
        self_pid: unsafe { GetCurrentProcessId() },
        map: HashMap::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut collector as *mut Collector as isize));
    }
    let mut list: Vec<RunningApp> = collector.map.into_values().collect();
    list.sort_by(|a, b| {
        a.exe_name
            .to_ascii_lowercase()
            .cmp(&b.exe_name.to_ascii_lowercase())
    });
    list
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&path[..length as usize]))
    }
}

#[repr(C)]
struct OpenFileNameW {
    l_struct_size: u32,
    hwnd_owner: isize,
    h_instance: isize,
    lpstr_filter: *const u16,
    lpstr_custom_filter: *mut u16,
    n_max_cust_filter: u32,
    n_filter_index: u32,
    lpstr_file: *mut u16,
    n_max_file: u32,
    lpstr_file_title: *mut u16,
    n_max_file_title: u32,
    lpstr_initial_dir: *const u16,
    lpstr_title: *const u16,
    flags: u32,
    n_file_offset: u16,
    n_file_extension: u16,
    lpstr_def_ext: *const u16,
    l_cust_data: isize,
    lpfn_hook: isize,
    lp_template_name: *const u16,
    pv_reserved: *mut c_void,
    dw_reserved: u32,
    flags_ex: u32,
}

const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

pub fn browse_exe_dialog(owner: HWND) -> Option<String> {
    type GetOpenFileNameFn = unsafe extern "system" fn(*mut OpenFileNameW) -> i32;
    unsafe {
        let comdlg = LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let proc = GetProcAddress(comdlg, s!("GetOpenFileNameW"))?;
        let get_open_file_name: GetOpenFileNameFn = std::mem::transmute(proc);

        let filter: Vec<u16> = "应用程序 (*.exe)\0*.exe\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let title: Vec<u16> = "选择应用程序可执行文件".encode_utf16().chain([0]).collect();
        let mut file_buf = vec![0u16; 32_768];

        let mut ofn = OpenFileNameW {
            l_struct_size: size_of::<OpenFileNameW>() as u32,
            hwnd_owner: owner.0 as isize,
            h_instance: 0,
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: std::ptr::null(),
            lpstr_title: title.as_ptr(),
            flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: PCWSTR(w!("exe").as_ptr()).0,
            l_cust_data: 0,
            lpfn_hook: 0,
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        if get_open_file_name(&mut ofn) != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let selected = String::from_utf16_lossy(&file_buf[..end]);
            normalize_rule(&selected)
        } else {
            None
        }
    }
}

pub fn read_clipboard_text() -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    extern "system" {
        fn OpenClipboard(hwnd: isize) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> isize;
        fn GlobalLock(hmem: isize) -> *const u16;
        fn GlobalUnlock(hmem: isize) -> i32;
    }
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let mut result = None;
        if handle != 0 {
            let ptr = GlobalLock(handle);
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let raw = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                result = Some(raw);
                let _ = GlobalUnlock(handle);
            }
        }
        let _ = CloseClipboard();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_matches_full_paths_and_process_names() {
        assert_eq!(
            normalize_rule("  \"C:/Program Files/Adobe/Photoshop.exe\"  ").as_deref(),
            Some(r"C:\Program Files\Adobe\Photoshop.exe")
        );
        assert!(matches_rule(
            r"C:\Program Files\Adobe\Photoshop.exe",
            r"c:\program files\adobe\photoshop.exe"
        ));
        assert!(!matches_rule(
            r"C:\Program Files\Adobe\Photoshop.exe",
            r"D:\Tools\Photoshop.exe"
        ));
        assert!(matches_rule("chrome.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
        assert!(matches_rule("Code", r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe"));
        assert!(!matches_rule("firefox.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
    }

    #[test]
    fn evaluates_global_scope_excluding_blacklist() {
        let blacklist = vec![r"C:\Games\Valorant.exe".to_string(), "photoshop.exe".to_string()];
        assert!(is_path_allowed(&[], Some(r"C:\Games\Valorant.exe")));
        assert!(!is_path_allowed(&blacklist, Some(r"C:\Games\Valorant.exe")));
        assert!(!is_path_allowed(&blacklist, Some(r"c:\games\valorant.exe")));
        assert!(!is_path_allowed(&blacklist, Some(r"D:\Adobe\Photoshop.exe")));
        assert!(is_path_allowed(&blacklist, Some(r"C:\Windows\notepad.exe")));
        assert!(is_path_allowed(&blacklist, None));
    }
}
