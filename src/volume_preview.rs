use crate::audio::{device_id, AudioDevice};
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, PlaySoundW, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    SND_ALIAS_ID, SND_ASYNC, SND_NODEFAULT, SND_SYSTEM, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

const SETTLE_TIME: Duration = Duration::from_millis(30);
const WARMUP_TIME: Duration = Duration::from_millis(120);
const WARMUP_BUFFER: Duration = Duration::from_millis(400);

struct Request {
    device_id: String,
    warmup: bool,
}

#[derive(Default)]
pub struct VolumePreview {
    worker: Option<Sender<Request>>,
}

impl VolumePreview {
    pub fn request(&mut self, device: &AudioDevice) {
        if self.worker.is_none() {
            let (sender, receiver) = mpsc::channel();
            if thread::Builder::new()
                .name("volume-preview".into())
                .spawn(move || run_worker(receiver))
                .is_err()
            {
                return;
            }
            self.worker = Some(sender);
        }

        let request = Request {
            device_id: device.id.clone(),
            warmup: needs_warmup(&device.name, &device.subtitle),
        };
        if self.worker.as_ref().is_some_and(|worker| worker.send(request).is_err()) {
            self.worker = None;
        }
    }
}

fn needs_warmup(name: &str, subtitle: &str) -> bool {
    [name, subtitle].iter().any(|label| label.to_ascii_uppercase().contains("MCHOSE V9 PRO"))
}

fn run_worker(requests: Receiver<Request>) {
    // Keep the WASAPI stream on its own COM thread so the slider never waits for audio.
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(
            &MMDeviceEnumerator, None, CLSCTX_ALL,
        ) {
            // On the affected endpoint, leave the stream alive into the start of the cue.
            let mut warmup: Option<(WarmupStream, String, Instant)> = None;
            loop {
                let request = match &warmup {
                    Some((_, _, expires)) => requests.recv_timeout(expires.saturating_duration_since(Instant::now())),
                    None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                let mut request = match request {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Timeout) => {
                        warmup = None;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };

                thread::sleep(SETTLE_TIME);
                if let Some(latest) = requests.try_iter().last() {
                    request = latest;
                }
                let Some(device) = ready_device(&enumerator, &request.device_id) else {
                    warmup = None;
                    continue;
                };
                if !request.warmup {
                    warmup = None;
                } else if !warmup.as_ref().is_some_and(|(_, id, expires)| {
                    id == &request.device_id && *expires > Instant::now() + WARMUP_TIME
                }) {
                    drop(warmup.take());
                    warmup = WarmupStream::start(&device).ok().map(|stream| {
                        (stream, request.device_id.clone(), Instant::now() + WARMUP_BUFFER)
                    });
                    if warmup.is_some() {
                        thread::sleep(WARMUP_TIME);
                        if ready_device(&enumerator, &request.device_id).is_none() {
                            warmup = None;
                            continue;
                        }
                    }
                }
                play_system_sound();
            }
        }
        CoUninitialize();
    }
}

fn ready_device(enumerator: &IMMDeviceEnumerator, requested_device: &str) -> Option<IMMDevice> {
    unsafe {
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        if device_id(&device).as_deref() != Some(requested_device) {
            return None;
        }
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        (!volume.GetMute().ok()?.as_bool() && volume.GetMasterVolumeLevelScalar().ok()? > 0.001)
            .then_some(device)
    }
}

fn play_system_sound() {
    const SND_ALIAS_SYSTEMDEFAULT: usize = u16::from_le_bytes(*b"SD") as usize;
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(SND_ALIAS_SYSTEMDEFAULT as *const u16),
            None,
            SND_ALIAS_ID | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM,
        );
    }
}

struct WarmupStream(IAudioClient);

impl WarmupStream {
    fn start(device: &IMMDevice) -> windows::core::Result<Self> {
        const SAMPLE_RATE: u32 = 48_000;
        const CHANNELS: u16 = 2;
        const FRAME_BYTES: u16 = CHANNELS * size_of::<i16>() as u16;
        let format = WAVEFORMATEX {
            wFormatTag: 1, // WAVE_FORMAT_PCM
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * u32::from(FRAME_BYTES),
            nBlockAlign: FRAME_BYTES,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                WARMUP_BUFFER.as_millis() as i64 * 10_000,
                0,
                &format,
                None,
            )?;
            let renderer: IAudioRenderClient = client.GetService()?;
            let frames = client.GetBufferSize()?;
            let buffer = renderer.GetBuffer(frames)?;
            // Submit zero-valued PCM as ordinary frames so the driver receives a running stream.
            buffer.write_bytes(0, frames as usize * usize::from(FRAME_BYTES));
            renderer.ReleaseBuffer(frames, 0)?;
            client.Start()?;
            Ok(Self(client))
        }
    }
}

impl Drop for WarmupStream {
    fn drop(&mut self) {
        unsafe { let _ = self.0.Stop(); }
    }
}

#[cfg(test)]
mod tests {
    use super::needs_warmup;

    #[test]
    fn warmup_is_specific_to_the_reported_endpoint() {
        assert!(needs_warmup("扬声器", "MCHOSE V9 PRO"));
        assert!(needs_warmup("Speakers (Mchose V9 Pro)", ""));
        assert!(!needs_warmup("扬声器", "EDIFIER M16+"));
        assert!(!needs_warmup("Speakers", "Realtek USB2.0 Audio"));
    }
}
