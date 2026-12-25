use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use crate::volume_preview::VolumePreview;
use windows::core::{implement, GUID, HRESULT, IUnknown, Interface, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IAudioCaptureClient,
    IAudioClient, IConnector, IDeviceTopology, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, IPart, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST,
    DEVICE_STATE, DEVICE_STATE_ACTIVE, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_AUDIO_CHANGED: u32 = 0x8000 + 20; // WM_APP + 20
const PLAYBACK_CHANGED: u32 = 1;
const CAPTURE_CHANGED: u32 = 2;
const DEVICE_LIST_CHANGED: u32 = 4;
const OUTPUT_TEST_FINISHED: u32 = 8;
const OUTPUT_SETTLE_TIME: Duration = Duration::from_millis(350);
const OUTPUT_RETRY_TIME: Duration = Duration::from_millis(450);

// Standard Windows Property Keys
const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
const PKEY_DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 2,
};
const PKEY_DEVICE_INTERFACE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822),
    pid: 2,
};
const PKEY_AUDIO_ENDPOINT_FORM_FACTOR: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
    pid: 0,
};

// Undocumented Windows IPolicyConfig COM GUIDs (Win7/8/10/11)
const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

// Fallback IPolicyConfigVista COM GUIDs
const CLSID_POLICY_CONFIG_VISTA: GUID = GUID::from_u128(0x294935ce_f637_4e7c_a41b_ab255460b862);
const IID_POLICY_CONFIG_VISTA: GUID = GUID::from_u128(0x568b9108_44bf_40b4_9006_86afe5b5a620);

#[repr(C)]
struct IPolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _get_mix_format: *const c_void,
    _get_device_format: *const c_void,
    _reset_device_format: *const c_void,
    _set_device_format: *const c_void,
    _get_processing_period: *const c_void,
    _set_processing_period: *const c_void,
    _get_share_mode: *const c_void,
    _set_share_mode: *const c_void,
    _get_property_value: *const c_void,
    _set_property_value: *const c_void,
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    _set_endpoint_visibility: *const c_void,
}

#[repr(C)]
struct IPolicyConfigVistaVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _get_mix_format: *const c_void,
    _get_device_format: *const c_void,
    _set_device_format: *const c_void,
    _get_processing_period: *const c_void,
    _set_processing_period: *const c_void,
    _get_share_mode: *const c_void,
    _set_share_mode: *const c_void,
    _get_property_value: *const c_void,
    _set_property_value: *const c_void,
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    _set_endpoint_visibility: *const c_void,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Speaker,
    Headphones,
    Headset,
    Monitor,
    Microphone,
}

impl DeviceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Speaker => "扬声器",
            Self::Headphones => "耳机",
            Self::Headset => "耳麦",
            Self::Monitor => "显示器音频",
            Self::Microphone => "麦克风",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeviceDetails {
    pub id: String,
    pub tab: AudioTab,
    pub name: String,
    pub subtitle: String,
    pub friendly_name: String,
    pub kind: DeviceKind,
    pub is_default: bool,
    pub is_default_comm: bool,
    pub volume_percent: Option<u32>,
    pub muted: bool,
    pub format_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTab {
    Playback,
    Capture,
}

impl AudioTab {
    fn flow(self) -> EDataFlow {
        match self {
            Self::Playback => eRender,
            Self::Capture => eCapture,
        }
    }

    fn change_flag(self) -> u32 {
        match self {
            Self::Playback => PLAYBACK_CHANGED,
            Self::Capture => CAPTURE_CHANGED,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub is_default: bool,
    pub is_default_comm: bool,
    pub kind: DeviceKind,
}

#[derive(Debug, Clone, Default)]
pub struct VolumeState {
    pub level: f32, // 0.0..=1.0
    pub muted: bool,
    pub available: bool,
}

struct AudioUpdates {
    hwnd: usize,
    pending: Mutex<AudioChanges>,
}

impl AudioUpdates {
    fn notify(&self, flags: u32) {
        self.publish(flags, None);
    }

    fn publish(&self, flags: u32, notice: Option<(AudioTab, String)>) {
        self.update_pending(flags, |pending| {
            if let Some(notice) = notice {
                pending.notice = Some(notice);
            }
        });
    }

    fn update_pending(&self, flags: u32, update: impl FnOnce(&mut AudioChanges)) {
        let mut pending = self.pending.lock().unwrap();
        // A single switch can change several roles. Merge notifications that are
        // already waiting for the window to read them.
        let already_posted = pending.flags != 0;
        pending.flags |= flags;
        update(&mut pending);
        if !already_posted {
            let result = unsafe {
                PostMessageW(HWND(self.hwnd as _), WM_APP_AUDIO_CHANGED, WPARAM(0), LPARAM(0))
            };
            if result.is_err() {
                *pending = AudioChanges::default();
            }
        }
    }
}

#[implement(IMMNotificationClient)]
struct AudioNotificationClient {
    updates: Arc<AudioUpdates>,
}

impl IMMNotificationClient_Impl for AudioNotificationClient_Impl {
    fn OnDeviceStateChanged(&self, _pwstrdeviceid: &PCWSTR, _dwnewstate: DEVICE_STATE) -> windows::core::Result<()> {
        self.updates.notify(DEVICE_LIST_CHANGED);
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        self.updates.notify(DEVICE_LIST_CHANGED);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        self.updates.notify(DEVICE_LIST_CHANGED);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        if role == eConsole || role == eCommunications {
            if flow == eRender {
                self.updates.notify(PLAYBACK_CHANGED);
            } else if flow == eCapture {
                self.updates.notify(CAPTURE_CHANGED);
            }
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _pwstrdeviceid: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        let displayed_properties = [
            PKEY_DEVICE_FRIENDLY_NAME,
            PKEY_DEVICE_DESC,
            PKEY_DEVICE_INTERFACE_FRIENDLY_NAME,
            PKEY_AUDIO_ENDPOINT_FORM_FACTOR,
        ];
        if displayed_properties.iter().any(|p| p.fmtid == key.fmtid && p.pid == key.pid) {
            self.updates.notify(DEVICE_LIST_CHANGED);
        }
        Ok(())
    }
}

// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT = {00000003-0000-0010-8000-00aa00389b71}
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WAVE_FMT_PCM: u16 = 1;
const WAVE_FMT_IEEE_FLOAT: u16 = 3;
const WAVE_FMT_EXTENSIBLE: u16 = 0xFFFE;

struct MicMonitor {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    meter: Option<IAudioMeterInformation>,
    channels: u16,
    bits_per_sample: u16,
    is_float: bool,
}

impl MicMonitor {
    fn start(dev: &IMMDevice) -> Option<Self> {
        unsafe {
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).ok()?;
            let mix_ptr = client.GetMixFormat().ok()?;
            if mix_ptr.is_null() {
                return None;
            }
            let fmt = std::ptr::read_unaligned(mix_ptr);
            let channels = fmt.nChannels.max(1);
            let bits_per_sample = fmt.wBitsPerSample;
            let is_float = if fmt.wFormatTag == WAVE_FMT_IEEE_FLOAT {
                true
            } else if fmt.wFormatTag == WAVE_FMT_EXTENSIBLE && fmt.cbSize >= 22 {
                let ext = std::ptr::read_unaligned(mix_ptr as *const WAVEFORMATEXTENSIBLE);
                let sub = ext.SubFormat;
                sub == SUBTYPE_IEEE_FLOAT
            } else {
                fmt.wFormatTag != WAVE_FMT_PCM && bits_per_sample == 32
            };

            // 100ms shared capture buffer (1_000_000 * 100ns)
            let init_res =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, mix_ptr, None);
            CoTaskMemFree(Some(mix_ptr as *const c_void));
            init_res.ok()?;

            let capture: IAudioCaptureClient = client.GetService().ok()?;
            let meter: Option<IAudioMeterInformation> = dev.Activate(CLSCTX_ALL, None).ok();
            client.Start().ok()?;

            Some(Self {
                client,
                capture,
                meter,
                channels,
                bits_per_sample,
                is_float,
            })
        }
    }

    fn poll_peak(&self) -> windows::core::Result<f32> {
        let mut peak = 0.0f32;
        unsafe {
            loop {
                let packet_len = self.capture.GetNextPacketSize()?;
                if packet_len == 0 {
                    break;
                }
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut flags: u32 = 0;
                if self
                    .capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                if num_frames > 0
                    && !data_ptr.is_null()
                    && (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) == 0
                {
                    let total_samples = (num_frames as usize) * (self.channels as usize);
                    if self.is_float && self.bits_per_sample == 32 {
                        let bytes = std::slice::from_raw_parts(data_ptr, total_samples * 4);
                        for chunk in bytes.chunks_exact(4) {
                            let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]).abs();
                            if s.is_finite() && s > peak {
                                peak = s;
                            }
                        }
                    } else if self.bits_per_sample == 16 {
                        let bytes = std::slice::from_raw_parts(data_ptr, total_samples * 2);
                        for chunk in bytes.chunks_exact(2) {
                            let s = (i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0).abs();
                            if s > peak {
                                peak = s;
                            }
                        }
                    } else if self.bits_per_sample == 32 {
                        let bytes = std::slice::from_raw_parts(data_ptr, total_samples * 4);
                        for chunk in bytes.chunks_exact(4) {
                            let s = (i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f32
                                / 2147483648.0)
                                .abs();
                            if s > peak {
                                peak = s;
                            }
                        }
                    } else if self.bits_per_sample == 24 {
                        let bytes = std::slice::from_raw_parts(data_ptr, total_samples * 3);
                        for chunk in bytes.chunks_exact(3) {
                            let raw = ((chunk[2] as i8 as i32) << 16)
                                | ((chunk[1] as i32) << 8)
                                | (chunk[0] as i32);
                            let s = (raw as f32 / 8388608.0).abs();
                            if s > peak {
                                peak = s;
                            }
                        }
                    }
                }

                let _ = self.capture.ReleaseBuffer(num_frames);
            }

            if let Some(meter) = &self.meter {
                if let Ok(mp) = meter.GetPeakValue() {
                    if mp.is_finite() && mp > peak {
                        peak = mp;
                    }
                }
            }
        }
        // Subtle perceptual curve so normal speaking voice bounces expressively
        let clamped = peak.clamp(0.0, 1.0);
        Ok(if clamped > 0.001 {
            clamped.powf(0.62).clamp(0.0, 1.0)
        } else {
            0.0
        })
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

enum SwitchTarget {
    Device { id: String, name: String },
    Next { devices: Vec<AudioDevice>, skip_unavailable: bool },
}

struct DeviceSwitch {
    tab: AudioTab,
    target: SwitchTarget,
    sync_communications: bool,
    show_notice: bool,
}

enum AudioCommand {
    Switch(DeviceSwitch),
    Monitor(Option<String>),
}

struct AudioWorker {
    commands: mpsc::Sender<AudioCommand>,
    peak: Arc<AtomicU32>,
}

impl AudioWorker {
    fn new(updates: Arc<AudioUpdates>) -> windows::core::Result<Self> {
        let (commands, receiver) = mpsc::channel();
        let (ready, initialized) = mpsc::sync_channel(1);
        let peak = Arc::new(AtomicU32::new(0));
        let worker_peak = peak.clone();
        std::thread::Builder::new()
            .name("audio-devices".into())
            .spawn(move || unsafe {
                let com = CoInitializeEx(None, COINIT_MULTITHREADED).ok();
                if com.is_err() {
                    let _ = ready.send(com);
                    return;
                }
                match CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                    Ok(enumerator) => {
                        let _ = ready.send(Ok(()));
                        run_audio_worker(&enumerator, receiver, &updates, &worker_peak);
                    }
                    Err(err) => {
                        let _ = ready.send(Err(err));
                    }
                }
                CoUninitialize();
            })
            .map_err(|err| windows::core::Error::new(E_FAIL, err.to_string()))?;
        initialized
            .recv()
            .map_err(|_| windows::core::Error::from_hresult(E_FAIL))??;
        Ok(Self { commands, peak })
    }
}

fn run_audio_worker(
    enumerator: &IMMDeviceEnumerator,
    commands: mpsc::Receiver<AudioCommand>,
    updates: &AudioUpdates,
    peak: &AtomicU32,
) {
    let mut monitor: Option<MicMonitor> = None;
    let mut monitor_id: Option<String> = None;
    let mut output_test: Option<OutputTest> = None;
    loop {
        let mic_delay = monitor_id.as_ref().map(|_| {
            Duration::from_millis(if monitor.is_some() { 10 } else { 250 })
        });
        let test_delay = output_test.as_ref()
            .map(|test| test.due.saturating_duration_since(Instant::now()));
        let wait = mic_delay.into_iter().chain(test_delay).min();
        let event = match wait {
            Some(delay) => commands.recv_timeout(delay),
            None => commands.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let command = match event {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if output_test.as_ref().is_some_and(|test| test.due <= Instant::now()) {
                    let test = output_test.take().unwrap();
                    if let Err(reason) = test.check(enumerator) {
                        if test.retry {
                            output_test = Some(OutputTest {
                                due: Instant::now() + OUTPUT_RETRY_TIME,
                                retry: false,
                                ..test
                            });
                        } else {
                            updates.update_pending(OUTPUT_TEST_FINISHED, |pending| {
                                pending.output_failure = Some((test.name, reason));
                            });
                        }
                    }
                } else if let Some(id) = &monitor_id {
                    if let Some(active) = &monitor {
                        match active.poll_peak() {
                            Ok(value) => peak.store(value.to_bits(), Ordering::Relaxed),
                            Err(_) => {
                                peak.store(0, Ordering::Relaxed);
                                monitor = None;
                            }
                        }
                    } else {
                        monitor = open_mic_monitor(enumerator, id);
                    }
                }
                continue;
            }
        };
        match command {
            AudioCommand::Monitor(id) => {
                peak.store(0, Ordering::Relaxed);
                drop(monitor.take());
                monitor = id.as_deref().and_then(|id| open_mic_monitor(enumerator, id));
                monitor_id = id;
            }
            AudioCommand::Switch(request) => {
                let tab = request.tab;
                let (id, name) = match request.target {
                    SwitchTarget::Device { id, name } => (id, name),
                    SwitchTarget::Next { devices, skip_unavailable } => {
                        let current = get_default_id(enumerator, tab.flow(), eConsole);
                        let current_idx = devices.iter().position(|device| Some(&device.id) == current.as_ref());
                        let chosen = if skip_unavailable {
                            pick_next_cycle_index(devices.len(), current_idx, |idx| {
                                is_endpoint_ready(enumerator, &devices[idx].id)
                            })
                        } else {
                            pick_next_cycle_index(devices.len(), current_idx, |_| true)
                        };
                        let Some(idx) = chosen else { continue };
                        let device = &devices[idx];
                        (device.id.clone(), output_label(device))
                    }
                };
                if tab == AudioTab::Playback {
                    updates.pending.lock().unwrap().output_failure = None;
                }
                let switched = set_default_endpoint_com(&id, request.sync_communications);
                if tab == AudioTab::Playback {
                    output_test = Some(OutputTest {
                        id: id.clone(),
                        name,
                        sync_communications: request.sync_communications,
                        due: Instant::now() + OUTPUT_SETTLE_TIME,
                        retry: true,
                    });
                }
                // Reconcile even after partial failures or if Windows sent no notification.
                let notice = (switched && request.show_notice).then_some((tab, id));
                updates.publish(tab.change_flag(), notice);
            }
        }
    }
}

struct OutputTest {
    id: String,
    name: String,
    sync_communications: bool,
    due: Instant,
    retry: bool,
}

impl OutputTest {
    fn check(&self, enumerator: &IMMDeviceEnumerator) -> Result<(), &'static str> {
        unsafe {
            let device = enumerator.GetDevice(&windows::core::HSTRING::from(&self.id))
                .map_err(|_| "目标设备已断开或不可用")?;
            if device.GetState().ok() != Some(DEVICE_STATE_ACTIVE) {
                return Err("目标设备已断开或不可用");
            }
            if [eConsole, eMultimedia].into_iter().any(|role| {
                get_default_id(enumerator, eRender, role).as_deref() != Some(self.id.as_str())
            }) {
                return Err("Windows 未将目标设为默认播放设备");
            }
            if self.sync_communications
                && get_default_id(enumerator, eRender, eCommunications).as_deref() != Some(self.id.as_str())
            {
                return Err("Windows 未将目标设为默认通信设备");
            }
            let open_stream = || {
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                if format.is_null() {
                    return Err(windows::core::Error::from_hresult(E_FAIL));
                }
                let opened = client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 0, 0, format, None,
                );
                CoTaskMemFree(Some(format.cast()));
                opened
            };
            open_stream().map_err(|error| match error.code() {
                AUDCLNT_E_DEVICE_IN_USE => "设备可能被其他应用独占",
                AUDCLNT_E_DEVICE_INVALIDATED => "目标设备已断开或不可用",
                AUDCLNT_E_SERVICE_NOT_RUNNING => "Windows 音频服务未运行",
                _ => "Windows 无法初始化此设备的共享播放流",
            })
        }
    }
}

fn output_label(device: &AudioDevice) -> String {
    if device.subtitle.trim().is_empty() { device.name.clone() } else { device.subtitle.clone() }
}

fn pick_next_cycle_index(
    len: usize,
    current_idx: Option<usize>,
    mut is_ready: impl FnMut(usize) -> bool,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let start = current_idx.map_or(0, |idx| (idx + 1) % len);
    for offset in 0..len {
        let candidate = (start + offset) % len;
        if current_idx == Some(candidate) {
            // Wrapped all the way back to the currently active device without finding another ready target.
            return None;
        }
        if is_ready(candidate) {
            return Some(candidate);
        }
    }
    None
}

fn is_endpoint_ready(enumerator: &IMMDeviceEnumerator, id: &str) -> bool {
    unsafe {
        let Ok(device) = enumerator.GetDevice(&windows::core::HSTRING::from(id)) else {
            return false;
        };
        if device.GetState().ok() != Some(DEVICE_STATE_ACTIVE) {
            return false;
        }
        if endpoint_jack_connected(&device) == Some(false) {
            return false;
        }
        let Ok(client) = device.Activate::<IAudioClient>(CLSCTX_ALL, None) else {
            return false;
        };
        let Ok(format) = client.GetMixFormat() else {
            return false;
        };
        if format.is_null() {
            return false;
        }
        let opened = client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_NOPERSIST,
            0,
            0,
            format,
            None,
        );
        CoTaskMemFree(Some(format.cast()));
        opened.is_ok()
    }
}

/// Inspects the Core Audio device topology for jack presence (`IKsJackDescription`).
/// Returns `Some(false)` only when the endpoint explicitly reports jacks and none are connected.
fn endpoint_jack_connected(device: &IMMDevice) -> Option<bool> {
    const IID_KS_JACK_DESCRIPTION: GUID = GUID::from_u128(0x4509f757_2d46_4637_8e62_ce7db944f57b);

    #[repr(C)]
    #[derive(Default)]
    struct KsJackDescription {
        channel_mapping: u32,
        color: u32,
        connection_type: i32,
        geo_location: i32,
        gen_location: i32,
        port_connection: i32,
        is_connected: i32,
    }

    #[repr(C)]
    struct IKsJackDescriptionVtbl {
        _query_interface: *const c_void,
        _add_ref: *const c_void,
        _release: *const c_void,
        get_jack_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        get_jack_description: unsafe extern "system" fn(*mut c_void, u32, *mut KsJackDescription) -> HRESULT,
    }

    unsafe {
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None).ok()?;
        let count = topology.GetConnectorCount().ok()?;
        let mut saw_jack = false;
        for index in 0..count {
            let Ok(connector): windows::core::Result<IConnector> = topology.GetConnector(index) else {
                continue;
            };
            if connector.IsConnected().ok().map(|b| b.as_bool()) != Some(true) {
                continue;
            }
            let Ok(peer) = connector.GetConnectedTo() else {
                continue;
            };
            let Ok(part) = peer.cast::<IPart>() else {
                continue;
            };
            let mut raw: *mut c_void = std::ptr::null_mut();
            if part.Activate(CLSCTX_ALL.0, &IID_KS_JACK_DESCRIPTION, Some(&mut raw)).is_err()
                || raw.is_null()
            {
                continue;
            }
            // Own the COM reference so it is always released when leaving this iteration.
            let _guard = IUnknown::from_raw(raw);
            let vtbl = *(raw as *const *const IKsJackDescriptionVtbl);
            let mut jack_count = 0u32;
            if ((*vtbl).get_jack_count)(raw, &mut jack_count).is_err() {
                continue;
            }
            for j in 0..jack_count {
                let mut desc = KsJackDescription::default();
                if ((*vtbl).get_jack_description)(raw, j, &mut desc).is_ok() {
                    saw_jack = true;
                    if desc.is_connected != 0 {
                        return Some(true);
                    }
                }
            }
        }
        saw_jack.then_some(false)
    }
}

#[cfg(test)]
mod output_test {
    use super::*;

    #[test]
    fn picks_next_ready_cycle_device_and_skips_unavailable() {
        // Normal cycle: 0 -> 1 -> 2 -> 0
        assert_eq!(pick_next_cycle_index(3, Some(0), |_| true), Some(1));
        assert_eq!(pick_next_cycle_index(3, Some(2), |_| true), Some(0));
        // Skip unavailable middle device (index 1)
        assert_eq!(pick_next_cycle_index(3, Some(0), |i| i != 1), Some(2));
        // Wrap around past unavailable index 0 to index 1
        assert_eq!(pick_next_cycle_index(3, Some(2), |i| i != 0), Some(1));
        // Currently on an excluded device (current_idx = None): pick first ready
        assert_eq!(pick_next_cycle_index(3, None, |i| i >= 1), Some(1));
        // Only current device is ready: do not switch to an unavailable device
        assert_eq!(pick_next_cycle_index(3, Some(0), |i| i == 0), None);
        // Empty list
        assert_eq!(pick_next_cycle_index(0, None, |_| true), None);
    }

    #[test]
    #[ignore = "requires Windows with an active default shared-mode playback device"]
    fn checks_the_actual_default_output_and_reports_unavailable_devices() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let result = (|| {
                let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(
                    &MMDeviceEnumerator, None, CLSCTX_ALL,
                ).map_err(|_| "Windows 音频设备枚举失败")?;
                let id = get_default_id(&enumerator, eRender, eConsole)
                    .ok_or("没有默认播放设备")?;
                let mut test = OutputTest {
                    id,
                    name: String::new(),
                    sync_communications: false,
                    due: Instant::now(),
                    retry: false,
                };
                test.check(&enumerator)?;
                test.id = "missing-test-playback-endpoint".to_owned();
                assert_eq!(test.check(&enumerator), Err("目标设备已断开或不可用"));
                Ok::<_, &'static str>(())
            })();
            CoUninitialize();
            assert_eq!(result, Ok(()));
        }
    }
}

fn open_mic_monitor(enumerator: &IMMDeviceEnumerator, id: &str) -> Option<MicMonitor> {
    let device = unsafe { enumerator.GetDevice(&windows::core::HSTRING::from(id)).ok()? };
    MicMonitor::start(&device)
}

fn get_default_id(enumerator: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, role).ok()? };
    device_id(&device)
}

#[derive(Default)]
pub struct AudioChanges {
    flags: u32,
    pub notice: Option<(AudioTab, String)>,
    pub output_failure: Option<(String, &'static str)>,
}

impl AudioChanges {
    pub fn only_output_test_finished(&self) -> bool {
        self.flags == OUTPUT_TEST_FINISHED
    }

    pub fn device_list_changed(&self) -> bool {
        self.flags & DEVICE_LIST_CHANGED != 0
    }

    pub fn defaults_changed(&self, tab: AudioTab) -> bool {
        self.flags & tab.change_flag() != 0
    }
}

pub struct AudioManager {
    enumerator: IMMDeviceEnumerator,
    client: Option<IMMNotificationClient>,
    updates: Arc<AudioUpdates>,
    worker: AudioWorker,
    monitored_mic: Option<String>,
    playback_endpoint: Option<IAudioEndpointVolume>,
    volume_preview: VolumePreview,
    pub playback_devices: Vec<AudioDevice>,
    pub capture_devices: Vec<AudioDevice>,
    pub playback_volume: VolumeState,
    pub capture_volume: VolumeState,
}

impl AudioManager {
    pub fn new(notify_hwnd: HWND) -> windows::core::Result<Self> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let updates = Arc::new(AudioUpdates {
                hwnd: notify_hwnd.0 as usize,
                pending: Mutex::default(),
            });
            let worker = AudioWorker::new(updates.clone())?;
            let client: IMMNotificationClient = AudioNotificationClient { updates: updates.clone() }.into();
            let _ = enumerator.RegisterEndpointNotificationCallback(&client);

            let mut mgr = Self {
                enumerator,
                client: Some(client),
                updates,
                worker,
                monitored_mic: None,
                playback_endpoint: None,
                volume_preview: VolumePreview::default(),
                playback_devices: Vec::new(),
                capture_devices: Vec::new(),
                playback_volume: VolumeState::default(),
                capture_volume: VolumeState::default(),
            };
            mgr.refresh();
            Ok(mgr)
        }
    }

    pub fn refresh(&mut self) {
        self.playback_devices = self.enumerate_flow(eRender);
        self.capture_devices = self.enumerate_flow(eCapture);
        self.refresh_volumes();
    }

    pub fn refresh_volumes(&mut self) {
        self.playback_endpoint = self.default_volume_endpoint(eRender);
        self.playback_volume = Self::read_volume(self.playback_endpoint.as_ref());
        self.capture_volume = Self::read_volume(self.default_volume_endpoint(eCapture).as_ref());
    }

    pub fn take_changes(&self) -> AudioChanges {
        std::mem::take(&mut *self.updates.pending.lock().unwrap())
    }

    pub fn refresh_defaults(&mut self, tab: AudioTab) -> bool {
        let flow = tab.flow();
        let default = unsafe { self.enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok() };
        let default_id = default.as_ref().and_then(device_id);
        let communications_id = get_default_id(&self.enumerator, flow, eCommunications);
        let devices = match tab {
            AudioTab::Playback => &mut self.playback_devices,
            AudioTab::Capture => &mut self.capture_devices,
        };
        let mut default_changed = false;
        let mut comm_changed = false;
        for device in devices {
            let is_default = default_id.as_deref() == Some(device.id.as_str());
            let is_default_comm = communications_id.as_deref() == Some(device.id.as_str());
            default_changed |= device.is_default != is_default;
            comm_changed |= device.is_default_comm != is_default_comm;
            device.is_default = is_default;
            device.is_default_comm = is_default_comm;
        }
        if default_changed {
            let endpoint = default.and_then(|device| unsafe { device.Activate(CLSCTX_ALL, None).ok() });
            match tab {
                AudioTab::Playback => {
                    self.playback_volume = Self::read_volume(endpoint.as_ref());
                    self.playback_endpoint = endpoint;
                }
                AudioTab::Capture => self.capture_volume = Self::read_volume(endpoint.as_ref()),
            }
        }
        default_changed || comm_changed
    }

    pub fn ensure_mic_monitor(&mut self) {
        let id = self.capture_devices.iter().find(|device| device.is_default)
            .map(|device| device.id.clone());
        self.set_monitored_mic(id);
    }

    pub fn stop_mic_monitor(&mut self) {
        self.set_monitored_mic(None);
    }

    fn set_monitored_mic(&mut self, id: Option<String>) {
        if self.monitored_mic != id {
            let _ = self.worker.commands.send(AudioCommand::Monitor(id.clone()));
            self.monitored_mic = id;
        }
    }

    pub fn mic_peak(&self) -> f32 {
        if self.capture_volume.muted || !self.capture_volume.available {
            return 0.0;
        }
        f32::from_bits(self.worker.peak.load(Ordering::Relaxed))
    }

    pub fn devices_for(&self, tab: AudioTab) -> &[AudioDevice] {
        match tab {
            AudioTab::Playback => &self.playback_devices,
            AudioTab::Capture => &self.capture_devices,
        }
    }

    pub fn volume_for(&self, tab: AudioTab) -> VolumeState {
        match tab {
            AudioTab::Playback => self.playback_volume.clone(),
            AudioTab::Capture => self.capture_volume.clone(),
        }
    }

    pub fn current_playback_name(&self) -> String {
        self.playback_devices
            .iter()
            .find(|d| d.is_default)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "无播放设备".to_string())
    }

    fn enumerate_flow(&self, flow: EDataFlow) -> Vec<AudioDevice> {
        let default_id = get_default_id(&self.enumerator, flow, eConsole);
        let default_comm_id = get_default_id(&self.enumerator, flow, eCommunications);

        let mut list = Vec::new();
        unsafe {
            let Ok(collection) = self
                .enumerator
                .EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)
            else {
                return list;
            };
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Some(id) = device_id(&dev) else {
                    continue;
                };
                let (name, subtitle, kind) = read_device_metadata(&dev, flow);
                let is_default = default_id.as_deref() == Some(id.as_str());
                let is_default_comm = default_comm_id.as_deref() == Some(id.as_str());
                list.push(AudioDevice {
                    id,
                    name,
                    subtitle,
                    is_default,
                    is_default_comm,
                    kind,
                });
            }
        }
        // Keep stable alphabetical order so devices don't jump around when clicked
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        list
    }

    fn default_volume_endpoint(&self, flow: EDataFlow) -> Option<IAudioEndpointVolume> {
        unsafe {
            let device = self.enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
            device.Activate(CLSCTX_ALL, None).ok()
        }
    }

    pub fn default_playback_device(&self) -> Option<IMMDevice> {
        unsafe { self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok() }
    }

    fn read_volume(endpoint: Option<&IAudioEndpointVolume>) -> VolumeState {
        let Some(vol) = endpoint else {
            return VolumeState::default();
        };
        unsafe {
            let level = vol.GetMasterVolumeLevelScalar().unwrap_or(0.0).clamp(0.0, 1.0);
            let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            VolumeState {
                level,
                muted,
                available: true,
            }
        }
    }

    pub fn set_playback_volume(&mut self, level: f32) {
        let Some(endpoint) = &self.playback_endpoint else {
            return;
        };
        let clamped = level.clamp(0.0, 1.0);
        unsafe {
            if clamped != self.playback_volume.level {
                if endpoint.SetMasterVolumeLevelScalar(clamped, std::ptr::null()).is_err() {
                    return;
                }
                self.playback_volume.level = clamped;
            }
            if clamped > 0.001 && self.playback_volume.muted
                && endpoint.SetMute(false, std::ptr::null()).is_ok()
            {
                self.playback_volume.muted = false;
            }
        }
    }

    pub fn refresh_playback_volume(&mut self) {
        self.playback_volume = Self::read_volume(self.playback_endpoint.as_ref());
    }

    pub fn play_volume_preview(&mut self) {
        if let Some(device) = self.playback_devices.iter().find(|device| device.is_default) {
            self.volume_preview.request(device);
        }
    }

    pub fn adjust_playback_volume(&mut self, delta: f32) {
        self.playback_endpoint = self.default_volume_endpoint(eRender);
        self.refresh_playback_volume();
        if self.playback_volume.available {
            self.set_playback_volume(self.playback_volume.level + delta);
            if let Some(level) = self.playback_endpoint.as_ref().and_then(|endpoint| unsafe {
                endpoint.GetMasterVolumeLevelScalar().ok()
            }) {
                self.playback_volume.level = level.clamp(0.0, 1.0);
            }
        }
    }

    pub fn toggle_mute(&mut self, tab: AudioTab) {
        let flow = match tab {
            AudioTab::Playback => eRender,
            AudioTab::Capture => eCapture,
        };
        let target_muted = !self.volume_for(tab).muted;
        unsafe {
            if let Ok(dev) = self.enumerator.GetDefaultAudioEndpoint(flow, eConsole) {
                if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    let _ = vol.SetMute(target_muted, std::ptr::null());
                }
            }
        }
        match tab {
            AudioTab::Playback => self.playback_volume.muted = target_muted,
            AudioTab::Capture => self.capture_volume.muted = target_muted,
        }
    }

    pub fn set_default_device(&self, tab: AudioTab, id: String, sync_communications: bool) {
        self.set_default_device_with_notice(tab, id, sync_communications, false);
    }

    pub fn set_default_device_with_notice(
        &self,
        tab: AudioTab,
        id: String,
        sync_communications: bool,
        show_notice: bool,
    ) {
        let name = self.devices_for(tab).iter().find(|device| device.id == id)
            .map_or_else(|| "所选播放设备".to_owned(), output_label);
        let _ = self.worker.commands.send(AudioCommand::Switch(DeviceSwitch {
            tab,
            target: SwitchTarget::Device { id, name },
            sync_communications,
            show_notice,
        }));
    }

    pub fn tab_for_device(&self, id: &str) -> Option<AudioTab> {
        if self.playback_devices.iter().any(|d| d.id == id) {
            Some(AudioTab::Playback)
        } else if self.capture_devices.iter().any(|d| d.id == id) {
            Some(AudioTab::Capture)
        } else {
            None
        }
    }

    pub fn device_details(&self, tab: AudioTab, id: &str) -> Option<DeviceDetails> {
        let dev = self.devices_for(tab).iter().find(|d| d.id == id)?;
        let fallback_friendly = if dev.subtitle.is_empty() {
            dev.name.clone()
        } else {
            format!("{} ({})", dev.name, dev.subtitle)
        };
        let mut friendly_name = fallback_friendly;
        let mut volume_percent = None;
        let mut muted = false;
        let mut format_summary = None;

        unsafe {
            if let Ok(endpoint) = self.enumerator.GetDevice(&windows::core::HSTRING::from(id)) {
                if let Ok(store) = endpoint.OpenPropertyStore(STGM_READ) {
                    if let Some(s) = read_prop_string(&store, &PKEY_DEVICE_FRIENDLY_NAME) {
                        if !s.trim().is_empty() {
                            friendly_name = s;
                        }
                    }
                }
                if let Ok(vol) = endpoint.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(level) = vol.GetMasterVolumeLevelScalar() {
                        volume_percent = Some((level.clamp(0.0, 1.0) * 100.0).round() as u32);
                    }
                    if let Ok(m) = vol.GetMute() {
                        muted = m.as_bool();
                    }
                }
                format_summary = read_device_format_summary(&endpoint);
            }
        }

        Some(DeviceDetails {
            id: dev.id.clone(),
            tab,
            name: dev.name.clone(),
            subtitle: dev.subtitle.clone(),
            friendly_name,
            kind: dev.kind,
            is_default: dev.is_default,
            is_default_comm: dev.is_default_comm,
            volume_percent,
            muted,
            format_summary,
        })
    }

    pub fn cycle_next_device(
        &self,
        tab: AudioTab,
        hidden_ids: &std::collections::HashSet<String>,
        excluded_ids: &std::collections::HashSet<String>,
        skip_unavailable: bool,
        sync_communications: bool,
        show_notice: bool,
    ) {
        let devices: Vec<AudioDevice> = self
            .devices_for(tab)
            .iter()
            .filter(|d| !hidden_ids.contains(&d.id) && !excluded_ids.contains(&d.id))
            .cloned()
            .collect();
        if !devices.is_empty() {
            let _ = self.worker.commands.send(AudioCommand::Switch(DeviceSwitch {
                tab,
                target: SwitchTarget::Next { devices, skip_unavailable },
                sync_communications,
                show_notice,
            }));
        }
    }

}

impl Drop for AudioManager {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            unsafe {
                let _ = self
                    .enumerator
                    .UnregisterEndpointNotificationCallback(&client);
            }
        }
    }
}

pub(crate) fn device_id(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let pwstr = dev.GetId().ok()?;
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }
}

fn read_prop_string(
    store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
    key: &PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let pv = store.GetValue(key).ok()?;
        let raw = pv.as_raw();
        if raw.Anonymous.Anonymous.vt == VT_LPWSTR.0 {
            let ptr = raw.Anonymous.Anonymous.Anonymous.pwszVal;
            if !ptr.is_null() {
                return PCWSTR(ptr).to_string().ok();
            }
        }
        None
    }
}

fn read_prop_u32(
    store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
    key: &PROPERTYKEY,
) -> Option<u32> {
    unsafe {
        let pv = store.GetValue(key).ok()?;
        let raw = pv.as_raw();
        // VT_UI4 = 19, VT_I4 = 3
        let vt = raw.Anonymous.Anonymous.vt;
        if vt == 19 {
            return Some(raw.Anonymous.Anonymous.Anonymous.ulVal);
        }
        if vt == 3 {
            return Some(raw.Anonymous.Anonymous.Anonymous.lVal as u32);
        }
        None
    }
}

fn read_device_format_summary(dev: &IMMDevice) -> Option<String> {
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).ok()?;
        let mix_ptr = client.GetMixFormat().ok()?;
        if mix_ptr.is_null() {
            return None;
        }
        let fmt = std::ptr::read_unaligned(mix_ptr);
        let channels = fmt.nChannels;
        let sample_rate = fmt.nSamplesPerSec;
        let mut bits = fmt.wBitsPerSample;
        if fmt.wFormatTag == WAVE_FMT_EXTENSIBLE && fmt.cbSize >= 22 {
            let ext = std::ptr::read_unaligned(mix_ptr as *const WAVEFORMATEXTENSIBLE);
            let valid = ext.Samples.wValidBitsPerSample;
            if valid > 0 {
                bits = valid;
            }
        }
        CoTaskMemFree(Some(mix_ptr as *const c_void));

        if channels == 0 || sample_rate == 0 {
            return None;
        }
        let ch_label = match channels {
            1 => "单声道".to_string(),
            2 => "立体声".to_string(),
            n => format!("{n} 声道"),
        };
        let rate_label = if sample_rate % 1000 == 0 {
            format!("{} kHz", sample_rate / 1000)
        } else {
            format!("{:.1} kHz", sample_rate as f32 / 1000.0)
        };
        if bits > 0 {
            Some(format!("{ch_label} · {bits} bit · {rate_label}"))
        } else {
            Some(format!("{ch_label} · {rate_label}"))
        }
    }
}

fn read_device_metadata(dev: &IMMDevice, flow: EDataFlow) -> (String, String, DeviceKind) {
    let mut friendly = String::new();
    let mut desc = String::new();
    let mut iface = String::new();
    let mut form_factor = 10u32;

    unsafe {
        if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
            if let Some(s) = read_prop_string(&store, &PKEY_DEVICE_FRIENDLY_NAME) {
                friendly = s;
            }
            if let Some(s) = read_prop_string(&store, &PKEY_DEVICE_DESC) {
                desc = s;
            }
            if let Some(s) = read_prop_string(&store, &PKEY_DEVICE_INTERFACE_FRIENDLY_NAME) {
                iface = s;
            }
            if let Some(ff) = read_prop_u32(&store, &PKEY_AUDIO_ENDPOINT_FORM_FACTOR) {
                form_factor = ff;
            }
        }
    }

    // Prefer short descriptive title + adapter subtitle (just like Win11 Sound Flyout)
    let (name, subtitle) = if !desc.is_empty() && !iface.is_empty() {
        (desc.clone(), iface.clone())
    } else if !friendly.is_empty() {
        (friendly.clone(), String::new())
    } else {
        ("未知音频设备".to_string(), String::new())
    };

    let kind = if flow == eCapture {
        DeviceKind::Microphone
    } else {
        match form_factor {
            3 => DeviceKind::Headphones,
            5 => DeviceKind::Headset,
            4 => DeviceKind::Microphone,
            9 => DeviceKind::Monitor,
            _ => {
                let low = format!("{} {}", name, subtitle).to_lowercase();
                if low.contains("headset") || low.contains("耳麦") {
                    DeviceKind::Headset
                } else if low.contains("headphone")
                    || low.contains("earphone")
                    || low.contains("airpods")
                    || low.contains("buds")
                    || low.contains("耳机")
                {
                    DeviceKind::Headphones
                } else if low.contains("hdmi")
                    || low.contains("display")
                    || low.contains("nvidia")
                    || low.contains("amd high definition")
                    || low.contains("monitor")
                    || low.contains("显示器")
                {
                    DeviceKind::Monitor
                } else {
                    DeviceKind::Speaker
                }
            }
        }
    };

    (name, subtitle, kind)
}

fn set_default_endpoint_com(device_id: &str, sync_communications: bool) -> bool {
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    let pcwstr = PCWSTR(wide.as_ptr());

    let roles: &[ERole] = if sync_communications {
        &[eConsole, eMultimedia, eCommunications]
    } else {
        &[eConsole, eMultimedia]
    };

    unsafe {
        // Primary: IPolicyConfig (Win7/8/10/11)
        if let Ok(unk) = CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) {
            let mut raw_ptr: *mut c_void = std::ptr::null_mut();
            if unk.query(&IID_POLICY_CONFIG, &mut raw_ptr).is_ok() && !raw_ptr.is_null() {
                let vtbl = *(raw_ptr as *const *const IPolicyConfigVtbl);
                let mut ok = true;
                for &role in roles {
                    if ((*vtbl).set_default_endpoint)(raw_ptr, pcwstr, role).is_err() {
                        ok = false;
                    }
                }
                ((*vtbl).release)(raw_ptr);
                if ok {
                    return true;
                }
            }
        }

        // Fallback: IPolicyConfigVista
        if let Ok(unk) = CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG_VISTA, None, CLSCTX_ALL) {
            let mut raw_ptr: *mut c_void = std::ptr::null_mut();
            if unk.query(&IID_POLICY_CONFIG_VISTA, &mut raw_ptr).is_ok() && !raw_ptr.is_null() {
                let vtbl = *(raw_ptr as *const *const IPolicyConfigVistaVtbl);
                let mut ok = true;
                for &role in roles {
                    if ((*vtbl).set_default_endpoint)(raw_ptr, pcwstr, role).is_err() {
                        ok = false;
                    }
                }
                ((*vtbl).release)(raw_ptr);
                return ok;
            }
        }
    }
    false
}
