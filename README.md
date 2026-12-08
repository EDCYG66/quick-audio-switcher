<div align="center">

<img src="docs/assets/icon.png" alt="QuickAudioSwitcher Logo" width="96" />

# QuickAudioSwitcher

**极速、超轻量的 Windows 10 / 11 原生音频设备切换工具**

使用 **Rust + 原生 Win32 / Direct2D / DirectWrite / Windows Core Audio** 编写  
零 Electron · 零 WebView · 单文件便携 EXE · 后台空闲 0% CPU · 毫秒级弹出

[![Latest Release](https://img.shields.io/github/v/release/EDCYG66/quick-audio-switcher?style=flat-square&color=0078D4&label=Release)](https://github.com/EDCYG66/quick-audio-switcher/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20x64-0078D4?style=flat-square)](https://github.com/EDCYG66/quick-audio-switcher/releases/latest)
[![Built With](https://img.shields.io/badge/Built%20With-Rust%20%2B%20Win32%20%2F%20Direct2D-DEA584?style=flat-square)](https://github.com/EDCYG66/quick-audio-switcher)
[![License](https://img.shields.io/github/license/EDCYG66/quick-audio-switcher?style=flat-square&color=blue)](LICENSE)
[![Downloads](https://img.shields.io/github/downloads/EDCYG66/quick-audio-switcher/total?style=flat-square&color=2EA043)](https://github.com/EDCYG66/quick-audio-switcher/releases)
[![LINUX DO](https://img.shields.io/badge/Community-LINUX%20DO-1C1C1E?style=flat-square&logo=linux&logoColor=white)](https://linux.do/)

[📥 下载最新便携版 EXE](https://github.com/EDCYG66/quick-audio-switcher/releases/latest) · [✨ 功能亮点](#-核心亮点) · [🖼️ 全页面截图](#️-全页面界面预览) · [🛠️ 源码编译](#️-从源码编译) · [🔗 LINUX DO 社区](https://linux.do/)

> 本项目完整开源并链接认可 **[LINUX DO](https://linux.do/)** 社区 — 真诚、友善、团结、专业，共建你我引以为荣之社区。

<br />

<img src="docs/assets/demo.gif" alt="QuickAudioSwitcher 整体功能动画演示" width="460" />

</div>

---

## ✨ 核心亮点

- **⚡ 毫秒级弹出，告别卡顿**：后台独立音频线程处理设备切换与实时采样，事件驱动消息循环休眠时 **0% CPU**，点击托盘图标即刻响应。
- **🎨 原生 Win11 Fluent 视觉**：内建独立「外观」设置栏，支持 **Mica / Mica Alt / 亚克力（可自定义透明度）/ 纯色** 背景材质、**跟随系统 / 浅色 / 深色** 主题、**跟随系统个性化主题色或自定义调色**（16 色预设 + 实时色相/明度滑块 + 整体界面主题色渲染），以及边缘自由拖拽缩放与字号调节。
- **🎛️ 应用级音量合成器**：无需打开系统设置，直接在播放设备页或桌面音量浮窗内展开调节各个正在发声应用的独立音量。
- **🎙️ 麦克风实时拾音测试**：切到「麦克风」页自动开启 28 段实时电平测试条与峰值保持点；关闭面板或切走立即释放麦克风占用。
- **📶 内置蓝牙设备添加与配对**：点击面板右上角 **`+`** 即可实时扫描附近蓝牙音频与常见外设（耳机 / 音箱 / 键盘 / 鼠标 / 手柄 / 手机 / 电脑 / 穿戴设备等 11 类专属图标），支持雷达扫描动画、免密与配对码核对/输入弹窗、音频设备免管理员一键连接/断开，以及一键开启蓝牙。
- **🎮 全屏游戏智能兼容**：支持 7 组自定义全局快捷键（播放/麦克风轮换、音量增减、切歌、呼出面板）；前台全屏自动切换 Raw Input 兼容路径，Direct3D 独占全屏时自动静默隐藏浮窗不打断游戏。
- **🔄 原生一键安全更新**：内建 GitHub Releases 检查与下载，使用 Windows 原生 `BCrypt` SHA-256 校验与原子替换，若新版启动异常自动回滚恢复旧版。

---

## 🖼️ 全页面界面预览

### 1. 主面板 · 浅色 / 深色双主题

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/playback-light.png" alt="播放设备主页（浅色模式）" width="360" /><br />
      <b>播放设备主页（浅色模式）</b><br />
      <sub>同步切换默认与通信设备 · 阻尼音量条</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/playback-dark.png" alt="播放设备主页（深色模式）" width="360" /><br />
      <b>播放设备主页（深色模式）</b><br />
      <sub>原生深色主题 · 自动跟随系统强调色</sub>
    </td>
  </tr>
</table>

### 2. 应用音量合成器 · 麦克风实时测试 · 隐藏设备管理

<table>
  <tr>
    <td align="center" width="33%">
      <img src="docs/assets/mixer.png" alt="应用音量合成器" width="300" /><br />
      <b>应用音量合成器</b><br />
      <sub>按应用分组并提取图标，独立调音量</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/assets/microphone.png" alt="麦克风切换与实时拾音测试" width="300" /><br />
      <b>麦克风 & 实时拾音测试</b><br />
      <sub>28 段动态电平条与峰值保持点</sub>
    </td>
    <td align="center" width="33%">
      <img src="docs/assets/hidden-devices.png" alt="隐藏闲置与虚拟音频设备" width="300" /><br />
      <b>隐藏设备管理</b><br />
      <sub>一键隐藏/恢复闲置与虚拟声卡</sub>
    </td>
  </tr>
</table>

### 3. 桌面快捷浮窗（OSD）

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/osd-device.png" alt="设备切换桌面提示浮窗" width="340" /><br />
      <b>设备切换提示浮窗</b><br />
      <sub>快捷键/中键轮换时无焦点弹出，独占全屏自动静默</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/osd-volume.png" alt="桌面音量浮窗与内嵌合成器" width="320" /><br />
      <b>可拖动音量浮窗 & 内嵌合成器</b><br />
      <sub>支持自由拖拽定位并直接展开调节各应用音量</sub>
    </td>
  </tr>
</table>

### 4. 内嵌设置页面全览（通用 · 外观 · 快捷键 · 更新 · 关于）

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/settings-general.png" alt="设置 - 通用" width="360" /><br />
      <b>设置 → 通用</b><br />
      <sub>主题、材质、字体比例、浮窗停留时长、托盘固定与自启</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/settings-hotkeys.png" alt="设置 - 快捷键" width="360" /><br />
      <b>设置 → 快捷键</b><br />
      <sub>7 组可视化快捷键录制 + 全屏游戏自动兼容</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/settings-updates.png" alt="设置 - 更新" width="360" /><br />
      <b>设置 → 更新</b><br />
      <sub>GitHub Releases 检查、自动下载、SHA-256 校验与一键安装</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/settings-about.png" alt="设置 - 关于" width="360" /><br />
      <b>设置 → 关于</b><br />
      <sub>版本信息与项目发布页快速入口</sub>
    </td>
  </tr>
</table>

---

## 💻 Windows 兼容性

发行目标为 **64 位 Windows 10（从 1507 起）和 Windows 11**。托盘、默认播放和录音设备切换、音量和快捷键使用同一个便携 EXE，启动时按系统接口自动选择兼容路径。

| 功能 | 系统要求与降级方式 |
| --- | --- |
| 背景材质 | 支持系统背景材质的 Windows 11（22H2 起）提供 Mica、Mica Alt、亚克力和纯色；旧系统自动使用纯色。 |
| 窗口圆角与字体 | 系统支持时使用原生圆角与 Segoe UI Variable；Windows 10 使用系统窗口边框与 Segoe UI。 |
| 托盘固定 | Windows 11 可在工具内一键开关；Windows 10 等旧版任务栏可通过设置按钮直达系统任务栏图标设置。 |
| 上一曲 / 下一曲 | Windows 10 1809 起精准定位当前播放的 Windows 媒体会话；较早版本向前台程序发送媒体命令。 |

> 发布前请在 Windows 10 和 Windows 11 上验证托盘启动、重复启动、播放与录音设备切换、音量及快捷键。默认音频端点切换依赖 Microsoft 未公开的 `IPolicyConfig` 接口，新 Windows 大版本发布后建议复测。

---

## ⌨️ 快捷操作与功能详情

- **双击启动**：双击 `QuickAudioSwitcher.exe` 后驻留托盘；再次双击将直接唤醒并弹出已运行实例的面板。
- **托盘图标交互**：
  - **左键单击**：瞬间呼出 / 关闭悬浮面板
  - **中键单击**：一键轮换下一个可见播放设备
  - **右键单击**：弹出原生 Win32 快捷菜单（含快速切设备、主题切换、同步通信与自启）
- **默认全局快捷键**（可在「设置 → 快捷键」自定义，`Backspace`/`Delete` 清除，`Esc` 取消）：
  - `Ctrl + Alt + S`：一键轮换下一个可见播放设备
  - `Ctrl + Alt + A`：随时呼出 / 关闭悬浮面板
  - 支持额外绑定：轮换麦克风设备、提高/降低系统音量、上一曲、下一曲
- **单设备专属快捷键与设备详情**：在面板的播放设备或麦克风列表中**右键点击任意设备**，可弹出设备详情卡片（完整名称、类型、状态、当前音量与音频格式），并为该设备单独绑定一键直达的全局切换快捷键（列表右侧同步显示快捷键徽标，支持全屏兼容模式）。
- **添加与管理蓝牙设备**：点击主面板右上角 **`+`** 按钮进入蓝牙扫描页，实时搜索附近经典蓝牙与 BLE 设备，支持「全部 / 仅音频」筛选、11 类设备图标识别、配对码确认/显示/键盘输入弹窗、蓝牙音频设备一键连接/断开与一键开启蓝牙。
- **后台静默输出检测**：通过本工具切换播放设备后，自动检查 Windows 默认输出和共享播放流能否初始化。检测失败时发送无声的 Windows 通知。检测过程不播放任何音频，也无法确认扬声器实际发声。
- **全屏自动兼容**：开启后，前台全屏时自动通过 Raw Input 接收音频快捷键；退出全屏自动恢复普通全局热键。Direct3D 独占全屏时自动隐藏浮窗，避免打断游戏画面。
- **外观与主题色**：在「设置 → 外观」中可统一配置外观主题、背景材质（选择「亚克力（半透明）」时支持 `0%`–`100%` 实时自定义背景透明度）、字体大小与主题颜色；主题色支持自动跟随 Windows 个性化颜色，也可通过预设色板或色相/明度滑块自定义，并可一键开关「主题色渲染界面背景」让主面板与浮窗整体融入主题色。
- **面板自由调整**：支持拖动窗口边缘或四角调整宽高，「设置 → 外观 → 字体大小」支持独立调节文字比例。
- **键盘导航**：面板打开时支持 `↑`/`↓` 选择、`Enter` 切换、`Tab` 切换播放/麦克风、`←`/`→` 调音量、`Esc` 关闭。
- **开机自启动**：通过 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 配置，无需管理员权限。

---

## ⚙️ 配置文件与一键更新

### 便携配置文件
程序采用便携优先策略，修改设置后会自动在 `QuickAudioSwitcher.exe` 同级目录生成 `config.json`（若目录不可写则回退至 `%APPDATA%\QuickAudioSwitcher\config.json`）。主题、材质、快捷键、隐藏设备列表、浮窗位置/停留时长、字号和更新偏好均保存在此文件。

### 检查与安装更新
在「设置 → 更新」可手动检查，也可按需开启自动检查与自动下载（默认关闭）。启用自动检查后，启动时及持续运行期间约每 24 小时检查一次正式 Release；下载包位于 `%LOCALAPPDATA%\QuickAudioSwitcher\updates\<版本标签>\`，经 GitHub SHA-256 校验通过后弹窗确认安装。确认后程序会二次校验、原子替换原 EXE 并自动重启；若新版未能完成启动，更新器会自动恢复并重启旧版。

> 从 `1.0.0` 升级时，请先从托盘退出旧版，再用新版 EXE 覆盖原文件；保留同级 `config.json` 即可沿用原设置。

---

## 🛠️ 从源码编译

在 Windows 上安装稳定版 Rust 及对应的 Windows 链接工具（MSVC 工具链需安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」组件；MinGW 工具链可使用 `x86_64-pc-windows-gnu`）：

```powershell
cargo build --release --locked
```

编译产物位于 `target\release\QuickAudioSwitcher.exe`。如果使用 MinGW 时链接器无法处理中文路径，可克隆至纯英文路径或通过 `--target-dir` 指定纯英文构建目录。

---

## 🔗 友情链接

- **[LINUX DO](https://linux.do/)** — 新的理想型社区，真诚、友善、团结、专业，共建你我引以为荣之社区。

