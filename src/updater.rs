use serde::Deserialize;
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE,
    BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, PostMessageW, IDCANCEL, IDOK, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_OKCANCEL,
    MB_SETFOREGROUND,
};

pub const AUTHOR: &str = env!("CARGO_PKG_AUTHORS");
pub const PROJECT_URL: &str = env!("CARGO_PKG_REPOSITORY");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const WM_UPDATE_READY: u32 = 0x8000 + 26;
pub const X64_ASSET: &str = "QuickAudioSwitcher-windows-x64.exe";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_DOWNLOAD: usize = 32 * 1024 * 1024;

type UpdateResult<T> = Result<T, &'static str>;

#[derive(Clone)]
pub struct Update {
    pub tag: String,
    pub notes: String,
    pub(crate) size: usize,
    pub(crate) sha256: String,
}

#[derive(Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    Downloading(Update),
    Downloaded(Update, PathBuf),
    PreparingInstall,
    InstallReady,
    InstallFailed(Update, PathBuf, &'static str),
    CheckFailed(&'static str),
    DownloadFailed(Update, &'static str),
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Self::Idle => "尚未检查更新".into(),
            Self::Checking => "正在检查 GitHub Releases…".into(),
            Self::Current => "当前已是最新正式版".into(),
            Self::Available(update) => format!("发现新版本 {}", update.tag),
            Self::Downloading(update) => format!("正在下载 {}…", update.tag),
            Self::Downloaded(update, _) => format!("{} 已下载并通过 SHA-256 校验", update.tag),
            Self::PreparingInstall => "正在校验并准备安装…".into(),
            Self::InstallReady => "正在重启以安装更新…".into(),
            Self::InstallFailed(_, _, reason) => (*reason).into(),
            Self::CheckFailed(message) | Self::DownloadFailed(_, message) => (*message).into(),
        }
    }

    pub fn can_download(&self) -> bool {
        matches!(self, Self::Available(_) | Self::DownloadFailed(_, _))
    }

    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_) | Self::PreparingInstall | Self::InstallReady)
    }

    pub fn install_package(&self) -> Option<(&Update, &Path)> {
        match self {
            Self::Downloaded(update, path) | Self::InstallFailed(update, path, _) => Some((update, path)),
            _ => None,
        }
    }

    pub fn update_info(&self) -> Option<&Update> {
        match self {
            Self::Available(update)
            | Self::Downloading(update)
            | Self::Downloaded(update, _)
            | Self::DownloadFailed(update, _)
            | Self::InstallFailed(update, _, _) => Some(update),
            _ => None,
        }
    }
}

enum ResultMessage {
    Checked(UpdateResult<Option<(Update, Option<PathBuf>)>>),
    Downloaded(UpdateResult<PathBuf>),
    Prepared(Update, PathBuf, UpdateResult<()>),
}

#[derive(Default)]
pub struct Updater {
    receiver: Option<Receiver<ResultMessage>>,
    last_check: Option<Instant>,
}

impl Updater {
    fn start(&mut self, hwnd: HWND, operation: impl FnOnce() -> ResultMessage + Send + 'static) -> bool {
        if self.receiver.is_some() { return false; }
        let (sender, receiver) = mpsc::channel();
        let window = hwnd.0 as usize;
        if std::thread::Builder::new().name("github-update".into()).spawn(move || {
            if sender.send(operation()).is_ok() {
                unsafe { let _ = PostMessageW(HWND(window as *mut c_void), WM_UPDATE_READY, WPARAM(0), LPARAM(0)); }
            }
        }).is_err() {
            return false;
        }
        self.receiver = Some(receiver);
        true
    }

    pub fn check(&mut self, hwnd: HWND, status: &mut Status, manual: bool) -> bool {
        if self.receiver.is_some() || (!manual && self.last_check.is_some_and(|last| last.elapsed() < CHECK_INTERVAL)) {
            return false;
        }
        self.last_check = Some(Instant::now());
        *status = if self.start(hwnd, || ResultMessage::Checked(check_release().map(|update| {
            update.map(|update| {
                let cached = cached_package(&update);
                (update, cached)
            })
        }))) {
            Status::Checking
        } else { Status::CheckFailed("无法启动更新检查") };
        true
    }

    pub fn download(&mut self, hwnd: HWND, status: &mut Status) -> bool {
        let update = match status {
            Status::Available(update) | Status::DownloadFailed(update, _) => update.clone(),
            _ => return false,
        };
        let job = update.clone();
        *status = if self.start(hwnd, move || ResultMessage::Downloaded(download_release(&job))) {
            Status::Downloading(update)
        } else { Status::DownloadFailed(update, "无法启动下载") };
        true
    }

    pub fn finish(&mut self, hwnd: HWND, status: &mut Status, auto_download: bool) -> bool {
        let Some(result) = self.receiver.as_ref().and_then(|receiver| receiver.try_recv().ok()) else { return false; };
        self.receiver = None;
        *status = match result {
            ResultMessage::Prepared(_, _, Ok(())) => Status::InstallReady,
            ResultMessage::Prepared(update, path, Err(reason)) => Status::InstallFailed(update, path, reason),
            ResultMessage::Checked(Ok(Some((update, Some(path))))) => Status::Downloaded(update, path),
            ResultMessage::Checked(Ok(Some((update, None)))) => Status::Available(update),
            ResultMessage::Checked(Ok(None)) => Status::Current,
            ResultMessage::Checked(Err(message)) => Status::CheckFailed(message),
            ResultMessage::Downloaded(result) => {
                let Status::Downloading(update) = status else { return false; };
                match result {
                    Ok(path) => Status::Downloaded(update.clone(), path),
                    Err(message) => Status::DownloadFailed(update.clone(), message),
                }
            }
        };
        if auto_download && matches!(status, Status::Available(_)) {
            self.download(hwnd, status);
        }
        true
    }

    pub fn install(&mut self, hwnd: HWND, status: &mut Status) -> bool {
        let Some((update, path)) = status.install_package() else { return false; };
        let job_update = update.clone();
        let job_path = path.to_owned();
        if self.start(hwnd, move || {
            let result = crate::install::prepare(&job_update, &job_path);
            ResultMessage::Prepared(job_update, job_path, result)
        }) {
            *status = Status::PreparingInstall;
            return true;
        }
        *status = Status::InstallFailed(update.clone(), path.to_owned(), "无法启动安装任务");
        true
    }
}

pub fn confirm_install(hwnd: HWND, update: &Update) -> Option<bool> {
    let notes_section = if update.notes.is_empty() {
        String::new()
    } else {
        format!("\n\n更新说明：\n{}", update.notes)
    };
    let message = HSTRING::from(format!(
        "QuickAudioSwitcher {} 已下载并通过 SHA-256 校验。{notes_section}\n\n是否现在安装并重启？点击「取消」可稍后在「设置 → 更新」中安装。",
        update.tag
    ));
    match unsafe {
        MessageBoxW(hwnd, &message, w!("QuickAudioSwitcher 更新"),
            MB_OKCANCEL | MB_ICONINFORMATION | MB_DEFBUTTON2 | MB_SETFOREGROUND)
    } {
        IDOK => Some(true),
        IDCANCEL => Some(false),
        _ => None,
    }
}

pub fn format_release_notes(raw: &str) -> String {
    const MAX_LINES: usize = 12;
    const MAX_CHARS: usize = 600;
    let mut lines = Vec::new();
    let mut total_chars = 0usize;
    let mut truncated = false;
    let mut in_code_fence = false;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code_fence = !in_code_fence;
            continue;
        }
        if in_code_fence || trimmed.is_empty() || trimmed.starts_with("<!--") {
            continue;
        }
        if trimmed.chars().all(|c| c == '-' || c == '=' || c == '*' || c == '_') && trimmed.len() >= 3 {
            continue;
        }
        // Stop before checksum / download verification footer blocks.
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("sha256") || lower.contains("sha-256") || lower.contains("校验") {
            if trimmed.starts_with('#') || trimmed.starts_with("校验") || lower.starts_with("sha") {
                break;
            }
        }

        let cleaned = clean_markdown_line(trimmed);
        if cleaned.is_empty() {
            continue;
        }
        let line_chars = cleaned.chars().count();
        if lines.len() >= MAX_LINES || (total_chars + line_chars > MAX_CHARS && !lines.is_empty()) {
            truncated = true;
            break;
        }
        total_chars += line_chars + 1;
        lines.push(cleaned);
    }

    if truncated {
        lines.push("…（更多详情请查看 Releases）".to_string());
    }
    lines.join("\n")
}

fn clean_markdown_line(line: &str) -> String {
    let mut s = line.trim();
    let is_bullet = if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
        s = rest.trim_start();
        true
    } else {
        false
    };
    while let Some(rest) = s.strip_prefix('#') {
        s = rest;
    }
    s = s.trim();
    if s.is_empty() {
        return String::new();
    }
    // Strip simple inline markdown formatting (**bold**, `code`) without mangling text.
    let mut plain = s.replace("**", "").replace("__", "").replace('`', "");
    plain = plain.trim().to_string();
    if plain.is_empty() {
        return String::new();
    }
    if is_bullet {
        format!("• {plain}")
    } else {
        plain
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    digest: Option<String>,
}

pub(crate) fn version(value: &str) -> Option<[u32; 3]> {
    let mut fields = value.strip_prefix('v').unwrap_or(value).split('.');
    let mut version = [0; 3];
    for number in &mut version {
        let field = fields.next()?;
        if field.is_empty() || (field.len() > 1 && field.starts_with('0')) || !field.bytes().all(|value| value.is_ascii_digit()) {
            return None;
        }
        *number = field.parse().ok()?;
    }
    fields.next().is_none().then_some(version)
}

fn select_update(release: Release, current: &str) -> UpdateResult<Option<Update>> {
    let latest = version(&release.tag_name).ok_or("Release 版本号格式无效")?;
    let current = version(current).ok_or("当前程序版本号无效")?;
    if release.draft || release.prerelease || latest <= current { return Ok(None); }
    if !cfg!(target_arch = "x86_64") { return Err("此架构请通过 GitHub Releases 下载"); }
    let asset = release.assets.into_iter().find(|asset| asset.name == X64_ASSET && (1..=MAX_DOWNLOAD).contains(&asset.size))
        .ok_or("新版本尚未提供 Windows x64 下载包")?;
    let sha256 = asset.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:"))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("下载包缺少有效的 SHA-256")?.to_ascii_lowercase();
    let notes = format_release_notes(&release.body);
    Ok(Some(Update { tag: release.tag_name, notes, size: asset.size, sha256 }))
}

fn latest_release() -> UpdateResult<Release> {
    let repository = repository_path()?;
    let path = format!("/repos/{repository}/releases/latest");
    let bytes = https_get("api.github.com", &path, 2 * 1024 * 1024)?;
    serde_json::from_slice(&bytes).map_err(|_| "无法读取 GitHub Release 信息")
}

fn repository_path() -> UpdateResult<&'static str> {
    PROJECT_URL.strip_prefix("https://github.com/").ok_or("项目的 GitHub 地址无效")
}

fn check_release() -> UpdateResult<Option<Update>> {
    select_update(latest_release()?, VERSION)
}

fn download_release(update: &Update) -> UpdateResult<PathBuf> {
    let destination = package_path(update).ok_or("无法定位本机下载目录")?;
    let directory = destination.parent().ok_or("无法定位本机下载目录")?;
    fs::create_dir_all(directory).map_err(|_| "无法创建本机下载目录")?;
    if package_is_valid(update, &destination) { return Ok(destination); }
    let repository = repository_path()?;
    let bytes = https_get("github.com", &format!("/{repository}/releases/download/{}/{X64_ASSET}", update.tag), update.size)?;
    if !valid_asset(update, &bytes) { return Err("下载包校验失败，请重新检查更新"); }
    save_package(directory, &destination, &bytes)?;
    Ok(destination)
}

fn package_path(update: &Update) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(root.join("QuickAudioSwitcher").join("updates").join(&update.tag).join(X64_ASSET))
}

fn package_is_valid(update: &Update, path: &Path) -> bool {
    let mut bytes = Vec::new();
    File::open(path).and_then(|file| file.take(update.size as u64 + 1).read_to_end(&mut bytes)).is_ok()
        && valid_asset(update, &bytes)
}

fn cached_package(update: &Update) -> Option<PathBuf> {
    package_path(update).filter(|path| package_is_valid(update, path))
}

pub(crate) fn valid_asset(update: &Update, bytes: &[u8]) -> bool {
    bytes.len() == update.size && sha256(bytes).is_some_and(|hash| hash == update.sha256)
}

fn save_package(directory: &Path, destination: &Path, bytes: &[u8]) -> UpdateResult<()> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let temporary = directory.join(format!("{}-{nonce}.part", std::process::id()));
    let result = (|| {
        let mut file = OpenOptions::new().create_new(true).write(true).open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, destination)
    })();
    if result.is_err() { let _ = fs::remove_file(temporary); }
    result.map_err(|_| "无法写入下载包")
}

struct InternetHandle(*mut c_void);

impl InternetHandle {
    fn new(handle: *mut c_void) -> UpdateResult<Self> {
        if handle.is_null() { Err("无法连接 GitHub") } else { Ok(Self(handle)) }
    }
}

impl Drop for InternetHandle {
    fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } }
}

fn https_get(host: &str, path: &str, limit: usize) -> UpdateResult<Vec<u8>> {
    let null = PCWSTR::null();
    unsafe {
        let agent = HSTRING::from(format!("QuickAudioSwitcher/{VERSION}"));
        let session = InternetHandle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null, null, 0))?;
        let network_error = |_| "连接 GitHub 失败或超时";
        WinHttpSetTimeouts(session.0, 5000, 5000, 6000, 6000).map_err(network_error)?;
        let connection = InternetHandle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = InternetHandle::new(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(path), null, null, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy)).map_err(network_error)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(network_error)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(network_error)?;
        let mut status = 0u32;
        let mut length = std::mem::size_of_val(&status) as u32;
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null, Some((&mut status as *mut u32).cast()), &mut length, std::ptr::null_mut()).map_err(network_error)?;
        match status {
            200 => {},
            403 | 429 => return Err("GitHub 暂时限制了检查请求，请稍后重试"),
            404 => return Err("GitHub 暂无可用的正式 Release 或下载包"),
            _ => return Err("GitHub 返回了下载错误"),
        }
        let mut bytes = Vec::new();
        let mut buffer = [0; 16 * 1024];
        let start = Instant::now();
        loop {
            if start.elapsed() > Duration::from_secs(90) { return Err("下载超时，请稍后重试"); }
            let mut read = 0;
            WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read).map_err(network_error)?;
            if read == 0 { return Ok(bytes); }
            if bytes.len() + read as usize > limit { return Err("GitHub 返回的数据超过预期大小"); }
            bytes.extend_from_slice(&buffer[..read as usize]);
        }
    }
}

fn sha256(bytes: &[u8]) -> Option<String> {
    let mut provider = BCRYPT_ALG_HANDLE::default();
    let mut hash = [0; 32];
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut provider, BCRYPT_SHA256_ALGORITHM, PCWSTR::null(), BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0)).0 < 0 {
            return None;
        }
        let result = BCryptHash(provider, None, bytes, &mut hash);
        let _ = BCryptCloseAlgorithmProvider(provider, 0);
        (result.0 >= 0).then(|| hash.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_newer_stable_releases_with_verified_asset_metadata() {
        let sample = serde_json::json!({"tag_name":"v1.10.0", "body":"## 更新内容\n- **播放 / 暂停**：合并快捷键\n- `黑名单` 自动让出快捷键\n\n### SHA-256\nabcdef", "draft":false,"prerelease":false,
            "assets":[{"name":X64_ASSET,"size":3,"digest":format!("sha256:{}",sha256(b"abc").unwrap())}]});
        let parse = || serde_json::from_value(sample.clone()).unwrap();
        let update = select_update(parse(), "1.9.9").unwrap().unwrap();
        assert_eq!(update.notes, "更新内容\n• 播放 / 暂停：合并快捷键\n• 黑名单 自动让出快捷键");
        assert!(valid_asset(&update, b"abc"));
        assert!(!valid_asset(&update, b"abd"));
        assert!(select_update(parse(), "1.10.0").unwrap().is_none());
        let mut preview: Release = parse();
        preview.prerelease = true;
        assert!(select_update(preview, "1.9.9").unwrap().is_none());
        assert!(version("v1.2.3/other").is_none());
    }

    #[test]
    #[ignore = "requires a published GitHub Release; set LOCALAPPDATA to a test directory"]
    fn downloads_and_verifies_published_release() {
        let update = select_update(latest_release().unwrap(), "0.0.0").unwrap().unwrap();
        let path = download_release(&update).unwrap();
        assert!(valid_asset(&update, &fs::read(&path).unwrap()));
        assert_eq!(download_release(&update).unwrap(), path);
    }
}
