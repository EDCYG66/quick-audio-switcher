# QuickAudioSwitcher

一款使用 Rust、原生 Win32、Direct2D 和 Windows Core Audio 编写的便携式音频切换工具。双击 `QuickAudioSwitcher.exe` 后，点击任务栏右下角的托盘图标打开面板。再次双击也能打开已运行实例的面板。

## Windows 兼容性

发行目标为 **64 位 Windows 10（从 1507 起）和 Windows 11**。托盘、默认播放和录音设备切换、音量和快捷键使用同一个便携 EXE。启动时会按系统提供的接口自动选择兼容路径。

| 功能 | 系统要求与降级方式 |
| --- | --- |
| 背景材质 | 支持系统背景材质的 Windows 11（22H2 起）提供 Mica、Mica Alt、亚克力和纯色。旧系统使用纯色。 |
| 窗口圆角与字体 | 系统支持时使用原生圆角和 Segoe UI Variable。Windows 10 使用系统窗口边框和 Segoe UI。 |
| 托盘固定 | 可用时在工具内切换。Windows 10 等旧版任务栏可通过设置中的按钮打开 Windows 任务栏设置，手动选择要显示的图标。 |
| 上一曲和下一曲 | Windows 10 1809 起可定位当前播放的 Windows 媒体会话。较早版本向前台程序发送媒体命令，实际支持取决于播放器。 |

发布前请在 Windows 10 和 Windows 11 上验证托盘启动、重复启动、播放与录音设备切换、音量及快捷键。新 Windows 版本发布后应复测，尤其是默认音频端点切换，它依赖 Microsoft 未公开的 `IPolicyConfig` 接口。

## 功能特性

- **轻量悬浮面板**：跟随系统主题、强调色和当前显示器的动画刷新节拍，支持高 DPI
- **播放设备 & 麦克风双标签页**：一键切换默认输出设备与默认录音设备
- **同步切换默认通信设备**：可在设置中开关，避免语音/会议软件停留在旧耳机
- **内嵌音量滑块与静音开关**：支持拖动、点击定位、滚轮微调以及一键静音
- **应用音量合成器**可从播放设备页和桌面音量浮窗展开，调节当前输出设备上的各应用音量。
- **浮窗设置**支持分别设置音量浮窗和设备切换提示的停留时间，以及拖动并保存音量浮窗位置。
- **隐藏闲置/虚拟设备**：点击右上角「眼睛」图标即可进入隐藏管理模式，随时隐藏或恢复不需要显示的设备
- **全局快捷键（可自定义）**：
  - 默认 `Ctrl + Alt + S`：一键轮换下一个可见播放设备（支持右下角轻量不抢焦点 OSD 提示）
  - 默认 `Ctrl + Alt + A`：随时呼出 / 关闭悬浮面板
  - 点击右上角「齿轮」进入内嵌设置页即可录制自定义快捷键（`Backspace`/`Delete` 清除，`Esc` 取消）
- **托盘快捷操作**：
  - **左键单击**：瞬间呼出 / 关闭悬浮面板
  - **中键单击**：直接一键轮换下一个可见播放设备
  - **右键单击**：弹出原生 Win32 快捷菜单
- **开机自启动**：通过 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 配置，无需管理员权限
- **键盘导航**：面板打开时支持 `↑`/`↓` 选择、`Enter` 切换、`Tab` 切换播放/麦克风、`←`/`→` 调音量、`Esc` 关闭

## 配置文件

程序采用便携优先策略，修改设置后会自动在 `QuickAudioSwitcher.exe` 同级目录生成 `config.json`（若目录不可写则回退至 `%APPDATA%\QuickAudioSwitcher\config.json`）。

主题、材质、快捷键、隐藏设备列表、浮窗设置和更新偏好保存在此文件。系统总音量、默认音频设备和应用音量由 Windows 管理。更新功能只从公开的 GitHub Releases 获取版本和发行文件。

## 检查与安装更新

在「设置 → 更新」可以手动检查，也可以启用自动检查和自动下载。两项自动选项默认关闭。启用自动检查后，启动时以及连续运行期间约每 24 小时检查一次正式 Release。启用自动下载后，检查发现新版本时会下载 Windows x64 便携 EXE，并校验 GitHub 提供的 SHA-256。

下载包位于 `%LOCALAPPDATA%\QuickAudioSwitcher\updates\<版本标签>\`。安装时先从托盘退出旧版本，再把已下载的文件改名为 `QuickAudioSwitcher.exe` 并替换原文件。保留同级的 `config.json`，下次启动即可载入原设置。

## 从源码编译

在 Windows 上安装稳定版 Rust 和对应的 Windows 链接工具。使用 MSVC 工具链时安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」组件。

```powershell
cargo build --release --locked
```

生成的文件是 `target\release\QuickAudioSwitcher.exe`。如果使用 MinGW 时链接器无法处理路径，可从纯英文路径克隆或用 `--target-dir` 指定一个纯英文构建目录。

## GitHub 发布

1. 更新 `Cargo.toml` 与 `Cargo.lock` 中的版本号。修复使用补丁版本，兼容的新功能使用次版本，重大不兼容变更使用主版本。
2. 运行 `cargo test --release --locked` 和 `cargo build --release --locked`，并在目标 Windows 版本上验证启动、检查更新和当次改动。
3. 将源码提交推送到 GitHub，为同一提交打 `vX.Y.Z` 标签并发布正式 Release。使用固定的附件名 `QuickAudioSwitcher-windows-x64.exe`，附上 SHA-256 校验文件和实测系统信息。
4. 在上一版的更新页检查新版本，验证能发现、下载并校验附件。

仓库忽略个人 `config.json`、本地构建输出和旧版 EXE 备份。需要灰度验证的版本可先发布为预发行版，正式版更新检查会跳过预发行版。
