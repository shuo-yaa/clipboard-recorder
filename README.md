# 剪切板记录器

Windows 剪切板历史记录工具：自动记录复制/剪切的文本与图片，重复内容只保留一条并置顶，点击即可再次复制。当前版本为 Tauri 2 + Rust 实现（单文件免安装 exe，约 3 MB），同时保留早期 Python + tkinter 版本源码。

## 功能

- 文本 / 图片剪贴板记录，同内容去重并刷新时间
- 图片缩略图、尺寸与文件大小显示
- 虚拟列表（5000 条流畅滚动）、搜索（仅文本）、置顶、右键复制/删除/清空/退出
- 设置：最多保留条数（10–5000）、是否记录图片、关闭时隐藏到系统托盘、开机自动启动
- 系统托盘、单实例唤出、窗口位置/大小记忆、高 DPI 适配
- 数据保存在程序同级 `data\`（或环境变量 `CLIP_DATA_DIR` 指定目录），`store.json` + `images\`，格式与 Python 版完全兼容

## 直接使用

运行 `dist\剪切板记录器.exe`（免安装，需要系统已安装 Microsoft Edge WebView2 Runtime；Win11 自带）。

详细使用说明见 `dist\使用说明.txt` 与根目录 `使用说明.txt`。

## 源码结构

```
clipboard_recorder.py       早期 Python + tkinter 版（v1.1，单文件）
make_icon.py                Python 版图标生成脚本
剪切板记录器.spec            PyInstaller 打包配置
使用说明.txt                早期 Python 版使用说明
dist/
  ├─ 剪切板记录器.exe        Tauri 版单文件可执行程序
  └─ 使用说明.txt            Tauri 版使用说明
tauri/                      Tauri 2 + Rust 版源码与文档
  ├─ web/                   原生 HTML/CSS/JS 前端（index.html / style.css / app.js）
  ├─ src-tauri/             Rust 后端（剪贴板、存储、托盘、窗口等）
  │  ├─ src/                main / clipboard / store / items / window / tray / commands …
  │  ├─ icons/              窗口与程序图标（32x32 / 128x128 / 128x128@2x / icon.ico）
  │  ├─ capabilities/       Tauri 权限配置
  │  ├─ Cargo.toml / Cargo.lock / tauri.conf.json / build.rs
  ├─ README.md              构建、模块说明、实测指标、与旧版差异
  ├─ 方案.md                Tauri 重写方案
  ├─ 验收报告.md            验收测试记录
  ├─ build.bat              Windows 构建脚本
  └─ post_build.bat
```

## 构建 Tauri 版

依赖 Rust（stable）、MSVC Build Tools、Windows SDK 与 WebView2。当前仓库里的 `tauri\build.bat` 指向开发机上的便携工具链路径（`D:\AI产物\toolss\.buildtools` 等，**文件为 GBK 编码**，因为路径含中文），换机器请按实际环境修改路径后执行：

```bat
cd tauri
build.bat
```

产物复制到 `dist\剪切板记录器.exe`。详细模块、技术选型、实测指标与与旧 Python 版的差异清单见 [`tauri/README.md`](tauri/README.md) 和 [`tauri/验收报告.md`](tauri/验收报告.md)。

## 注意事项

- **不要同时运行新（Tauri）旧（Python）两个版本**：单实例锁不同、互不感知，会互相覆盖同一个 `store.json` 导致记录丢失。
- **同一张图片跨版本不会互相去重**：图片 id 基于 PNG 编码字节的 SHA-1，旧版 Pillow 与新版 Rust `image` 编码字节不同。
- 本仓库不包含个人剪贴板数据（`data\`）与构建缓存（`target\`）。
