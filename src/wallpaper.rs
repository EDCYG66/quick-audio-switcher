use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::Graphics::Imaging::{
    IWICImagingFactory, CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};

type Rgb = [u8; 3];

#[derive(Default)]
pub struct WallpaperTint {
    cached: Option<(PathBuf, Option<SystemTime>, Option<Rgb>)>,
}

impl WallpaperTint {
    pub fn color(&mut self, monitor: HMONITOR) -> Option<Rgb> {
        let (path, desktop_color) = wallpaper(monitor)?;
        let Some(path) = path else { return Some(desktop_color) };
        let modified = path.metadata().and_then(|metadata| metadata.modified()).ok();
        if let Some((previous, time, color)) = &self.cached {
            if previous == &path && *time == modified {
                return color.or(Some(desktop_color));
            }
        }
        let color = average_wallpaper(&path);
        self.cached = Some((path, modified, color));
        color.or(Some(desktop_color))
    }
}

fn wallpaper(monitor: HMONITOR) -> Option<(Option<PathBuf>, Rgb)> {
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).ok()?;
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let has_monitor = GetMonitorInfoW(monitor, &mut info).as_bool();
        let path = (0..desktop.GetMonitorDevicePathCount().unwrap_or_default()).find_map(|index| {
            let id = desktop.GetMonitorDevicePathAt(index).ok()?;
            let monitor_id = PCWSTR(id.0);
            let matches = !has_monitor || desktop.GetMonitorRECT(monitor_id).ok() == Some(info.rcMonitor);
            let path = matches.then(|| desktop.GetWallpaper(monitor_id).ok().and_then(take_path)).flatten();
            CoTaskMemFree(Some(id.0.cast()));
            path
        }).or_else(|| desktop.GetWallpaper(PCWSTR::null()).ok().and_then(take_path));
        let color = desktop.GetBackgroundColor().ok()?.0;
        Some((path, [color as u8, (color >> 8) as u8, (color >> 16) as u8]))
    }
}

fn take_path(value: PWSTR) -> Option<PathBuf> {
    if value.is_null() { return None }
    unsafe {
        let path = OsString::from_wide(value.as_wide());
        CoTaskMemFree(Some(value.0.cast()));
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

fn average_wallpaper(path: &Path) -> Option<Rgb> {
    const SIDE: u32 = 24;
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let name = HSTRING::from(path.as_os_str());
        let decoder = factory.CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, SIDE, SIDE, WICBitmapInterpolationModeFant).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter.Initialize(&scaler, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut pixels = [0; (SIDE * SIDE * 4) as usize];
        converter.CopyPixels(std::ptr::null(), SIDE * 4, &mut pixels).ok()?;
        // Sample the wallpaper near the tray, where the panel is anchored.
        let start = SIDE * 3 / 4;
        let mut sum = [0u32; 3];
        for row in pixels.chunks_exact((SIDE * 4) as usize).skip(start as usize) {
            for pixel in row.chunks_exact(4).skip(start as usize) {
                for (total, channel) in sum.iter_mut().zip([pixel[2], pixel[1], pixel[0]]) {
                    *total += u32::from(channel);
                }
            }
        }
        let count = (SIDE - start).pow(2);
        Some(sum.map(|total| (total / count) as u8))
    }
}
