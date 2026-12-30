# 蓝牙电量 · Bluetooth Battery Widget（Rust 重构版）

> 原 Python/PyQt5 版本的 Rust 重构实现：Windows 10/11 桌面小组件，极简深色无边框透明窗口，实时显示已连接蓝牙设备的电量。

![Rust](https://img.shields.io/badge/Rust-1.83%2B-orange?logo=rust) ![Windows](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-blue?logo=windows)

---

## 功能特性

- **自绘界面**：紫色渐变卡片表示已连接设备，深灰卡片表示已配对但未连接；卡片随窗口大小自动换行、居中分布
- **电量环**：环形进度 + 百分比 + 设备类型图标；电量 ≤ 阈值（默认 30%）时变红并带呼吸脉冲
- **自适应名称**：卡片足够大时常显设备名，小卡片悬停气泡显示
- **原生右键菜单**：刷新间隔、低电量阈值、显示筛选、始终置顶、锁定位置、开机自启、重置窗口位置与大小
- **系统托盘**：托盘图标实时显示最低电量颜色，悬停提示各设备电量；单击托盘图标恢复窗口
- **单实例**：重复启动时唤醒已有窗口
- **设备变更监听**：收到 `WM_DEVICECHANGE` 后防抖刷新；并做 80ms 级平滑过渡动画
- **低电量气泡通知**：新进入低电量状态时通知一次，恢复后重新武装
- **窗口记忆**：位置、大小、所有设置保存到 `settings.ini`
- **低资源占用**：自绘 + 后台刷新线程 + 按需重绘，开机常驻也几乎无感

## 界面效果

```
┌──────────────────────────────────────────────┐
│  ╭─────────╮ ╭─────────╮ ╭─────────╮         │
│  │  ◯ 86%  │ │  ◯ 24%  │ │  ◯ 61%  │  ▊      │
│  │ 🎧      │ │ 🎧  (红) │ │ 🖱      │         │
│  │ WH-1000 │ │ AirPods │ │ MX 3S   │         │
│  ╰─────────╯ ╰─────────╯ ╰─────────╯         │
└──────────────────────────────────────────────┘
```

- 窗口默认 **360 × 116**，最小 **100 × 100**，可拖动卡片/空白处移动（默认锁定关闭时），拖四边四角缩放
- 无内容时显示蓝牙符文空状态（读取中 / 暂无设备 / 读取失败，单击刷新）
- 右下角有缩放提示角标（悬停时淡入）

## 环境要求

- **Windows 10 / 11 x64**
- **Rust 工具链**（GNU 目标：`x86_64-pc-windows-gnu`，推荐方式见下）
- **MSYS2 提供的 binutils + gcc**（`dlltool`、`windres`、`ar`、`gcc`）：
  - 链接器已在 `bt-widget-rs/.cargo/config.toml` 中指定为工具链自带的 `rust-lld`
  - 资源编译（`build.rs` 里的 `winresource`）会调用 `windres`，而 `windres` 需要一个可用的 C 预处理器（`gcc`），所以建议安装完整的 `mingw-w64-x86_64-gcc`

> 如果不想装 GNU 工具链，也可以用 MSVC 工具链（安装 Visual Studio Build Tools 的 C++ 生成工具即可），但需要删除 `bt-widget-rs/.cargo/config.toml` 里的 `linker = "rust-lld"` 配置（MSVC 会使用 `link.exe`），且 `build.rs` 会改用 `rc.exe` 编译资源。

### 安装步骤（推荐：GNU + MSYS2）

**1. 安装 Rust**

```powershell
# 方式 A：官方 rustup（默认装 msvc；这里指定 GNU 工具链）
winget install Rustlang.Rustup
# 或到 https://rustup.rs 下载 rustup-init.exe 安装

rustup toolchain install stable-x86_64-pc-windows-gnu
rustup default stable-x86_64-pc-windows-gnu
```

**2. 安装 MSYS2 及编译工具**

到 https://www.msys2.org 安装 MSYS2 后，在 MSYS2 终端执行：

```bash
pacman -S --needed mingw-w64-x86_64-binutils mingw-w64-x86_64-gcc
```

**3. 配置环境变量**

把以下目录加入 `PATH`：

| 目录 | 作用 |
|---|---|
| `%USERPROFILE%\.cargo\bin` | `cargo` / `rustc` / `rustup` |
| `%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin` | `rust-lld` 链接器 |
| `C:\msys64\mingw64\bin` | `dlltool.exe`、`windres.exe`、`ar.exe`、`gcc.exe`（按实际安装路径调整） |

Git Bash 临时生效示例：

```bash
export PATH="/c/Users/你的用户名/.cargo/bin:/c/Users/你的用户名/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin:/c/msys64/mingw64/bin:$PATH"
```

PowerShell 永久生效（需重开终端）：

```powershell
$dirs = @(
  "$env:USERPROFILE\.cargo\bin",
  "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin",
  "C:\msys64\mingw64\bin"
)
$old = [Environment]::GetEnvironmentVariable("Path", "User")
[Environment]::SetEnvironmentVariable("Path", ($dirs + $old) -join ";", "User")
```

**4. 国内网络加速（可选）**

如果 rustup / crates.io 下载慢，可设置：

```bash
# Rust 工具链下载镜像（安装 rustup 工具链时生效）
export RUSTUP_DIST_SERVER=https://rsproxy.cn
export RUSTUP_UPDATE_ROOT=https://rsproxy.cn/rustup
```

并在 `%USERPROFILE%\.cargo\config.toml` 中配置 crates 镜像：

```toml
[source.crates-io]
replace-with = "rsproxy-sparse"

[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"

[net]
git-fetch-with-cli = true
```

> 注意：不要覆盖工程里的 `bt-widget-rs/.cargo/config.toml`（它只配置了 GNU 链接器），全局与项目的配置会自动合并。

**5. 可选环境变量**

| 变量 | 说明 |
|---|---|
| `CARGO_TARGET_DIR` | 把构建目录放到纯英文路径（个别工具对中文路径兼容不佳时可设） |
| `WINDRES` | 显式指定 `windres.exe` 路径（`build.rs` 使用 `winresource` 时识别） |
| `AR` | 显式指定 `ar.exe` 路径 |

## 编译

```bash
cd bt-widget-rs
cargo build --release
```

首次编译会下载依赖并构建 eframe/egui/tray-icon/muda 等 crate，约需 1~3 分钟。

编译完成后生成：

```
bt-widget-rs/target/release/bt-widget.exe
```

也可以运行单元测试（分类、名称清洗、编码解码、MAC 提取等）：

```bash
cd bt-widget-rs
cargo test
```

### 编译产物效果

| 项目 | 说明 |
|---|---|
| 文件 | 单个 `bt-widget.exe`，约 **4~5.5 MB** |
| 图标 | `build.rs` 使用 `winresource` 把 `assets/app.ico` 写入 exe 多尺寸图标（16~256px） |
| 子系统 | Release 下为 `windows` 子系统，双击**不弹控制台窗口** |
| 运行库 | 仅依赖 Windows 系统 DLL（user32/gdi32/shell32/setupapi/ole32/opengl32 等），**无需安装 Python、VC++ 运行库或任何第三方 DLL** |
| 跨机运行 | 把 `bt-widget.exe` 复制到任意 Windows 10/11 x64 电脑即可直接运行 |
| 静态资源 | 字体（微软雅黑 `msyh.ttc`、Segoe UI `segoeui.ttf`）在运行时从系统字体目录**内存映射**读取，不占私有内存；配置与日志写入 `%APPDATA%\BluetoothBatteryWidget\` |
| 资源占用（本机 12 线程实测） | 显示状态：工作集约 **8~15 MB**，CPU 约 **0.2%~0.5%**；隐藏到托盘：约 **4 MB**，CPU 接近 **0%** |

## 运行参数

| 参数 | 说明 |
|---|---|
| `--hidden` | 启动后隐藏到托盘（窗口移到屏幕外，保留定时刷新与托盘事件） |
| `--demo` | 使用演示数据（预览界面用，不读取真实蓝牙设备） |
| `--dump` | 调试用：打印读取到的设备列表（`key|name|battery|address|icon|connected`），建议 `cargo run -- --dump` 查看输出 |
| `--export-icon <path>` | 调试用：根据代码重新生成 `assets/app.ico` |

## 使用说明

- 按住任意卡片或深色边框拖动组件；拖动窗口四边或四角调整大小（最小 100×100）
- 大卡片直接显示设备名，小卡片悬停显示名称气泡
- 紫色渐变卡片 = 已连接，深灰卡片 = 已配对但未连接
- 右键任意位置打开设置（原生菜单）；空白处单击刷新
- 快捷键：`Esc` 隐藏到托盘、`F5` 刷新、`Ctrl+Q` 退出
- 关闭/隐藏后单击托盘图标可重新显示
- 电量 ≤ 阈值即视为低电量；未向 Windows 上报电量的设备显示 “—”
- 电量数据来自 Windows 系统缓存（PnP 属性 `{104EA319-6EE2-4701-BD47-8DDBF425BBE5}` pid 2），不是主动扫描蓝牙

## 设置与日志位置

```
%APPDATA%\BluetoothBatteryWidget\settings.ini   # 设置（与原 Python 版 INI 兼容）
%APPDATA%\BluetoothBatteryWidget\app.log        # 运行日志（超过 256KB 自动轮转一份）
```

`settings.ini` 常用项：

```ini
interval=30          # 刷新间隔（秒）
threshold=30         # 低电量阈值（%）
always_on_top=true   # 始终置顶
position_locked=false
low_notifications=true
show_unknown=true
show_disconnected=true
show_icons=true
win_w=360
win_h=116
pos_x=...
pos_y=...
```

## 目录结构

```
bt-widget-rs/
├── .cargo/config.toml        # GNU 目标链接器 rust-lld
├── Cargo.toml / Cargo.lock
├── build.rs                  # 嵌入 exe 图标与版本信息（winresource）
├── assets/app.ico            # 程序图标
└── src/
    ├── main.rs               # 入口：单实例检测、命令行参数、eframe 启动
    ├── config.rs             # 常量、INI 设置读写、开机自启、日志
    ├── model.rs              # BtDevice 数据模型
    ├── host.rs               # 隐藏宿主窗口：WM_DEVICECHANGE、单实例唤醒、气泡通知、消息框
    ├── theme.rs              # 配色与颜色工具
    ├── icons.rs              # 图标生成（托盘、窗口、ICO 导出）
    ├── win.rs                # Win32 动态加载与内存映射工具
    ├── provider/
    │   ├── mod.rs            # SetupAPI 电量读取、BluetoothApis 连接状态、注册表已配对设备
    │   └── classify.rs       # 名称清洗/解码、CoD/名称分类、电量聚合、MAC 提取（含单元测试）
    └── ui/
        ├── app.rs            # 主窗口状态机、托盘、原生右键菜单、刷新线程、通知
        ├── draw.rs           # 圆角渐变、圆弧、设备图标绘制
        ├── tile.rs           # 设备卡片绘制与动画
        ├── empty.rs          # 空状态/加载中/错误占位视图
        └── mod.rs
```

## 技术依赖

| 功能 | Crate |
|---|---|
| 窗口与自绘界面 | `eframe` / `egui`（glow 渲染后端） |
| 系统托盘与原生菜单 | `tray-icon`、`muda` |
| 注册表（开机自启、已配对设备名称） | `winreg` |
| 名称解析与编码 | `regex`、`encoding_rs` |
| 日志 | `log`（自写文件轮转日志） |
| exe 图标资源嵌入 | `winresource` |
| 原生窗口句柄 | `raw-window-handle` |

## 许可

个人项目，仅供学习与自用。
