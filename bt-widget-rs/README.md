# 蓝牙电量 · Rust 重构版

对应原 Python 工程（`bt_config.py` / `bt_provider.py` / `bt_theme.py` / `bt_widgets.py` / `bt_device_power.py`）的 Rust 实现，界面使用 `eframe/egui` 自绘。

## 产物

- 上级目录的 `蓝牙电量RUST重构版.exe`（由 `target/release/bt-widget.exe` 复制改名而来）
- 单文件、无控制台窗口，大小约 5.5 MB，只依赖 Windows 系统 DLL，可直接复制到其他 Windows 10/11 x64 电脑运行，无需安装 Python 或任何运行库
- 原 Python 版备份为上级目录的 `蓝牙电量-Python旧版.exe`

## 运行参数

- `--hidden`：启动后隐藏到托盘
- `--demo`：使用演示数据（预览界面）
- `--dump`：调试用，打印读取到的蓝牙设备列表（仅 debug 构建有控制台输出）
- `--export-icon <path>`：调试用，重新生成 `assets/app.ico`

设置与日志仍保存在 `%APPDATA%\BluetoothBatteryWidget\`（`settings.ini` 与 `app.log`），与原 Python 版配置兼容。

## 模块对应

| Rust 文件 | 原 Python 模块 | 说明 |
|---|---|---|
| `src/config.rs` | `bt_config.py` | 常量、INI 设置读写、开机自启、日志 |
| `src/provider/classify.rs` | `bt_provider.py` 工具函数 | 名称清洗/解码、CoD 与名称分类、电量聚合、MAC 提取（含单元测试） |
| `src/provider/mod.rs` | `bt_provider.py` 主体 | SetupAPI 电量读取、BluetoothApis 连接状态、注册表已配对设备 |
| `src/theme.rs` / `src/icons.rs` | `bt_theme.py` | 配色、托盘/窗口/EXE 图标生成 |
| `src/ui/draw.rs` / `tile.rs` / `empty.rs` | `bt_widgets.py` | 自绘卡片、电量环、动画、空状态 |
| `src/ui/app.rs` | `bt_device_power.py` | 主窗口状态机、托盘、原生右键菜单、刷新线程、通知 |
| `src/host.rs` | `bt_device_power.py` 中的 Win32 部分 | 隐藏宿主窗口（WM_DEVICECHANGE、单实例唤醒、节拍）、气泡通知、消息框 |

## 构建

需要 Rust 工具链（`x86_64-pc-windows-gnu`）以及 `dlltool`、`windres`、`ar`（MSYS2 binutils），并保证 `windres` 能用 C 预处理器；本机环境位于：

- `C:\Users\yy132\.cargo\bin`
- `C:\Users\yy132\tools\mingw64\mingw64\bin`

```bash
cargo build --release
cargo test
```

产物在 `target/release/bt-widget.exe`。`.cargo/config.toml` 已配置使用 `rust-lld` 链接器。`build.rs` 会把 `assets/app.ico` 作为图标资源嵌入 exe。
