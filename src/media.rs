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
pub enum TrackDirection {
    Previous,
    Next,
}

#[derive(Default)]
pub struct MediaController(Option<mpsc::Sender<TrackDirection>>);

impl MediaController {
    pub fn skip(&mut self, direction: TrackDirection) {
        if let Some(sender) = &self.0 {
            if sender.send(direction).is_ok() {
                return;
            }
        }
        let (sender, receiver) = mpsc::channel();
        if std::thread::Builder::new().name("media-controls".into())
            .spawn(move || run_worker(receiver)).is_ok()
        {
            let _ = sender.send(direction);
            self.0 = Some(sender);
        }
    }
}

fn run_worker(commands: mpsc::Receiver<TrackDirection>) {
    let com_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    {
        let mut manager = None;
        for direction in commands {
            if com_ready && manager.is_none() {
                manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .and_then(|operation| operation.get()).ok();
            }
            if let Some(manager) = &manager {
                if let Ok(has_sessions) = skip_playing_session(manager, direction) {
                    if has_sessions {
                        continue;
                    }
                }
            }
            send_legacy_media_command(direction);
        }
    }
    if com_ready {
        unsafe { CoUninitialize() };
    }
}

fn skip_playing_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    direction: TrackDirection,
) -> windows::core::Result<bool> {
    let current = manager.GetCurrentSession().ok();
    if let Some(session) = &current {
        if status(session) == Some(PlaybackStatus::Playing) {
            skip(session, direction);
            return Ok(true);
        }
    }

    let sessions = manager.GetSessions()?;
    let session_count = sessions.Size()?;
    for index in 0..session_count {
        let Ok(session) = sessions.GetAt(index) else { continue };
        if status(&session) == Some(PlaybackStatus::Playing) {
            skip(&session, direction);
            return Ok(true);
        }
    }
    if let Some(session) = &current {
        if status(session) == Some(PlaybackStatus::Changing) {
            skip(session, direction);
        }
    }
    // Existing but paused media sessions should stay paused and on the same track.
    Ok(current.is_some() || session_count != 0)
}

fn status(session: &GlobalSystemMediaTransportControlsSession) -> Option<PlaybackStatus> {
    session.GetPlaybackInfo().and_then(|info| info.PlaybackStatus()).ok()
}

fn skip(session: &GlobalSystemMediaTransportControlsSession, direction: TrackDirection) {
    let command = match direction {
        TrackDirection::Previous => session.TrySkipPreviousAsync(),
        TrackDirection::Next => session.TrySkipNextAsync(),
    };
    let _ = command.and_then(|operation| operation.get());
}

fn send_legacy_media_command(direction: TrackDirection) {
    // Standard WM_APPCOMMAND values for the hardware media keys.
    let command = match direction {
        TrackDirection::Next => 11,
        TrackDirection::Previous => 12,
    };
    unsafe {
        let foreground = GetForegroundWindow();
        if !foreground.0.is_null() {
            let _ = PostMessageW(foreground, WM_APPCOMMAND, WPARAM(foreground.0 as usize), LPARAM(command << 16));
        }
    }
}
