use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HMONITOR, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_FRAME: u32 = 0x8000 + 23;

#[derive(Default)]
pub struct FrameClock {
    worker: Option<FrameWorker>,
    monitor: Option<HMONITOR>,
    generation: usize,
}

struct FrameWorker {
    commands: mpsc::Sender<Option<Display>>,
    pending: Arc<AtomicBool>,
}

struct Display {
    monitor: usize,
    generation: usize,
}

impl FrameClock {
    pub fn start(&mut self, hwnd: HWND) -> bool {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if self.monitor == Some(monitor) {
            return true;
        }

        let worker = match &self.worker {
            Some(worker) => worker,
            None => {
                let Some(worker) = FrameWorker::new(hwnd) else {
                    return false;
                };
                self.worker.insert(worker)
            }
        };
        self.generation = self.generation.wrapping_add(1);
        self.monitor = Some(monitor);
        if worker.commands.send(Some(Display {
            monitor: monitor.0 as usize,
            generation: self.generation,
        })).is_err() {
            self.worker = None;
            self.monitor = None;
            return false;
        }
        true
    }

    pub fn is_running(&self) -> bool {
        self.monitor.is_some()
    }

    pub fn stop(&mut self) {
        if self.monitor.take().is_some() {
            if let Some(worker) = &self.worker {
                let _ = worker.commands.send(None);
            }
        }
    }

    pub fn accept(&self, generation: usize) -> bool {
        if let Some(worker) = &self.worker {
            worker.pending.store(false, Ordering::Release);
        }
        self.monitor.is_some() && self.generation == generation
    }
}

impl FrameWorker {
    fn new(hwnd: HWND) -> Option<Self> {
        let (commands, receiver) = mpsc::channel();
        let window = hwnd.0 as usize;
        let pending = Arc::new(AtomicBool::new(false));
        let pending_frame = pending.clone();
        std::thread::Builder::new()
            .name("display-frames".into())
            .spawn(move || run_worker(window, receiver, pending_frame))
            .ok()?;
        Some(Self { commands, pending })
    }
}

fn run_worker(window: usize, commands: mpsc::Receiver<Option<Display>>, pending: Arc<AtomicBool>) {
    let mut active: Option<(FrameSource, usize)> = None;
    loop {
        let command = if let Some((source, generation)) = &mut active {
            source.wait();
            match commands.try_recv() {
                Ok(command) => command,
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {
                    // Keep at most one frame request queued when painting falls behind.
                    if !pending.swap(true, Ordering::AcqRel) {
                        let result = unsafe {
                            PostMessageW(HWND(window as _), WM_APP_FRAME, WPARAM(*generation), LPARAM(0))
                        };
                        if result.is_err() {
                            pending.store(false, Ordering::Release);
                        }
                    }
                    continue;
                }
            }
        } else {
            let Ok(command) = commands.recv() else { return };
            command
        };
        active = command.map(|display| {
            let monitor = HMONITOR(display.monitor as _);
            (FrameSource::new(monitor), display.generation)
        });
    }
}

struct FrameSource {
    output: Option<IDXGIOutput>,
    period: Duration,
    last_frame: Instant,
}

impl FrameSource {
    fn new(monitor: HMONITOR) -> Self {
        Self {
            output: dxgi_output(monitor),
            period: Duration::from_secs_f64(1.0 / f64::from(refresh_hz(monitor))),
            last_frame: Instant::now(),
        }
    }

    fn wait(&mut self) {
        if let Some(output) = &self.output {
            if unsafe { output.WaitForVBlank() }.is_err() {
                self.output = None;
            }
        }
        // Occluded or disconnected outputs can return immediately rather than wait.
        let elapsed = self.last_frame.elapsed();
        if self.output.is_none() || elapsed < self.period / 2 {
            std::thread::sleep(self.period.saturating_sub(elapsed));
        }
        self.last_frame = Instant::now();
    }
}

fn dxgi_output(monitor: HMONITOR) -> Option<IDXGIOutput> {
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        for index in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(index) else { break };
            for output_index in 0.. {
                let Ok(output) = adapter.EnumOutputs(output_index) else { break };
                if output.GetDesc().is_ok_and(|desc| desc.Monitor == monitor) {
                    return Some(output);
                }
            }
        }
    }
    None
}

fn refresh_hz(monitor: HMONITOR) -> u32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW::default();
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    unsafe {
        if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool()
            && EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool()
            && mode.dmDisplayFrequency > 1
        {
            return mode.dmDisplayFrequency;
        }
    }
    60
}
