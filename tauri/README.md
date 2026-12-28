# 剪切板记录器 · Tauri 2 版

Python + tkinter v1.1 的 Tauri 2 + Rust 重写版。功能、交互、`data\store.json` 数据格式与旧版完全一致，可与旧版双向读写。

- **交付物**：`dist\剪切板记录器.exe`（单文件免安装，3,185,664 字节 ≈ 3.04 MiB；最终构建 sha256 `44d7db00…`）；`dist\使用说明.txt`（4,768 B），`dist\` 合计 3,190,432 字节
- **源码**：`tauri\`（本目录）；旧版 `clipboard_recorder.py`、`.spec`、根目录旧 exe、`使用说明.txt`、`data\` 一律未改动
- **验收报告**：`tauri\验收报告.md`

## 构建

```
tauri\build.bat
```

使用便携工具链（`D:\AI产物\toolss\.buildtools` 的 rustc/cargo 1.100.1 + `D:\VS2022BuildTools` 的 MSVC 14.44 + WinSDK 10.0.26100），执行 `cargo build --release` 后由 `post_build.bat` 把 `src-tauri\target\release\clipboard-recorder.exe` 拷到 `..\dist\剪切板记录器.exe`。不依赖 tauri-cli / npm / 网络安装。

- **可复现构建实测**（2026-12-18）：移走 `src-tauri\target` 后直接运行 `build.bat`，一次成功（`Finished release profile [optimized] target(s) in 4m 09s`，`BUILD_EXIT=0`），产物 3,167,744 字节、`sha256=f85e0703c34657c0508ad3b6e184a14f93e725450ace0736a8eababdfcdec3b4`。之后按验收答复合并两项改动（`Cargo.toml` 启用 `serde_json` 的 `float_roundtrip` + `web/app.js` 虚拟列表 overscan 由 3 调为 24）增量重建 2m09s，产物 3,186,176 字节、`sha256=79367e04…`。滚动空白根治后再次增量构建（`view_open` 一次性下发卡片元数据 + 前端首帧后 idle 解析 + 滚动同步建卡，overscan 回 3）2m56s，当前产物 3,185,664 字节、`sha256=44d7db000f85e78703584e0e01fee33be6c5161ec30f5196c09ea978315310a9`。
- `build.bat` 为 GBK + CRLF 编码（cmd 936 直接双击可用）；`post_build.bat` 纯 ASCII。
- 仅重编本项目源码（增量）约 2 分钟；`target\` 约 1.3 GB，不要打进 `dist\`。

## 目录结构

```
tauri/
├─ build.bat / post_build.bat     构建脚本
├─ 方案.md                        方案（v2）
├─ README.md                      本文件
├─ 验收报告.md                    收尾验收：指标/回归/手工清单/结论
├─ web/  index.html style.css app.js   原生前端，零构建链
└─ src-tauri/
   ├─ Cargo.toml  build.rs  tauri.conf.json
   ├─ capabilities/default.json  最小权限（仅事件监听）
   ├─ icons/
   └─ src/
      ├─ main.rs        入口、panic hook、单实例插件、命令注册、CloseRequested 拦截
      ├─ state.rs       AppState 与数据目录解析（CLIP_DATA_DIR/CB_DATA_DIR → exe 同级 data → %APPDATA%\ClipboardRecorder）
      ├─ store.rs       Store/Item 模型（serde flatten 保留未知字段）、加载校验、防抖原子写盘
      ├─ clipboard.rs   剪贴板专用线程（260ms 轮询、自写规避、文本写入+读回校验、图片写 CF_DIB+注册 PNG、CF_HDROP）
      ├─ images.rs      DIB 解码、PNG 编码、手写 CF_DIB（白底 BGR24 bottom-up）、缩略图 round(96×scale)
      ├─ items.rs       文本/图片 id、去重置顶、add_text/add_image、trim、卡片布局估算
      ├─ commands.rs    所有 IPC 命令（view_open 一次性下发卡片元数据/copy_item/toggle_pin/delete_item/clear_all/get_thumb/get_autostart/set_autostart/save_settings/quit_app…）
      ├─ window.rs      默认/恢复几何、snapshot、托盘隐藏、show_window、quit、CloseRequested
      ├─ geom.rs        窗口几何纯计算（物理像素校验 → 逻辑像素，独立可测）
      ├─ tray.rs        托盘图标与右键菜单（打开主窗口 / 退出程序）
      ├─ autostart.rs   HKCU\...\Run 写入/读取/删除 ClipboardRecorder
      └─ log.rs         error.log / click.log
```

## 数据与兼容

- 数据目录：环境变量 `CLIP_DATA_DIR`（其次 `CB_DATA_DIR`）→ exe 同级 `data\`（可写探测）→ `%APPDATA%\ClipboardRecorder`
- `data\store.json`：`version`("1.1")、`max_items`、`record_images`、`always_top`、`minimize_on_close`、`geometry`、`items`；未知顶层字段与 item 未知字段原样保留
- 文本项：`{id: sha1(utf8文本)[40], type:"text", text, ts}`（文本最多 10 万字符）
- 图片项：`{id: sha1(PNG字节)[:20], type:"image", file:"<id>.png", thumb:"<id>_t.png", w, h, ts}`，文件在 `data\images\`
- 写盘：`store-writer` 线程 700ms 防抖 + 3s 硬上限；设置/置顶/删单条/清空/隐藏/退出 立即 `Flush` 落盘；统一 `tmp → rename`
- 双向兼容（`tauri\验收报告.md` 有完整数据）：Tauri 写 → 旧版/独立 Python 读 ✓；旧版写 → Tauri 读 ✓；`images` 文件与引用一致
- 浮点细节（已修复）：`Cargo.toml` 已启用 `serde_json = { version = "1", features = ["float_roundtrip"] }`；重建后复测「Tauri 读旧版 store 再写回」200 条 items 逐位完全一致（tsDiff=0，原 21 条 1 ULP 消失；此前 1 ULP 仅 2.38e-7 秒，只影响逐位一致、不影响显示/排序/去重）
- ⚠️ **不要与旧 Python 版同时运行**：见下方差异清单

## 功能与交互（与 v1.1 对照）

- 顶栏：搜索框（`×` 清除）+「置顶」按钮（置顶后显示「已置顶」并高亮）；页面内不加标题
- 列表：虚拟滚动（Rust 算每卡高度/行数/预览与元数据；`view_open` 单次下发全部卡片：小头部含 heights + 前 64 张首屏卡，余下完整卡片数组同包附带，前端首帧可见后用 idle 解析；滚动/搜索/删除刷新时前端前缀二分 + 直接从内存同步建卡，无需每次 IPC；overscan=3，5000 条 DOM 恒 11–16 张；图片缩略图仍经 `get_thumb` 异步加载）；卡片左侧类型色条、徽标「文本/图片」、时间、字符数或 `W × H` + 文件大小；图片缩略图高 62px
- 点击卡片 = 复制到剪贴板（700ms 高亮 + 状态栏「已复制」1.4s；失败「复制失败」）；点空白「没有点到条目」
- 搜索：`trim` 后小写子串匹配，仅文本项，重置滚动；无结果占位「当前搜索无结果」
- 状态栏：`共 N 条 · 上限 M 条` / 搜索时 `匹配 K 条 / 共 N 条 · 上限 M 条`；`清空` 按钮与右键「清空全部」→ 页内确认模态（取消/清空）
- 右键菜单：复制 / 删除 / 分隔 / 清空全部 / 退出程序
- 设置（页内模态）：最多保留条数（10–5000，超出自动删最早并删对应图片文件）、记录图片、关闭窗口时隐藏到系统托盘、开机自动启动，以及「退出程序 / 取消 / 保存」
  - 非法数字：输入框下方红字提示 + 状态栏 toast「请输入数字」，模态保持打开；重新输入即清除提示
  - 数字按 `trunc` 取整（`12.9`→12）再夹取到 10–5000；保存后立即落盘、裁剪、列表回到顶部并 toast「设置已保存」
  - 自启写入失败 toast「开机自启设置失败（可能被杀毒软件拦截）」；取消勾选托盘并保存立即销毁托盘图标
- 托盘：左键单击托盘图标打开主窗口；右键菜单「打开主窗口 / 退出程序」；不弹气泡
- 关闭窗口：勾选托盘则隐藏并继续后台记录，否则退出；退出前快照几何并落盘
- 开机自启：`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 项 `ClipboardRecorder = "<exe路径>" --startup`；`--startup` 且勾选托盘 → 静默进托盘（托盘创建失败则显示窗口）；取消勾选保存即删除该项
- 单实例：重复启动时第二个进程退出并把已有窗口唤到前台（含隐藏/最小化状态）

### 快捷键结论（对照源码逐条核实）

- **没有任何全局热键、没有系统级快捷键、没有其它业务快捷键**（不注册 RegisterHotKey，不用键盘钩子）。
- 旧 Python 源码中唯一的按键绑定是设置窗口的 `<Return>` = 保存；本版**保留设置模态 `Enter` = 保存**，并因页内模态化了确认框，额外实现：
  - 设置模态：`Enter` = 保存，`Esc` = 取消（不保存）
  - 清空确认模态：`Enter` = 确认清空，`Esc` = 取消
  - 右键菜单打开时 `Esc` = 关闭菜单
- 屏蔽：`F5`、`Ctrl+P` 被拦截；WebView 默认右键菜单被屏蔽（输入框内右键放行）；全局禁选文本（输入框放行）。

## 差异清单（相对旧 Python v1.1）

| # | 差异 | 影响 |
|---|---|---|
| 1 | **同一张图跨版本不会互相去重（PNG 编码字节不同）**：图片 id = `sha1(PNG 字节)[:20]`，旧版用 Pillow、新版用 Rust `image` crate 编码；即使像素完全相同，两次编码出的 PNG 字节也不同 → 同一张图在旧版记录过的，切到新版再复制一次会各存一条、各占一份 `images` 文件；各自版本内部去重正常。新增图与旧图不共享 id，不影响读取/显示/点击复制 | 仅影响跨版本切换时的图片去重；文本按 `sha1(utf8)` 跨版本一致，可互相去重移顶 |
| 2 | **新旧两版不可同时运行：单实例锁名不同、互不感知；同时开启时各有各的内存数据，交替写同一个 `store.json` 会互相覆盖，导致记录成批丢失**（不是合并，是后写者覆盖先写者） | 切换版本前必须先退出另一版；详见 `dist\使用说明.txt` |
| 3 | 渲染层：Tk → WebView2（系统需已安装 WebView2 Runtime；Win11 自带，Win10 新版 Edge 已装）。界面用 HTML/CSS 重画，配色/字号/布局/文案按旧版逐项对齐 | 无网/精简系统若缺 WebView2 需先安装运行时 |
| 4 | 设置界面：旧版是独立 `Toplevel` 小窗（会单独出现在任务栏/Alt-Tab）；新版是主窗口内的页内模态（按拍板实现） | 不再有独立设置窗口；内容与校验规则一致 |
| 5 | 键盘：旧版仅设置窗 `Enter`=保存；新版设置窗另加 `Esc`=取消，清空确认另加 `Enter`=确认 / `Esc`=取消（模态内按键，无全局热键） | 新增便利键，不改变鼠标操作 |
| 6 | 图片写回剪贴板：旧版只写 `CF_DIB`；新版写 `CF_DIB` 同时附加注册格式 `PNG`（勾选记录图片时读回也支持 PNG 格式兜底）。主格式仍为 `CF_DIB`，粘贴目标一致 | 提升透明/兼容兜底；对普通粘贴无感 |
| 7 | 体积/速度/内存：3.02 MiB / 冷启动约 0.95 s / 空闲整树 339.8 MB 工作集（184.3 MB 私有）vs 旧版 17.4 MiB / 约 4.2 s / 53.8 MB（27.3 MB 私有，2 进程） | WebView2 固定开销，详见验收报告 |
| 8 | 写入 `ts` 浮点末位：Tauri 写回未改动条目时 21/199 条有 1 ULP（2.38e-7 秒）差异；旧版 `json` 保留原值 | 显示到秒无影响；详见验收报告说明 |
| 9 | 日志：两者都在 `data\` 写 `click.log`（点击复制校验）与 `error.log`（异常）；新版另把 panic 位置写入 `error.log`（`panic=abort` + hook），click.log 超过 200 KB 自动截尾 | 便于排障，不影响数据 |
| 10 | 安装包：旧版为 PyInstaller 单 exe；新版同为单文件免安装 exe，未制作 NSIS 安装包（本机离线无 NSIS） | 同为零安装绿色使用 |

其余数据格式、去重/裁剪/搜索规则、图片缺失条目加载丢弃（同样只丢弃条目、不清理其 `_t.png` 缩略图，与旧版一致）、托盘、自启、几何记忆、单实例逻辑均对齐旧版。

## DPI 与窗口几何

- 保存：`inner_size()`/`outer_position()` 均为物理像素，直接拼 `"{w}x{h}+{x}+{y}"`（不再乘 scale）
- 恢复：按物理像素校验（`200 < w ≤ 主屏宽`、`200 < h ≤ 主屏高`、坐标在屏内），合法值 **÷ scale** 转逻辑像素后 `set_size/set_position`；非法回落默认值（`w=min(round(478×S), round(屏宽×0.92))`、`h=min(round(700×S), round(屏高×0.78))`、位置 `(sw−w)/2, (sh−h)/2.6`）
- 缩略图：最长边 `round(96 × scale)` 等比不放大（150% 屏为 144×…）；界面全部用逻辑 px，随系统缩放自动放大
- 最小窗口：340×380（逻辑）；设置模态 360px 宽，最小窗口下自动收窄为 316px 并完整可见
- 几何纯计算单测 6 项（`geom.rs`，可用便携 `rustc --test` 独立跑）：100/150/200% 默认几何、4K@200%、恢复 ÷scale、恢复→快照不漂移、非法值回落

## 验收指标实测（2026-12-18，本机 150% 屏 2560×1600，16 逻辑核）

测量对象：`dist\剪切板记录器.exe` 同字节副本 + 真实数据副本（200 条）；旧版为根目录 v1.1 exe 副本 + 同数据副本。

| 指标 | 目标 | Tauri 版实测 | 旧 Python 版 | 结论 |
|---|---|---|---|---|
| 单文件 exe | ≤ 8 MB | **3,185,664 B（3.04 MiB）**（最终构建；此前 3,186,176 / 3,167,744 B） | 18,216,001 B（17.4 MiB） | ✅ |
| 免安装目录 | ≤ 15 MB | **3.04 MiB**（dist = exe 3,185,664 B + 使用说明.txt 4,768 B = 3,190,432 B；首次退出后多几 KB `store.json`） | 17.4 MiB + data | ✅ |
| 冷启动：进程创建 → 主窗口可见（3 次） | 记录实测（不设硬门槛） | **约 0.95 s（1,374 / 879 / 1,017 ms，第 2、3 次中位 948 ms；验收基线）**；最终改为首帧后 idle 解析完整卡片（首屏 64 张随头部同步下发，不阻塞窗口可见） | 未按同口径复测（阶段⑥同法 explorer→可见中位约 4.2 s，仅供参考） | 记录值（WebView2 启动约 0.67 s 为固定开销；旧版明显更慢） |
| 空闲内存（静置 30 s 后整棵进程树） | 参考值（验收答复：不设硬门槛；私有 106 MB 参考在 120 MB 内） | **339.8 MB 工作集 / 184.3 MB 私有**，7 进程（app 1 + msedgewebview2 6） | **53.8 MB 工作集 / 27.3 MB 私有**，2 进程 | 记录实测（WebView2 运行时固定开销；`app.exe` 自身约 24.7 MB WS；`--disable-gpu` 参考值 317.8/106.1 MB 已否掉，保持硬件加速） |
| 空闲 CPU（静置 30 s 平均） | ≈ 0% | **0.199%（单核）≈ 0.012%（16 逻辑核整机）**，30 s 共 62.5 ms | 0.000%（30 s 共 0 ms） | ✅ 约 0% |
| 双向数据兼容 | 互读 | Tauri→Python ✓；Python→Tauri ✓ | — | ✅ |
| 逻辑回归 | 不变 | 去重/裁剪/缺图/点击复制全部 ✓ | — | ✅ |
| 文本边界 | 完整 | 5 万字 / emoji 代理对 / 多行 / 纯空白全部 ✓ | — | ✅ |
| 虚拟列表 5000 条 | DOM 有界、滚动无空白 | **DOM 卡片数 11–16**（overscan=3，内存同步建卡）；滚轮 697 帧 / 拖动滚动条到底回顶 517 帧 / 搜索后滚动 627 帧 / 滚动中删除可见卡 374 帧 **全部 0 异常帧** | — | ✅ 通过（验收报告 §六） |

> 参考（未默认启用）：给 WebView2 加 `--disable-gpu` 时 Tauri 空闲为 317.8 MB 工作集 / **106.1 MB 私有**；按拍板「不关硬件加速」保持默认。

## 自测摘要（阶段①–⑥，全部用数据副本 + `CLIP_DATA_DIR`）

详细记录见 `.workbuddy/memory/2026-12-18.md` 与 `tauri\验收报告.md`：

- 阶段①–④：文本/图片捕获与写回（CF_DIB+注册 PNG、CF_DIB/CF_DIBV5/PNG/CF_HDROP 读取）、去重裁剪、虚拟列表 5000 条、搜索、右键、清空确认、置顶、托盘隐藏、单实例唤出、静默启动、自启注册表读写恢复
- 阶段⑤：设置模态全流程（回填/非法数字/夹取/裁剪/托盘/自启/退出程序）、150% 实机最小窗、200% 等效视口、几何单测
- 阶段⑥ / 收尾验收：从零构建、冷启动、空闲内存/CPU、双向兼容、逻辑回归、文本边界、5000 条 DOM、文档交付
- 最终滚动修复（§六）：`view_open` 一次包下发（头部+主体帧）+ 首帧后 idle 解析 + 滚动同步建卡，5000 条三类滚动操作及滚动中删除均 0 空白帧

## 未做 / 需你手工确认

- **NSIS 安装包**：本机离线环境无 NSIS，未制作；现为单文件免安装 exe。后续有 NSIS 时按 per-user 安装到 `%LOCALAPPDATA%\Programs\剪切板记录器`、卸载不删 `data` 即可，不影响现有代码。
- **需人工验证项**（清单与步骤见 `tauri\验收报告.md` 第二节）：图片粘贴到微信/QQ/Word/WPS、托盘、单实例、开机自启注册表、150%/200% 缩放及跨屏拖动、窗口几何记忆。
- **多显示器跨屏拖动**：开发机为单屏，未能实测；几何恢复按主屏校验（与旧版一致）。


## 验收后四项答复处理（2026-12-18 14:05）

- **ts 1 ULP**：已按答复在 `Cargo.toml` 启用 `serde_json` 的 `float_roundtrip`，未单独重编，合并到 overscan 调整的构建中生效；复测 Tauri 读旧版 store 再写回，200 条 items 逐位完全一致（tsDiff=0）。
- **缺图 `_t.png` 残留**：不改，保持与旧版 `_load` 行为一致。
- **冷启动 / 内存**：按答复接受现状、不设硬门槛、`--disable-gpu` 否掉（保持硬件加速）；本文指标表按实测值记录并保留旧版同口径对比。新构建复测冷启动 3 次：1,496 / 1,039 / 1,033 ms，第 2、3 次中位 1,036 ms。
- **虚拟列表**：按答复在滚轮快速滚动 + 拖动滚动条校验未全通过后把 overscan 调到 24；随后按确认思路改为 `view_open` 一次性下发卡片元数据（不用 20 次分块 `view_cards` 预取）、首帧后 idle 解析、滚动同步建卡，overscan 回 3。最终实测三类滚动操作与滚动中删除均 0 空白帧，DOM 11–16 张，详见 `验收报告.md` §六。

## 常见问题

- **为什么和旧版同时开着会丢记录？** 见差异清单第 2 条：两版单实例锁不同、互不感知，各写各的 `store.json` 会互相覆盖。请只运行其中一个版本。
- **同一张图从旧版切到新版后为什么多了一条？** 见差异清单第 1 条：PNG 编码字节不同导致 id 不同，跨版本不会互相去重。
- **想换回旧版**：退出 Tauri 版，直接运行根目录旧 exe 即可；`store.json` 与 `images\` 完全兼容。
- **exe 换目录后自启失效**：注册表记的是绝对路径，到设置里重新勾选「开机自动启动」并保存。
- **托盘图标找不到**：Win11 会把新图标收进任务栏 `^` 溢出区，拖到任务栏上可固定。
- **缺少 WebView2**：Win11 自带；Win10 一般已随 Edge 安装，若报错请安装 Microsoft Edge WebView2 Runtime。
