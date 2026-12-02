use std::ffi::c_void;
use crate::volume_preview::VolumePreview;
use windows::core::{implement, GUID, HRESULT, IUnknown, Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IAudioCaptureClient,
    IAudioClient, IMMDevice, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE, DEVICE_STATE_ACTIVE, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_AUDIO_CHANGED: u32 = 0x8000 + 20; // WM_APP + 20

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTab {
    Playback,
    Capture,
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

#[implement(IMMNotificationClient)]
struct AudioNotificationClient {
    hwnd: isize,
}

impl AudioNotificationClient {
    fn notify(&self) {
        if self.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.hwnd as *mut c_void),
                    WM_APP_AUDIO_CHANGED,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

impl IMMNotificationClient_Impl for AudioNotificationClient_Impl {
    fn OnDeviceStateChanged(&self, _pwstrdeviceid: &PCWSTR, _dwnewstate: DEVICE_STATE) -> windows::core::Result<()> {
        self.notify();
        Ok(())
    }

    fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        self.notify();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _pwstrdeviceid: &PCWSTR) -> windows::core::Result<()> {
        self.notify();
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        _flow: EDataFlow,
        _role: ERole,
        _pwstrdefaultdeviceid: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.notify();
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _pwstrdeviceid: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        // Ignore noisy property events unless friendly name or form factor changed
        if _key.fmtid == PKEY_DEVICE_FRIENDLY_NAME.fmtid || _key.fmtid == PKEY_AUDIO_ENDPOINT_FORM_FACTOR.fmtid {
            self.notify();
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
    device_id: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    meter: Option<IAudioMeterInformation>,
    channels: u16,
    bits_per_sample: u16,
    is_float: bool,
}

impl MicMonitor {
    fn start(dev: &IMMDevice, device_id: String) -> Option<Self> {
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
                device_id,
                client,
                capture,
                meter,
                channels,
                bits_per_sample,
                is_float,
            })
        }
    }

    fn poll_peak(&self) -> f32 {
        let mut peak = 0.0f32;
        unsafe {
            loop {
                let packet_len = self.capture.GetNextPacketSize().unwrap_or(0);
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
        if clamped > 0.001 {
            clamped.powf(0.62).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

pub struct AudioManager {
    enumerator: IMMDeviceEnumerator,
    client: Option<IMMNotificationClient>,
    mic_monitor: Option<MicMonitor>,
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
            let client: IMMNotificationClient = AudioNotificationClient {
                hwnd: notify_hwnd.0 as isize,
            }
            .into();
            let _ = enumerator.RegisterEndpointNotificationCallback(&client);

            let mut mgr = Self {
                enumerator,
                client: Some(client),
                mic_monitor: None,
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

    pub fn ensure_mic_monitor(&mut self) {
        let target_id = self.get_default_id(eCapture, eConsole);
        match (&self.mic_monitor, &target_id) {
            (Some(mon), Some(id)) if mon.device_id == *id => return,
            (_, None) => {
                self.mic_monitor = None;
                return;
            }
            _ => {}
        }
        self.mic_monitor = None;
        if let Some(id) = target_id {
            unsafe {
                if let Ok(dev) = self.enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
                    self.mic_monitor = MicMonitor::start(&dev, id);
                }
            }
        }
    }

    pub fn stop_mic_monitor(&mut self) {
        self.mic_monitor = None;
    }

    pub fn poll_mic_peak(&mut self) -> f32 {
        if self.capture_volume.muted || !self.capture_volume.available {
            return 0.0;
        }
        self.ensure_mic_monitor();
        self.mic_monitor
            .as_ref()
            .map(|m| m.poll_peak())
            .unwrap_or(0.0)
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

    fn get_default_id(&self, flow: EDataFlow, role: ERole) -> Option<String> {
        unsafe {
            let dev = self.enumerator.GetDefaultAudioEndpoint(flow, role).ok()?;
            device_id(&dev)
        }
    }

    fn enumerate_flow(&self, flow: EDataFlow) -> Vec<AudioDevice> {
        let default_id = self.get_default_id(flow, eConsole);
        let default_comm_id = self.get_default_id(flow, eCommunications);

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

    pub fn set_default_device(&mut self, device_id: &str, sync_communications: bool) -> bool {
        let ok = set_default_endpoint_com(device_id, sync_communications);
        if ok {
            self.refresh();
        }
        ok
    }

    /// Cycle to the next visible device in the requested direction.
    pub fn cycle_next_device(
        &mut self,
        tab: AudioTab,
        hidden_ids: &std::collections::HashSet<String>,
        sync_communications: bool,
    ) -> Option<AudioDevice> {
        self.refresh();
        let visible: Vec<&AudioDevice> = self
            .devices_for(tab)
            .iter()
            .filter(|d| !hidden_ids.contains(&d.id))
            .collect();
        if visible.is_empty() {
            return None;
        }
        let next_idx = match visible.iter().position(|d| d.is_default) {
            Some(idx) => (idx + 1) % visible.len(),
            None => 0,
        };
        let target = (*visible[next_idx]).clone();
        if self.set_default_device(&target.id, sync_communications) {
            Some(target)
        } else {
            None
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
