use crate::audio::DeviceKind;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{implement, GUID, HSTRING, IInspectable, Interface, PCWSTR};
use windows::Devices::Bluetooth::{
    BluetoothAdapter, BluetoothCacheMode, BluetoothDevice, BluetoothLEDevice,
};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationCustomPairing, DeviceInformationKind,
    DeviceInformationUpdate, DevicePairingKinds, DevicePairingProtectionLevel,
    DevicePairingRequestedEventArgs, DevicePairingResultStatus, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Devices::Radios::RadioState;
use windows::Foundation::Collections::{IIterable, IIterable_Impl, IIterator, IIterator_Impl};
use windows::Foundation::{IPropertyValue, PropertyType, TypedEventHandler};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_BT_CHANGED: u32 = 0x8000 + 28;
const SCAN_TIMEOUT: Duration = Duration::from_secs(16);
const PAIRING_PROMPT_TIMEOUT: Duration = Duration::from_secs(60);

// Classic Bluetooth + Bluetooth LE Association Endpoint (AEP) protocol filter
const BT_AQS_FILTER: &str = r#"System.Devices.Aep.ProtocolId:="{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}" OR System.Devices.Aep.ProtocolId:="{bb7bb05e-5972-42b5-94fc-76eaa7084d49}""#;

// KSCATEGORY_AUDIO ({6994AD04-93EF-11D0-A3CC-00A0C9223196})
const KSCATEGORY_AUDIO: GUID = GUID::from_u128(0x6994ad04_93ef_11d0_a3cc_00a0c9223196);
// KSPROPSETID_BtAudio ({7FA06C40-B8F6-4C7E-8556-E8C33A12E54D})
const KSPROPSETID_BTAUDIO: GUID = GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d);
const KSPROPERTY_ONESHOT_RECONNECT: u32 = 0;
const KSPROPERTY_ONESHOT_DISCONNECT: u32 = 1;
const KSPROPERTY_TYPE_GET: u32 = 1;
const IOCTL_KS_PROPERTY: u32 = 0x002F_0003;

#[implement(IIterable<HSTRING>)]
struct HStringList(Vec<HSTRING>);

#[implement(IIterator<HSTRING>)]
struct HStringIter {
    items: Vec<HSTRING>,
    index: AtomicUsize,
}

impl IIterable_Impl<HSTRING> for HStringList_Impl {
    fn First(&self) -> windows::core::Result<IIterator<HSTRING>> {
        Ok(HStringIter {
            items: self.0.clone(),
            index: AtomicUsize::new(0),
        }
        .into())
    }
}

impl IIterator_Impl<HSTRING> for HStringIter_Impl {
    fn Current(&self) -> windows::core::Result<HSTRING> {
        let idx = self.index.load(Ordering::Relaxed);
        self.items
            .get(idx)
            .cloned()
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_BOUNDS))
    }

    fn HasCurrent(&self) -> windows::core::Result<bool> {
        Ok(self.index.load(Ordering::Relaxed) < self.items.len())
    }

    fn MoveNext(&self) -> windows::core::Result<bool> {
        let next = self.index.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(next < self.items.len())
    }

    fn GetMany(&self, items: &mut [HSTRING]) -> windows::core::Result<u32> {
        let start = self.index.load(Ordering::Relaxed);
        let avail = self.items.len().saturating_sub(start);
        let count = avail.min(items.len());
        for i in 0..count {
            items[i] = self.items[start + i].clone();
        }
        self.index.store(start + count, Ordering::Relaxed);
        Ok(count as u32)
    }
}

fn hstring_iterable(keys: &[&str]) -> IIterable<HSTRING> {
    HStringList(keys.iter().map(|s| HSTRING::from(*s)).collect()).into()
}

#[repr(C)]
struct KsProperty {
    set: GUID,
    id: u32,
    flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtRadioStatus {
    Checking,
    On,
    Off,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtDeviceCategory {
    Headphones,
    Headset,
    Speaker,
    Microphone,
    Keyboard,
    Mouse,
    Gamepad,
    Phone,
    Computer,
    Wearable,
    Other,
}

impl BtDeviceCategory {
    pub fn is_audio(self) -> bool {
        matches!(
            self,
            Self::Headphones | Self::Headset | Self::Speaker | Self::Microphone
        )
    }

    pub fn audio_kind(self) -> Option<DeviceKind> {
        match self {
            Self::Headphones => Some(DeviceKind::Headphones),
            Self::Headset => Some(DeviceKind::Headset),
            Self::Speaker => Some(DeviceKind::Speaker),
            Self::Microphone => Some(DeviceKind::Microphone),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Headphones => "蓝牙耳机",
            Self::Headset => "蓝牙耳麦",
            Self::Speaker => "蓝牙音箱",
            Self::Microphone => "蓝牙麦克风",
            Self::Keyboard => "蓝牙键盘",
            Self::Mouse => "蓝牙鼠标",
            Self::Gamepad => "游戏手柄",
            Self::Phone => "手机设备",
            Self::Computer => "电脑 / 平板",
            Self::Wearable => "穿戴设备",
            Self::Other => "蓝牙设备",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtDeviceAction {
    Idle,
    Pairing,
    Connecting,
    Disconnecting,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BtPairingPrompt {
    /// Numeric comparison: confirm that the 6-digit PIN matches the remote device.
    ConfirmPinMatch {
        device_name: String,
        category: BtDeviceCategory,
        pin: String,
    },
    /// Passkey display: type the displayed digits on the Bluetooth keyboard + press Enter.
    DisplayPin {
        device_name: String,
        category: BtDeviceCategory,
        pin: String,
    },
    /// User PIN input: enter a PIN (e.g. 0000 / 1234 or remote code) to pair.
    ProvidePin {
        device_name: String,
        category: BtDeviceCategory,
    },
}

#[derive(Debug, Clone)]
pub enum PairingReply {
    Confirm,
    Pin(String),
    Cancel,
}

#[derive(Debug, Clone)]
pub struct BluetoothCandidate {
    pub id: String,
    pub name: String,
    pub address: String,
    pub is_paired: bool,
    pub is_connected: bool,
    pub can_pair: bool,
    pub is_audio: bool,
    pub is_ble: bool,
    pub category: BtDeviceCategory,
    pub rssi: Option<i32>,
    pub action: BtDeviceAction,
}

#[derive(Debug, Clone)]
pub struct BluetoothSnapshot {
    pub radio: BtRadioStatus,
    pub scanning: bool,
    pub devices: Vec<BluetoothCandidate>,
    pub pairing_prompt: Option<BtPairingPrompt>,
    pub status_message: Option<String>,
    pub error_message: Option<String>,
    pub audio_refresh_needed: bool,
}

impl Default for BluetoothSnapshot {
    fn default() -> Self {
        Self {
            radio: BtRadioStatus::Checking,
            scanning: false,
            devices: Vec::new(),
            pairing_prompt: None,
            status_message: None,
            error_message: None,
            audio_refresh_needed: false,
        }
    }
}

enum BtCommand {
    StartScan,
    StopScan,
    EnableRadio,
    PairAndConnect(String),
    Connect(String),
    Disconnect(String),
    Shutdown,
}

enum WatcherEvent {
    Added(BluetoothCandidate),
    Updated {
        id: String,
        is_paired: Option<bool>,
        is_connected: Option<bool>,
        can_pair: Option<bool>,
        rssi: Option<i32>,
    },
    Removed(String),
    EnumerationCompleted,
    Stopped,
}

struct SharedState {
    hwnd: usize,
    snapshot: BluetoothSnapshot,
}

impl SharedState {
    fn notify(&self) {
        unsafe {
            let _ = PostMessageW(HWND(self.hwnd as _), WM_APP_BT_CHANGED, WPARAM(0), LPARAM(0));
        }
    }
}

pub struct BluetoothManager {
    commands: mpsc::Sender<BtCommand>,
    shared: Arc<Mutex<SharedState>>,
    pending_reply: Arc<Mutex<Option<mpsc::Sender<PairingReply>>>>,
}

impl BluetoothManager {
    pub fn new(hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(SharedState {
            hwnd: hwnd.0 as usize,
            snapshot: BluetoothSnapshot::default(),
        }));
        let pending_reply = Arc::new(Mutex::new(None));
        let worker_shared = Arc::clone(&shared);
        let worker_reply = Arc::clone(&pending_reply);
        let _ = std::thread::Builder::new()
            .name("bluetooth-worker".into())
            .spawn(move || run_worker(rx, worker_shared, worker_reply));
        Self {
            commands: tx,
            shared,
            pending_reply,
        }
    }

    pub fn start_scan(&self) {
        let _ = self.commands.send(BtCommand::StartScan);
    }

    pub fn stop_scan(&self) {
        self.respond_pairing(PairingReply::Cancel);
        let _ = self.commands.send(BtCommand::StopScan);
    }

    pub fn enable_radio(&self) {
        let _ = self.commands.send(BtCommand::EnableRadio);
    }

    pub fn pair_and_connect(&self, id: String) {
        let _ = self.commands.send(BtCommand::PairAndConnect(id));
    }

    pub fn connect(&self, id: String) {
        let _ = self.commands.send(BtCommand::Connect(id));
    }

    pub fn disconnect(&self, id: String) {
        let _ = self.commands.send(BtCommand::Disconnect(id));
    }

    pub fn respond_pairing(&self, reply: PairingReply) {
        if let Some(tx) = self.pending_reply.lock().unwrap().take() {
            let _ = tx.send(reply);
        }
        let mut guard = self.shared.lock().unwrap();
        if guard.snapshot.pairing_prompt.take().is_some() {
            guard.notify();
        }
    }

    pub fn take_snapshot(&self) -> BluetoothSnapshot {
        let mut guard = self.shared.lock().unwrap();
        let snap = guard.snapshot.clone();
        guard.snapshot.audio_refresh_needed = false;
        snap
    }
}

impl Drop for BluetoothManager {
    fn drop(&mut self) {
        self.respond_pairing(PairingReply::Cancel);
        let _ = self.commands.send(BtCommand::Shutdown);
    }
}

struct ActiveScan {
    watcher: DeviceWatcher,
    events: mpsc::Receiver<WatcherEvent>,
    started: Instant,
    enumeration_done: bool,
}

impl ActiveScan {
    fn stop(&mut self) {
        let status = self.watcher.Status().ok();
        if matches!(
            status,
            Some(DeviceWatcherStatus::Started) | Some(DeviceWatcherStatus::EnumerationCompleted)
        ) {
            let _ = self.watcher.Stop();
        }
    }
}

impl Drop for ActiveScan {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_worker(
    commands: mpsc::Receiver<BtCommand>,
    shared: Arc<Mutex<SharedState>>,
    pending_reply: Arc<Mutex<Option<mpsc::Sender<PairingReply>>>>,
) {
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
    let mut devices: HashMap<String, BluetoothCandidate> = HashMap::new();
    let mut active_scan: Option<ActiveScan> = None;

    loop {
        let mut changed = false;
        let mut stop_scan_reason: Option<Option<String>> = None;
        if let Some(scan) = active_scan.as_mut() {
            while let Ok(ev) = scan.events.try_recv() {
                match ev {
                    WatcherEvent::Added(mut dev) => {
                        if let Some(prev) = devices.get(&dev.id) {
                            if !matches!(prev.action, BtDeviceAction::Idle) {
                                dev.action = prev.action.clone();
                            }
                        }
                        devices.insert(dev.id.clone(), dev);
                        changed = true;
                    }
                    WatcherEvent::Updated { id, is_paired, is_connected, can_pair, rssi } => {
                        if let Some(dev) = devices.get_mut(&id) {
                            if let Some(v) = is_paired {
                                dev.is_paired = v;
                            }
                            if let Some(v) = is_connected {
                                dev.is_connected = v;
                                if v && matches!(dev.action, BtDeviceAction::Connecting | BtDeviceAction::Pairing) {
                                    dev.action = BtDeviceAction::Idle;
                                } else if !v && matches!(dev.action, BtDeviceAction::Disconnecting) {
                                    dev.action = BtDeviceAction::Idle;
                                }
                            }
                            if let Some(v) = can_pair {
                                dev.can_pair = v;
                            }
                            if let Some(v) = rssi {
                                dev.rssi = Some(v);
                            }
                            changed = true;
                        }
                    }
                    WatcherEvent::Removed(id) => {
                        if let Some(dev) = devices.get(&id) {
                            if !dev.is_paired {
                                devices.remove(&id);
                                changed = true;
                            }
                        }
                    }
                    WatcherEvent::EnumerationCompleted => {
                        scan.enumeration_done = true;
                        changed = true;
                    }
                    WatcherEvent::Stopped => {
                        stop_scan_reason = Some(None);
                    }
                }
            }
            if stop_scan_reason.is_none() && scan.started.elapsed() >= SCAN_TIMEOUT {
                stop_scan_reason = Some(None);
            }
        }

        if let Some(err) = stop_scan_reason {
            if let Some(mut scan) = active_scan.take() {
                scan.stop();
            }
            publish(&shared, None, Some(false), &devices, None, err, false);
        } else if changed {
            publish(&shared, None, Some(active_scan.is_some()), &devices, None, None, false);
        }

        let cmd = if active_scan.is_some() {
            match commands.recv_timeout(Duration::from_millis(80)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match commands.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };

        let Some(cmd) = cmd else { continue };
        match cmd {
            BtCommand::Shutdown => break,
            BtCommand::StopScan => {
                if let Some(mut scan) = active_scan.take() {
                    scan.stop();
                }
                publish(&shared, None, Some(false), &devices, None, None, false);
            }
            BtCommand::EnableRadio => {
                publish(
                    &shared,
                    Some(BtRadioStatus::Checking),
                    Some(false),
                    &devices,
                    Some("正在开启蓝牙…".to_string()),
                    None,
                    false,
                );
                match set_radio_on() {
                    Ok(true) => {
                        let radio = query_radio_status();
                        if radio == BtRadioStatus::On {
                            devices.clear();
                            if let Some(mut old) = active_scan.take() {
                                old.stop();
                            }
                            match start_watcher() {
                                Ok(scan) => {
                                    active_scan = Some(scan);
                                    publish(&shared, Some(BtRadioStatus::On), Some(true), &devices, None, None, false);
                                }
                                Err(_) => {
                                    publish(
                                        &shared,
                                        Some(BtRadioStatus::On),
                                        Some(false),
                                        &devices,
                                        None,
                                        Some("启动蓝牙扫描失败".to_string()),
                                        false,
                                    );
                                }
                            }
                        } else {
                            publish(
                                &shared,
                                Some(radio),
                                Some(false),
                                &devices,
                                None,
                                Some("未能开启蓝牙，请前往系统设置打开".to_string()),
                                false,
                            );
                        }
                    }
                    _ => {
                        let radio = query_radio_status();
                        publish(
                            &shared,
                            Some(radio),
                            Some(false),
                            &devices,
                            None,
                            Some("无法自动开启蓝牙，请点击右下角打开系统设置".to_string()),
                            false,
                        );
                    }
                }
            }
            BtCommand::StartScan => {
                if let Some(mut old) = active_scan.take() {
                    old.stop();
                }
                publish(&shared, Some(BtRadioStatus::Checking), Some(true), &devices, None, None, false);
                let radio = query_radio_status();
                if radio != BtRadioStatus::On {
                    devices.clear();
                    publish(&shared, Some(radio), Some(false), &devices, None, None, false);
                    continue;
                }
                devices.retain(|_, d| !matches!(d.action, BtDeviceAction::Idle));
                match start_watcher() {
                    Ok(scan) => {
                        active_scan = Some(scan);
                        publish(&shared, Some(BtRadioStatus::On), Some(true), &devices, None, None, false);
                    }
                    Err(_) => {
                        publish(
                            &shared,
                            Some(BtRadioStatus::On),
                            Some(false),
                            &devices,
                            None,
                            Some("启动蓝牙扫描失败，请重试".to_string()),
                            false,
                        );
                    }
                }
            }
            BtCommand::PairAndConnect(id) => {
                let (addr, name, category, is_audio, is_ble) = match devices.get_mut(&id) {
                    Some(dev) => {
                        dev.action = BtDeviceAction::Pairing;
                        (dev.address.clone(), dev.name.clone(), dev.category, dev.is_audio, dev.is_ble)
                    }
                    None => continue,
                };
                publish(&shared, None, None, &devices, Some(format!("正在配对 {name}…")), None, false);

                let pair_res = pair_device(&id, &name, category, &shared, &pending_reply);
                clear_pairing_prompt(&shared, &pending_reply);

                match pair_res {
                    Ok(()) => {
                        if let Some(dev) = devices.get_mut(&id) {
                            dev.is_paired = true;
                            dev.can_pair = false;
                            dev.action = BtDeviceAction::Connecting;
                        }
                        let msg = if is_audio {
                            format!("已配对 {name}，正在连接音频…")
                        } else {
                            format!("已配对 {name}，正在连接…")
                        };
                        publish(&shared, None, None, &devices, Some(msg), None, is_audio);
                        std::thread::sleep(Duration::from_millis(650));
                        let connected = connect_paired_device(&id, &addr, is_audio, is_ble);
                        if let Some(dev) = devices.get_mut(&id) {
                            dev.is_connected = connected || query_is_connected(&id);
                            dev.action = BtDeviceAction::Idle;
                        }
                        publish(
                            &shared,
                            None,
                            None,
                            &devices,
                            Some(format!("已成功添加 {name}")),
                            None,
                            is_audio,
                        );
                    }
                    Err(msg) => {
                        if let Some(dev) = devices.get_mut(&id) {
                            dev.action = BtDeviceAction::Error(msg.clone());
                        }
                        publish(&shared, None, None, &devices, None, Some(msg), false);
                    }
                }
            }
            BtCommand::Connect(id) => {
                let (addr, name, is_audio, is_ble, category) = match devices.get_mut(&id) {
                    Some(dev) => {
                        dev.action = BtDeviceAction::Connecting;
                        (dev.address.clone(), dev.name.clone(), dev.is_audio, dev.is_ble, dev.category)
                    }
                    None => continue,
                };
                publish(&shared, None, None, &devices, Some(format!("正在连接 {name}…")), None, false);

                let ok = connect_paired_device(&id, &addr, is_audio, is_ble);
                let mut now_connected = ok;
                if !now_connected {
                    for _ in 0..4 {
                        std::thread::sleep(Duration::from_millis(350));
                        if query_is_connected(&id) {
                            now_connected = true;
                            break;
                        }
                    }
                }
                if now_connected {
                    if let Some(dev) = devices.get_mut(&id) {
                        dev.is_connected = true;
                        dev.action = BtDeviceAction::Idle;
                    }
                    publish(&shared, None, None, &devices, Some(format!("已连接 {name}")), None, is_audio);
                } else {
                    let err = match category {
                        BtDeviceCategory::Mouse | BtDeviceCategory::Keyboard => {
                            "请移动鼠标或按键盘任意键唤醒回连".to_string()
                        }
                        BtDeviceCategory::Gamepad => "请按下手柄电源键唤醒并回连".to_string(),
                        _ => "连接失败，请确认设备已开机并靠近电脑".to_string(),
                    };
                    if let Some(dev) = devices.get_mut(&id) {
                        dev.action = BtDeviceAction::Error(err.clone());
                    }
                    publish(&shared, None, None, &devices, None, Some(err), false);
                }
            }
            BtCommand::Disconnect(id) => {
                let (addr, name, is_audio) = match devices.get_mut(&id) {
                    Some(dev) => {
                        dev.action = BtDeviceAction::Disconnecting;
                        (dev.address.clone(), dev.name.clone(), dev.is_audio)
                    }
                    None => continue,
                };
                publish(&shared, None, None, &devices, Some(format!("正在断开 {name}…")), None, false);

                let ok = is_audio && trigger_bt_audio_oneshot(&addr, false);
                std::thread::sleep(Duration::from_millis(350));
                let still_connected = query_is_connected(&id);
                if ok || !still_connected {
                    if let Some(dev) = devices.get_mut(&id) {
                        dev.is_connected = still_connected;
                        dev.action = BtDeviceAction::Idle;
                    }
                    publish(&shared, None, None, &devices, Some(format!("已断开 {name}")), None, is_audio);
                } else {
                    let err = "断开失败，可在系统蓝牙设置中管理".to_string();
                    if let Some(dev) = devices.get_mut(&id) {
                        dev.action = BtDeviceAction::Error(err.clone());
                    }
                    publish(&shared, None, None, &devices, None, Some(err), false);
                }
            }
        }
    }

    clear_pairing_prompt(&shared, &pending_reply);
    drop(active_scan);
    if com_ok {
        unsafe { CoUninitialize() };
    }
}

fn clear_pairing_prompt(
    shared: &Arc<Mutex<SharedState>>,
    pending_reply: &Arc<Mutex<Option<mpsc::Sender<PairingReply>>>>,
) {
    let _ = pending_reply.lock().unwrap().take();
    let mut guard = shared.lock().unwrap();
    if guard.snapshot.pairing_prompt.take().is_some() {
        guard.notify();
    }
}

fn set_pairing_prompt(shared: &Arc<Mutex<SharedState>>, prompt: BtPairingPrompt) {
    let mut guard = shared.lock().unwrap();
    guard.snapshot.pairing_prompt = Some(prompt);
    guard.snapshot.error_message = None;
    guard.notify();
}

fn publish(
    shared: &Arc<Mutex<SharedState>>,
    radio: Option<BtRadioStatus>,
    scanning: Option<bool>,
    devices: &HashMap<String, BluetoothCandidate>,
    status_message: Option<String>,
    error_message: Option<String>,
    audio_refresh_needed: bool,
) {
    let mut list: Vec<BluetoothCandidate> = devices.values().cloned().collect();
    sort_candidates(&mut list);
    let mut guard = shared.lock().unwrap();
    if let Some(r) = radio {
        guard.snapshot.radio = r;
    }
    if let Some(s) = scanning {
        guard.snapshot.scanning = s;
    }
    guard.snapshot.devices = list;
    if status_message.is_some() || error_message.is_some() {
        guard.snapshot.status_message = status_message;
        guard.snapshot.error_message = error_message;
    } else if guard.snapshot.scanning {
        guard.snapshot.error_message = None;
    }
    guard.snapshot.audio_refresh_needed |= audio_refresh_needed;
    guard.notify();
}

fn sort_candidates(list: &mut [BluetoothCandidate]) {
    list.sort_by(|a, b| {
        let rank = |d: &BluetoothCandidate| -> u8 {
            if d.is_paired && !d.is_connected {
                if d.is_audio { 0 } else { 1 }
            } else if !d.is_paired {
                if d.is_audio { 2 } else { 3 }
            } else if d.is_audio {
                4
            } else {
                5
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| b.rssi.unwrap_or(-120).cmp(&a.rssi.unwrap_or(-120)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn query_radio_status() -> BtRadioStatus {
    let Ok(op) = BluetoothAdapter::GetDefaultAsync() else {
        return BtRadioStatus::Unavailable;
    };
    let Ok(adapter) = op.get() else {
        return BtRadioStatus::Unavailable;
    };
    let Ok(radio_op) = adapter.GetRadioAsync() else {
        return BtRadioStatus::Unavailable;
    };
    let Ok(radio) = radio_op.get() else {
        return BtRadioStatus::Unavailable;
    };
    match radio.State() {
        Ok(RadioState::On) => BtRadioStatus::On,
        Ok(RadioState::Off) | Ok(RadioState::Disabled) => BtRadioStatus::Off,
        _ => BtRadioStatus::Unavailable,
    }
}

fn set_radio_on() -> windows::core::Result<bool> {
    let adapter = BluetoothAdapter::GetDefaultAsync()?.get()?;
    let radio = adapter.GetRadioAsync()?.get()?;
    let _ = radio.SetStateAsync(RadioState::On)?.get()?;
    Ok(radio.State()? == RadioState::On)
}

fn start_watcher() -> windows::core::Result<ActiveScan> {
    let iterable = hstring_iterable(&[
        "System.Devices.Aep.IsPaired",
        "System.Devices.Aep.IsConnected",
        "System.Devices.Aep.CanPair",
        "System.Devices.Aep.DeviceAddress",
        "System.Devices.Aep.SignalStrength",
        "System.Devices.Aep.Category",
        "System.Devices.Aep.Bluetooth.Le.IsConnectable",
    ]);
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(BT_AQS_FILTER),
        &iterable,
        DeviceInformationKind::AssociationEndpoint,
    )?;

    let (tx, rx) = mpsc::channel();
    {
        let tx = tx.clone();
        watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
            if let Some(info) = info.as_ref() {
                if let Some(candidate) = parse_device_info(info) {
                    let _ = tx.send(WatcherEvent::Added(candidate));
                }
            }
            Ok(())
        }))?;
    }
    {
        let tx = tx.clone();
        watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
            if let Some(upd) = upd.as_ref() {
                if let Ok(id) = upd.Id() {
                    let props = upd.Properties().ok();
                    let is_paired = props.as_ref().and_then(|p| read_prop_bool(p, "System.Devices.Aep.IsPaired"));
                    let is_connected = props.as_ref().and_then(|p| read_prop_bool(p, "System.Devices.Aep.IsConnected"));
                    let can_pair = props.as_ref().and_then(|p| read_prop_bool(p, "System.Devices.Aep.CanPair"));
                    let rssi = props.as_ref().and_then(|p| read_prop_i32(p, "System.Devices.Aep.SignalStrength"));
                    if is_paired.is_some() || is_connected.is_some() || can_pair.is_some() || rssi.is_some() {
                        let _ = tx.send(WatcherEvent::Updated {
                            id: id.to_string(),
                            is_paired,
                            is_connected,
                            can_pair,
                            rssi,
                        });
                    }
                }
            }
            Ok(())
        }))?;
    }
    {
        let tx = tx.clone();
        watcher.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, upd| {
            if let Some(upd) = upd.as_ref() {
                if let Ok(id) = upd.Id() {
                    let _ = tx.send(WatcherEvent::Removed(id.to_string()));
                }
            }
            Ok(())
        }))?;
    }
    {
        let tx = tx.clone();
        watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
            let _ = tx.send(WatcherEvent::EnumerationCompleted);
            Ok(())
        }))?;
    }
    {
        let tx = tx.clone();
        watcher.Stopped(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
            let _ = tx.send(WatcherEvent::Stopped);
            Ok(())
        }))?;
    }

    watcher.Start()?;
    Ok(ActiveScan {
        watcher,
        events: rx,
        started: Instant::now(),
        enumeration_done: false,
    })
}

fn parse_device_info(info: &DeviceInformation) -> Option<BluetoothCandidate> {
    let id = info.Id().ok()?.to_string();
    let name = info.Name().ok()?.to_string().trim().to_string();
    if name.is_empty() {
        return None;
    }
    let props = info.Properties().ok()?;
    let pairing = info.Pairing().ok();
    let is_paired = read_prop_bool(&props, "System.Devices.Aep.IsPaired")
        .or_else(|| pairing.as_ref().and_then(|p| p.IsPaired().ok()))
        .unwrap_or(false);
    let can_pair = read_prop_bool(&props, "System.Devices.Aep.CanPair")
        .or_else(|| pairing.as_ref().and_then(|p| p.CanPair().ok()))
        .unwrap_or(false);
    let is_connected = read_prop_bool(&props, "System.Devices.Aep.IsConnected").unwrap_or(false);
    let is_ble = id.to_ascii_lowercase().contains("bluetoothle");
    let ble_connectable = read_prop_bool(&props, "System.Devices.Aep.Bluetooth.Le.IsConnectable");

    if !is_paired {
        if !can_pair || ble_connectable == Some(false) {
            return None;
        }
        if looks_like_raw_mac(&name) {
            return None;
        }
    }

    let address = read_prop_string(&props, "System.Devices.Aep.DeviceAddress").unwrap_or_default();
    let rssi = read_prop_i32(&props, "System.Devices.Aep.SignalStrength");
    let categories = read_prop_string_list(&props, "System.Devices.Aep.Category");
    let category = classify_bt_category(&name, &categories);

    Some(BluetoothCandidate {
        id,
        name,
        address,
        is_paired,
        is_connected,
        can_pair,
        is_audio: category.is_audio(),
        is_ble,
        category,
        rssi,
        action: BtDeviceAction::Idle,
    })
}

fn looks_like_raw_mac(name: &str) -> bool {
    let s = name.trim();
    if s.len() != 17 {
        return false;
    }
    s.bytes().enumerate().all(|(i, b)| {
        if i % 3 == 2 {
            b == b':' || b == b'-'
        } else {
            b.is_ascii_hexdigit()
        }
    })
}

fn classify_bt_category(name: &str, categories: &[String]) -> BtDeviceCategory {
    let cats = categories.join(" ").to_lowercase();
    let low = name.to_lowercase();

    // 1. Audio peripherals
    if cats.contains("microphone") || low.contains("mic") || low.contains("麦克风") {
        return BtDeviceCategory::Microphone;
    }
    if cats.contains("headset") || low.contains("headset") || low.contains("耳麦") {
        return BtDeviceCategory::Headset;
    }
    if cats.contains("headphone")
        || cats.contains("earbud")
        || low.contains("airpods")
        || low.contains("buds")
        || low.contains("headphone")
        || low.contains("earphone")
        || low.contains("freebuds")
        || low.contains("enco")
        || low.contains("w820")
        || low.contains("wh-")
        || low.contains("wf-")
        || low.contains("耳机")
        || low.contains("pods")
    {
        return BtDeviceCategory::Headphones;
    }
    if cats.contains("speaker")
        || cats.contains("audio")
        || cats.contains("multimedia")
        || low.contains("speaker")
        || low.contains("soundbar")
        || low.contains("edifier")
        || low.contains("jbl")
        || low.contains("bose")
        || low.contains("marshall")
        || low.contains("beats")
        || low.contains("sennheiser")
        || low.contains("audio")
        || low.contains("音箱")
        || low.contains("音响")
        || low.contains("扬声器")
    {
        return BtDeviceCategory::Speaker;
    }

    // 2. Input & gaming peripherals (Keyboard / Mouse / Gamepad)
    if cats.contains("keyboard")
        || low.contains("keyboard")
        || low.contains("keychron")
        || low.contains("hhkb")
        || low.contains("mx keys")
        || low.contains("k380")
        || low.contains("k580")
        || low.contains("nuphy")
        || low.contains("leopold")
        || low.contains("filco")
        || low.contains("键盘")
    {
        return BtDeviceCategory::Keyboard;
    }
    if cats.contains("mouse")
        || cats.contains("pointing")
        || low.contains("mouse")
        || low.contains("mx master")
        || low.contains("mx anywhere")
        || low.contains("mx vertical")
        || low.contains("viper")
        || low.contains("deathadder")
        || low.contains("superlight")
        || low.contains("trackpad")
        || low.contains("鼠标")
    {
        return BtDeviceCategory::Mouse;
    }
    if cats.contains("gaming")
        || cats.contains("gamepad")
        || cats.contains("controller")
        || low.contains("xbox")
        || low.contains("dualsense")
        || low.contains("dualshock")
        || low.contains("wireless controller")
        || low.contains("pro controller")
        || low.contains("joy-con")
        || low.contains("8bitdo")
        || low.contains("gamepad")
        || low.contains("手柄")
    {
        return BtDeviceCategory::Gamepad;
    }

    // 3. Phones, computers/tablets & wearables
    if cats.contains("phone")
        || low.contains("iphone")
        || low.contains("galaxy s")
        || low.contains("galaxy z")
        || low.contains("pixel")
        || low.contains("xiaomi")
        || low.contains("redmi")
        || low.contains("huawei")
        || low.contains("mate ")
        || low.contains("oppo")
        || low.contains("vivo")
        || low.contains("oneplus")
        || low.contains("honor")
        || low.contains("手机")
    {
        return BtDeviceCategory::Phone;
    }
    if cats.contains("watch")
        || cats.contains("wearable")
        || low.contains("watch")
        || low.contains("mi band")
        || low.contains("smart band")
        || low.contains("手表")
        || low.contains("手环")
    {
        return BtDeviceCategory::Wearable;
    }
    if cats.contains("computer")
        || cats.contains("tablet")
        || cats.contains("laptop")
        || low.contains("macbook")
        || low.contains("ipad")
        || low.contains("surface")
        || low.contains("thinkpad")
        || low.contains("desktop-")
        || low.contains("laptop-")
        || low.contains("平板")
        || low.contains("电脑")
    {
        return BtDeviceCategory::Computer;
    }

    BtDeviceCategory::Other
}

fn read_prop_bool(
    props: &windows::Foundation::Collections::IMapView<HSTRING, IInspectable>,
    key: &str,
) -> Option<bool> {
    let val = props.Lookup(&HSTRING::from(key)).ok()?;
    let pv: IPropertyValue = val.cast().ok()?;
    if pv.Type().ok()? == PropertyType::Boolean {
        pv.GetBoolean().ok()
    } else {
        None
    }
}

fn read_prop_i32(
    props: &windows::Foundation::Collections::IMapView<HSTRING, IInspectable>,
    key: &str,
) -> Option<i32> {
    let val = props.Lookup(&HSTRING::from(key)).ok()?;
    let pv: IPropertyValue = val.cast().ok()?;
    match pv.Type().ok()? {
        PropertyType::Int32 => pv.GetInt32().ok(),
        PropertyType::Int16 => pv.GetInt16().ok().map(i32::from),
        PropertyType::UInt32 => pv.GetUInt32().ok().map(|v| v as i32),
        _ => None,
    }
}

fn read_prop_string(
    props: &windows::Foundation::Collections::IMapView<HSTRING, IInspectable>,
    key: &str,
) -> Option<String> {
    let val = props.Lookup(&HSTRING::from(key)).ok()?;
    let pv: IPropertyValue = val.cast().ok()?;
    if pv.Type().ok()? == PropertyType::String {
        pv.GetString().ok().map(|s| s.to_string())
    } else {
        None
    }
}

fn read_prop_string_list(
    props: &windows::Foundation::Collections::IMapView<HSTRING, IInspectable>,
    key: &str,
) -> Vec<String> {
    let Ok(val) = props.Lookup(&HSTRING::from(key)) else {
        return Vec::new();
    };
    let Ok(pv) = val.cast::<IPropertyValue>() else {
        return Vec::new();
    };
    if pv.Type().ok() != Some(PropertyType::StringArray) {
        return Vec::new();
    }
    let mut arr = windows::core::Array::<HSTRING>::new();
    if pv.GetStringArray(&mut arr).is_ok() {
        arr.iter().map(|s| s.to_string()).collect()
    } else {
        Vec::new()
    }
}

fn pair_device(
    id: &str,
    device_name: &str,
    category: BtDeviceCategory,
    shared: &Arc<Mutex<SharedState>>,
    pending_reply: &Arc<Mutex<Option<mpsc::Sender<PairingReply>>>>,
) -> Result<(), String> {
    let info = DeviceInformation::CreateFromIdAsync(&HSTRING::from(id))
        .and_then(|op| op.get())
        .map_err(|_| "无法读取该蓝牙设备信息".to_string())?;
    let pairing = info.Pairing().map_err(|_| "该设备不支持配对".to_string())?;
    if pairing.IsPaired().unwrap_or(false) {
        return Ok(());
    }

    if let Ok(custom) = pairing.Custom() {
        let shared_cb = Arc::clone(shared);
        let reply_cb = Arc::clone(pending_reply);
        let name_cb = device_name.to_string();

        let token = custom.PairingRequested(&TypedEventHandler::<
            DeviceInformationCustomPairing,
            DevicePairingRequestedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            match args.PairingKind() {
                Ok(DevicePairingKinds::ConfirmOnly) => {
                    let _ = args.Accept();
                }
                Ok(DevicePairingKinds::DisplayPin) => {
                    let pin = args.Pin().map(|s| s.to_string()).unwrap_or_default();
                    set_pairing_prompt(
                        &shared_cb,
                        BtPairingPrompt::DisplayPin {
                            device_name: name_cb.clone(),
                            category,
                            pin,
                        },
                    );
                    let _ = args.Accept();
                }
                Ok(DevicePairingKinds::ConfirmPinMatch) => {
                    let pin = args.Pin().map(|s| s.to_string()).unwrap_or_default();
                    let deferral = args.GetDeferral().ok();
                    let (tx, rx) = mpsc::channel();
                    *reply_cb.lock().unwrap() = Some(tx);
                    set_pairing_prompt(
                        &shared_cb,
                        BtPairingPrompt::ConfirmPinMatch {
                            device_name: name_cb.clone(),
                            category,
                            pin,
                        },
                    );
                    if let Ok(PairingReply::Confirm) = rx.recv_timeout(PAIRING_PROMPT_TIMEOUT) {
                        let _ = args.Accept();
                    }
                    if let Some(d) = deferral {
                        let _ = d.Complete();
                    }
                }
                Ok(DevicePairingKinds::ProvidePin) => {
                    let deferral = args.GetDeferral().ok();
                    let (tx, rx) = mpsc::channel();
                    *reply_cb.lock().unwrap() = Some(tx);
                    set_pairing_prompt(
                        &shared_cb,
                        BtPairingPrompt::ProvidePin {
                            device_name: name_cb.clone(),
                            category,
                        },
                    );
                    if let Ok(PairingReply::Pin(pin)) = rx.recv_timeout(PAIRING_PROMPT_TIMEOUT) {
                        if !pin.is_empty() {
                            let _ = args.AcceptWithPin(&HSTRING::from(pin));
                        }
                    }
                    if let Some(d) = deferral {
                        let _ = d.Complete();
                    }
                }
                _ => {}
            }
            Ok(())
        }));

        let supported_kinds = DevicePairingKinds::ConfirmOnly
            | DevicePairingKinds::DisplayPin
            | DevicePairingKinds::ConfirmPinMatch
            | DevicePairingKinds::ProvidePin;
        let res = custom
            .PairWithProtectionLevelAsync(supported_kinds, DevicePairingProtectionLevel::Default)
            .and_then(|op| op.get());
        if let Ok(tok) = token {
            let _ = custom.RemovePairingRequested(tok);
        }
        if let Ok(result) = res {
            match result.Status() {
                Ok(DevicePairingResultStatus::Paired) | Ok(DevicePairingResultStatus::AlreadyPaired) => {
                    return Ok(());
                }
                Ok(DevicePairingResultStatus::AuthenticationTimeout) => {
                    return Err("配对超时，请确认设备处于配对模式".to_string());
                }
                Ok(DevicePairingResultStatus::RejectedByHandler) => {
                    return Err("已取消配对".to_string());
                }
                Ok(DevicePairingResultStatus::AuthenticationFailure)
                | Ok(DevicePairingResultStatus::InvalidCeremonyData) => {
                    return Err("配对码校验失败，请重试".to_string());
                }
                _ => {}
            }
        }
    }

    // Fallback to standard Windows pairing
    let result = pairing
        .PairAsync()
        .and_then(|op| op.get())
        .map_err(|_| "配对请求失败，请确认设备已进入配对模式".to_string())?;
    match result.Status() {
        Ok(DevicePairingResultStatus::Paired) | Ok(DevicePairingResultStatus::AlreadyPaired) => Ok(()),
        Ok(DevicePairingResultStatus::AuthenticationTimeout) => {
            Err("配对超时，请确认设备处于配对模式".to_string())
        }
        Ok(DevicePairingResultStatus::RejectedByHandler) => Err("已取消配对".to_string()),
        _ => Err("配对失败，请确认设备已进入配对模式后重试".to_string()),
    }
}

fn query_is_connected(id: &str) -> bool {
    let iterable = hstring_iterable(&["System.Devices.Aep.IsConnected"]);
    DeviceInformation::CreateFromIdAsyncAdditionalProperties(&HSTRING::from(id), &iterable)
        .and_then(|op| op.get())
        .ok()
        .and_then(|info| info.Properties().ok())
        .and_then(|p| read_prop_bool(&p, "System.Devices.Aep.IsConnected"))
        .unwrap_or(false)
}

fn connect_paired_device(id: &str, address: &str, is_audio: bool, is_ble: bool) -> bool {
    // 1. Audio devices: native Windows Bluetooth Audio one-shot reconnect (A2DP / HFP)
    if is_audio && trigger_bt_audio_oneshot(address, true) {
        return true;
    }

    // 2. BLE peripherals (mice, keyboards, wearables): wake GATT session
    if is_ble {
        if let Ok(le) = BluetoothLEDevice::FromIdAsync(&HSTRING::from(id)).and_then(|op| op.get()) {
            let _ = le
                .GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
                .and_then(|op| op.get());
            if query_is_connected(id) {
                return true;
            }
        }
    }

    // 3. Classic Bluetooth fallback: wake ACL link via uncached RFCOMM service discovery
    if let Ok(dev) = BluetoothDevice::FromIdAsync(&HSTRING::from(id)).and_then(|op| op.get()) {
        if let Ok(services) = dev
            .GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)
            .and_then(|op| op.get())
        {
            if services.Services().map(|s| s.Size().unwrap_or(0) > 0).unwrap_or(false) {
                if is_audio {
                    let _ = trigger_bt_audio_oneshot(address, true);
                }
                return query_is_connected(id);
            }
        }
    }
    query_is_connected(id)
}

fn normalize_mac(address: &str) -> String {
    address
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn trigger_bt_audio_oneshot(address: &str, connect: bool) -> bool {
    let mac = normalize_mac(address);
    if mac.len() != 12 {
        return false;
    }

    unsafe {
        let Ok(dev_info) = SetupDiGetClassDevsW(
            Some(&KSCATEGORY_AUDIO),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return false;
        };
        if dev_info.is_invalid() {
            return false;
        }

        let mut triggered = false;
        let mut index = 0u32;
        loop {
            let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(
                dev_info,
                None,
                &KSCATEGORY_AUDIO,
                index,
                &mut iface_data,
            )
            .is_err()
            {
                break;
            }
            index += 1;

            let mut required = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                None,
                0,
                Some(&mut required),
                None,
            );
            if required == 0 {
                continue;
            }
            let mut buf = vec![0u8; required as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                Some(detail),
                required,
                None,
                None,
            )
            .is_err()
            {
                continue;
            }
            let path_ptr = (*detail).DevicePath.as_ptr();
            let mut len = 0usize;
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, len));
            let lower = path.to_ascii_lowercase();
            if !lower.contains("bth") || !lower.contains(&mac) {
                continue;
            }

            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = CreateFileW(
                PCWSTR(wide.as_ptr()),
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                HANDLE::default(),
            );
            if let Ok(handle) = handle {
                if handle != INVALID_HANDLE_VALUE {
                    let prop = KsProperty {
                        set: KSPROPSETID_BTAUDIO,
                        id: if connect {
                            KSPROPERTY_ONESHOT_RECONNECT
                        } else {
                            KSPROPERTY_ONESHOT_DISCONNECT
                        },
                        flags: KSPROPERTY_TYPE_GET,
                    };
                    let mut returned = 0u32;
                    if DeviceIoControl(
                        handle,
                        IOCTL_KS_PROPERTY,
                        Some((&prop as *const KsProperty).cast::<c_void>()),
                        size_of::<KsProperty>() as u32,
                        None,
                        0,
                        Some(&mut returned),
                        None,
                    )
                    .is_ok()
                    {
                        triggered = true;
                    }
                    let _ = CloseHandle(handle);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(dev_info);
        triggered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_and_sorts_bluetooth_candidates() {
        assert_eq!(
            classify_bt_category("EDIFIER W820NB 双金标版", &[]),
            BtDeviceCategory::Headphones
        );
        assert_eq!(
            classify_bt_category("JBL Flip 6", &["Audio.Speaker".to_string()]),
            BtDeviceCategory::Speaker
        );
        assert_eq!(
            classify_bt_category("Logitech MX Master 3S", &[]),
            BtDeviceCategory::Mouse
        );
        assert_eq!(
            classify_bt_category("Keychron K3 Pro", &[]),
            BtDeviceCategory::Keyboard
        );
        assert_eq!(
            classify_bt_category("Xbox Wireless Controller", &[]),
            BtDeviceCategory::Gamepad
        );
        assert_eq!(
            classify_bt_category("iPhone 16 Pro", &[]),
            BtDeviceCategory::Phone
        );
        assert_eq!(
            classify_bt_category("Apple Watch Ultra", &[]),
            BtDeviceCategory::Wearable
        );
        assert_eq!(
            classify_bt_category("iPad Pro", &[]),
            BtDeviceCategory::Computer
        );
        assert!(looks_like_raw_mac("64:68:76:46:40:9C"));
        assert!(!looks_like_raw_mac("EDIFIER W820NB"));
        assert_eq!(normalize_mac("64:68:76:46:40:9C"), "64687646409c");

        let mut list = vec![
            BluetoothCandidate {
                id: "c".into(),
                name: "Connected Buds".into(),
                address: String::new(),
                is_paired: true,
                is_connected: true,
                can_pair: false,
                is_audio: true,
                is_ble: false,
                category: BtDeviceCategory::Headphones,
                rssi: Some(-40),
                action: BtDeviceAction::Idle,
            },
            BluetoothCandidate {
                id: "b".into(),
                name: "Nearby Keyboard".into(),
                address: String::new(),
                is_paired: false,
                is_connected: false,
                can_pair: true,
                is_audio: false,
                is_ble: true,
                category: BtDeviceCategory::Keyboard,
                rssi: Some(-55),
                action: BtDeviceAction::Idle,
            },
            BluetoothCandidate {
                id: "a".into(),
                name: "Paired Headphones".into(),
                address: String::new(),
                is_paired: true,
                is_connected: false,
                can_pair: false,
                is_audio: true,
                is_ble: false,
                category: BtDeviceCategory::Headphones,
                rssi: None,
                action: BtDeviceAction::Idle,
            },
        ];
        sort_candidates(&mut list);
        assert_eq!(list[0].id, "a");
        assert_eq!(list[1].id, "b");
        assert_eq!(list[2].id, "c");
    }
}
