#![windows_subsystem = "windows"]

mod app_filter;
mod audio;
mod bluetooth;
mod config;
mod display;
mod frame_clock;
mod instance;
mod install;
mod media;
mod mixer;
mod osd;
mod panel;
mod raw_hotkeys;
mod theme;
mod tray;
mod tray_pin;
mod updater;
mod volume_preview;
mod wallpaper;

use audio::{AudioDevice, AudioManager, AudioTab, WM_APP_AUDIO_CHANGED};
use bluetooth::{BluetoothManager, BtPairingPrompt, BtRadioStatus, PairingReply, WM_APP_BT_CHANGED};
use config::{
    is_autostart_enabled, set_autostart_enabled, AccentColorMode, AppConfig, BackgroundMaterial,
    HotkeyAction, HotkeySpec, HotkeyTarget, PopupKind, ThemeMode, VolumeOsdPosition,
};
use frame_clock::{FrameClock, WM_APP_FRAME};
use instance::{Instance, WM_APP_SHOW_PANEL};
use mixer::SessionMixer;
use media::{MediaCommand, MediaController};
use panel::{
    apply_window_layout, AppFilterTab, ColorSliderKind, HitTarget, PanelView, SettingsPage,
    WindowLayout, MAX_FONT_PERCENT, MIN_FONT_PERCENT, MIN_PANEL_HEIGHT_DIP, MIN_PANEL_WIDTH_DIP,
};
use std::cell::RefCell;
use std::process::ExitCode;
use std::time::{Duration, Instant};
use theme::{apply_window_appearance, rgb_to_hsl, ThemeSpec, WindowAppearance};
use tray::{
    TrayIcon, CMD_CYCLE_NEXT, CMD_CYCLE_THEME, CMD_DEVICE_BASE, CMD_EXIT, CMD_OPEN_PANEL,
    CMD_TOGGLE_AUTOSTART, CMD_TOGGLE_SYNC_COMM, TRAY_PIN_TIMER, WM_APP_TRAY,
};
use windows::core::{w, Error, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, RedrawWindow, UpdateWindow, HMONITOR, PAINTSTRUCT, RDW_FRAME,
    RDW_INVALIDATE, RDW_NOERASE, RDW_UPDATENOW,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::Ime::ImmAssociateContextEx;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey,
    TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_LEFT,
    VK_LWIN, VK_MENU, VK_PACKET, VK_PROCESSKEY, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowRect,
    IsIconic, IsWindowVisible, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, IDC_ARROW, MB_ICONERROR, MB_SETFOREGROUND, MSG, SW_HIDE, SW_RESTORE, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CHAR, WM_COMMAND,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DWMCOLORIZATIONCOLORCHANGED,
    WM_DWMCOMPOSITIONCHANGED, WM_HOTKEY, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_THEMECHANGED, WM_TIMER,
    HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    MINMAXINFO, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_NCHITTEST, WM_SIZE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_THICKFRAME,
};

const PANEL_CLASS: PCWSTR = w!("QuickAudioSwitcherPanelWnd");
const DRAG_WRITE_INTERVAL: Duration = Duration::from_millis(32);
const VOLUME_HOTKEY_STEP: f32 = 0.05;
const PAINT_RETRY_TIMER: usize = 7003;
const FRAME_FALLBACK_TIMER: usize = 7004;
const BACKDROP_REFRESH_TIMER: usize = 7005;
const MIXER_REFRESH_TIMER: usize = 7006;
const UPDATE_TIMER: usize = 7007;
const FULLSCREEN_HOTKEY_TIMER: usize = 7008;
const FULLSCREEN_CHECK_MS: u32 = 250;
const MIXER_REFRESH_MS: u32 = 600;
const BACKDROP_REFRESH_MS: u32 = 40;
const BACKDROP_FINAL_REFRESH_MS: u32 = 110;
const MAX_PAINT_RETRIES: u8 = 3;
const TEMP_HOTKEY_TEST_ID: i32 = 999;
const DEVICE_HOTKEY_ID_BASE: i32 = 1000;

struct AppState {
    hwnd: HWND,
    audio: AudioManager,
    bluetooth: BluetoothManager,
    raw_hotkeys: raw_hotkeys::RawHotkeys,
    device_hotkey_ids: Vec<(i32, String)>,
    config: AppConfig,
    panel: PanelView,
    updater: updater::Updater,
    confirming_update: bool,
    resize_start: Option<RECT>,
    mixer: SessionMixer,
    mixer_drag: Option<MixerDrag>,
    tray: TrayIcon,
    media: MediaController,
    wm_taskbar_created: u32,
    tracking_mouse: bool,
    paint_retries: u8,
    backdrop_refresh_pending: bool,
    last_drag_write: Instant,
    last_deactivate: Option<Instant>,
}

struct MixerDrag {
    id: String,
    level: f32,
    written: Option<f32>,
}

/// Side-effect actions returned from APP borrow scopes and executed ONLY AFTER
/// the RefCell borrow is dropped, preventing synchronous Win32 WndProc re-entrancy.
#[derive(Default)]
struct UiActions {
    resize: Option<(WindowLayout, bool)>,
    appearance: Option<WindowAppearance>,
    repaint: bool,
    repaint_now: bool,
    show_panel: bool,
    focus_panel: bool,
    hide_panel: bool,
    start_anim: bool,
    stop_anim: bool,
    set_capture: bool,
    release_capture: bool,
    preview_volume: bool,
    destroy_window: bool,
    open_taskbar_settings: bool,
    browse_exe_filter: bool,
    confirm_update: Option<updater::Update>,
    open_location: Option<HSTRING>,
    osd: Option<(osd::Notice, ThemeSpec, BackgroundMaterial)>,
    dismiss_volume_osd: bool,
    context_menu: Option<(Vec<AudioDevice>, bool, bool, ThemeMode)>,
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static FRAME_CLOCK: RefCell<FrameClock> = RefCell::new(FrameClock::default());
}

fn with_app<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut borrow = cell.try_borrow_mut().ok()?;
        borrow.as_mut().map(f)
    })
}

fn save_volume_osd_position(position: VolumeOsdPosition) {
    with_app(|app| {
        if app.config.volume_osd_position != Some(position) {
            app.config.volume_osd_position = Some(position);
            app.config.save();
        }
    });
}

fn default_popup_playback_device() -> Option<windows::Win32::Media::Audio::IMMDevice> {
    with_app(|app| app.audio.default_playback_device()).flatten()
}

fn set_popup_playback_volume(level: f32, released: bool) -> Option<audio::VolumeState> {
    let (hwnd, volume, repaint) = with_app(|app| {
        app.audio.refresh_playback_volume();
        app.audio.set_playback_volume(level);
        let volume = app.audio.playback_volume.clone();
        if released {
            app.refresh_tray();
            if volume.available && !volume.muted && volume.level > 0.001 {
                app.audio.play_volume_preview();
            }
        }
        (app.hwnd, volume, !app.panel.show_settings && app.panel.active_tab == AudioTab::Playback)
    })?;
    if repaint && panel_is_open(hwnd) {
        run_actions(hwnd, UiActions { start_anim: true, repaint: true, ..Default::default() });
    }
    Some(volume)
}

fn panel_is_open(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

unsafe fn activate_panel(hwnd: HWND) {
    let _ = SetForegroundWindow(hwnd);
    if GetForegroundWindow() == hwnd { let _ = SetFocus(hwnd); }
}

fn run_actions(hwnd: HWND, actions: UiActions) {
    unsafe {
        if actions.stop_anim {
            FRAME_CLOCK.with_borrow_mut(FrameClock::stop);
            let _ = KillTimer(hwnd, FRAME_FALLBACK_TIMER);
        }
        if actions.hide_panel {
            let _ = KillTimer(hwnd, PAINT_RETRY_TIMER);
            let _ = KillTimer(hwnd, BACKDROP_REFRESH_TIMER);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if let Some((layout, activate)) = actions.resize {
            apply_window_layout(hwnd, layout, activate);
            with_app(|app| app.panel.sync_rt_size(layout));
        }
        if actions.show_panel {
            let command = if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW };
            let _ = ShowWindow(hwnd, command);
            activate_panel(hwnd);
        } else if actions.focus_panel && GetForegroundWindow() == hwnd {
            let _ = SetFocus(hwnd);
        }
        let applied_backdrop = actions.appearance.map(|appearance| {
            let has_backdrop = apply_window_appearance(hwnd, appearance);
            let refresh = with_app(|app| {
                app.panel.set_backdrop(appearance.material, has_backdrop);
                app.paint_retries = 0;
                let refresh = app.panel.needs_backdrop_refresh();
                app.backdrop_refresh_pending = refresh;
                refresh
            }).unwrap_or(false);
            refresh
        });
        if actions.start_anim {
            with_app(|app| app.panel.begin_animation());
            if FRAME_CLOCK.with_borrow_mut(|clock| clock.start(hwnd)) {
                let _ = KillTimer(hwnd, FRAME_FALLBACK_TIMER);
            } else {
                let _ = SetTimer(hwnd, FRAME_FALLBACK_TIMER, 16, None);
            }
        }
        if actions.set_capture {
            SetCapture(hwnd);
        }
        if actions.release_capture && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        if actions.preview_volume {
            with_app(|app| app.audio.play_volume_preview());
        }
        if let Some((notice, theme_spec, material)) = actions.osd {
            osd::show_osd(notice, theme_spec, material);
        }
        if actions.dismiss_volume_osd {
            osd::dismiss_volume();
        }
        if let Some(has_backdrop) = applied_backdrop {
            // Wait for DWM to pick up the new frame and activation before presenting it.
            let _ = DwmFlush();
            let _ = KillTimer(hwnd, BACKDROP_REFRESH_TIMER);
            if has_backdrop && panel_is_open(hwnd) {
                let _ = SetTimer(hwnd, BACKDROP_REFRESH_TIMER, BACKDROP_REFRESH_MS, None);
            }
        }
        if actions.repaint || actions.repaint_now || applied_backdrop.is_some() {
            let _ = InvalidateRect(hwnd, None, false);
            if actions.repaint_now || applied_backdrop.is_some() {
                let _ = UpdateWindow(hwnd);
            }
        }
        if let Some((devices, sync_comm, autostart, mode)) = actions.context_menu {
            tray::show_context_menu(hwnd, &devices, sync_comm, autostart, mode);
        }
        if actions.open_taskbar_settings {
            let _ = ShellExecuteW(hwnd, w!("open"), w!("ms-settings:taskbar"), None, None, SW_SHOW);
        }
        if actions.browse_exe_filter {
            with_app(|app| app.confirming_update = true);
            let picked = app_filter::browse_exe_dialog(hwnd);
            let follow_up = with_app(|app| {
                app.confirming_update = false;
                if let Some(path) = picked {
                    app.add_filter_rule(&path);
                }
                UiActions {
                    focus_panel: true,
                    repaint_now: true,
                    ..Default::default()
                }
            });
            activate_panel(hwnd);
            if let Some(a) = follow_up {
                run_actions(hwnd, a);
            }
        }
        if let Some(update) = actions.confirm_update {
            with_app(|app| app.confirming_update = true);
            let answer = updater::confirm_install(hwnd, &update);
            let installing = with_app(|app| {
                app.confirming_update = false;
                if answer == Some(true) {
                    app.updater.install(hwnd, &mut app.panel.update_status)
                } else {
                    false
                }
            });
            activate_panel(hwnd);
            if installing == Some(true) && panel_is_open(hwnd) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
        if let Some(location) = actions.open_location {
            let _ = ShellExecuteW(None, w!("open"), &location, None, None, SW_SHOW);
        }
        if actions.destroy_window {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn main() -> ExitCode {
    if let Some(result) = install::helper() {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => startup_error(message.into()),
        };
    }
    unsafe {
        display::init_dpi_awareness();

        let _lock = match instance::acquire(PANEL_CLASS) {
            Ok(Instance::Primary(lock)) => lock,
            Ok(Instance::ActivatedExisting) => return ExitCode::SUCCESS,
            Ok(Instance::Busy) => {
                return startup_error("当前会话中已有 QuickAudioSwitcher 正在运行但未响应（或位于其他桌面）。请退出已有实例后再试。".into());
            }
            Err(err) => return startup_error(format!("无法检查已有实例。\n{err}")),
        };

        if let Err(err) = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() {
            return startup_error(format!("无法初始化 Windows COM。\n{err}"));
        }

        let result = run_app();
        CoUninitialize();
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => startup_error(format!("QuickAudioSwitcher 无法启动或继续运行。\n{err}")),
        }
    }
}

fn startup_error(message: String) -> ExitCode {
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("QuickAudioSwitcher"),
            MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
    ExitCode::FAILURE
}

unsafe fn run_app() -> windows::core::Result<()> {
    let hinstance = GetModuleHandleW(None)?;
    let app_icon = LoadIconW(hinstance, PCWSTR(1 as *const u16)).unwrap_or_default();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(panel_wnd_proc),
        hInstance: hinstance.into(),
        hIcon: app_icon,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        lpszClassName: PANEL_CLASS,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(Error::from_win32());
    }

    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        PANEL_CLASS,
        w!("QuickAudioSwitcher"),
        WS_POPUP | WS_THICKFRAME,
        0,
        0,
        348,
        260,
        None,
        None,
        hinstance,
        None,
    )?;
    // The panel records physical shortcuts and has no text input controls.
    let _ = ImmAssociateContextEx(hwnd, None, 0);

    let wm_taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
    let _ = osd::init_osd();

    let config = AppConfig::load();
    let audio = AudioManager::new(hwnd)?;
    let bluetooth = BluetoothManager::new(hwnd);
    let mut panel = PanelView::new(hwnd, &config)?;
    let _theme_watcher = theme::ThemeWatcher::new(hwnd).ok();
    let tooltip = format_tooltip(&audio);
    let tray = TrayIcon::new(hwnd, &tooltip, config.pin_tray_icon);

    let mut device_hotkey_ids = Vec::new();
    register_hotkeys(hwnd, &config, &mut panel, &mut device_hotkey_ids, None);

    APP.with(|cell| {
        *cell.borrow_mut() = Some(AppState {
            hwnd,
            audio,
            bluetooth,
            raw_hotkeys: raw_hotkeys::RawHotkeys::default(),
            device_hotkey_ids,
            config,
            panel,
            updater: updater::Updater::default(),
            confirming_update: false,
            resize_start: None,
            mixer: SessionMixer::default(),
            mixer_drag: None,
            tray,
            media: MediaController::default(),
            wm_taskbar_created,
            tracking_mouse: false,
            paint_retries: 0,
            backdrop_refresh_pending: false,
            last_drag_write: Instant::now(),
            last_deactivate: None,
        });
    });
    if with_app(|app| app.config.auto_check_updates) == Some(true) {
        let _ = SetTimer(hwnd, UPDATE_TIMER, 1500, None);
    }
    if with_app(|app| app.needs_foreground_monitor()) == Some(true) {
        let _ = SetTimer(hwnd, FULLSCREEN_HOTKEY_TIMER, FULLSCREEN_CHECK_MS, None);
        with_app(AppState::poll_foreground_hotkeys);
    }
    install::report_started();

    // Pure event-driven message loop: sleeps at 0.0% CPU when idle
    let mut msg = MSG::default();
    let loop_result = loop {
        match GetMessageW(&mut msg, None, 0, 0).0 {
            0 => break Ok(()),
            -1 => break Err(Error::from_win32()),
            _ => {}
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    };

    FRAME_CLOCK.with_borrow_mut(FrameClock::stop);
    APP.with(|cell| {
        if let Ok(mut b) = cell.try_borrow_mut() {
            *b = None;
        }
    });
    loop_result
}

fn format_tooltip(audio: &AudioManager) -> String {
    let name = audio.current_playback_name();
    let vol = if audio.playback_volume.muted {
        "静音".to_string()
    } else {
        format!("{}%", (audio.playback_volume.level * 100.0).round() as i32)
    };
    format!("QuickAudioSwitcher\n{} ({})", name, vol)
}

fn register_hotkeys(
    hwnd: HWND,
    cfg: &AppConfig,
    panel: &mut PanelView,
    device_hotkey_ids: &mut Vec<(i32, String)>,
    already_registered: Option<HotkeyAction>,
) {
    panel.unregistered_hotkeys.clear();
    for action in HotkeyAction::ALL {
        if already_registered != Some(action)
            && !(panel.fullscreen_hotkeys_active && HotkeyAction::AUDIO_SHORTCUTS.contains(&action))
            && register_hotkey(hwnd, action, cfg.hotkey(action)).is_err()
        {
            panel.unregistered_hotkeys.push(action);
        }
    }
    register_device_hotkeys(hwnd, cfg, panel, device_hotkey_ids);
}

fn register_hotkey(hwnd: HWND, action: HotkeyAction, spec: HotkeySpec) -> windows::core::Result<()> {
    if spec.is_valid() {
        unsafe { RegisterHotKey(hwnd, action as i32, spec.win32_modifiers(action.repeat()), spec.vk)?; }
    }
    Ok(())
}

fn register_device_hotkeys(
    hwnd: HWND,
    cfg: &AppConfig,
    panel: &mut PanelView,
    device_hotkey_ids: &mut Vec<(i32, String)>,
) {
    unregister_device_hotkeys(hwnd, device_hotkey_ids);
    panel.unregistered_device_hotkeys.clear();
    if panel.fullscreen_hotkeys_active {
        return;
    }
    for (idx, (dev_id, &spec)) in cfg.device_hotkeys.iter().enumerate() {
        if !spec.is_valid() {
            continue;
        }
        let id = DEVICE_HOTKEY_ID_BASE + idx as i32;
        if unsafe { RegisterHotKey(hwnd, id, spec.win32_modifiers(false), spec.vk) }.is_ok() {
            device_hotkey_ids.push((id, dev_id.clone()));
        } else {
            panel.unregistered_device_hotkeys.insert(dev_id.clone());
        }
    }
}

fn unregister_device_hotkeys(hwnd: HWND, device_hotkey_ids: &mut Vec<(i32, String)>) {
    for (id, _) in device_hotkey_ids.drain(..) {
        unsafe { let _ = UnregisterHotKey(hwnd, id); }
    }
}

fn unregister_hotkeys(hwnd: HWND, device_hotkey_ids: &mut Vec<(i32, String)>) {
    for action in HotkeyAction::ALL {
        unsafe { let _ = UnregisterHotKey(hwnd, action as i32); }
    }
    unregister_device_hotkeys(hwnd, device_hotkey_ids);
}

impl AppState {
    fn cancel_hotkey_recording(&mut self) -> bool {
        self.panel.hotkey_error = None;
        self.panel.hotkey_preview = None;
        let was_recording = self.panel.recording_hotkey.take().is_some();
        if was_recording {
            register_hotkeys(self.hwnd, &self.config, &mut self.panel, &mut self.device_hotkey_ids, None);
        }
        was_recording
    }

    fn record_hotkey(&mut self, target: HotkeyTarget) {
        if self.panel.recording_hotkey.as_ref() == Some(&target) {
            self.cancel_hotkey_recording();
        } else {
            if self.panel.recording_hotkey.is_none() {
                unregister_hotkeys(self.hwnd, &mut self.device_hotkey_ids);
            }
            self.panel.recording_hotkey = Some(target);
            self.panel.hotkey_error = None;
            self.panel.hotkey_preview = None;
        }
    }

    fn save_recorded_hotkey(&mut self, target: HotkeyTarget, spec: HotkeySpec) {
        if self.config.has_hotkey_conflict(&target, spec) {
            self.panel.hotkey_error = Some("此组合键已分配给其他操作或设备");
            return;
        }
        let uses_raw_input = self.panel.fullscreen_hotkeys_active
            && match &target {
                HotkeyTarget::Action(action) => HotkeyAction::AUDIO_SHORTCUTS.contains(action),
                HotkeyTarget::Device(_) => true,
            };
        let mut already_registered = None;
        if !uses_raw_input && spec.is_valid() {
            match &target {
                HotkeyTarget::Action(action) => {
                    if register_hotkey(self.hwnd, *action, spec).is_err() {
                        self.panel.hotkey_error = Some("此组合键被占用或无法注册，请换一个");
                        return;
                    }
                    already_registered = Some(*action);
                }
                HotkeyTarget::Device(_) => {
                    if unsafe {
                        RegisterHotKey(self.hwnd, TEMP_HOTKEY_TEST_ID, spec.win32_modifiers(false), spec.vk)
                    }
                    .is_err()
                    {
                        self.panel.hotkey_error = Some("此组合键被占用或无法注册，请换一个");
                        return;
                    }
                    unsafe { let _ = UnregisterHotKey(self.hwnd, TEMP_HOTKEY_TEST_ID); }
                }
            }
        }
        self.config.set_hotkey_target(&target, spec);
        self.config.save();
        self.panel.recording_hotkey = None;
        self.panel.hotkey_error = None;
        self.panel.hotkey_preview = None;
        self.raw_hotkeys = raw_hotkeys::RawHotkeys::default();
        register_hotkeys(
            self.hwnd,
            &self.config,
            &mut self.panel,
            &mut self.device_hotkey_ids,
            already_registered,
        );
    }

    fn clear_device_hotkey(&mut self, device_id: &str) {
        self.panel.recording_hotkey = None;
        self.panel.hotkey_error = None;
        self.panel.hotkey_preview = None;
        unregister_hotkeys(self.hwnd, &mut self.device_hotkey_ids);
        self.config.set_device_hotkey(device_id, HotkeySpec::none());
        self.config.save();
        self.raw_hotkeys = raw_hotkeys::RawHotkeys::default();
        register_hotkeys(self.hwnd, &self.config, &mut self.panel, &mut self.device_hotkey_ids, None);
    }

    fn needs_foreground_monitor(&self) -> bool {
        self.config.fullscreen_hotkeys || !self.config.hotkey_blacklist.is_empty()
    }

    fn sync_foreground_monitor_timer(&self) -> bool {
        unsafe {
            if self.needs_foreground_monitor() {
                SetTimer(self.hwnd, FULLSCREEN_HOTKEY_TIMER, FULLSCREEN_CHECK_MS, None) != 0
            } else {
                let _ = KillTimer(self.hwnd, FULLSCREEN_HOTKEY_TIMER);
                true
            }
        }
    }

    fn toggle_fullscreen_hotkeys(&mut self) {
        let enabled = !self.config.fullscreen_hotkeys;
        self.config.fullscreen_hotkeys = enabled;
        if !self.sync_foreground_monitor_timer() {
            self.config.fullscreen_hotkeys = !enabled;
            self.panel.hotkey_error = Some("无法启动全屏检测");
            return;
        }
        self.config.save();
        self.poll_foreground_hotkeys();
    }

    fn poll_foreground_hotkeys(&mut self) -> bool {
        if self.panel.recording_hotkey.is_some() {
            return false;
        }
        let allowed = app_filter::foreground_process_allowed(&self.config);
        if !allowed {
            if !self.panel.hotkeys_suspended_by_filter {
                self.panel.hotkeys_suspended_by_filter = true;
                if self.panel.fullscreen_hotkeys_active {
                    let _ = raw_hotkeys::register(self.hwnd, false);
                    self.panel.fullscreen_hotkeys_active = false;
                }
                unregister_hotkeys(self.hwnd, &mut self.device_hotkey_ids);
                self.raw_hotkeys = raw_hotkeys::RawHotkeys::default();
            }
            return false;
        }
        if self.panel.hotkeys_suspended_by_filter {
            self.panel.hotkeys_suspended_by_filter = false;
            register_hotkeys(
                self.hwnd,
                &self.config,
                &mut self.panel,
                &mut self.device_hotkey_ids,
                None,
            );
        }
        self.update_fullscreen_hotkeys()
    }

    fn add_filter_rule(&mut self, raw: &str) {
        let Some(norm) = app_filter::normalize_rule(raw) else {
            return;
        };
        let key = app_filter::rule_key(&norm);
        if self.config.hotkey_blacklist.iter().any(|existing| app_filter::rule_key(existing) == key) {
            let (name, _) = app_filter::display_parts(&norm);
            self.panel.app_filter_status = Some(format!("{name} 已在黑名单中"));
            return;
        }
        let (name, _) = app_filter::display_parts(&norm);
        self.config.hotkey_blacklist.push(norm);
        self.config.save();
        self.panel.app_filter_status = Some(format!("已加入黑名单：{name}"));
        let _ = self.sync_foreground_monitor_timer();
        self.poll_foreground_hotkeys();
    }

    fn toggle_running_filter_rule(&mut self, exe_path: &str) {
        let before = self.config.hotkey_blacklist.len();
        self.config.hotkey_blacklist.retain(|rule| !app_filter::matches_rule(rule, exe_path));
        let (name, _) = app_filter::display_parts(exe_path);
        if self.config.hotkey_blacklist.len() != before {
            self.panel.app_filter_status = Some(format!("已移出黑名单：{name}"));
        } else {
            self.config.hotkey_blacklist.push(exe_path.to_string());
            self.panel.app_filter_status = Some(format!("已加入黑名单：{name}"));
        }
        self.config.save();
        let _ = self.sync_foreground_monitor_timer();
        self.poll_foreground_hotkeys();
    }

    fn update_fullscreen_hotkeys(&mut self) -> bool {
        if self.panel.recording_hotkey.is_some() || self.panel.hotkeys_suspended_by_filter {
            return false;
        }
        let active = self.config.fullscreen_hotkeys && display::foreground_is_fullscreen();
        if active == self.panel.fullscreen_hotkeys_active {
            return std::mem::take(&mut self.panel.hotkey_registration_failed);
        }
        if active && raw_hotkeys::register(self.hwnd, true).is_err() {
            return !std::mem::replace(&mut self.panel.hotkey_registration_failed, true);
        }
        if !active { let _ = raw_hotkeys::register(self.hwnd, false); }

        self.panel.fullscreen_hotkeys_active = active;
        self.panel.hotkey_registration_failed = false;
        self.raw_hotkeys = raw_hotkeys::RawHotkeys::default();
        self.panel.unregistered_hotkeys.retain(|action| !HotkeyAction::AUDIO_SHORTCUTS.contains(action));
        for action in HotkeyAction::AUDIO_SHORTCUTS {
            if active {
                unsafe { let _ = UnregisterHotKey(self.hwnd, action as i32); }
            } else if register_hotkey(self.hwnd, action, self.config.hotkey(action)).is_err() {
                self.panel.unregistered_hotkeys.push(action);
            }
        }
        if active {
            unregister_device_hotkeys(self.hwnd, &mut self.device_hotkey_ids);
            self.panel.unregistered_device_hotkeys.clear();
        } else {
            register_device_hotkeys(self.hwnd, &self.config, &mut self.panel, &mut self.device_hotkey_ids);
        }
        true
    }

    fn dispatch_hotkey_target(&mut self, target: HotkeyTarget) -> UiActions {
        match target {
            HotkeyTarget::Action(action) => self.dispatch_hotkey(action),
            HotkeyTarget::Device(device_id) => self.dispatch_device_hotkey(&device_id),
        }
    }

    fn dispatch_device_hotkey(&mut self, device_id: &str) -> UiActions {
        if self.panel.recording_hotkey.is_some()
            || !app_filter::foreground_process_allowed(&self.config)
        {
            return UiActions::default();
        }
        let tab = self.audio.tab_for_device(device_id).or_else(|| {
            self.audio.refresh();
            self.audio.tab_for_device(device_id)
        });
        let Some(tab) = tab else {
            return UiActions::default();
        };
        let release_capture = self.finish_drags();
        self.audio.set_default_device_with_notice(
            tab,
            device_id.to_string(),
            self.config.sync_communications,
            self.config.show_osd,
        );
        UiActions {
            release_capture,
            repaint: release_capture,
            ..Default::default()
        }
    }

    fn dispatch_hotkey(&mut self, action: HotkeyAction) -> UiActions {
        if self.panel.recording_hotkey.is_some()
            || !app_filter::foreground_process_allowed(&self.config)
        {
            return UiActions::default();
        }
        match action {
            HotkeyAction::Cycle => return self.prepare_cycle_next(AudioTab::Playback),
            HotkeyAction::CycleCapture => return self.prepare_cycle_next(AudioTab::Capture),
            HotkeyAction::Panel => return self.prepare_toggle_panel(),
            HotkeyAction::VolumeUp => return self.adjust_volume_hotkey(VOLUME_HOTKEY_STEP),
            HotkeyAction::VolumeDown => return self.adjust_volume_hotkey(-VOLUME_HOTKEY_STEP),
            HotkeyAction::PlayPause => self.media.send(MediaCommand::PlayPause),
            HotkeyAction::PreviousTrack => self.media.send(MediaCommand::Previous),
            HotkeyAction::NextTrack => self.media.send(MediaCommand::Next),
        }
        UiActions::default()
    }

    fn adjust_system_volume(&mut self, delta: f32) -> UiActions {
        let release_capture = self.finish_drags();
        self.audio.adjust_playback_volume(delta);
        self.refresh_tray();
        let show_slider = unsafe { IsWindowVisible(self.hwnd).as_bool() }
            && !self.panel.show_settings && self.panel.active_tab == AudioTab::Playback;
        UiActions {
            release_capture,
            start_anim: show_slider,
            repaint: show_slider,
            ..Default::default()
        }
    }

    fn adjust_volume_hotkey(&mut self, delta: f32) -> UiActions {
        let mut actions = self.adjust_system_volume(delta);
        if self.config.show_volume_osd && self.audio.playback_volume.available {
            actions.osd = Some(self.volume_notice(false));
        }
        actions
    }

    fn volume_notice(&self, preview: bool) -> (osd::Notice, ThemeSpec, BackgroundMaterial) {
        let volume = &self.audio.playback_volume;
        (
            osd::Notice::Volume {
                level: volume.level,
                muted: volume.muted,
                position: self.config.volume_osd_position,
                preview,
                hold_ms: self.config.popup_hold_ms(PopupKind::Volume),
            },
            ThemeSpec::from_config(&self.config),
            self.config.background_material,
        )
    }

    fn compute_panel_layout(&mut self) -> WindowLayout {
        self.panel.compute_layout(self.panel_device_count())
    }

    fn panel_device_count(&self) -> usize {
        self.panel.visible_devices(self.audio.devices_for(self.panel.active_tab), &self.config).len()
    }

    fn refresh_tray(&mut self) {
        let tip = format_tooltip(&self.audio);
        self.tray.update(&tip);
    }

    fn write_drag_volume(&mut self, level: f32) {
        let current = &self.audio.playback_volume;
        if level != current.level || (level > 0.001 && current.muted) {
            self.audio.set_playback_volume(level);
            self.last_drag_write = Instant::now();
        }
    }

    fn finish_volume_drag(&mut self) -> bool {
        let Some(level) = self.panel.take_drag_volume() else {
            return false;
        };
        self.write_drag_volume(level);
        self.refresh_tray();
        true
    }

    fn update_color_drag(&mut self, x_dip: f32) -> bool {
        let Some(kind) = self.panel.drag_color else {
            return false;
        };
        let current = if self.config.accent_color_mode == AccentColorMode::Custom {
            self.config.custom_accent_rgb
        } else {
            self.panel.theme_accent_rgb()
        };
        let next_rgb = self.panel.color_from_slider_x(kind, x_dip, current);
        self.config.accent_color_mode = AccentColorMode::Custom;
        self.config.custom_accent_rgb = next_rgb;
        self.panel.refresh_theme_live(&self.config);
        true
    }

    fn finish_color_drag(&mut self) -> bool {
        if self.panel.drag_color.take().is_none() {
            return false;
        }
        self.config.save();
        true
    }

    fn update_acrylic_drag(&mut self, x_dip: f32) -> bool {
        if !self.panel.drag_acrylic {
            return false;
        }
        let next = self.panel.acrylic_transparency_from_x(x_dip);
        if self.config.acrylic_transparency != next {
            self.config.acrylic_transparency = next;
            self.panel.refresh_theme_live(&self.config);
        }
        true
    }

    fn finish_acrylic_drag(&mut self) -> bool {
        if !std::mem::take(&mut self.panel.drag_acrylic) {
            return false;
        }
        self.config.save();
        true
    }

    fn finish_drags(&mut self) -> bool {
        self.finish_volume_drag()
            | self.finish_mixer_drag()
            | self.finish_color_drag()
            | self.finish_acrylic_drag()
    }

    fn refresh_mixer(&mut self) -> bool {
        let rows = self.mixer.refresh(self.audio.default_playback_device());
        self.panel.replace_mixer_rows(rows)
    }

    fn collapse_mixer(&mut self) {
        if self.panel.mixer_open {
            self.panel.mixer_open = false;
            self.panel.replace_mixer_rows(Vec::new());
            self.mixer = SessionMixer::default();
            unsafe { let _ = KillTimer(self.hwnd, MIXER_REFRESH_TIMER); }
        }
    }

    fn update_mixer_drag(&mut self, x: f32) {
        if let Some(drag) = &mut self.mixer_drag {
            drag.level = self.panel.update_mixer_level(&drag.id, x);
        }
    }

    fn write_mixer_drag(&mut self) {
        if let Some(drag) = &mut self.mixer_drag {
            if drag.written != Some(drag.level) {
                self.mixer.set_level(&drag.id, drag.level);
                drag.written = Some(drag.level);
                self.last_drag_write = Instant::now();
            }
        }
    }

    fn finish_mixer_drag(&mut self) -> bool {
        self.write_mixer_drag();
        self.mixer_drag.take().is_some()
    }

    fn sync_mic_monitor(&mut self, panel_visible: bool) {
        if panel_visible && self.panel.is_mic_live_active() {
            self.audio.ensure_mic_monitor();
        } else {
            self.audio.stop_mic_monitor();
        }
    }

    fn prepare_open_panel(&mut self) -> UiActions {
        let release_capture = self.finish_drags();
        self.collapse_mixer();
        self.audio.refresh();
        self.panel.show_settings = false;
        self.panel.show_add_device = false;
        self.panel.app_filter_modal_open = false;
        self.panel.app_filter_input_focused = false;
        self.bluetooth.stop_scan();
        self.panel.device_popup = None;
        self.panel.supports_tray_pin = tray_pin::supports_icon_promotion();
        self.panel.material_menu_open = false;
        self.panel.anchor_on_pointer_display();
        self.cancel_hotkey_recording();
        self.panel.hover_target = HitTarget::None;
        self.panel.selected_index = None;
        let devices = self.audio.devices_for(self.panel.active_tab).to_vec();
        let vol = self.audio.volume_for(self.panel.active_tab);
        self.panel.snap_animations(&devices, &vol, &self.config);
        self.sync_mic_monitor(true);
        let layout = self.compute_panel_layout();
        self.refresh_tray();
        UiActions {
            resize: Some((layout, true)),
            appearance: Some(self.panel.prepare_appearance(&self.config)),
            show_panel: true,
            release_capture,
            start_anim: self.panel.is_mic_live_active(),
            repaint: true,
            ..Default::default()
        }
    }

    fn prepare_hide_panel(&mut self) -> UiActions {
        let release_capture = self.finish_drags();
        self.collapse_mixer();
        self.cancel_hotkey_recording();
        self.panel.device_popup = None;
        self.panel.show_add_device = false;
        self.panel.app_filter_modal_open = false;
        self.panel.app_filter_input_focused = false;
        self.bluetooth.stop_scan();
        self.panel.material_menu_open = false;
        self.audio.stop_mic_monitor();
        self.panel.release_gpu();
        UiActions {
            hide_panel: true,
            release_capture,
            stop_anim: true,
            ..Default::default()
        }
    }

    fn prepare_toggle_panel(&mut self) -> UiActions {
        if self.confirming_update {
            return UiActions::default();
        }
        if panel_is_open(self.hwnd) {
            self.prepare_hide_panel()
        } else {
            if let Some(t) = self.last_deactivate {
                if t.elapsed() < Duration::from_millis(180) {
                    self.last_deactivate = None;
                    return UiActions::default();
                }
            }
            self.prepare_open_panel()
        }
    }

    fn prepare_cycle_next(&mut self, tab: AudioTab) -> UiActions {
        let release_capture = self.finish_drags();
        self.audio.cycle_next_device(
            tab,
            &self.config.hidden_devices,
            &self.config.cycle_excluded_devices,
            self.config.skip_unavailable_in_cycle,
            self.config.sync_communications,
            self.config.show_osd,
        );
        UiActions {
            release_capture,
            repaint: release_capture,
            ..Default::default()
        }
    }

    fn handle_audio_change(&mut self, visible: bool) -> UiActions {
        let changes = self.audio.take_changes();
        if let Some((device, reason)) = &changes.output_failure {
            self.tray.show_output_failure(device, reason);
        }
        if changes.only_output_test_finished() {
            return UiActions::default();
        }
        let topology = changes.device_list_changed();
        let release_capture = (topology || changes.defaults_changed(AudioTab::Playback))
            && self.finish_drags();
        let (playback_changed, capture_changed) = if topology {
            self.audio.refresh();
            (true, true)
        } else {
            (
                changes.defaults_changed(AudioTab::Playback) && self.audio.refresh_defaults(AudioTab::Playback),
                changes.defaults_changed(AudioTab::Capture) && self.audio.refresh_defaults(AudioTab::Capture),
            )
        };
        if capture_changed {
            self.sync_mic_monitor(visible);
        }
        if playback_changed {
            self.refresh_tray();
        }
        let mixer_visible = visible && playback_changed && self.panel.mixer_visible();
        let previous_mixer_count = self.panel.mixer_rows.len();
        let mixer_changed = mixer_visible && self.refresh_mixer();
        let mut popup_changed = false;
        if let Some(current) = self.panel.device_popup.as_ref() {
            let next = self.audio.device_details(current.tab, &current.id);
            if next.is_none() {
                self.cancel_hotkey_recording();
            }
            self.panel.device_popup = next;
            popup_changed = true;
        }
        let layout_changed = topology
            || previous_mixer_count != self.panel.mixer_rows.len()
            || (popup_changed && self.panel.device_popup.is_none());
        let panel_changed = visible && (topology || mixer_changed || popup_changed || match self.panel.active_tab {
            AudioTab::Playback => playback_changed,
            AudioTab::Capture => capture_changed,
        });
        let osd = changes.notice.and_then(|(tab, id)| {
            if !self.config.show_osd {
                return None;
            }
            let device = self.audio.devices_for(tab).iter().find(|d| d.id == id && d.is_default)?;
            let name = if device.subtitle.trim().is_empty() { &device.name } else { &device.subtitle };
            Some((
                osd::Notice::Device {
                    name: name.clone(),
                    kind: device.kind,
                    tab,
                    hold_ms: self.config.popup_hold_ms(PopupKind::Device),
                },
                ThemeSpec::from_config(&self.config),
                self.config.background_material,
            ))
        });
        UiActions {
            resize: (visible && layout_changed).then(|| (self.compute_panel_layout(), false)),
            release_capture,
            start_anim: panel_changed || (visible && release_capture),
            repaint: panel_changed || (visible && release_capture),
            osd,
            ..Default::default()
        }
    }

    fn apply_theme_mode(&mut self, mode: ThemeMode) -> UiActions {
        self.config.theme_mode = mode;
        self.config.save();
        UiActions {
            appearance: Some(self.panel.prepare_appearance(&self.config)),
            start_anim: true,
            ..Default::default()
        }
    }

    fn begin_page_transition(&mut self) {
        let tab = self.panel.active_tab;
        let devices = self.audio.devices_for(tab);
        let volume = self.audio.volume_for(tab);
        self.panel.begin_page_transition(devices, &volume, &self.config);
        self.panel.hover_target = HitTarget::None;
    }

    fn open_device_popup(&mut self, device_id: &str) -> UiActions {
        let Some(details) = self.audio.device_details(self.panel.active_tab, device_id) else {
            return UiActions::default();
        };
        self.cancel_hotkey_recording();
        self.panel.device_popup = Some(details);
        self.panel.hover_target = HitTarget::None;
        UiActions {
            resize: Some((self.compute_panel_layout(), false)),
            focus_panel: true,
            repaint_now: true,
            ..Default::default()
        }
    }

    fn close_device_popup(&mut self) -> UiActions {
        self.cancel_hotkey_recording();
        self.panel.device_popup = None;
        self.panel.hover_target = HitTarget::None;
        UiActions {
            resize: Some((self.compute_panel_layout(), false)),
            repaint_now: true,
            ..Default::default()
        }
    }

    fn handle_bt_change(&mut self, visible: bool) -> UiActions {
        let snap = self.bluetooth.take_snapshot();
        if snap.audio_refresh_needed {
            self.audio.refresh();
            self.refresh_tray();
        }
        let has_prompt = snap.pairing_prompt.is_some();
        self.panel.update_bt_state(snap);
        if visible && self.panel.show_add_device {
            UiActions {
                focus_panel: has_prompt,
                start_anim: self.panel.is_bt_animating(),
                repaint: true,
                ..Default::default()
            }
        } else {
            UiActions::default()
        }
    }

    fn submit_bt_pairing(&mut self) -> UiActions {
        match &self.panel.bt_state.pairing_prompt {
            Some(BtPairingPrompt::ConfirmPinMatch { .. }) => {
                self.bluetooth.respond_pairing(PairingReply::Confirm);
                self.panel.bt_state.pairing_prompt = None;
                UiActions { start_anim: true, repaint_now: true, ..Default::default() }
            }
            Some(BtPairingPrompt::ProvidePin { .. }) => {
                let pin = self.panel.bt_pin_input.trim().to_string();
                if pin.is_empty() {
                    return UiActions::default();
                }
                self.panel.bt_pin_input.clear();
                self.bluetooth.respond_pairing(PairingReply::Pin(pin));
                self.panel.bt_state.pairing_prompt = None;
                UiActions { start_anim: true, repaint_now: true, ..Default::default() }
            }
            _ => UiActions::default(),
        }
    }

    fn cancel_bt_pairing(&mut self) -> UiActions {
        self.panel.bt_pin_input.clear();
        self.bluetooth.respond_pairing(PairingReply::Cancel);
        self.panel.bt_state.pairing_prompt = None;
        UiActions { start_anim: self.panel.is_bt_animating(), repaint_now: true, ..Default::default() }
    }

    fn handle_right_click(&mut self, x_dip: f32, y_dip: f32) -> UiActions {
        if self.panel.show_settings || self.panel.show_add_device {
            return UiActions::default();
        }
        let hit = self.panel.hit_test(x_dip, y_dip);
        if self.panel.device_popup.is_some() {
            if hit == HitTarget::DevicePopupBackdrop {
                return self.close_device_popup();
            }
            return UiActions::default();
        }
        if let HitTarget::DeviceRow(id) = hit {
            return self.open_device_popup(&id);
        }
        UiActions::default()
    }

    fn handle_click(&mut self, x_dip: f32, y_dip: f32) -> UiActions {
        let mut actions = UiActions::default();
        let hit = self.panel.hit_test(x_dip, y_dip);
        if self.panel.material_menu_open
            && !matches!(hit, HitTarget::MaterialPicker | HitTarget::MaterialChoice(_))
        {
            self.panel.material_menu_open = false;
            if hit != HitTarget::BtnHome {
                actions.repaint = true;
                return actions;
            }
        }
        let changes_page = match hit {
            HitTarget::TabPlayback => self.panel.active_tab != AudioTab::Playback || self.panel.show_add_device,
            HitTarget::TabCapture => self.panel.active_tab != AudioTab::Capture || self.panel.show_add_device,
            HitTarget::BtnHome | HitTarget::BtnAddDevice | HitTarget::BtnManageHidden | HitTarget::BtnSettings => true,
            HitTarget::SettingsPage(page) => self.panel.settings_page != page,
            HitTarget::ToggleMixer => true,
            _ => false,
        };
        if changes_page {
            self.begin_page_transition();
            actions.repaint_now = true;
        }
        if !matches!(hit, HitTarget::SettingHotkey(_) | HitTarget::DevicePopupHotkey(_)) {
            actions.repaint = self.cancel_hotkey_recording();
        }
        match hit {
            HitTarget::TabPlayback | HitTarget::BtnHome => {
                self.panel.show_settings = false;
                if self.panel.show_add_device {
                    self.panel.show_add_device = false;
                    self.bluetooth.stop_scan();
                }
                if hit == HitTarget::BtnHome {
                    self.panel.manage_hidden = false;
                    self.panel.hover_target = HitTarget::None;
                }
                self.panel.active_tab = AudioTab::Playback;
                self.panel.scroll_offset = 0;
                self.panel.selected_index = None;
                self.panel.reset_active_row_anim();
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::TabCapture => {
                self.collapse_mixer();
                self.panel.show_settings = false;
                if self.panel.show_add_device {
                    self.panel.show_add_device = false;
                    self.bluetooth.stop_scan();
                }
                self.panel.active_tab = AudioTab::Capture;
                self.panel.scroll_offset = 0;
                self.panel.selected_index = None;
                self.panel.reset_active_row_anim();
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtnAddDevice => {
                self.collapse_mixer();
                self.panel.show_settings = false;
                self.panel.manage_hidden = false;
                self.panel.device_popup = None;
                self.panel.show_add_device = !self.panel.show_add_device;
                self.panel.bt_scroll_offset = 0;
                self.panel.hover_target = HitTarget::None;
                if self.panel.show_add_device {
                    self.panel.bt_state.radio = BtRadioStatus::Checking;
                    self.panel.bt_state.scanning = true;
                    self.panel.bt_state.status_message = None;
                    self.panel.bt_state.error_message = None;
                    self.bluetooth.start_scan();
                } else {
                    self.bluetooth.stop_scan();
                    self.panel.reset_active_row_anim();
                }
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtRescan => {
                if self.panel.bt_state.scanning {
                    self.bluetooth.stop_scan();
                    self.panel.bt_state.scanning = false;
                    actions.repaint = true;
                } else {
                    self.panel.bt_state.scanning = true;
                    self.panel.bt_state.status_message = None;
                    self.panel.bt_state.error_message = None;
                    self.bluetooth.start_scan();
                    actions.start_anim = true;
                    actions.repaint = true;
                }
            }
            HitTarget::BtEnableRadio => {
                self.panel.bt_state.radio = BtRadioStatus::Checking;
                self.panel.bt_state.error_message = None;
                self.bluetooth.enable_radio();
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtToggleAudioFilter => {
                self.panel.bt_audio_only = !self.panel.bt_audio_only;
                self.panel.bt_scroll_offset = 0;
                actions.repaint_now = true;
            }
            HitTarget::BtOpenSettings => {
                actions = self.prepare_hide_panel();
                actions.open_location = Some(HSTRING::from("ms-settings:bluetooth"));
            }
            HitTarget::BtPair(id) => {
                self.bluetooth.pair_and_connect(id);
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtConnect(id) => {
                self.bluetooth.connect(id);
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtDisconnect(id) => {
                self.bluetooth.disconnect(id);
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtPairingConfirm => return self.submit_bt_pairing(),
            HitTarget::BtPairingCancel => return self.cancel_bt_pairing(),
            HitTarget::BtPairingPresetPin(pin) => {
                self.panel.bt_pin_input = pin.to_string();
                actions.focus_panel = true;
                actions.repaint_now = true;
            }
            HitTarget::BtPairingClearPin => {
                self.panel.bt_pin_input.clear();
                actions.focus_panel = true;
                actions.repaint_now = true;
            }
            HitTarget::BtnManageHidden => {
                self.panel.show_settings = false;
                if self.panel.show_add_device {
                    self.panel.show_add_device = false;
                    self.bluetooth.stop_scan();
                }
                self.panel.manage_hidden = !self.panel.manage_hidden;
                self.panel.scroll_offset = 0;
                self.panel.reset_active_row_anim();
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::BtnSettings => {
                self.collapse_mixer();
                if self.panel.show_add_device {
                    self.panel.show_add_device = false;
                    self.bluetooth.stop_scan();
                }
                self.panel.show_settings = !self.panel.show_settings;
                self.panel.set_settings_page(SettingsPage::General);
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::DeviceHideToggle(id) => {
                self.config.toggle_hidden(&id);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::DeviceRow(id) => {
                self.audio.set_default_device(self.panel.active_tab, id, self.config.sync_communications);
            }
            HitTarget::DevicePopupBackdrop | HitTarget::DevicePopupClose => {
                return self.close_device_popup();
            }
            HitTarget::DevicePopupHotkey(id) => {
                self.record_hotkey(HotkeyTarget::Device(id));
                actions.focus_panel = self.panel.recording_hotkey.is_some();
                actions.repaint_now = true;
            }
            HitTarget::DevicePopupClearHotkey(id) => {
                self.clear_device_hotkey(&id);
                actions.repaint_now = true;
            }
            HitTarget::DevicePopupToggleCycle(id) => {
                self.config.toggle_cycle_excluded(&id);
                actions.repaint_now = true;
            }
            HitTarget::DevicePopupSwitch(id) => {
                let tab = self.panel.device_popup.as_ref().map_or(self.panel.active_tab, |d| d.tab);
                self.audio.set_default_device(tab, id, self.config.sync_communications);
            }
            HitTarget::MuteButton => {
                self.audio.toggle_mute(self.panel.active_tab);
                self.refresh_tray();
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::VolumeSlider => {
                self.audio.refresh_playback_volume();
                if self.audio.playback_volume.available {
                    self.panel.drag_volume = Some(self.panel.volume_from_x(x_dip));
                    self.last_drag_write = Instant::now();
                    actions.set_capture = true;
                    actions.start_anim = true;
                    actions.repaint = true;
                }
            }
            HitTarget::ToggleMixer => {
                if self.panel.mixer_open {
                    self.collapse_mixer();
                } else {
                    self.panel.mixer_open = true;
                    self.refresh_mixer();
                    unsafe { let _ = SetTimer(self.hwnd, MIXER_REFRESH_TIMER, MIXER_REFRESH_MS, None); }
                }
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::MixerScroll(forward) => actions.repaint = self.panel.scroll_mixer(forward),
            HitTarget::MixerSlider(id) => {
                let level = self.panel.update_mixer_level(&id, x_dip);
                self.mixer_drag = Some(MixerDrag { id, level, written: None });
                self.last_drag_write = Instant::now();
                actions.set_capture = true;
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::ThemeSystem => return self.apply_theme_mode(ThemeMode::System),
            HitTarget::ThemeLight => return self.apply_theme_mode(ThemeMode::Light),
            HitTarget::ThemeDark => return self.apply_theme_mode(ThemeMode::Dark),
            HitTarget::AccentModeSystem => {
                self.config.accent_color_mode = AccentColorMode::System;
                self.config.save();
                actions.appearance = Some(self.panel.prepare_appearance(&self.config));
                actions.start_anim = true;
            }
            HitTarget::AccentModeCustom => {
                self.config.accent_color_mode = AccentColorMode::Custom;
                self.panel.custom_hue = rgb_to_hsl(self.config.custom_accent_rgb).0;
                self.config.save();
                actions.appearance = Some(self.panel.prepare_appearance(&self.config));
                actions.start_anim = true;
            }
            HitTarget::AccentSwatch(rgb) => {
                self.config.accent_color_mode = AccentColorMode::Custom;
                self.config.custom_accent_rgb = rgb;
                self.panel.custom_hue = rgb_to_hsl(rgb).0;
                self.config.save();
                actions.appearance = Some(self.panel.prepare_appearance(&self.config));
                actions.start_anim = true;
            }
            HitTarget::AccentHueSlider => {
                self.panel.drag_color = Some(ColorSliderKind::Hue);
                self.update_color_drag(x_dip);
                actions.set_capture = true;
                actions.start_anim = true;
                actions.repaint_now = true;
            }
            HitTarget::AccentLightSlider => {
                self.panel.drag_color = Some(ColorSliderKind::Lightness);
                self.update_color_drag(x_dip);
                actions.set_capture = true;
                actions.start_anim = true;
                actions.repaint_now = true;
            }
            HitTarget::SettingTintSurface => {
                self.config.tint_window_with_accent = !self.config.tint_window_with_accent;
                self.config.save();
                actions.appearance = Some(self.panel.prepare_appearance(&self.config));
                actions.start_anim = true;
            }
            HitTarget::AcrylicTransparencySlider => {
                self.panel.drag_acrylic = true;
                self.update_acrylic_drag(x_dip);
                actions.set_capture = true;
                actions.repaint_now = true;
            }
            HitTarget::MaterialPicker => {
                self.panel.material_menu_open = !self.panel.material_menu_open;
                actions.repaint_now = true;
            }
            HitTarget::MaterialChoice(material) => {
                self.panel.material_menu_open = false;
                if self.config.background_material != material {
                    self.config.background_material = material;
                    self.config.save();
                }
                actions.appearance = Some(self.panel.prepare_appearance(&self.config));
                actions.resize = Some((self.compute_panel_layout(), false));
            }
            HitTarget::SettingSyncComm => {
                self.config.sync_communications = !self.config.sync_communications;
                self.config.save();
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::SettingSkipUnavailable => {
                self.config.skip_unavailable_in_cycle = !self.config.skip_unavailable_in_cycle;
                self.config.save();
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::SettingAutostart => {
                let cur = is_autostart_enabled();
                let _ = set_autostart_enabled(!cur);
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::SettingShowOsd => {
                self.config.show_osd = !self.config.show_osd;
                self.config.save();
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::SettingShowVolumeOsd => {
                self.config.show_volume_osd = !self.config.show_volume_osd;
                self.config.save();
                actions.dismiss_volume_osd = !self.config.show_volume_osd;
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::SettingMoveVolumeOsd => {
                actions.osd = Some(self.volume_notice(true));
            }
            HitTarget::PopupDuration(kind, increase) => {
                self.config.adjust_popup_hold(kind, increase);
                self.config.save();
                actions.repaint_now = true;
            }
            HitTarget::SettingPinTray => {
                self.config.pin_tray_icon = !self.config.pin_tray_icon;
                self.config.save();
                self.tray.set_pinned(self.config.pin_tray_icon);
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::OpenTraySettings => {
                actions = self.prepare_hide_panel();
                actions.open_taskbar_settings = true;
            }
            HitTarget::SettingsPage(page) => {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                self.panel.set_settings_page(page);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint = true;
            }
            HitTarget::AutoCheckUpdates => {
                self.config.auto_check_updates = !self.config.auto_check_updates;
                self.config.save();
                unsafe {
                    if self.config.auto_check_updates {
                        let _ = SetTimer(self.hwnd, UPDATE_TIMER, 250, None);
                    } else {
                        let _ = KillTimer(self.hwnd, UPDATE_TIMER);
                    }
                }
                actions.repaint_now = true;
            }
            HitTarget::AutoDownloadUpdates => {
                self.config.auto_download_updates = !self.config.auto_download_updates;
                self.config.save();
                if self.config.auto_download_updates && matches!(self.panel.update_status, updater::Status::Available(_)) {
                    self.updater.download(self.hwnd, &mut self.panel.update_status);
                }
                actions.repaint_now = true;
            }
            HitTarget::CheckForUpdates => {
                actions.repaint_now = self.updater.check(self.hwnd, &mut self.panel.update_status, true);
            }
            HitTarget::DownloadUpdate => {
                actions.repaint_now = self.updater.download(self.hwnd, &mut self.panel.update_status);
            }
            HitTarget::InstallUpdate => {
                if let Some((update, _)) = self.panel.update_status.install_package() {
                    actions.confirm_update = Some(update.clone());
                }
            }
            HitTarget::FontSize(increase) => {
                let old = self.config.font_percent.clamp(MIN_FONT_PERCENT, MAX_FONT_PERCENT);
                let next = if increase { old + 5 } else { old - 5 }.clamp(MIN_FONT_PERCENT, MAX_FONT_PERCENT);
                if self.panel.set_font_percent(next).is_ok() {
                    self.config.font_percent = next;
                    self.config.save();
                    actions.repaint_now = true;
                }
            }
            HitTarget::OpenUpdateFolder => {
                if let Some((_, path)) = self.panel.update_status.install_package() {
                    actions.open_location = path.parent().map(|directory| HSTRING::from(directory.as_os_str()));
                }
            }
            HitTarget::OpenProject => actions.open_location = Some(HSTRING::from(updater::PROJECT_URL)),
            HitTarget::OpenReleases => actions.open_location = Some(HSTRING::from(format!("{}/releases", updater::PROJECT_URL))),
            HitTarget::SettingHotkey(action) => {
                self.record_hotkey(HotkeyTarget::Action(action));
                actions.focus_panel = self.panel.recording_hotkey.is_some();
                actions.repaint_now = true;
            }
            HitTarget::ToggleFullscreenHotkeys => {
                self.toggle_fullscreen_hotkeys();
                actions.repaint_now = true;
            }
            HitTarget::OpenAppFilterModal => {
                self.panel.app_filter_modal_open = true;
                self.panel.app_filter_tab = AppFilterTab::Rules;
                self.panel.app_filter_scroll = 0;
                self.panel.app_filter_running = app_filter::running_apps();
                self.panel.app_filter_path_input.clear();
                self.panel.app_filter_input_focused = false;
                self.panel.app_filter_status = None;
                self.panel.hover_target = HitTarget::None;
                actions.focus_panel = true;
                actions.repaint_now = true;
            }
            HitTarget::AppFilterClose => {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                self.panel.hover_target = HitTarget::None;
                actions.repaint_now = true;
            }
            HitTarget::AppFilterTab(tab) => {
                self.panel.app_filter_tab = tab;
                self.panel.app_filter_scroll = 0;
                self.panel.app_filter_input_focused = false;
                if tab == AppFilterTab::Running {
                    self.panel.app_filter_running = app_filter::running_apps();
                }
                actions.repaint_now = true;
            }
            HitTarget::AppFilterRefreshRunning => {
                self.panel.app_filter_running = app_filter::running_apps();
                self.panel.app_filter_scroll = 0;
                self.panel.app_filter_status = Some(format!("已扫描 {} 个运行中程序", self.panel.app_filter_running.len()));
                actions.repaint_now = true;
            }
            HitTarget::AppFilterRemove(idx) => {
                self.panel.app_filter_input_focused = false;
                if idx < self.config.hotkey_blacklist.len() {
                    let removed = self.config.hotkey_blacklist.remove(idx);
                    let (name, _) = app_filter::display_parts(&removed);
                    self.config.save();
                    self.panel.app_filter_status = Some(format!("已移出黑名单：{name}"));
                    let _ = self.sync_foreground_monitor_timer();
                    self.poll_foreground_hotkeys();
                }
                actions.repaint_now = true;
            }
            HitTarget::AppFilterToggleRunning(path) => {
                self.panel.app_filter_input_focused = false;
                self.toggle_running_filter_rule(&path);
                actions.repaint_now = true;
            }
            HitTarget::AppFilterPathInput => {
                self.panel.app_filter_input_focused = true;
                actions.focus_panel = true;
                actions.start_anim = true;
                actions.repaint_now = true;
            }
            HitTarget::AppFilterAddTyped => {
                let text = std::mem::take(&mut self.panel.app_filter_path_input);
                self.add_filter_rule(&text);
                actions.focus_panel = true;
                actions.repaint_now = true;
            }
            HitTarget::AppFilterBrowseExe => {
                self.panel.app_filter_input_focused = false;
                actions.browse_exe_filter = true;
            }
            HitTarget::SettingExitApp => {
                actions.stop_anim = true;
                actions.destroy_window = true;
            }
            HitTarget::None | HitTarget::MixerArea => {
                if self.panel.app_filter_input_focused {
                    self.panel.app_filter_input_focused = false;
                    actions.repaint_now = true;
                }
            }
        }
        actions
    }

    fn handle_recording_key(&mut self, vk: u32, pressed: bool, repeat: bool) -> Option<UiActions> {
        let target = self.panel.recording_hotkey.clone()?;
        let modifier = is_modifier_vk(vk);
        if repeat || (!pressed && !modifier) || vk == VK_PACKET.0 as u32 || vk == VK_PROCESSKEY.0 as u32 {
            return Some(UiActions::default());
        }

        let mods = current_modifiers();
        if modifier {
            if self.panel.hotkey_preview.is_none_or(|spec| !spec.is_valid()) || pressed {
                self.panel.hotkey_preview = (mods != 0).then_some(HotkeySpec { modifiers: mods, vk: 0 });
            }
            if pressed {
                self.panel.hotkey_error = None;
            }
        } else if mods == 0 && vk == VK_ESCAPE.0 as u32 {
            self.cancel_hotkey_recording();
        } else if mods == 0 && (vk == VK_BACK.0 as u32 || vk == VK_DELETE.0 as u32) {
            self.save_recorded_hotkey(target, HotkeySpec::none());
        } else {
            let spec = HotkeySpec { modifiers: mods, vk };
            self.panel.hotkey_preview = Some(spec);
            if mods == 0 && !(0x70..=0x87).contains(&vk) {
                self.panel.hotkey_error = Some("请加 Ctrl、Alt、Shift 或 Win 键");
            } else {
                self.save_recorded_hotkey(target, spec);
            }
        }
        Some(UiActions { repaint_now: true, ..Default::default() })
    }

    fn handle_key(&mut self, vk: u32) -> UiActions {
        let mut actions = UiActions::default();

        if self.panel.device_popup.is_some() {
            if self.panel.show_add_device && self.panel.bt_state.pairing_prompt.is_some() {
            if self.panel.show_settings && self.panel.app_filter_modal_open {
            if vk == VK_ESCAPE.0 as u32 {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                actions.repaint_now = true;
                return actions;
            }
            if self.panel.app_filter_input_focused {
                if vk == VK_RETURN.0 as u32 {
                    let text = std::mem::take(&mut self.panel.app_filter_path_input);
                    self.add_filter_rule(&text);
                    actions.repaint_now = true;
                    return actions;
                }
                if vk == VK_BACK.0 as u32 {
                    self.panel.app_filter_path_input.pop();
                    actions.repaint_now = true;
                    return actions;
                }
            }
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                actions.repaint_now = self.panel.scroll_app_filter(vk == VK_DOWN.0 as u32, &self.config);
            }
            return actions;
        }

        if vk == VK_ESCAPE.0 as u32 {
                return self.cancel_bt_pairing();
            }
            if vk == VK_RETURN.0 as u32 {
                return self.submit_bt_pairing();
            }
            if vk == VK_BACK.0 as u32 && self.panel.is_bt_pin_input_active() {
                self.panel.bt_pin_input.pop();
                actions.repaint_now = true;
            }
            return actions;
        }

        if self.panel.show_settings && self.panel.app_filter_modal_open {
            if vk == VK_ESCAPE.0 as u32 {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                actions.repaint_now = true;
                return actions;
            }
            if self.panel.app_filter_input_focused {
                if vk == VK_RETURN.0 as u32 {
                    let text = std::mem::take(&mut self.panel.app_filter_path_input);
                    self.add_filter_rule(&text);
                    actions.repaint_now = true;
                    return actions;
                }
                if vk == VK_BACK.0 as u32 {
                    self.panel.app_filter_path_input.pop();
                    actions.repaint_now = true;
                    return actions;
                }
            }
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                actions.repaint_now = self.panel.scroll_app_filter(vk == VK_DOWN.0 as u32, &self.config);
            }
            return actions;
        }

        if vk == VK_ESCAPE.0 as u32 {
                return self.close_device_popup();
            }
            return actions;
        }

        if self.panel.show_add_device && self.panel.bt_state.pairing_prompt.is_some() {
            if self.panel.show_settings && self.panel.app_filter_modal_open {
            if vk == VK_ESCAPE.0 as u32 {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                actions.repaint_now = true;
                return actions;
            }
            if self.panel.app_filter_input_focused {
                if vk == VK_RETURN.0 as u32 {
                    let text = std::mem::take(&mut self.panel.app_filter_path_input);
                    self.add_filter_rule(&text);
                    actions.repaint_now = true;
                    return actions;
                }
                if vk == VK_BACK.0 as u32 {
                    self.panel.app_filter_path_input.pop();
                    actions.repaint_now = true;
                    return actions;
                }
            }
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                actions.repaint_now = self.panel.scroll_app_filter(vk == VK_DOWN.0 as u32, &self.config);
            }
            return actions;
        }

        if vk == VK_ESCAPE.0 as u32 {
                return self.cancel_bt_pairing();
            }
            if vk == VK_RETURN.0 as u32 {
                return self.submit_bt_pairing();
            }
            if vk == VK_BACK.0 as u32 && self.panel.is_bt_pin_input_active() {
                self.panel.bt_pin_input.pop();
                actions.repaint_now = true;
            }
            return actions;
        }

        if self.panel.show_settings && self.panel.app_filter_modal_open {
            if vk == VK_ESCAPE.0 as u32 {
                self.panel.app_filter_modal_open = false;
                self.panel.app_filter_input_focused = false;
                actions.repaint_now = true;
                return actions;
            }
            if self.panel.app_filter_input_focused {
                if vk == VK_RETURN.0 as u32 {
                    let text = std::mem::take(&mut self.panel.app_filter_path_input);
                    self.add_filter_rule(&text);
                    actions.repaint_now = true;
                    return actions;
                }
                if vk == VK_BACK.0 as u32 {
                    self.panel.app_filter_path_input.pop();
                    actions.repaint_now = true;
                    return actions;
                }
            }
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                actions.repaint_now = self.panel.scroll_app_filter(vk == VK_DOWN.0 as u32, &self.config);
            }
            return actions;
        }

        if vk == VK_ESCAPE.0 as u32 {
            if self.panel.material_menu_open {
                self.panel.material_menu_open = false;
                actions.repaint = true;
                return actions;
            }
            if self.panel.show_add_device {
                self.begin_page_transition();
                self.panel.show_add_device = false;
                self.bluetooth.stop_scan();
                self.panel.reset_active_row_anim();
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint_now = true;
                return actions;
            }
            if self.panel.show_settings {
                self.begin_page_transition();
                self.panel.show_settings = false;
                self.sync_mic_monitor(true);
                actions.resize = Some((self.compute_panel_layout(), false));
                actions.start_anim = true;
                actions.repaint_now = true;
                return actions;
            } else {
                return self.prepare_hide_panel();
            }
        }

        if self.panel.show_add_device {
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                actions.repaint_now = self.panel.scroll_bt(vk == VK_DOWN.0 as u32);
            }
            return actions;
        }

        if self.panel.show_settings {
            if vk == VK_UP.0 as u32 || vk == VK_DOWN.0 as u32 {
                self.panel.scroll_settings(if vk == VK_UP.0 as u32 { -44.0 } else { 44.0 });
                actions.repaint_now = true;
            }
            return actions;
        }

        if vk == VK_TAB.0 as u32 {
            self.begin_page_transition();
            self.collapse_mixer();
            self.panel.active_tab = match self.panel.active_tab {
                AudioTab::Playback => AudioTab::Capture,
                AudioTab::Capture => AudioTab::Playback,
            };
            self.panel.scroll_offset = 0;
            self.panel.selected_index = None;
            self.panel.reset_active_row_anim();
            self.sync_mic_monitor(true);
            actions.resize = Some((self.compute_panel_layout(), false));
            actions.start_anim = true;
            actions.repaint_now = true;
            return actions;
        }

        let visible_ids: Vec<String> = self
            .panel
            .visible_devices(self.audio.devices_for(self.panel.active_tab), &self.config)
            .into_iter()
            .map(|d| d.id.clone())
            .collect();

        if vk == VK_UP.0 as u32 && !visible_ids.is_empty() {
            let next = match self.panel.selected_index {
                Some(i) if i > 0 => i - 1,
                _ => visible_ids.len() - 1,
            };
            self.panel.selected_index = Some(next);
            if next < self.panel.scroll_offset {
                self.panel.scroll_offset = next;
            } else if next >= self.panel.scroll_offset + self.panel.visible_device_rows {
                self.panel.scroll_offset = next + 1 - self.panel.visible_device_rows;
            }
            actions.repaint = true;
        } else if vk == VK_DOWN.0 as u32 && !visible_ids.is_empty() {
            let next = match self.panel.selected_index {
                Some(i) if i + 1 < visible_ids.len() => i + 1,
                _ => 0,
            };
            self.panel.selected_index = Some(next);
            if next < self.panel.scroll_offset {
                self.panel.scroll_offset = next;
            } else if next >= self.panel.scroll_offset + self.panel.visible_device_rows {
                self.panel.scroll_offset = next + 1 - self.panel.visible_device_rows;
            }
            actions.repaint = true;
        } else if vk == VK_RETURN.0 as u32 {
            if let Some(idx) = self.panel.selected_index {
                if let Some(id) = visible_ids.get(idx) {
                    self.audio.set_default_device(self.panel.active_tab, id.clone(), self.config.sync_communications);
                }
            }
        } else if vk == VK_LEFT.0 as u32 && self.panel.active_tab == AudioTab::Playback {
            return self.adjust_system_volume(-VOLUME_HOTKEY_STEP);
        } else if vk == VK_RIGHT.0 as u32 && self.panel.active_tab == AudioTab::Playback {
            return self.adjust_system_volume(VOLUME_HOTKEY_STEP);
        }
        actions
    }
}

fn is_modifier_vk(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5 | 0x5B | 0x5C
    )
}

fn current_modifiers() -> u32 {
    unsafe {
        let mut mods = 0u32;
        if (GetKeyState(VK_MENU.0 as i32) as u16) & 0x8000 != 0 {
            mods |= 1;
        }
        if (GetKeyState(VK_CONTROL.0 as i32) as u16) & 0x8000 != 0 {
            mods |= 2;
        }
        if (GetKeyState(VK_SHIFT.0 as i32) as u16) & 0x8000 != 0 {
            mods |= 4;
        }
        if ((GetKeyState(VK_LWIN.0 as i32) as u16) & 0x8000 != 0)
            || ((GetKeyState(VK_RWIN.0 as i32) as u16) & 0x8000 != 0)
        {
            mods |= 8;
        }
        mods
    }
}

fn lparam_xy(lparam: LPARAM) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x, y)
}

unsafe extern "system" fn panel_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let is_taskbar_created = APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|b| {
                b.as_ref()
                    .map(|a| a.wm_taskbar_created != 0 && msg == a.wm_taskbar_created)
            })
            .unwrap_or(false)
    });
    if is_taskbar_created {
        with_app(|app| {
            let tip = format_tooltip(&app.audio);
            app.tray.add(&tip);
        });
        return LRESULT(0);
    }

    match msg {
        WM_NCCALCSIZE => LRESULT(0),
        WM_NCHITTEST => {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let (x, y) = lparam_xy(lparam);
            let border = (7.0 * display::window_dpi(hwnd) / 96.0).ceil();
            let horizontal = if x < rect.left as f32 + border { -1 }
                else if x >= rect.right as f32 - border { 1 } else { 0 };
            let vertical = if y < rect.top as f32 + border { -1 }
                else if y >= rect.bottom as f32 - border { 1 } else { 0 };
            LRESULT(match (horizontal, vertical) {
                (-1, -1) => HTTOPLEFT, (1, -1) => HTTOPRIGHT,
                (-1, 1) => HTBOTTOMLEFT, (1, 1) => HTBOTTOMRIGHT,
                (-1, _) => HTLEFT, (1, _) => HTRIGHT,
                (_, -1) => HTTOP, (_, 1) => HTBOTTOM, _ => HTCLIENT,
            } as isize)
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam.0 as *mut MINMAXINFO);
            let (work, dpi) = display::work_area(hwnd, HMONITOR::default());
            let scale = dpi / 96.0;
            info.ptMaxTrackSize.x = (work.right - work.left).max(1);
            info.ptMaxTrackSize.y = (work.bottom - work.top).max(1);
            info.ptMinTrackSize.x = ((MIN_PANEL_WIDTH_DIP * scale).ceil() as i32).min(info.ptMaxTrackSize.x);
            info.ptMinTrackSize.y = ((MIN_PANEL_HEIGHT_DIP * scale).ceil() as i32).min(info.ptMaxTrackSize.y);
            LRESULT(0)
        }
        WM_ENTERSIZEMOVE => {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                with_app(|app| app.resize_start = Some(rect));
            }
            LRESULT(0)
        }
        WM_SIZE | WM_EXITSIZEMOVE => {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_ok() {
                let changed = with_app(|app| {
                    let start = if msg == WM_EXITSIZEMOVE { app.resize_start.take() } else { app.resize_start };
                    let Some(start) = start else { return false; };
                    if start == rect && app.config.panel_size.is_none() && msg == WM_EXITSIZEMOVE {
                        return false;
                    }
                    let size = app.panel.resize_from_window(rect, app.panel_device_count());
                    if msg == WM_EXITSIZEMOVE && app.config.panel_size != Some(size) {
                        app.config.panel_size = Some(size);
                        app.config.save();
                    }
                    true
                });
                if changed == Some(true) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FULLSCREEN_HOTKEY_TIMER => {
            if with_app(AppState::poll_foreground_hotkeys) == Some(true) && panel_is_open(hwnd) {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == UPDATE_TIMER => {
            let _ = KillTimer(hwnd, UPDATE_TIMER);
            if let Some(repaint) = with_app(|app| {
                if !app.config.auto_check_updates { return false; }
                let _ = SetTimer(hwnd, UPDATE_TIMER, 3_600_000, None);
                !app.confirming_update && app.updater.check(hwnd, &mut app.panel.update_status, false)
            }) {
                if repaint && panel_is_open(hwnd) { let _ = InvalidateRect(hwnd, None, false); }
            }
            LRESULT(0)
        }
        updater::WM_UPDATE_READY => {
            let result = with_app(|app| {
                if !app.updater.finish(hwnd, &mut app.panel.update_status, app.config.auto_download_updates) {
                    return None;
                }
                let resize_layout = if panel_is_open(hwnd)
                    && app.panel.show_settings
                    && app.panel.settings_page == SettingsPage::Updates
                {
                    Some(app.compute_panel_layout())
                } else {
                    None
                };
                match &app.panel.update_status {
                    updater::Status::InstallReady => Some((true, None, resize_layout)),
                    updater::Status::Downloaded(update, _)
                        if !app.confirming_update && app.config.deferred_update_tag.as_deref() != Some(&update.tag) =>
                    {
                        app.confirming_update = true;
                        Some((false, Some(update.clone()), resize_layout))
                    }
                    _ => Some((false, None, resize_layout)),
                }
            }).flatten();
            let Some((install_ready, prompt_update, resize_layout)) = result else { return LRESULT(0); };
            if install_ready {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if let Some(layout) = resize_layout {
                apply_window_layout(hwnd, layout, false);
                with_app(|app| app.panel.sync_rt_size(layout));
            }
            if panel_is_open(hwnd) { let _ = InvalidateRect(hwnd, None, false); }
            if let Some(update) = prompt_update {
                // The modal dialog dispatches window messages, so no APP borrow may span this call.
                let answer = updater::confirm_install(hwnd, &update);
                let installing = with_app(|app| {
                    app.confirming_update = false;
                    if !matches!(&app.panel.update_status, updater::Status::Downloaded(cur, _) if cur.tag == update.tag) {
                        return false;
                    }
                    match answer {
                        Some(true) => app.updater.install(hwnd, &mut app.panel.update_status),
                        Some(false) => {
                            app.config.deferred_update_tag = Some(update.tag);
                            app.config.save();
                            false
                        }
                        None => false,
                    }
                });
                if installing == Some(true) && panel_is_open(hwnd) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TRAY_PIN_TIMER => {
            with_app(|app| app.tray.retry_pin());
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PAINT_RETRY_TIMER => {
            let _ = KillTimer(hwnd, PAINT_RETRY_TIMER);
            if IsWindowVisible(hwnd).as_bool() {
                let _ = InvalidateRect(hwnd, None, false);
                let _ = UpdateWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == BACKDROP_REFRESH_TIMER => {
            let _ = KillTimer(hwnd, BACKDROP_REFRESH_TIMER);
            if !panel_is_open(hwnd) { return LRESULT(0) }
            if with_app(|app| app.panel.needs_backdrop_refresh()) == Some(true) {
                let appearance = with_app(|app| {
                    std::mem::take(&mut app.backdrop_refresh_pending).then(|| app.panel.prepare_appearance(&app.config))
                }).flatten();
                if let Some(appearance) = appearance {
                    // The tray flyout may still own activation while its notification is delivered.
                    // Refresh the visible DWM frame after that notification has returned.
                    let has_backdrop = apply_window_appearance(hwnd, appearance);
                    with_app(|app| app.panel.set_backdrop(appearance.material, has_backdrop));
                    if has_backdrop {
                        let _ = SetTimer(hwnd, BACKDROP_REFRESH_TIMER, BACKDROP_FINAL_REFRESH_MS, None);
                    }
                } else {
                    with_app(|app| app.panel.refresh_backdrop_surface());
                }
                let _ = DwmFlush();
                let _ = RedrawWindow(hwnd, None, None, RDW_FRAME | RDW_INVALIDATE | RDW_NOERASE | RDW_UPDATENOW);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == MIXER_REFRESH_TIMER => {
            if panel_is_open(hwnd) {
                if let Some(actions) = with_app(|app| {
                    if !app.panel.mixer_visible() || app.mixer_drag.is_some() || app.panel.drag_volume.is_some() {
                        return UiActions::default();
                    }
                    let previous = app.panel.mixer_rows.len();
                    let changed = app.refresh_mixer();
                    let resize = (previous != app.panel.mixer_rows.len())
                        .then(|| (app.compute_panel_layout(), false));
                    UiActions { resize, repaint: changed, ..Default::default() }
                }) {
                    run_actions(hwnd, actions);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let painted = with_app(|app| {
                let devices = app.audio.devices_for(app.panel.active_tab);
                let vol = app.audio.volume_for(app.panel.active_tab);
                app.panel.render(devices, &vol, &app.config)
            });
            let _ = EndPaint(hwnd, &ps);
            if painted == Some(true) {
                let _ = KillTimer(hwnd, PAINT_RETRY_TIMER);
                with_app(|app| app.paint_retries = 0);
            } else if IsWindowVisible(hwnd).as_bool() {
                let retry = with_app(|app| {
                    if app.paint_retries == MAX_PAINT_RETRIES {
                        return false;
                    }
                    app.paint_retries += 1;
                    true
                });
                if retry == Some(true) {
                    // The D2D target may be lost as the DWM frame is being replaced.
                    let _ = SetTimer(hwnd, PAINT_RETRY_TIMER, 16, None);
                }
            }
            LRESULT(0)
        }
        WM_APP_FRAME | WM_TIMER if msg == WM_APP_FRAME || wparam.0 == FRAME_FALLBACK_TIMER => {
            if msg == WM_APP_FRAME && !FRAME_CLOCK.with_borrow(|clock| clock.accept(wparam.0)) {
                return LRESULT(0);
            }
            let visible = IsWindowVisible(hwnd).as_bool();
            let actions = with_app(|app| {
                if !visible {
                    app.audio.stop_mic_monitor();
                    return UiActions {
                        stop_anim: true,
                        ..Default::default()
                    };
                }
                let raw_mic = if app.panel.is_mic_live_active() {
                    app.audio.mic_peak()
                } else {
                    0.0
                };
                if app.last_drag_write.elapsed() >= DRAG_WRITE_INTERVAL {
                    if let Some(level) = app.panel.drag_volume {
                        app.write_drag_volume(level);
                    }
                    app.write_mixer_drag();
                }
                let devices = app.audio.devices_for(app.panel.active_tab);
                let vol = app.audio.volume_for(app.panel.active_tab);
                let (needs_repaint, keep_running) =
                    app.panel.tick_animations(devices, &vol, &app.config, raw_mic);
                let (layout, page_animated) = app.panel.advance_page_transition();
                UiActions {
                    resize: layout.map(|layout| (layout, false)),
                    repaint: needs_repaint || page_animated,
                    stop_anim: !keep_running && !page_animated && app.panel.drag_volume.is_none() && app.mixer_drag.is_none(),
                    ..Default::default()
                }
            });
            if let Some(a) = actions {
                let repaint = a.repaint;
                run_actions(hwnd, a);
                if repaint {
                    let _ = UpdateWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            let actions = match event {
                WM_LBUTTONUP => with_app(|app| app.prepare_toggle_panel()),
                WM_MBUTTONUP => with_app(|app| app.prepare_cycle_next(AudioTab::Playback)),
                WM_RBUTTONUP => with_app(|app| {
                    let mut a = app.prepare_hide_panel();
                    app.audio.refresh();
                    let visible: Vec<AudioDevice> = app
                        .audio
                        .playback_devices
                        .iter()
                        .filter(|d| !app.config.is_hidden(&d.id))
                        .cloned()
                        .collect();
                    a.context_menu = Some((
                        visible,
                        app.config.sync_communications,
                        is_autostart_enabled(),
                        app.config.theme_mode,
                    ));
                    a
                }),
                _ => None,
            };
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = (wparam.0 & 0xFFFF) as usize;
            let actions = with_app(|app| match cmd {
                CMD_OPEN_PANEL => app.prepare_open_panel(),
                CMD_CYCLE_NEXT => app.prepare_cycle_next(AudioTab::Playback),
                CMD_CYCLE_THEME => {
                    let next = app.config.theme_mode.next();
                    app.config.theme_mode = next;
                    app.config.save();
                    if IsWindowVisible(hwnd).as_bool() {
                        UiActions {
                            appearance: Some(app.panel.prepare_appearance(&app.config)),
                            start_anim: true,
                            ..Default::default()
                        }
                    } else {
                        UiActions::default()
                    }
                }
                CMD_TOGGLE_SYNC_COMM => {
                    app.config.sync_communications = !app.config.sync_communications;
                    app.config.save();
                    UiActions::default()
                }
                CMD_TOGGLE_AUTOSTART => {
                    let cur = is_autostart_enabled();
                    let _ = set_autostart_enabled(!cur);
                    UiActions::default()
                }
                CMD_EXIT => UiActions {
                    stop_anim: true,
                    destroy_window: true,
                    ..Default::default()
                },
                id if id >= CMD_DEVICE_BASE => {
                    let idx = id - CMD_DEVICE_BASE;
                    let dev_id = app
                        .audio
                        .playback_devices
                        .iter()
                        .filter(|d| !app.config.is_hidden(&d.id))
                        .nth(idx)
                        .map(|d| d.id.clone());
                    if let Some(dev_id) = dev_id {
                        app.audio.set_default_device(AudioTab::Playback, dev_id, app.config.sync_communications);
                    }
                    UiActions::default()
                }
                _ => UiActions::default(),
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let actions = with_app(|app| {
                if let Some(action) = HotkeyAction::ALL.into_iter().find(|&action| action as i32 == id) {
                    if app.panel.fullscreen_hotkeys_active && HotkeyAction::AUDIO_SHORTCUTS.contains(&action) {
                        return None;
                    }
                    return Some(app.dispatch_hotkey(action));
                }
                if !app.panel.fullscreen_hotkeys_active {
                    let dev_id = app
                        .device_hotkey_ids
                        .iter()
                        .find(|(reg_id, _)| *reg_id == id)
                        .map(|(_, dev_id)| dev_id.clone());
                    if let Some(dev_id) = dev_id {
                        return Some(app.dispatch_device_hotkey(&dev_id));
                    }
                }
                None
            }).flatten();
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_INPUT => {
            let actions = with_app(|app| {
                if !app.panel.fullscreen_hotkeys_active {
                    return None;
                }
                let target = app.raw_hotkeys.event(lparam, &app.config)?;
                Some(app.dispatch_hotkey_target(target))
            }).flatten();
            let result = DefWindowProcW(hwnd, msg, wparam, lparam);
            if let Some(actions) = actions {
                run_actions(hwnd, actions);
            }
            result
        }
        WM_APP_AUDIO_CHANGED => {
            let visible = IsWindowVisible(hwnd).as_bool();
            if let Some(a) = with_app(|app| app.handle_audio_change(visible)) {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_APP_BT_CHANGED => {
            let visible = IsWindowVisible(hwnd).as_bool();
            if let Some(a) = with_app(|app| app.handle_bt_change(visible)) {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_APP_SHOW_PANEL => {
            if panel_is_open(hwnd) {
                activate_panel(hwnd);
                return LRESULT(1);
            }
            if let Some(a) = with_app(|app| app.prepare_open_panel()) {
                run_actions(hwnd, a);
            }
            LRESULT(panel_is_open(hwnd) as isize)
        }
        theme::WM_APP_THEME_CHANGED | WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE
        | WM_DWMCOLORIZATIONCOLORCHANGED | WM_DWMCOMPOSITIONCHANGED => {
            let visible = IsWindowVisible(hwnd).as_bool();
            let actions = with_app(|app| {
                app.refresh_tray();
                if visible {
                    UiActions {
                        resize: Some((app.compute_panel_layout(), false)),
                        appearance: Some(app.panel.prepare_appearance(&app.config)),
                        ..Default::default()
                    }
                } else {
                    UiActions::default()
                }
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            if with_app(|app| app.resize_start.is_some()) == Some(true) {
                let rect = &*(lparam.0 as *const RECT);
                apply_window_layout(hwnd, WindowLayout {
                    x: rect.left, y: rect.top, w_px: rect.right - rect.left,
                    h_px: rect.bottom - rect.top, dpi: display::window_dpi(hwnd),
                }, false);
                return LRESULT(0);
            }
            if let Some(a) = with_app(|app| UiActions {
                resize: Some((app.compute_panel_layout(), false)),
                repaint: true,
                ..Default::default()
            }) {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            if IsWindowVisible(hwnd).as_bool() {
                if let Some(actions) = with_app(|app| UiActions {
                    resize: Some((app.compute_panel_layout(), false)),
                    stop_anim: true,
                    start_anim: true,
                    repaint: true,
                    ..Default::default()
                }) {
                    run_actions(hwnd, actions);
                }
            }
            LRESULT(0)
        }
        WM_MOVE => {
            FRAME_CLOCK.with_borrow_mut(|clock| {
                if clock.is_running() {
                    clock.start(hwnd);
                }
            });
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ACTIVATE => {
            let state = (wparam.0 & 0xFFFF) as u32;
            let result = DefWindowProcW(hwnd, msg, wparam, lparam);
            if state == WA_INACTIVE && IsWindowVisible(hwnd).as_bool() {
                if let Some(a) = with_app(|app| {
                    if app.confirming_update { return UiActions::default(); }
                    app.last_deactivate = Some(Instant::now());
                    app.prepare_hide_panel()
                }) {
                    run_actions(hwnd, a);
                }
            } else if state != WA_INACTIVE && with_app(|app| {
                let has_backdrop = app.panel.needs_backdrop_refresh();
                app.backdrop_refresh_pending |= has_backdrop;
                has_backdrop
            }) == Some(true) {
                let _ = SetTimer(hwnd, BACKDROP_REFRESH_TIMER, BACKDROP_REFRESH_MS, None);
            }
            result
        }
        WM_MOUSEMOVE => {
            let (x_px, y_px) = lparam_xy(lparam);
            let actions = with_app(|app| {
                if !app.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_mouse = true;
                }
                let scale = app.panel.scale();
                let x_dip = x_px / scale;
                let y_dip = y_px / scale;
                if app.panel.drag_acrylic {
                    app.update_acrylic_drag(x_dip);
                    UiActions { repaint_now: true, ..Default::default() }
                } else if app.panel.drag_color.is_some() {
                    app.update_color_drag(x_dip);
                    UiActions { repaint_now: true, ..Default::default() }
                } else if app.mixer_drag.is_some() {
                    app.update_mixer_drag(x_dip);
                    UiActions { repaint: true, ..Default::default() }
                } else if app.panel.drag_volume.is_some() {
                    app.panel.drag_volume = Some(app.panel.volume_from_x(x_dip));
                    UiActions::default()
                } else {
                    let hit = app.panel.hit_test(x_dip, y_dip);
                    if hit != app.panel.hover_target {
                        let involves_slider = hit == HitTarget::VolumeSlider
                            || app.panel.hover_target == HitTarget::VolumeSlider;
                        app.panel.hover_target = hit;
                        UiActions {
                            start_anim: involves_slider,
                            repaint: true,
                            ..Default::default()
                        }
                    } else {
                        UiActions::default()
                    }
                }
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let actions = with_app(|app| {
                app.tracking_mouse = false;
                if app.panel.drag_volume.is_none() && app.mixer_drag.is_none() && app.panel.drag_color.is_none() && !app.panel.drag_acrylic && app.panel.hover_target != HitTarget::None {
                    let was_slider = app.panel.hover_target == HitTarget::VolumeSlider;
                    app.panel.hover_target = HitTarget::None;
                    UiActions {
                        start_anim: was_slider,
                        repaint: true,
                        ..Default::default()
                    }
                } else {
                    UiActions::default()
                }
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x_px, y_px) = lparam_xy(lparam);
            let actions = with_app(|app| {
                let scale = app.panel.scale();
                app.handle_click(x_px / scale, y_px / scale)
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let (x_px, y_px) = lparam_xy(lparam);
            let actions = with_app(|app| {
                let scale = app.panel.scale();
                app.handle_right_click(x_px / scale, y_px / scale)
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let actions = with_app(|app| {
                let master_drag = app.panel.drag_volume.is_some();
                let color_drag = app.panel.drag_color.is_some();
                if msg == WM_LBUTTONUP {
                    let (x_px, _) = lparam_xy(lparam);
                    let x = x_px / app.panel.scale();
                    if master_drag {
                        app.panel.drag_volume = Some(app.panel.volume_from_x(x));
                    }
                    app.update_acrylic_drag(x);
                    app.update_color_drag(x);
                    app.update_mixer_drag(x);
                }
                if app.finish_drags() {
                    UiActions {
                        appearance: color_drag.then(|| app.panel.prepare_appearance(&app.config)),
                        release_capture: msg == WM_LBUTTONUP,
                        preview_volume: master_drag && msg == WM_LBUTTONUP
                            && app.audio.playback_volume.level > 0.001
                            && !app.audio.playback_volume.muted,
                        start_anim: true,
                        repaint: true,
                        ..Default::default()
                    }
                } else {
                    UiActions::default()
                }
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            let actions = with_app(|app| {
                if app.panel.drag_volume.is_some() || app.mixer_drag.is_some() || app.panel.drag_color.is_some() || app.panel.drag_acrylic || app.panel.device_popup.is_some() || delta == 0 {
                    return UiActions::default();
                }
                if app.panel.show_add_device {
                    if app.panel.bt_state.pairing_prompt.is_some() {
                        return UiActions::default();
                    }
                    return UiActions {
                        repaint_now: app.panel.scroll_bt(delta < 0),
                        ..Default::default()
                    };
                }
                if app.panel.show_settings {
                    if app.panel.app_filter_modal_open {
                        return UiActions {
                            repaint_now: app.panel.scroll_app_filter(delta < 0, &app.config),
                            ..Default::default()
                        };
                    }
                    if app.panel.hover_target == HitTarget::AcrylicTransparencySlider {
                        let cur = app.config.acrylic_transparency.min(100) as i32;
                        let next = (cur + if delta > 0 { 5 } else { -5 }).clamp(0, 100) as u32;
                        if app.config.acrylic_transparency != next {
                            app.config.acrylic_transparency = next;
                            app.config.save();
                            app.panel.refresh_theme_live(&app.config);
                            return UiActions { repaint_now: true, ..Default::default() };
                        }
                        return UiActions::default();
                    }
                    app.panel.scroll_settings(-f32::from(delta) * 44.0 / 120.0);
                    return UiActions { repaint_now: true, ..Default::default() };
                }
                if matches!(app.panel.hover_target, HitTarget::MixerArea | HitTarget::MixerSlider(_) | HitTarget::MixerScroll(_)) {
                    return UiActions { repaint: app.panel.scroll_mixer(delta < 0), ..Default::default() };
                }
                if app.panel.active_tab == AudioTab::Playback
                    && matches!(
                        app.panel.hover_target,
                        HitTarget::VolumeSlider | HitTarget::MuteButton
                    )
                {
                    let step = if delta > 0 { 0.04 } else { -0.04 };
                    app.adjust_system_volume(step)
                } else {
                    let total = app
                        .panel
                        .visible_devices(
                            app.audio.devices_for(app.panel.active_tab),
                            &app.config,
                        )
                        .len();
                    if delta < 0 && app.panel.scroll_offset + app.panel.visible_device_rows < total {
                        app.panel.scroll_offset += 1;
                        app.panel.reset_active_row_anim();
                        UiActions {
                            repaint: true,
                            ..Default::default()
                        }
                    } else if delta > 0 && app.panel.scroll_offset > 0 {
                        app.panel.scroll_offset -= 1;
                        app.panel.reset_active_row_anim();
                        UiActions {
                            repaint: true,
                            ..Default::default()
                        }
                    } else {
                        UiActions::default()
                    }
                }
            });
            if let Some(a) = actions {
                run_actions(hwnd, a);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if let Some(a) = with_app(|app| {
                    if app.panel.is_bt_pin_input_active() {
                        if ch.is_ascii_alphanumeric() && app.panel.bt_pin_input.len() < 16 {
                            app.panel.bt_pin_input.push(ch);
                            return Some(UiActions { repaint_now: true, ..Default::default() });
                        }
                    } else if app.panel.is_app_filter_input_active() {
                        if wparam.0 == 0x16 {
                            // Ctrl+V paste path or process name from clipboard
                            if let Some(clip) = app_filter::read_clipboard_text() {
                                let clean: String = clip
                                    .lines()
                                    .next()
                                    .unwrap_or("")
                                    .chars()
                                    .filter(|c| !c.is_control())
                                    .collect();
                                for c in clean.chars() {
                                    if app.panel.app_filter_path_input.chars().count() >= 260 {
                                        break;
                                    }
                                    app.panel.app_filter_path_input.push(c);
                                }
                                return Some(UiActions { repaint_now: true, ..Default::default() });
                            }
                        } else if !ch.is_control()
                            && app.panel.app_filter_path_input.chars().count() < 260
                        {
                            app.panel.app_filter_path_input.push(ch);
                            return Some(UiActions { repaint_now: true, ..Default::default() });
                        }
                    }
                    None
                })
                .flatten()
                {
                    run_actions(hwnd, a);
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            let vk = wparam.0 as u32;
            let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let repeat = pressed && (lparam.0 & (1 << 30) != 0);
            if let Some(a) = with_app(|app| {
                if let Some(actions) = app.handle_recording_key(vk, pressed, repeat) {
                    return Some(actions);
                }
                if !pressed {
                    return None;
                }
                let release_capture = app.finish_drags();
                let mut actions = app.handle_key(vk);
                actions.release_capture |= release_capture;
                actions.repaint |= release_capture;
                actions.start_anim |= release_capture && !actions.hide_panel;
                Some(actions)
            }).flatten() {
                run_actions(hwnd, a);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            FRAME_CLOCK.with_borrow_mut(FrameClock::stop);
            let _ = KillTimer(hwnd, PAINT_RETRY_TIMER);
            let _ = KillTimer(hwnd, BACKDROP_REFRESH_TIMER);
            let _ = KillTimer(hwnd, MIXER_REFRESH_TIMER);
            let _ = KillTimer(hwnd, UPDATE_TIMER);
            let _ = KillTimer(hwnd, FULLSCREEN_HOTKEY_TIMER);
            with_app(|app| {
                unregister_hotkeys(hwnd, &mut app.device_hotkey_ids);
                app.finish_drags();
                app.audio.stop_mic_monitor();
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
