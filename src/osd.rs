use crate::audio::{AudioTab, DeviceKind};
use crate::config::{BackgroundMaterial, ThemeMode, VolumeOsdPosition};
use crate::display;
use crate::frame_clock::{FrameClock, WM_APP_FRAME};
use crate::mixer::{MixerRow, SessionMixer};
use crate::panel::{draw_chevron, draw_mixer_contents, hit_target, HitBox, HitTarget, MixerLayout, PanelBrushes, MAX_MIXER_ROWS};
use crate::theme::{
    apply_window_appearance, create_window_target, ui_font_family, ThemeColors, ThemeSpec, WindowAppearance,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, D2D1_ELLIPSE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, MonitorFromPoint, UpdateWindow,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowRect,
    IsWindowVisible, KillTimer, LoadCursorW, RegisterClassW, SetCursor, SetLayeredWindowAttributes, SetTimer,
    SetWindowPos, ShowWindow, SystemParametersInfoW, WindowFromPoint, CS_HREDRAW, CS_VREDRAW, HTCLIENT,
    HWND_TOPMOST, IDC_ARROW, IDC_SIZEALL, LWA_ALPHA, MA_NOACTIVATE, SM_SWAPBUTTON, SWP_NOACTIVATE, SWP_NOZORDER,
    SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const OSD_CLASS: PCWSTR = w!("QuickAudioSwitcherOsdWnd");
const OSD_TIMER_ID: usize = 9001;
const OSD_REPAINT_TIMER_ID: usize = 9002;
const OSD_ANIMATION_TIMER_ID: usize = 9003;
const OSD_DRAG_TIMER_ID: usize = 9004;
const OSD_MIXER_TIMER_ID: usize = 9005;
const OSD_MIXER_POLL_MS: u32 = 125;
const OSD_OUTSIDE_CLICK_MS: u32 = 24;
const OSD_WIDTH_DIP: f32 = 300.0;
const OSD_HEIGHT_DIP: f32 = 64.0;
const VOLUME_WIDTH_DIP: f32 = 272.0;
const VOLUME_HEIGHT_DIP: f32 = 46.0;
const MASTER_TRACK_LEFT: f32 = 48.0;
const MASTER_TRACK_RIGHT: f32 = VOLUME_WIDTH_DIP - 92.0;
const VOLUME_PREVIEW_MS: u32 = 10_000;
const MIXER_RESIZE_DURATION: Duration = Duration::from_millis(200);

pub enum Notice {
    Device { name: String, kind: DeviceKind, tab: AudioTab, hold_ms: u32 },
    Volume {
        level: f32,
        muted: bool,
        position: Option<VolumeOsdPosition>,
        preview: bool,
        hold_ms: u32,
    },
}

impl Notice {
    fn size(&self) -> (f32, f32) {
        match self {
            Self::Device { .. } => (OSD_WIDTH_DIP, OSD_HEIGHT_DIP),
            Self::Volume { .. } => (VOLUME_WIDTH_DIP, VOLUME_HEIGHT_DIP),
        }
    }

    fn is_volume(&self) -> bool {
        matches!(self, Self::Volume { .. })
    }

    fn hold_ms(&self) -> u32 {
        match self {
            Self::Device { hold_ms, .. } | Self::Volume { hold_ms, .. } => *hold_ms,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FadeDirection {
    In,
    Out,
}

impl FadeDirection {
    fn duration_ms(self) -> u32 {
        match self {
            Self::In => 160,
            Self::Out => 240,
        }
    }
}

struct VolumeDrag {
    pointer: POINT,
    offset_x: f32,
    offset_y: f32,
    position: Option<VolumeOsdPosition>,
}

struct SliderDrag {
    target: HitTarget,
    last_write: Option<Instant>,
}

struct PopupMixer {
    anchor: POINT,
    sessions: SessionMixer,
    rows: Vec<MixerRow>,
    scroll: usize,
    last_refresh: Instant,
    button_was_down: bool,
    closing: bool,
}

struct MixerResize {
    from: RECT,
    to: RECT,
    last: RECT,
    started: Instant,
}

struct OsdState {
    hwnd: HWND,
    d2d_factory: ID2D1Factory,
    rt: Option<ID2D1HwndRenderTarget>,
    font_title: IDWriteTextFormat,
    font_caption: IDWriteTextFormat,
    notice: Notice,
    theme: ThemeColors,
    has_backdrop: bool,
    appearance: Option<WindowAppearance>,
    hide_at: Instant,
    fade: Option<(FadeDirection, Instant)>,
    animation_clock: FrameClock,
    drag: Option<VolumeDrag>,
    slider: Option<SliderDrag>,
    mixer: Option<PopupMixer>,
    mixer_resize: Option<MixerResize>,
    hits: Vec<HitBox>,
    hover: HitTarget,
}

thread_local! {
    static OSD_STATE: RefCell<Option<OsdState>> = const { RefCell::new(None) };
}

pub fn init_osd() -> windows::core::Result<()> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(osd_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: OSD_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            OSD_CLASS,
            w!(""),
            WS_POPUP,
            0,
            0,
            300,
            64,
            None,
            None,
            hinstance,
            None,
        )?;

        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as *const c_void,
            std::mem::size_of_val(&round) as u32,
        );

        let d2d_factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let family = ui_font_family(&dwrite_factory);

        let font_title = dwrite_factory.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.5,
            w!("zh-CN"),
        )?;
        let _ = font_title.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        let _ = font_title.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = font_title.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        if let Ok(ellipsis) = dwrite_factory.CreateEllipsisTrimmingSign(&font_title) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = font_title.SetTrimming(&trimming, &ellipsis);
        }

        let font_caption = dwrite_factory.CreateTextFormat(
            family,
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.0,
            w!("zh-CN"),
        )?;
        let _ = font_caption.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        let _ = font_caption.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = font_caption.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

        OSD_STATE.with(|cell| {
            *cell.borrow_mut() = Some(OsdState {
                hwnd,
                d2d_factory,
                rt: None,
                font_title,
                font_caption,
                notice: Notice::Volume { level: 0.0, muted: false, position: None, preview: false, hold_ms: 0 },
                theme: ThemeColors::for_mode(ThemeMode::System),
                has_backdrop: false,
                appearance: None,
                hide_at: Instant::now(),
                fade: None,
                animation_clock: FrameClock::default(),
                drag: None,
                slider: None,
                mixer: None,
                mixer_resize: None,
                hits: Vec::new(),
                hover: HitTarget::None,
            });
        });
        Ok(())
    }
}

pub fn show_osd(notice: Notice, theme_spec: ThemeSpec, material: BackgroundMaterial) {
    // A topmost overlay can disrupt exclusive presentation even when it never takes focus.
    if exclusive_fullscreen() {
        let window = OSD_STATE.with_borrow(|cell| cell.as_ref().map(|state| state.hwnd));
        if let Some(hwnd) = window {
            unsafe {
                if IsWindowVisible(hwnd).as_bool() {
                    hide_osd(hwnd);
                }
            }
        }
        return;
    }

    let is_volume = notice.is_volume();
    let (width, height) = notice.size();
    let (position, duration_ms) = match &notice {
        Notice::Device { .. } => (None, notice.hold_ms()),
        Notice::Volume { position, preview, .. } => (*position, if *preview { VOLUME_PREVIEW_MS } else { notice.hold_ms() }),
    };
    let theme = ThemeColors::resolve(theme_spec);
    let appearance = WindowAppearance {
        is_dark: theme.is_dark,
        border_color: theme.window_border_colorref,
        material,
    };
    let window = OSD_STATE.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return None;
        };
        let state = borrow.as_mut()?;
        if (state.drag.is_some() || state.slider.is_some()) && !is_volume {
            return None;
        }
        if !is_volume && state.mixer.take().is_some() {
            state.mixer_resize = None;
            unsafe { let _ = KillTimer(state.hwnd, OSD_MIXER_TIMER_ID); }
        }
        let was_volume = state.notice.is_volume();
        state.notice = notice;
        let interacting = state.drag.is_some() || state.slider.is_some() || state.mixer.is_some();
        Some((state.hwnd, state.appearance, was_volume, interacting, state.fade))
    });

    let Some((hwnd, previous_appearance, was_volume, dragging, fade)) = window else {
        return;
    };

    unsafe {
        let visible = IsWindowVisible(hwnd).as_bool();
        let fade_in = !visible || is_volume != was_volume;
        let keep_fading_in = !fade_in
            && fade.is_some_and(|(direction, _)| direction == FadeDirection::In);
        if !keep_fading_in {
            stop_fade(hwnd);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), if fade_in { 0 } else { 255 }, LWA_ALPHA);
        }
        if !dragging {
            let monitor = position.map_or_else(display::monitor_at_pointer, |saved| {
                MonitorFromPoint(POINT { x: saved.x, y: saved.y }, MONITOR_DEFAULTTONEAREST)
            });
            let (work, dpi) = display::work_area(hwnd, monitor);
            let scale = dpi / 96.0;
            let w_px = (width * scale).round() as i32;
            let h_px = (height * scale).round() as i32;
            let margin = (14.0 * scale).round() as i32;
            let default_x = if is_volume {
                work.left + (work.right - work.left - w_px) / 2
            } else {
                work.right - w_px - margin
            };
            let position = position.unwrap_or(VolumeOsdPosition {
                x: default_x,
                y: work.bottom - h_px - margin,
            });
            let position = fit_to_work_area(position, work, w_px, h_px);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, position.x, position.y, w_px, h_px, SWP_NOACTIVATE);
        }
        let applied = (previous_appearance != Some(appearance))
            .then(|| apply_window_appearance(hwnd, appearance));

        OSD_STATE.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                if let Some(state) = borrow.as_mut() {
                    if let Some(has_backdrop) = applied {
                        state.appearance = Some(appearance);
                        state.has_backdrop = has_backdrop;
                        state.rt = None;
                    }
                    state.theme = if state.has_backdrop { theme.with_material(material) } else { theme };
                }
            }
        });

        if !visible {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        if applied.is_some() {
            // Repaint after DWM has had a chance to commit the changed backdrop.
            let _ = SetTimer(hwnd, OSD_REPAINT_TIMER_ID, 32, None);
        }
        let _ = InvalidateRect(hwnd, None, false);
        if fade_in {
            start_fade(hwnd, FadeDirection::In);
        }
        if !dragging {
            let fade_remaining = if fade_in {
                FadeDirection::In.duration_ms()
            } else if let Some((FadeDirection::In, started)) = fade {
                FadeDirection::In.duration_ms().saturating_sub(started.elapsed().as_millis() as u32)
            } else { 0 };
            schedule_hide(hwnd, duration_ms + fade_remaining);
        }
    }
}

fn exclusive_fullscreen() -> bool {
    // QUNS_BUSY also covers borderless fullscreen windows and presentations.
    unsafe { SHQueryUserNotificationState().is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

fn fit_to_work_area(position: VolumeOsdPosition, work: RECT, width: i32, height: i32) -> VolumeOsdPosition {
    VolumeOsdPosition {
        x: position.x.clamp(work.left, (work.right - width).max(work.left)),
        y: position.y.clamp(work.top, (work.bottom - height).max(work.top)),
    }
}

unsafe fn schedule_hide(hwnd: HWND, duration_ms: u32) {
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() {
            state.hide_at = Instant::now() + Duration::from_millis(u64::from(duration_ms));
        }
    });
    let _ = SetTimer(hwnd, OSD_TIMER_ID, duration_ms, None);
}

unsafe fn stop_fade(hwnd: HWND) {
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() {
            state.fade = None;
        }
    });
    sync_animation_clock(hwnd);
}

unsafe fn hide_osd(hwnd: HWND) {
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() {
            state.rt = None;
            state.appearance = None;
            state.drag = None;
            state.slider = None;
            state.mixer = None;
            state.mixer_resize = None;
            state.hits.clear();
            state.hover = HitTarget::None;
        }
    });
    stop_fade(hwnd);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let _ = KillTimer(hwnd, OSD_TIMER_ID);
    let _ = KillTimer(hwnd, OSD_REPAINT_TIMER_ID);
    let _ = KillTimer(hwnd, OSD_DRAG_TIMER_ID);
    let _ = KillTimer(hwnd, OSD_MIXER_TIMER_ID);
    let _ = ShowWindow(hwnd, SW_HIDE);
}

pub fn dismiss_volume() {
    let window = OSD_STATE.with_borrow(|cell| {
        cell.as_ref().filter(|state| state.notice.is_volume()).map(|state| state.hwnd)
    });
    if let Some(hwnd) = window {
        unsafe { hide_osd(hwnd) };
    }
}

unsafe fn start_fade(hwnd: HWND, direction: FadeDirection) {
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() { state.fade = Some((direction, Instant::now())); }
    });
    sync_animation_clock(hwnd);
}

unsafe fn sync_animation_clock(hwnd: HWND) {
    let interval = OSD_STATE.with_borrow_mut(|cell| {
        let state = cell.as_mut()?;
        if state.fade.is_none() && state.mixer_resize.is_none() {
            state.animation_clock.stop();
            return None;
        }
        if !state.animation_clock.start(hwnd) { return Some(16); }
        // Wake at the earliest animation deadline even if the display stops sending frames.
        let fade = state.fade.map(|(direction, start)| {
            Duration::from_millis(u64::from(direction.duration_ms())).saturating_sub(start.elapsed())
        });
        let resize = state.mixer_resize.as_ref().map(|resize| {
            MIXER_RESIZE_DURATION.saturating_sub(resize.started.elapsed())
        });
        fade.into_iter().chain(resize).min().map(|time| time.as_millis() as u32 + 1)
    });
    if let Some(interval) = interval {
        let _ = SetTimer(hwnd, OSD_ANIMATION_TIMER_ID, interval, None);
    } else {
        let _ = KillTimer(hwnd, OSD_ANIMATION_TIMER_ID);
    }
}

unsafe fn tick_fade(hwnd: HWND, direction: FadeDirection, started: Instant) {
    let duration = Duration::from_millis(u64::from(direction.duration_ms()));
    let progress = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0);
    let eased = progress * progress * (3.0 - 2.0 * progress);
    let opacity = if direction == FadeDirection::In { eased } else { 1.0 - eased };
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), (opacity * 255.0).round() as u8, LWA_ALPHA);
    if progress >= 1.0 {
        if direction == FadeDirection::Out {
            hide_osd(hwnd);
        } else {
            stop_fade(hwnd);
        }
    }
}

unsafe fn mouse_screen_point(hwnd: HWND, lparam: LPARAM) -> Option<POINT> {
    let mut point = POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    };
    ClientToScreen(hwnd, &mut point).as_bool().then_some(point)
}

fn popup_coordinates(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let scale = 96.0 / display::window_dpi(hwnd);
    (f32::from(lparam.0 as i16) * scale, f32::from((lparam.0 >> 16) as i16) * scale)
}

unsafe fn primary_button_down() -> bool {
    let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
    GetAsyncKeyState(i32::from(button.0)) < 0
}

unsafe fn begin_volume_drag(hwnd: HWND, pointer: POINT) {
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return;
    }
    let scale = display::window_dpi(hwnd) / 96.0;
    let started = OSD_STATE.with_borrow_mut(|cell| {
        let Some(state) = cell.as_mut().filter(|state| state.notice.is_volume()) else {
            return false;
        };
        state.drag = Some(VolumeDrag {
            pointer,
            offset_x: (pointer.x - rect.left) as f32 / scale,
            offset_y: (pointer.y - rect.top) as f32 / scale,
            position: None,
        });
        true
    });
    if started {
        let _ = KillTimer(hwnd, OSD_TIMER_ID);
        stop_fade(hwnd);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        SetCapture(hwnd);
        if primary_button_down() {
            // A non-activating window may stop getting mouse messages once the pointer leaves it.
            let _ = SetTimer(hwnd, OSD_DRAG_TIMER_ID, 16, None);
        } else if GetCapture() != hwnd {
            finish_volume_drag(hwnd);
        }
    }
}

unsafe fn move_volume_drag(hwnd: HWND, pointer: POINT) {
    let offsets = OSD_STATE.with_borrow_mut(|cell| {
        let drag = cell.as_mut()?.drag.as_mut()?;
        if drag.pointer == pointer {
            return None;
        }
        drag.pointer = pointer;
        Some((drag.offset_x, drag.offset_y))
    });
    let Some((offset_x, offset_y)) = offsets else { return };
    let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
    let (work, dpi) = display::work_area(hwnd, monitor);
    let scale = dpi / 96.0;
    let width = (VOLUME_WIDTH_DIP * scale).round() as i32;
    let height = (VOLUME_HEIGHT_DIP * scale).round() as i32;
    let position = fit_to_work_area(
        VolumeOsdPosition {
            x: pointer.x - (offset_x * scale).round() as i32,
            y: pointer.y - (offset_y * scale).round() as i32,
        },
        work,
        width,
        height,
    );
    if SetWindowPos(hwnd, None, position.x, position.y, width, height, SWP_NOACTIVATE | SWP_NOZORDER).is_ok() {
        OSD_STATE.with_borrow_mut(|cell| {
            if let Some(drag) = cell.as_mut().and_then(|state| state.drag.as_mut()) {
                drag.position = Some(position);
            }
        });
    }
}

unsafe fn finish_volume_drag(hwnd: HWND) {
    let result = OSD_STATE.with_borrow_mut(|cell| {
        let state = cell.as_mut()?;
        Some((state.drag.take()?, state.notice.hold_ms()))
    });
    let Some((drag, hold_ms)) = result else { return };
    let _ = KillTimer(hwnd, OSD_DRAG_TIMER_ID);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if let Some(position) = drag.position {
        crate::save_volume_osd_position(position);
    }
    schedule_hide(hwnd, hold_ms);
}

fn repaint_popup(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(hwnd, None, false);
        let _ = UpdateWindow(hwnd);
    }
}

fn mixer_bounds(hwnd: HWND, anchor: POINT, rows: Option<usize>) -> RECT {
    let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
    let (work, dpi) = display::work_area(hwnd, monitor);
    let scale = dpi / 96.0;
    let extra = rows.map_or(0.0, |count| MixerLayout::height(count, MAX_MIXER_ROWS));
    let w = (VOLUME_WIDTH_DIP * scale).round() as i32;
    let h = ((VOLUME_HEIGHT_DIP + extra) * scale).round() as i32;
    let position = fit_to_work_area(VolumeOsdPosition { x: anchor.x, y: anchor.y }, work, w, h);
    RECT { left: position.x, top: position.y, right: position.x + w, bottom: position.y + h }
}

unsafe fn apply_mixer_bounds(hwnd: HWND, rect: RECT) {
    let _ = SetWindowPos(hwnd, None, rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top, SWP_NOACTIVATE | SWP_NOZORDER);
}

unsafe fn complete_mixer_resize(hwnd: HWND) {
    let hold = OSD_STATE.with_borrow_mut(|cell| {
        let state = cell.as_mut()?;
        state.mixer_resize = None;
        if state.mixer.as_ref().is_some_and(|mixer| mixer.closing) {
            state.mixer = None;
            if state.slider.is_none() { return Some(state.notice.hold_ms()); }
        }
        None
    });
    sync_animation_clock(hwnd);
    if let Some(hold) = hold { schedule_hide(hwnd, hold); }
}

unsafe fn animate_mixer_resize(hwnd: HWND, anchor: POINT, rows: Option<usize>) {
    let to = mixer_bounds(hwnd, anchor, rows);
    let mut from = RECT::default();
    let mut animations = BOOL(1);
    let _ = SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION, 0, Some((&mut animations as *mut BOOL).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    if GetWindowRect(hwnd, &mut from).is_err() || from == to || !animations.as_bool() {
        apply_mixer_bounds(hwnd, to);
        complete_mixer_resize(hwnd);
        repaint_popup(hwnd);
        return;
    }
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() {
            state.mixer_resize = Some(MixerResize { from, to, last: from, started: Instant::now() });
        }
    });
    sync_animation_clock(hwnd);
    repaint_popup(hwnd);
}

unsafe fn tick_mixer_resize(hwnd: HWND) {
    let update = OSD_STATE.with_borrow_mut(|cell| {
        let resize = cell.as_mut()?.mixer_resize.as_mut()?;
        let t = (resize.started.elapsed().as_secs_f32() / MIXER_RESIZE_DURATION.as_secs_f32()).min(1.0);
        let progress = t * t * (3.0 - 2.0 * t);
        let lerp = |from: i32, to: i32| from + ((to - from) as f32 * progress).round() as i32;
        let rect = RECT {
            left: lerp(resize.from.left, resize.to.left), top: lerp(resize.from.top, resize.to.top),
            right: lerp(resize.from.right, resize.to.right), bottom: lerp(resize.from.bottom, resize.to.bottom),
        };
        let changed = rect != std::mem::replace(&mut resize.last, rect);
        Some((rect, changed, t >= 1.0))
    });
    if let Some((rect, changed, finished)) = update {
        if changed { apply_mixer_bounds(hwnd, rect); }
        if finished { complete_mixer_resize(hwnd); }
        if changed || finished { repaint_popup(hwnd); }
    }
}

unsafe fn toggle_mixer(hwnd: HWND) {
    let active = OSD_STATE.with_borrow_mut(|cell| {
        let mixer = cell.as_mut()?.mixer.as_mut()?;
        mixer.closing = !mixer.closing;
        mixer.button_was_down = true;
        Some((mixer.anchor, (!mixer.closing).then_some(mixer.rows.len())))
    });
    if let Some((anchor, rows)) = active {
        if rows.is_some() {
            stop_fade(hwnd);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let _ = SetTimer(hwnd, OSD_MIXER_TIMER_ID, OSD_OUTSIDE_CLICK_MS, None);
        } else {
            let _ = KillTimer(hwnd, OSD_MIXER_TIMER_ID);
        }
        animate_mixer_resize(hwnd, anchor, rows);
        return;
    }

    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() { return }
    let anchor = POINT { x: rect.left, y: rect.top };
    let mut sessions = SessionMixer::default();
    let rows = sessions.refresh(crate::default_popup_playback_device());
    let count = rows.len();
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() {
            let now = Instant::now();
            state.mixer = Some(PopupMixer { anchor, sessions, rows, scroll: 0, last_refresh: now, button_was_down: true, closing: false });
        }
    });
    stop_fade(hwnd);
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    let _ = KillTimer(hwnd, OSD_TIMER_ID);
    let _ = SetTimer(hwnd, OSD_MIXER_TIMER_ID, OSD_OUTSIDE_CLICK_MS, None);
    animate_mixer_resize(hwnd, anchor, Some(count));
}

unsafe fn refresh_mixer(hwnd: HWND) {
    let refresh = OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| {
        state.slider.is_none() && state.mixer.as_ref().is_some_and(|mixer| !mixer.closing && mixer.last_refresh.elapsed() >= Duration::from_millis(500))
    }));
    if !refresh { return }
    let device = crate::default_popup_playback_device();
    let update = OSD_STATE.with_borrow_mut(|cell| {
        let mixer = cell.as_mut()?.mixer.as_mut()?;
        mixer.last_refresh = Instant::now();
        let rows = mixer.sessions.refresh(device);
        if rows == mixer.rows { return None }
        let resize = (rows.len().min(MAX_MIXER_ROWS) != mixer.rows.len().min(MAX_MIXER_ROWS))
            .then_some((mixer.anchor, rows.len()));
        mixer.scroll = mixer.scroll.min(rows.len().saturating_sub(MAX_MIXER_ROWS));
        mixer.rows = rows;
        Some(resize)
    });
    match update {
        Some(Some((anchor, count))) => animate_mixer_resize(hwnd, anchor, Some(count)),
        Some(None) => repaint_popup(hwnd),
        None => {}
    }
}

fn scroll_mixer(hwnd: HWND, forward: bool) {
    let changed = OSD_STATE.with_borrow_mut(|cell| {
        let Some(mixer) = cell.as_mut().and_then(|state| state.mixer.as_mut()) else { return false };
        let old = mixer.scroll;
        mixer.scroll = if forward { (old + 1).min(mixer.rows.len().saturating_sub(MAX_MIXER_ROWS)) }
            else { old.saturating_sub(1) };
        old != mixer.scroll
    });
    if changed { repaint_popup(hwnd); }
}

fn event_target(x: f32, y: f32) -> HitTarget {
    if (0.0..VOLUME_HEIGHT_DIP).contains(&y) {
        if x >= VOLUME_WIDTH_DIP - 41.0 {
            return HitTarget::ToggleMixer;
        }
        if (MASTER_TRACK_LEFT - 7.0..=MASTER_TRACK_RIGHT + 7.0).contains(&x) {
            return HitTarget::VolumeSlider;
        }
    }
    OSD_STATE.with_borrow(|cell| cell.as_ref().map_or(HitTarget::None, |state| {
        if state.mixer.as_ref().is_some_and(|mixer| mixer.closing) { return HitTarget::None; }
        hit_target(&state.hits, x, y)
    }))
}

unsafe fn pointer_over_popup(hwnd: HWND) -> bool {
    let mut pointer = POINT::default();
    GetCursorPos(&mut pointer).is_ok() && WindowFromPoint(pointer) == hwnd
}

unsafe fn slider_position(hwnd: HWND, pointer: POINT, final_write: bool) {
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() { return }
    let x = (pointer.x - rect.left) as f32 * 96.0 / display::window_dpi(hwnd);
    let master = OSD_STATE.with_borrow_mut(|cell| {
        let state = cell.as_mut()?;
        let slider = state.slider.as_mut()?;
        let write = final_write || slider.last_write.is_none_or(|last| last.elapsed() >= Duration::from_millis(32));
        if write { slider.last_write = Some(Instant::now()); }
        match &slider.target {
            HitTarget::VolumeSlider => {
                let volume = ((x - MASTER_TRACK_LEFT) / (MASTER_TRACK_RIGHT - MASTER_TRACK_LEFT)).clamp(0.0, 1.0);
                if let Notice::Volume { level, .. } = &mut state.notice { *level = volume; }
                write.then_some(volume)
            }
            HitTarget::MixerSlider(id) => {
                let mixer = state.mixer.as_mut()?;
                let level = MixerLayout::volume_from_x(VOLUME_WIDTH_DIP, x);
                if let Some(row) = mixer.rows.iter_mut().find(|row| row.id == *id) {
                    row.level = level;
                }
                if write { mixer.sessions.set_level(id, level); }
                None
            }
            _ => None,
        }
    });
    if let Some(level) = master {
        if let Some(volume) = crate::set_popup_playback_volume(level, final_write) {
            OSD_STATE.with_borrow_mut(|cell| {
                if let Some(Notice::Volume { level, muted, .. }) = cell.as_mut().map(|state| &mut state.notice) {
                    *level = volume.level;
                    *muted = volume.muted;
                }
            });
        }
    }
    repaint_popup(hwnd);
}

unsafe fn begin_slider(hwnd: HWND, target: HitTarget, pointer: POINT) {
    OSD_STATE.with_borrow_mut(|cell| {
        if let Some(state) = cell.as_mut() { state.slider = Some(SliderDrag { target, last_write: None }); }
    });
    stop_fade(hwnd);
    let _ = KillTimer(hwnd, OSD_TIMER_ID);
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    SetCapture(hwnd);
    if primary_button_down() { let _ = SetTimer(hwnd, OSD_DRAG_TIMER_ID, 16, None); }
    slider_position(hwnd, pointer, false);
}

unsafe fn finish_slider(hwnd: HWND, pointer: Option<POINT>) {
    if OSD_STATE.with_borrow(|cell| cell.as_ref().is_none_or(|state| state.slider.is_none())) { return }
    if let Some(pointer) = pointer { slider_position(hwnd, pointer, true); }
    let hold = OSD_STATE.with_borrow_mut(|cell| {
        let state = cell.as_mut()?;
        state.slider = None;
        state.mixer.is_none().then_some(state.notice.hold_ms())
    });
    let _ = KillTimer(hwnd, OSD_DRAG_TIMER_ID);
    if GetCapture() == hwnd { let _ = ReleaseCapture(); }
    if let Some(hold) = hold { schedule_hide(hwnd, hold); }
}

fn paint_osd(state: &mut OsdState) {
    unsafe {
        let dpi = display::window_dpi(state.hwnd);
        let (width, _) = state.notice.size();
        let mut client = RECT::default();
        if GetClientRect(state.hwnd, &mut client).is_err() { return; }
        let w_px = client.right.max(1) as u32;
        let h_px = client.bottom.max(1) as u32;

        if state.rt.is_none() {
            state.rt = create_window_target(&state.d2d_factory, state.hwnd, dpi, w_px, h_px, state.has_backdrop).ok();
        }

        let Some(rt) = state.rt.clone() else {
            return;
        };
        let size = D2D_SIZE_U { width: w_px.max(1), height: h_px.max(1) };
        if rt.GetPixelSize() != size && rt.Resize(&size).is_err() {
            state.rt = None;
            return;
        }
        rt.SetDpi(dpi, dpi);

        let theme = state.theme;
        state.hits.clear();
        rt.BeginDraw();
        rt.Clear(Some(&theme.clear_color(state.has_backdrop)));

        match &state.notice {
            Notice::Device { name, kind, tab, .. } => paint_device(state, &rt, name, *kind, *tab),
            Notice::Volume { level, muted, .. } => paint_volume(state, &rt, *level, *muted),
        }
        if let Some(mixer) = &state.mixer {
            if let Ok(brushes) = PanelBrushes::new(&rt, theme) {
                let layout = MixerLayout { top: VOLUME_HEIGHT_DIP, width, rows: &mixer.rows, scroll: mixer.scroll, visible: MAX_MIXER_ROWS };
                draw_mixer_contents(&rt, &brushes, &layout,
                    [&state.font_title, &state.font_title, &state.font_caption, &state.font_caption], &state.hover, &mut state.hits);
            }
        }

        if rt.EndDraw(None, None).is_err() {
            state.rt = None;
        }
    }
}

fn paint_device(state: &OsdState, rt: &ID2D1HwndRenderTarget, name: &str, kind: DeviceKind, tab: AudioTab) {
    let theme = state.theme;
    unsafe {
        if let (Ok(accent_brush), Ok(text_brush), Ok(sub_brush), Ok(badge_brush)) = (
            rt.CreateSolidColorBrush(&theme.accent, None),
            rt.CreateSolidColorBrush(&theme.text_primary, None),
            rt.CreateSolidColorBrush(&theme.text_secondary, None),
            rt.CreateSolidColorBrush(&theme.surface, None),
        ) {
            // Left accent bar
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 8.0,
                        top: 14.0,
                        right: 11.5,
                        bottom: OSD_HEIGHT_DIP - 14.0,
                    },
                    radiusX: 1.75,
                    radiusY: 1.75,
                },
                &accent_brush,
            );

            // Icon circle badge
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: 36.0, y: 32.0 },
                    radiusX: 16.0,
                    radiusY: 16.0,
                },
                &badge_brush,
            );
            crate::panel::draw_device_icon(rt, kind, 36.0, 32.0, &accent_brush);

            // Caption + device name
            let caption = match tab {
                AudioTab::Playback => "已切换播放设备",
                AudioTab::Capture => "已切换麦克风设备",
            };
            let cap_w: Vec<u16> = caption.encode_utf16().collect();
            rt.DrawText(
                &cap_w,
                &state.font_caption,
                &D2D_RECT_F {
                    left: 62.0,
                    top: 11.0,
                    right: OSD_WIDTH_DIP - 14.0,
                    bottom: 28.0,
                },
                &sub_brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );

            let name_w: Vec<u16> = name.encode_utf16().collect();
            rt.DrawText(
                &name_w,
                &state.font_title,
                &D2D_RECT_F {
                    left: 62.0,
                    top: 28.0,
                    right: OSD_WIDTH_DIP - 14.0,
                    bottom: 52.0,
                },
                &text_brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn paint_volume(state: &OsdState, rt: &ID2D1HwndRenderTarget, level: f32, muted: bool) {
    let theme = state.theme;
    let level = level.clamp(0.0, 1.0);
    let center_y = VOLUME_HEIGHT_DIP * 0.5;
    let fill_color = if muted { theme.text_muted } else { theme.accent };
    unsafe {
        let (Ok(text), Ok(track), Ok(fill), Ok(thumb), Ok(button)) = (
            rt.CreateSolidColorBrush(&theme.text_primary, None),
            rt.CreateSolidColorBrush(&theme.slider_track, None),
            rt.CreateSolidColorBrush(&fill_color, None),
            rt.CreateSolidColorBrush(&theme.slider_thumb_outer, None),
            rt.CreateSolidColorBrush(&theme.surface_hover, None),
        ) else {
            return;
        };

        crate::panel::draw_device_icon(rt, DeviceKind::Speaker, 25.0, center_y, &text);
        if muted {
            rt.DrawLine(
                D2D_POINT_2F { x: 17.0, y: center_y + 7.0 },
                D2D_POINT_2F { x: 33.0, y: center_y - 7.0 },
                &text, 1.5, None,
            );
        }

        let bar = D2D_RECT_F {
            left: MASTER_TRACK_LEFT,
            top: center_y - 2.5,
            right: MASTER_TRACK_RIGHT,
            bottom: center_y + 2.5,
        };
        let mut rounded = D2D1_ROUNDED_RECT { rect: bar, radiusX: 2.5, radiusY: 2.5 };
        rt.FillRoundedRectangle(&rounded, &track);
        if level > 0.0 {
            rounded.rect.right = bar.left + level * (bar.right - bar.left);
            rt.FillRoundedRectangle(&rounded, &fill);
        }
        let thumb_x = bar.left + level * (bar.right - bar.left);
        for (radius, brush) in [(7.5, &thumb), (4.6, &fill)] {
            rt.FillEllipse(&D2D1_ELLIPSE { point: D2D_POINT_2F { x: thumb_x, y: center_y }, radiusX: radius, radiusY: radius }, brush);
        }

        let percent: Vec<u16> = format!("{}%", (level * 100.0).round() as u32)
            .encode_utf16()
            .collect();
        rt.DrawText(
            &percent,
            &state.font_title,
            &D2D_RECT_F {
                left: MASTER_TRACK_RIGHT + 13.0,
                top: 0.0,
                right: VOLUME_WIDTH_DIP - 42.0,
                bottom: VOLUME_HEIGHT_DIP,
            },
            &text,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        let rect = D2D_RECT_F { left: VOLUME_WIDTH_DIP - 41.0, top: 8.0, right: VOLUME_WIDTH_DIP - 11.0, bottom: 38.0 };
        let expanded = state.mixer.as_ref().is_some_and(|mixer| !mixer.closing);
        if expanded || state.hover == HitTarget::ToggleMixer {
            rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: 5.0, radiusY: 5.0 }, &button);
        }
        draw_chevron(rt, VOLUME_WIDTH_DIP - 26.0, center_y, expanded, &text);
    }
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR if (lparam.0 as u16) == HTCLIENT as u16 => {
            let movable = OSD_STATE.with_borrow(|cell| {
                cell.as_ref().is_some_and(|state| state.notice.is_volume() && state.mixer.is_none() && state.hover == HitTarget::None)
            });
            if let Ok(cursor) = LoadCursorW(None, if movable { IDC_SIZEALL } else { IDC_ARROW }) {
                SetCursor(cursor);
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let volume = OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| state.notice.is_volume()));
            if !volume { return LRESULT(0) }
            let (x, y) = popup_coordinates(hwnd, lparam);
            match event_target(x, y) {
                HitTarget::ToggleMixer => toggle_mixer(hwnd),
                HitTarget::MixerScroll(forward) => scroll_mixer(hwnd, forward),
                target @ (HitTarget::VolumeSlider | HitTarget::MixerSlider(_)) => {
                    if let Some(pointer) = mouse_screen_point(hwnd, lparam) { begin_slider(hwnd, target, pointer); }
                }
                HitTarget::None if y < VOLUME_HEIGHT_DIP => {
                    let collapsed = OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| state.mixer.is_none()));
                    if collapsed {
                        if let Some(pointer) = mouse_screen_point(hwnd, lparam) { begin_volume_drag(hwnd, pointer); }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let pointer = mouse_screen_point(hwnd, lparam);
            let sliding = OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| state.slider.is_some()));
            if sliding {
                if msg == WM_LBUTTONUP { finish_slider(hwnd, pointer); }
                else if let Some(pointer) = pointer { slider_position(hwnd, pointer, false); }
                return LRESULT(0);
            }
            if let Some(pointer) = pointer { move_volume_drag(hwnd, pointer); }
            if msg == WM_LBUTTONUP {
                finish_volume_drag(hwnd);
            } else {
                let (x, y) = popup_coordinates(hwnd, lparam);
                let hit = event_target(x, y);
                let changed = OSD_STATE.with_borrow_mut(|cell| cell.as_mut().is_some_and(|state| {
                    if !state.notice.is_volume() || state.drag.is_some() || state.hover == hit { return false }
                    state.hover = hit;
                    true
                }));
                if changed { repaint_popup(hwnd); }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            finish_volume_drag(hwnd);
            finish_slider(hwnd, None);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = (wparam.0 >> 16) as i16;
            if delta != 0 { scroll_mixer(hwnd, delta < 0); }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            OSD_STATE.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    if let Some(state) = borrow.as_mut() {
                        paint_osd(state);
                    }
                }
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == OSD_REPAINT_TIMER_ID => {
            let _ = KillTimer(hwnd, OSD_REPAINT_TIMER_ID);
            let _ = InvalidateRect(hwnd, None, false);
            let _ = UpdateWindow(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == OSD_DRAG_TIMER_ID => {
            let mut pointer = POINT::default();
            let got_pointer = GetCursorPos(&mut pointer).is_ok();
            let sliding = OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| state.slider.is_some()));
            let held = primary_button_down();
            if sliding {
                if !held { finish_slider(hwnd, got_pointer.then_some(pointer)); }
                else if got_pointer { slider_position(hwnd, pointer, false); }
            } else {
                if got_pointer { move_volume_drag(hwnd, pointer); }
                if !held { finish_volume_drag(hwnd); }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == OSD_MIXER_TIMER_ID => {
            let down = primary_button_down();
            let outside = down && !pointer_over_popup(hwnd);
            let dismiss = OSD_STATE.with_borrow_mut(|cell| {
                let Some(state) = cell.as_mut() else { return false };
                let Some(mixer) = state.mixer.as_mut() else { return false };
                let pressed = !std::mem::replace(&mut mixer.button_was_down, down) && outside;
                pressed && state.slider.is_none() && state.fade.is_none()
            });
            if dismiss {
                start_fade(hwnd, FadeDirection::Out);
            } else { refresh_mixer(hwnd); }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == OSD_TIMER_ID => {
            let state = OSD_STATE.with_borrow(|cell| {
                cell.as_ref().map(|state| (state.hide_at, state.notice.is_volume(), state.drag.is_some() || state.slider.is_some() || state.mixer.is_some()))
            });
            let Some((hide_at, volume, dragging)) = state else { return LRESULT(0) };
            if dragging {
                return LRESULT(0);
            }
            let remaining = hide_at.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                // Windows can deliver a timer tick just before the deadline.
                let _ = SetTimer(hwnd, OSD_TIMER_ID, remaining.as_millis() as u32 + 1, None);
                return LRESULT(0);
            }
            if volume && pointer_over_popup(hwnd) {
                let _ = SetTimer(hwnd, OSD_TIMER_ID, OSD_MIXER_POLL_MS, None);
                return LRESULT(0);
            }
            let _ = KillTimer(hwnd, OSD_TIMER_ID);
            if IsWindowVisible(hwnd).as_bool() {
                start_fade(hwnd, FadeDirection::Out);
            } else {
                hide_osd(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_FRAME | WM_TIMER if msg == WM_APP_FRAME || wparam.0 == OSD_ANIMATION_TIMER_ID => {
            if msg == WM_APP_FRAME && !OSD_STATE.with_borrow(|cell| cell.as_ref().is_some_and(|state| state.animation_clock.accept(wparam.0))) {
                return LRESULT(0);
            }
            let fade = OSD_STATE.with_borrow(|cell| cell.as_ref().and_then(|state| state.fade));
            if let Some((direction, started)) = fade {
                tick_fade(hwnd, direction, started);
            }
            tick_mixer_resize(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
