use std::sync::OnceLock;
use windows::core::{s, w, HRESULT};
use windows::Win32::Foundation::{BOOL, FARPROC, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetDeviceCaps, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    HMONITOR, LOGPIXELSX, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI, MONITOR_DPI_TYPE,
    PROCESS_DPI_AWARENESS, PROCESS_PER_MONITOR_DPI_AWARE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, SetProcessDPIAware, SystemParametersInfoW, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

type SetDpiContext = unsafe extern "system" fn(DPI_AWARENESS_CONTEXT) -> BOOL;
type SetDpiAwareness = unsafe extern "system" fn(PROCESS_DPI_AWARENESS) -> HRESULT;
type GetWindowDpi = unsafe extern "system" fn(HWND) -> u32;
type GetMonitorDpi = unsafe extern "system" fn(HMONITOR, MONITOR_DPI_TYPE, *mut u32, *mut u32) -> HRESULT;

struct DpiApis {
    set_context: Option<SetDpiContext>,
    set_awareness: Option<SetDpiAwareness>,
    window_dpi: Option<GetWindowDpi>,
    monitor_dpi: Option<GetMonitorDpi>,
}

fn dpi_apis() -> &'static DpiApis {
    static APIS: OnceLock<DpiApis> = OnceLock::new();
    APIS.get_or_init(|| unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll")).ok();
        // Keep this system module loaded while its function pointers are in use.
        let shcore = LoadLibraryExW(w!("shcore.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
        DpiApis {
            set_context: std::mem::transmute::<FARPROC, Option<SetDpiContext>>(
                user32.and_then(|module| GetProcAddress(module, s!("SetProcessDpiAwarenessContext"))),
            ),
            set_awareness: std::mem::transmute::<FARPROC, Option<SetDpiAwareness>>(
                shcore.and_then(|module| GetProcAddress(module, s!("SetProcessDpiAwareness"))),
            ),
            window_dpi: std::mem::transmute::<FARPROC, Option<GetWindowDpi>>(
                user32.and_then(|module| GetProcAddress(module, s!("GetDpiForWindow"))),
            ),
            monitor_dpi: std::mem::transmute::<FARPROC, Option<GetMonitorDpi>>(
                shcore.and_then(|module| GetProcAddress(module, s!("GetDpiForMonitor"))),
            ),
        }
    })
}

pub fn init_dpi_awareness() {
    let apis = dpi_apis();
    unsafe {
        if let Some(set_context) = apis.set_context {
            if set_context(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).as_bool()
                || set_context(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE).as_bool()
            {
                return;
            }
        }
        if apis.set_awareness.is_some_and(|set| set(PROCESS_PER_MONITOR_DPI_AWARE).is_ok()) {
            return;
        }
        let _ = SetProcessDPIAware();
    }
}

pub fn window_dpi(hwnd: HWND) -> f32 {
    unsafe {
        if let Some(get_dpi) = dpi_apis().window_dpi {
            let dpi = get_dpi(hwnd);
            if dpi != 0 {
                return dpi as f32;
            }
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if let Some(dpi) = monitor_dpi(monitor) {
            return dpi;
        }
        let dc = GetDC(None);
        if !dc.is_invalid() {
            let dpi = GetDeviceCaps(dc, LOGPIXELSX);
            let _ = ReleaseDC(None, dc);
            if dpi > 0 {
                return dpi as f32;
            }
        }
    }
    96.0
}

fn monitor_dpi(monitor: HMONITOR) -> Option<f32> {
    let get_dpi = dpi_apis().monitor_dpi?;
    let mut x = 0;
    let mut y = 0;
    unsafe { get_dpi(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok().ok()?; }
    (x != 0).then_some(x as f32)
}

pub fn monitor_at_pointer() -> HMONITOR {
    unsafe {
        let mut cursor = POINT::default();
        if GetCursorPos(&mut cursor).is_ok() {
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromPoint(cursor, MONITOR_DEFAULTTOPRIMARY)
        }
    }
}

pub fn work_area(hwnd: HWND, preferred: HMONITOR) -> (RECT, f32) {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut monitor = preferred;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                let _ = SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some((&mut info.rcWork as *mut RECT).cast()),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
        }
        (info.rcWork, monitor_dpi(monitor).unwrap_or_else(|| window_dpi(hwnd)))
    }
}
