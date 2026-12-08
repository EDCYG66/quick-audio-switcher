use crate::updater::{valid_asset, version, Update, VERSION};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, ReplaceFileW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, REPLACE_FILE_FLAGS,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, QueryFullProcessImageNameW, SetEvent,
    WaitForSingleObject, EVENT_MODIFY_STATE, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};

const HELPER_MODE: &str = "--qas-install-update";
const JOB_PREFIX: &str = ".qas-update-";
const READY_ENV: &str = "QAS_UPDATE_STARTED_EVENT";
const MAX_PACKAGE: usize = 32 * 1024 * 1024;
type InstallResult<T> = Result<T, &'static str>;

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

fn event_name(job: &Path, stage: &str) -> InstallResult<HSTRING> {
    let suffix = job.file_name().and_then(OsStr::to_str).and_then(|name| name.strip_prefix(JOB_PREFIX))
        .filter(|name| !name.is_empty() && name.len() < 80
            && name.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
        .ok_or("更新任务目录无效")?;
    Ok(HSTRING::from(format!("Local\\QuickAudioSwitcher.Update.{suffix}.{stage}")))
}

fn create_event(name: &HSTRING) -> InstallResult<Handle> {
    unsafe { CreateEventW(None, true, false, name) }.map(Handle).map_err(|_| "无法创建更新通知")
}

fn notify(name: &HSTRING) -> InstallResult<()> {
    unsafe {
        let handle = Handle(OpenEventW(EVENT_MODIFY_STATE, false, name).map_err(|_| "无法连接更新程序")?);
        SetEvent(handle.0).map_err(|_| "无法发送更新通知")
    }
}

pub fn report_started() {
    if let Some(name) = std::env::var_os(READY_ENV) {
        let _ = notify(&HSTRING::from(name.as_os_str()));
    }
}

fn verify_package(path: &Path, update: &Update) -> InstallResult<Vec<u8>> {
    if !matches!((version(&update.tag), version(VERSION)), (Some(next), Some(current)) if next > current)
        || !(1..=MAX_PACKAGE).contains(&update.size)
    {
        return Err("更新包版本或大小无效");
    }
    let mut bytes = Vec::new();
    File::open(path).and_then(|file| file.take(update.size as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| "无法读取下载包，请重新下载")?;
    if !valid_asset(update, &bytes) { return Err("安装前校验失败，请重新下载"); }
    if !windows_x64_image(&bytes) { return Err("更新包不是有效的 Windows x64 程序"); }
    Ok(bytes)
}

fn windows_x64_image(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"MZ") { return false; }
    let Some(offset) = bytes.get(60..64).and_then(|offset| offset.try_into().ok()).map(u32::from_le_bytes)
        else { return false; };
    bytes.get(offset as usize..offset as usize + 6) == Some(b"PE\0\0\x64\x86")
}

pub fn prepare(update: &Update, path: &Path) -> InstallResult<()> {
    let bytes = verify_package(path, update)?;
    let exe = std::env::current_exe().map_err(|_| "无法定位当前程序")?;
    let parent = exe.parent().ok_or("无法定位安装目录")?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let job = parent.join(format!("{JOB_PREFIX}{}-{nonce}", std::process::id()));
    fs::create_dir(&job).map_err(|_| "安装目录不可写，请把程序移到可写目录后重试")?;
    let helper = job.join("helper.exe");
    let package = job.join("next.exe");
    let result = (|| {
        let mut staged = OpenOptions::new().write(true).create_new(true).open(&package)
            .map_err(|_| "无法准备安装文件")?;
        staged.write_all(&bytes).and_then(|_| staged.sync_all()).map_err(|_| "无法写入安装文件")?;
        drop(staged);
        fs::copy(&exe, &helper).map_err(|_| "无法准备更新程序")?;
        let ready = create_event(&event_name(&job, "ready")?)?;
        let mut child = Command::new(&helper).arg(HELPER_MODE).arg(std::process::id().to_string())
            .arg(exe.file_name().ok_or("程序文件名无效")?)
            .args([update.tag.as_str(), &update.size.to_string(), update.sha256.as_str()])
            .current_dir(parent).spawn().map_err(|_| "无法启动更新程序")?;
        if unsafe { WaitForSingleObject(ready.0, 5000) } != WAIT_OBJECT_0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err("更新程序未能完成准备，旧版本仍可使用");
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&package);
        let _ = fs::remove_file(&helper);
        let _ = fs::remove_dir(&job);
    }
    result
}

pub fn helper() -> Option<InstallResult<()>> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(HELPER_MODE)) { return None; }
    Some(run_helper(args.collect()))
}

fn run_helper(args: Vec<OsString>) -> InstallResult<()> {
    let [pid, name, tag, size, digest] = args.as_slice() else { return Err("更新任务参数无效"); };
    let pid: u32 = pid.to_str().and_then(|pid| pid.parse().ok()).ok_or("更新进程无效")?;
    let file = Path::new(name);
    if file.file_name() != Some(name.as_os_str())
        || !file.extension().and_then(OsStr::to_str).is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("目标程序文件名无效");
    }
    let helper = std::env::current_exe().map_err(|_| "无法定位更新程序")?;
    let job = helper.parent().ok_or("更新任务目录无效")?;
    let target = job.parent().ok_or("安装目录无效")?.join(file);
    let package = job.join("next.exe");
    let previous = job.join("previous.exe");
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) }
        .map(Handle).map_err(|_| "无法打开正在运行的旧版本")?;
    let mut image = vec![0u16; 32_768];
    let mut len = image.len() as u32;
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(image.as_mut_ptr()), &mut len) }
        .map_err(|_| "无法验证旧版本的安装路径")?;
    use std::os::windows::ffi::OsStringExt;
    let running_exe = PathBuf::from(OsString::from_wide(&image[..len as usize]));
    if fs::canonicalize(&running_exe).ok() != Some(fs::canonicalize(&target).map_err(|_| "无法定位旧版本")?) {
        return Err("更新目标与正在运行的程序不一致");
    }
    let update = Update {
        tag: tag.to_str().ok_or("更新版本无效")?.into(),
        notes: String::new(),
        size: size.to_str().and_then(|size| size.parse().ok()).ok_or("更新包大小无效")?,
        sha256: digest.to_str().ok_or("校验值无效")?.into(),
    };
    verify_package(&package, &update)?;
    let started_name = event_name(job, "started")?;
    let started = create_event(&started_name)?;
    notify(&event_name(job, "ready")?)?;
    if unsafe { WaitForSingleObject(process.0, 12_000) } != WAIT_OBJECT_0 { return Err("旧版本未退出，更新已取消"); }

    if replace(&target, &package, &previous).is_err() {
        if !target.exists() && previous.exists() { let _ = fs::rename(&previous, &target); }
        let _ = restart(&target);
        return Err("无法替换程序文件，请确认安装目录可写");
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    if let Ok(mut child) = command(&target).env(READY_ENV, started_name.to_string_lossy()).spawn() {
        while Instant::now() < deadline {
            match unsafe { WaitForSingleObject(started.0, 120) } {
                WAIT_OBJECT_0 => return Ok(()),
                WAIT_TIMEOUT if matches!(child.try_wait(), Ok(None)) => {},
                _ => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    restore(&target, &previous)?;
    restart(&target).map_err(|_| "文件已恢复，请双击程序重新启动")?;
    Err("新版本未能启动，已恢复旧版")
}

fn replace(target: &Path, source: &Path, backup: &Path) -> windows::core::Result<()> {
    unsafe {
        ReplaceFileW(&HSTRING::from(target.as_os_str()), &HSTRING::from(source.as_os_str()),
            &HSTRING::from(backup.as_os_str()), REPLACE_FILE_FLAGS(0), None, None)
    }
}

fn restore(target: &Path, previous: &Path) -> InstallResult<()> {
    let target = HSTRING::from(target.as_os_str());
    let previous = HSTRING::from(previous.as_os_str());
    // A failed process start can briefly leave the image open in the loader.
    for _ in 0..15 {
        if unsafe { MoveFileExW(&previous, &target, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("启动失败且无法自动恢复，旧版本保存在更新备份目录")
}
fn command(target: &Path) -> Command {
    let mut command = Command::new(target);
    if let Some(parent) = target.parent() { command.current_dir(parent); }
    command
}

fn restart(target: &Path) -> std::io::Result<()> {
    command(target).spawn().map(|_| ())
}
