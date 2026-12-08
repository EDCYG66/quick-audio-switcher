use std::sync::mpsc;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, PostMessageW, WM_APPCOMMAND,
};

#[derive(Clone, Copy)]
pub enum MediaCommand {
    Previous,
    Next,
    PlayPause,
}

#[derive(Default)]
pub struct MediaController(Option<mpsc::Sender<MediaCommand>>);

impl MediaController {
    pub fn send(&mut self, command: MediaCommand) {
        if let Some(sender) = &self.0 {
            if sender.send(command).is_ok() {
                return;
            }
        }
        let (sender, receiver) = mpsc::channel();
        if std::thread::Builder::new()
            .name("media-controls".into())
            .spawn(move || run_worker(receiver))
            .is_ok()
        {
            let _ = sender.send(command);
            self.0 = Some(sender);
        }
    }
}

fn run_worker(commands: mpsc::Receiver<MediaCommand>) {
    let com_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    {
        let mut manager = None;
        for command in commands {
            if com_ready && manager.is_none() {
                manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .and_then(|operation| operation.get())
                    .ok();
            }
            if let Some(manager) = &manager {
                if let Ok(has_sessions) = dispatch_session_command(manager, command) {
                    if has_sessions {
                        continue;
                    }
                }
            }
            send_legacy_media_command(command);
        }
    }
    if com_ready {
        unsafe { CoUninitialize() };
    }
}

fn dispatch_session_command(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    command: MediaCommand,
) -> windows::core::Result<bool> {
    let current = manager.GetCurrentSession().ok();
    let sessions = manager.GetSessions()?;
    let session_count = sessions.Size()?;

    match command {
        MediaCommand::Previous | MediaCommand::Next => {
            if let Some(session) = &current {
                if status(session) == Some(PlaybackStatus::Playing) {
                    apply_to_session(session, command);
                    return Ok(true);
                }
            }
            for index in 0..session_count {
                let Ok(session) = sessions.GetAt(index) else { continue };
                if status(&session) == Some(PlaybackStatus::Playing) {
                    apply_to_session(&session, command);
                    return Ok(true);
                }
            }
            if let Some(session) = &current {
                if status(session) == Some(PlaybackStatus::Changing) {
                    apply_to_session(session, command);
                }
            }
        }
        MediaCommand::PlayPause => {
            // If anything is currently playing, pause all active sessions so pressing once reliably pauses.
            let mut paused_any = false;
            if let Some(session) = &current {
                if matches!(status(session), Some(PlaybackStatus::Playing | PlaybackStatus::Changing)) {
                    let _ = session.TryPauseAsync().and_then(|op| op.get());
                    paused_any = true;
                }
            }
            for index in 0..session_count {
                let Ok(session) = sessions.GetAt(index) else { continue };
                if matches!(status(&session), Some(PlaybackStatus::Playing | PlaybackStatus::Changing)) {
                    let _ = session.TryPauseAsync().and_then(|op| op.get());
                    paused_any = true;
                }
            }
            if paused_any {
                return Ok(true);
            }
            // Otherwise resume the current or first resumable session (fallback to toggle if state is unknown).
            if let Some(session) = &current {
                if matches!(
                    status(session),
                    Some(PlaybackStatus::Paused | PlaybackStatus::Stopped | PlaybackStatus::Opened)
                ) {
                    if !matches!(session.TryPlayAsync().and_then(|op| op.get()), Ok(true)) {
                        let _ = session.TryTogglePlayPauseAsync().and_then(|op| op.get());
                    }
                    return Ok(true);
                }
            }
            for index in 0..session_count {
                let Ok(session) = sessions.GetAt(index) else { continue };
                if matches!(
                    status(&session),
                    Some(PlaybackStatus::Paused | PlaybackStatus::Stopped | PlaybackStatus::Opened)
                ) {
                    if !matches!(session.TryPlayAsync().and_then(|op| op.get()), Ok(true)) {
                        let _ = session.TryTogglePlayPauseAsync().and_then(|op| op.get());
                    }
                    return Ok(true);
                }
            }
            if let Some(session) = &current {
                let _ = session.TryTogglePlayPauseAsync().and_then(|op| op.get());
                return Ok(true);
            }
        }
    }

    Ok(current.is_some() || session_count != 0)
}

fn status(session: &GlobalSystemMediaTransportControlsSession) -> Option<PlaybackStatus> {
    session.GetPlaybackInfo().and_then(|info| info.PlaybackStatus()).ok()
}

fn apply_to_session(session: &GlobalSystemMediaTransportControlsSession, command: MediaCommand) {
    let op = match command {
        MediaCommand::Previous => session.TrySkipPreviousAsync(),
        MediaCommand::Next => session.TrySkipNextAsync(),
        MediaCommand::PlayPause => session.TryTogglePlayPauseAsync(),
    };
    let _ = op.and_then(|operation| operation.get());
}

fn send_legacy_media_command(command: MediaCommand) {
    // Standard WM_APPCOMMAND values for hardware media keys:
    // 11 = NEXTTRACK, 12 = PREVIOUSTRACK, 14 = MEDIA_PLAY_PAUSE.
    let app_cmd = match command {
        MediaCommand::Next => 11,
        MediaCommand::Previous => 12,
        MediaCommand::PlayPause => 14,
    };
    unsafe {
        let foreground = GetForegroundWindow();
        if !foreground.0.is_null() {
            let _ = PostMessageW(
                foreground,
                WM_APPCOMMAND,
                WPARAM(foreground.0 as usize),
                LPARAM(app_cmd << 16),
            );
        }
    }
}
