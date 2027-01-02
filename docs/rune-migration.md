# Aura 桌面端迁移到 Rust + Rune

**当前：Windows 独立版和 DSH 组件已切换到 Rune。** 参见[独立版使用指南](windows-guide.md)、[插件试用](#4f-dsh-宿主与组包)和[隔离升级演练](windows-ga-verification.md#rune-独立版升级演练)。[公开索引](../distribution/dsh/index.json)中的 `0.1.0-preview.5` 已使用 Rune，Stage 8–11 的改动尚未发布。正式签名、原始发布客户端升级、ARM64 真机、无 WebView2 的干净系统、混合 DPI、双显卡、输入法和读屏体验仍需独立验收。

在仓库根目录用 PowerShell 7.2 或更高版本运行 `./native/scripts/stage4.ps1 -Step Manage`，打开[本机开发版管理窗口](#4d-精简管理中心)。只用方案和应用两页且不读取历史时使用 `-Step Profiles`。只想查看五页示例、不保存更改时使用 `-Step Manual`。四种开发与发行配置的检查入口见[贡献指南](../CONTRIBUTING.md#验证改动)。

运行 `./native/scripts/stage4.ps1 -Step Capture -Theme Dark -Language zh-CN` 可保存五页示例窗口截图，英文浅色使用 `-Theme Light -Language en`。截图只取新建预览进程的客户区，放在 `artifacts/rune-stage4/Capture-*`，不会覆盖首页图片。

## 架构边界与隔离

| 归属 | 决策 |
| --- | --- |
| 桌面入口 | `native/` 与 `src-tauri/` 各有 Cargo 工作区、工具链、`Cargo.lock` 和构建目录。Rune 与 Tauri 各自管理主线程和窗口，不互相链接。每次只允许一个入口接管真实划词、快捷键和写入。 |
| 共享逻辑 | [aura-core](../src-tauri/crates/aura-core/src/lib.rs) 只用标准库，无 I/O。Rune 通过路径依赖复用 `src-tauri/crates/aura-runtime`，两个工作区分别锁定依赖。 |
| 公共接口 | 只暴露标准库类型、Aura 数据与错误、[TranslationEventSink](../src-tauri/crates/aura-runtime/src/translate.rs) 等自有 trait。窗口句柄留在平台适配层。禁止将 Tauri、Rune、`windows`、Tokio、reqwest 类型跨工作区传递。 |
| 异步执行 | 默认由 `aura-runtime` 在每个进程中用一条专用线程驱动一个 Tokio 单线程运行时，阻塞工作限并发。壳层提交命令、接收事件，不注入执行器。退出时停止接单、取消请求、清理 MCP 子进程、限时收尾并显式关闭运行时。 |
| 数据隔离 | 首次读写前显式指定 [RuntimeScope](../src-tauri/crates/aura-runtime/src/scope.rs)，禁止根据管道连接或 `ready` 时序推断。开发版使用 `aura-translation-native-dev` 或 `aura-translation-dsh-native-dev`；DSH Rune 预览包使用 `aura-translation-dsh-rune`。目录不可用则停止，禁止回落到其他路径。 |
| 防误写 | 独立发行版承接旧数据及凭据。开发版和插件禁写正式启动项。兼容测试只加载隔离副本和测试凭据，拒绝指向正式目录的路径或联接。正式接管前确保旧进程退出。 |

## Rune 特性与系统能力

锁定 [OpenCode v2.6.0 使用的 Rune](https://github.com/anomalyco/opencode/blob/v2.6.0/packages/desktop/Cargo.toml) 提交 `ee8292efbc2fae95cba793cdda7db67c8221f25f`，升级单独评审。关闭[默认特性](https://github.com/anomalyco/rune/blob/ee8292efbc2fae95cba793cdda7db67c8221f25f/crates/rune/Cargo.toml)，优先用系统字体。

| 构建 | Rune Features | 用途 |
| --- | --- | --- |
| A 最小 | `desktop-shell`、`text-full` | 测量基础开销，不能据此判定 CPU 浮层或编辑能力 |
| **B 默认** | A + `cpu-boot`、`text-edit`（含选择）、`accessibility` | Windows 正式路线，覆盖透明浮层和可编辑普通窗口 |
| C 画质对照 | B + `uber-shaders` | 100% 缩放手测未见明显收益，仅保留对照。默认关闭 `layer-effects`、媒体和浏览器特性 |
| 自动化 | 按需启用 `headless`、`tooling` | 元素树、脚本交互及关键截图。测试工具和开发面板不进正式包 |

| 现有能力 | Rune 侧替代与约束 |
| --- | --- |
| 托盘、`global-shortcut` | Rune 托盘和 [shortcuts](https://github.com/anomalyco/rune/blob/ee8292efbc2fae95cba793cdda7db67c8221f25f/crates/rune/src/shortcuts/windows.rs)。保留暂停、动态菜单与[注册冲突回滚](../src-tauri/src/lib.rs#L1299)。 |
| `clipboard-manager` | Win32 文本读写，沿用[变化监听](../src-tauri/crates/aura-runtime/src/windows_events.rs)、序列号和自复制抑制。关闭监听后不读，取词拒绝时不能回退读取剪贴板。 |
| 操作反馈 | 在操作所在页面显示简短提示；快捷键冲突同时在托盘显示。省去独立通知中心。 |
| `single-instance`、开机启动 | Windows 适配层按用户与会话互斥，仅转发允许的唤起动作。保留 `--login`、`--settings`、`--translate` 语义及[启动项归属](../src-tauri/src/autostart.rs)。 |
| [文件选择器](../src-tauri/src/transfer/dialog.rs) | 优先用 `native-file-dialog` 的 [STA 实现](https://github.com/anomalyco/rune/blob/ee8292efbc2fae95cba793cdda7db67c8221f25f/crates/rune/src/file_dialog/windows.rs)。验证 JSON 过滤、取消、覆盖确认、不写最近文件及随窗口清理。禁止将 [with_raw_handle](https://github.com/anomalyco/rune/blob/ee8292efbc2fae95cba793cdda7db67c8221f25f/crates/rune/src/window/handle/requests.rs#L245-L256) 借出的 HWND 带出回调。 |
| `updater`、`guest-trial` | 独立版改用 Rust 更新器，DSH 和 Scoop 由各自渠道更新。Rune 不迁移游客在线试译、端点及专属词库，保留已配置服务的试译。旧构建保留[排除检查](../scripts/check-trial-bundle.mjs)，新产物也须验证。 |

## Stage 0 · 最小技术探针（Go）

2026-12-29，Windows x64 的 0A 构建、0B 浮窗复验及微软拼音手测通过。全路径优先纯 CPU，托盘不预热 GPU。DX12 和 WARP 仅作对照与降级验证。

| 项目 | 定案与验证 |
| --- | --- |
| 工具链与构建 | [Rust 1.99.1](../native/rust-toolchain.toml) + [B 组](../native/crates/aura-spike/Cargo.toml)，关闭 `uber-shaders`。Windows MSVC 使用 [`+crt-static`](../native/.cargo/config.toml)，已消除 `VCRUNTIME140.dll` 直接依赖。 |
| 划词浮层 | [方案 A](../native/crates/aura-spike/src/overlay.rs) 使用 `RendererKind::Cpu`。弹出时锁定屏幕和锚点，固定透明画布，文字与卡片高度在同一帧缓动更新。已验证选区与焦点保持、按钮命中、透明区和阴影穿透。 |
| 普通窗口 | 默认 `CpuFirst::Only`，不主动启动 DX12。150% 应用内缩放下完成流式追加、滚动及调整窗口大小。微软拼音候选框跟随正常，组词时 Enter、Esc、Backspace 符合预期。 |
| 资源与降级 | 冷托盘及 CPU 气泡均未观察到 GPU 设备创建。收起 330 秒时私有工作集分别约 2.90 和 4.95 MB。DX12 对照约 301 秒后显存归零。强制 WARP 收起、重开和滚动通过。 |
| DSH | [受限启动](../native/scripts/smoke-dsh.mjs)通过，保留环境白名单与 System32 PATH。空缓存及隔离目录拒写时均能出帧，协议流无污染，退出无残留。 |

**待验项**　4F 已完成 DSH ARM64 的 MSVC 交叉链接。ARM64 真机、真实多屏混合 DPI、双显卡独显休眠、多品牌第三方输入法另行验收。

[测量入口](../native/scripts/measure.ps1)与[自动判定](../native/scripts/summarize.mjs)保留在仓库，原始记录位于本地 `artifacts/rune-spike/`。

## Stage 1–5 · 先完成 DSH 闭环

| 阶段 | 交付与验收 |
| --- | --- |
| Stage 1 · 原生划词图标与浮窗 | 显式启动后[读取真实选区](../src-tauri/crates/aura-runtime/src/selection/win32.rs)，仅用可控延迟的固定中英文流。还原图标、明暗主题、固定、复制与关闭。旧分片不得覆盖新选区，关闭后可再次唤起。Rust 与 Svelte 共用 [en.json](../ui/lib/locales/en.json) 和消息测试样例。 |
| Stage 2 · 共享运行时与桌面服务 | 抽取 `aura-runtime`，接通托盘、快捷键、剪贴板、按应用规则和模拟宿主。纳入 [MCP HTTP/stdio](../src-tauri/crates/aura-runtime/src/mcp.rs) 与 [Job Object 清理](../src-tauri/crates/aura-runtime/src/mcp_job.rs)，DSH 排除独立服务执行路径。验收流式增量、用量、重试、撤权、取消及宿主断开。 |
| Stage 3 · 双语编辑与历史 | 重建 `TranslationWindowView`、`TranslationPopup`、语言选择、历史列表与回放确认。保留草稿、原方案及 MCP 绑定校验。验证 IME、键盘与屏幕阅读器、重译和回放不重复发送。 |
| Stage 4 · DSH 管理中心与翻译浮窗 | [按 4A–4F 分步交付](#交付顺序)。覆盖账号授权与计费、触发、应用、方案术语、历史隐私、译文浮窗及手动输入。调整[构建](../scripts/dsh/build.ps1)、[组包](../scripts/dsh/package.mjs)与 [CI](../.github/workflows/dsh.yml)。保留 `aura-dsh.exe`、架构选择和完整性校验。在无 WebView2 环境验证组件，另用真实 DSH 验证启停、翻译、取消。 |
| Stage 5 · 独立版完整设置与旧数据兼容 | 补齐服务商、凭据、代理、MCP 工具与执行授权、开机启动。用隔离副本验证首次读取、保存后旧版回读、受损数据恢复和[保存失败保留旧凭据](../src-tauri/crates/aura-runtime/src/settings_commit_tests.rs)。 |

**请求与写入**　按窗口实例和请求编号区分任务，自动选区另验令牌。发送与重试前复核服务、代理、暂停、敏感内容及授权。仅自动重试连接建立失败；已收到部分结果、HTTP 5xx 或执行结果不明时停止。关闭或替换后丢弃迟到事件，按最新策略仅为有效成功请求写一次历史。保留 [选区竞态](../src-tauri/src/selection.rs) 和 [窗口重建](../src-tauri/src/translate.rs) 用例。

**DSH 协议 v2**　拆开[绑定宿主与发送就绪](../src-tauri/crates/aura-runtime/src/host/mod.rs)。校验 `hello` → 确定宿主与数据作用域 → 启动管道、事件循环、托盘与请求处理 → 发送 `ready` → 按需开窗。就绪前失败走 `startup`。保留旧组件的 [`webview` 分支](../packages/host-sdk/index.js#L140-L149)。就绪后开窗失败单独诊断，不重发握手、不切换账号。`stdout` 只写协议帧。

**界面与测试**　保留 `DashboardService`、`DashboardApps`、`ProfileManager` 的关键操作，简化 `DashboardOverview` 装饰和加载动画，复用 [dashboardArt](../ui/lib/dashboardArt.ts) 必要图标及[许可](../static/Lucide-LICENSE.txt)。按行为迁移旧测试。Rust 测规则与竞态，Rune Headless 测组件树和交互，原生窗口行为由 Windows 实测。

## Stage 2 开发版验证

在仓库根目录用 Windows x64、PowerShell 7、Node 24 和对应的 Rust/MSVC 工具链运行。性能脚本还需要 Python 3、`dumpbin` 和 Windows 的 Process V2、GPU Process Memory、GPU Engine 计数器。每次运行在 `artifacts/rune-stage2/` 下新建目录。

```powershell
./native/scripts/stage2.ps1 -Step Manual
```

首次编译或源码变更后，Release 链接可能需要几分钟。**请等到终端显示「划词监听已就绪（PID …）」并保留该终端**。`Evidence:` 指向本次日志目录；若已返回 PowerShell 提示符且没有就绪提示，查看其中的 `link-standalone.log` 和 `standalone/result.json`（若已启动）。

这个入口启动独立版和一个只监听 `127.0.0.1` 随机端口的 HTTP/SSE 服务。在记事本里拖选一段非敏感示例并点击图标，气泡会逐步显示「本机回环已收到：」和实际选区。可传 `-SourcePid 1234` 限定测试编辑器的进程。剪贴板和快捷键初始关闭，托盘变更仅在本次运行生效。测试固定、滚动、复制、替换、暂停、关闭，再从托盘退出；回环服务随之停止。此模式不加载开发配置、方案和密钥，不记录历史。固定模拟流单独用 `--listen --mock` 启动。

**自配服务。** 在 `native/` 下执行 `cargo +1.99.1 run --locked --target x86_64-pc-windows-msvc -p aura-desktop -- --listen`，首次启动会建立独立的 `%APPDATA%\aura-translation-native-dev\config.json`。先退出，在此开发目录配置服务，再按同一命令启动。不要拷贝生产文件或凭据。示例（将模型名替换为已安装的本机模型）：

```json
{
  "provider": "ollama",
  "api_base_url": "http://localhost:11434/v1",
  "model": "local-model",
  "source_lang": "auto",
  "target_lang": "Chinese",
  "aura_mode_enabled": false,
  "desktop": { "selection": "icon", "local_only": true, "history": "none" }
}
```

`desktop.selection` 可选 `off`、`icon`、`modifier`、`instant`。`desktop.rules` 以应用标识为键，可限制 `enabled`、`trigger`、`profile`；全局关闭划词时应用规则不能开启它。`aura_mode_enabled` 单独控制复制后翻译。多方案使用同目录的 `profiles.json`，有方案时以其活动项为准。运行中检测到配置或方案文件变更会拒绝继续使用旧授权，需重新启动。联网服务同时需要 `local_only: false` 和 `--allow-remote`；MCP 需确认完整地址，stdio 还需要 `--approve-stdio` 和匹配命令、参数、环境名、凭据来源的 `stdio_approval`。不要把密钥放进命令行。联网和工具执行可能产生费用或把文字发送给第三方。

| `-Step` | 检查内容 |
| --- | --- |
| `2A` | 两个工作区各自的锁定依赖元数据、回归与 x64 链接、作用域、ACL、词库。存在旧基线时逐名生成 `coverage.json`。 |
| `2B` | 相同隐藏 Edit 控件选区和回环响应、流式解析、撤权与重试、MCP HTTP/stdio、进程树、宿主管道。 |
| `2C` | Windows 事件窗口、应用规则、无系统剪贴板读写的阻断测试、真实快捷键冲突和 Rune 布局。 |
| `2D` | 分别链接两个 x64 Release，记录直接导入、单文件 ZIP、受限 SDK 启动、断流与实际 CPU 气泡。持续约六分钟，另计构建时间。 |

DSH 使用 `--no-default-features --features dsh-companion`。开发组件只在父进程通过 v2 握手后启动，默认不监听取词、不调用账号。SDK 启停测试断言原始启动参数，再在测试进程附加 `--stage2-idle`，防止 Windows 已知文件夹解析到用户的开发目录。业务测试通过 SDK 的 `connect` 连接显式合成负载，宿主模拟探测、增量、用量及取消。独立版走回环 SSE。二者均关闭真实输入、历史和气泡命中；先后启动，活动阶段错开，收起后的空闲观察期重叠。`summary.json` 的内存单位为字节，CPU 百分比以一个逻辑核为 100%，时间单位为毫秒。首帧及间隔取数据更新后的 `after_presented` 确认，包含模拟服务发包节奏，不能作为显示器刷新率。数据仅用于开发回归，真实账号、分发包和人工交互另行验收。

## Stage 3 双语编辑器试用

此入口保留为早期开发和回归基线。Stage 4 已调整产品方向：划词和复制后只展示译文，手动翻译按需展开输入框。管理中心没有单独的双语编辑器入口。

在仓库根目录用 PowerShell 7 运行。若之前的 Aura 原生开发版仍在运行，先从该开发版托盘退出。

```powershell
./native/scripts/stage3.ps1 -Step Manual
```

等终端显示「双语编辑窗口已就绪（PID …）」后，保留终端。此入口启动 `--editor`，不注册划词、剪贴板监听和全局快捷键。两个示例方案都将文本发往本机随机端口的 HTTP/SSE 回显服务，不调用模型。请用非敏感样例，草稿和历史只在本次进程中保留。复制按钮会写系统剪贴板。

1. 在左栏用中文输入法组词，验证候选框、Enter、Esc 和退格。普通 Enter 换行，Ctrl+Enter 翻译；可用 Tab 切换控件。试用两栏选择与复制、长文滚动、Ctrl+Z 撤销及重做。
2. 提交后继续修改左栏，右栏显示上一份提交的结果。试用取消、重译、语言和方案切换。Ctrl+S 保存草稿，Ctrl+N 新建；有未提交修改时检查取消、放弃及保存。
3. Ctrl+H 打开历史。搜索原文、译文或方案，点状态和语言对循环筛选。在详情中载入只供查看；重译时先核对原方案与当前方案的目的地，再确认发送。试用单条删除与清空。
4. 固定、移动和调整窗口大小，关闭后从托盘的「翻译窗口」重开，核对草稿、位置、尺寸和置顶。用托盘的「退出」结束试用。

**自配服务与存储。** 使用上节的隔离开发配置，把启动参数 `--listen` 改为 `--editor` 即可单独运行旧编辑器。编辑器内切换方案和语言仅影响本窗口。首次授权和配置变更遵循 Stage 2 的规则。回放前重新核对记录、方案、服务地址、模型及 MCP 启动绑定。旧的 stdio 记录缺少绑定时，原方案回放会被拒绝。

自配服务模式以 `editor-window.json` 保存位置、尺寸和置顶。允许记录手动历史时，明确保存的单份草稿写入同一开发目录的 `editor-draft.json`，下次启动恢复。草稿包含原文、语言和方案 ID，按明文保存；不保存译文、启动参数或凭据。关闭历史时草稿仅存于内存。提交上限为 32,000 个字符，持久化草稿另做敏感信息检查。

**验证。** `./native/scripts/stage3.ps1 -Step Test` 运行原生和共享 Rust 回归，存在旧基线时逐名比对。`-Step Measure` 链接 x64 Release，临时置顶本次测试窗口，使用合成文本和本地回环，检查流式编辑、回放请求数、草稿及窗口恢复。测量时保持桌面可见，不操作该窗口。结果位于 `artifacts/rune-stage3/`，内存为字节。`drawIntervalsMs` 包含程序化滚动和服务发包的节奏；`updateToAckMs` 记录从状态更新到 Rune `after_presented` 回调的时间。Windows CPU 后端以事件循环确认绘制，不能据此推算物理显示延迟。真实中文输入法和读屏体验需人工验证。

## Stage 4 管理中心与翻译浮窗

### 4A / 4B 视觉验收

在 Windows x64 的仓库根目录用 PowerShell 7.2+ 运行[预览脚本](../native/scripts/stage4.ps1)。使用 Rust 1.99.1、MSVC（含 `dumpbin`）和 Windows SDK，无需 Node 服务。首次 Release 构建可能需要几分钟，等终端显示「管理中心已就绪（PID …）」。

```powershell
./native/scripts/stage4.ps1 -Step Manual
```

默认中文、深色；也可传 `-Theme Light -Language en` 或 `-Theme System`。关闭窗口即退出。此入口只在独立版开发程序中使用 `--center-preview`，不启动宿主管道、翻译服务、托盘或桌面监听，不读取已安装应用、配置、凭据和真实历史。开关、暂停和快捷键只在预览内模拟，不向系统注册快捷键或发送翻译请求。所有更改仅保留至本次退出。

| 检查位置 | 建议操作 |
| --- | --- |
| 窗口 | 在默认 1040 × 716 和最小 740 × 530 之间调整窗口，检查 72 点窄导航、52 点标题栏、按钮命中和文字边界。左下角查看键盘操作，右上角切换语言和主题。 |
| 概览 | 切换方案，检查语言方向和「预览浮窗」的示例译文。试用暂停、恢复、关闭划词、启用复制后翻译时取消确认，以及模拟快捷键选择。 |
| 方案 | 浏览另一项，核对行高亮与「使用中」标志。明确启用后返回概览，检查当前方案。 |
| 应用 | 用 Ctrl+F 搜索示例应用，切换权限、指定方案与划词方式，返回概览检查允许数。再次进入保留搜索条件。 |
| 历史、设置 | 选中历史条目，对照原文与译文。切换模拟账号开关，观察概览的暂停原因。右下角还原示例会保留所选语言和主题。 |

Ctrl+1 至 Ctrl+5 切换页面。下拉菜单可用方向键移动，Enter 确认，Esc 取消并还原焦点。`./native/scripts/stage4.ps1 -Step Test` 运行管理中心的 Rune Headless 测试。日志、隔离目录与程序副本保存在 `artifacts/rune-stage4/`。

### 4C-1 翻译方案管理

在 Windows x64 的仓库根目录运行，构建环境与预览相同。此窗口与原生独立开发版共用单实例锁。如果已有该开发版在运行，请先保存工作并退出。

```powershell
./native/scripts/stage4.ps1 -Step Profiles
```

独立版入口 `--profiles` 提供方案（Ctrl+2）和应用（Ctrl+3）两页。它在 Windows 漫游应用数据目录的 `aura-translation-native-dev` 下读写 `config.json` 和 `profiles.json`，首次打开会初始化缺失的默认配置。**方案名称、提示词、术语和应用规则路径以明文保存，请勿填写密钥或敏感内容。** 不启动托盘、桌面监听、翻译服务或 MCP 进程，不加载或改写历史记录。主题和界面语言只在本次窗口中有效。DSH 组件仍要求宿主握手。

| 操作 | 预期结果 |
| --- | --- |
| Ctrl+N 新建 | 填写名称、语言方向和自定义提示词。开启「智能双向」后选择第二语言和首选语言。空白或重复名称、冲突语言会提示修正。 |
| Ctrl+S 保存 | 列表底色表示浏览项，勾号标出使用中的方案。保存新方案后勾号仍在原处。编辑使用中的方案会更新其当前配置。 |
| 复制、修改 | 新建沿用当前生效方案的服务和模型；复制以浏览项为模板，保留语言、提示词、术语和输出偏好。新方案不继承密钥、MCP 地址、启动参数、凭据环境变量或执行授权。服务配置在此页只读。 |
| 切换方案或关闭 | 未保存时可保存、放弃或取消。保存失败保留草稿。磁盘内容发生冲突时，先复制要保留的修改，再重开窗口。`Manual` 示例关闭后全部丢弃。 |
| 启用、重启 | 在确认框核对服务、模型和语言，再次打开应保留勾号。下次启动原生开发版翻译时使用新配置。启用不会授予联网或启动程序的权限；需要密钥的服务仍须单独配置凭据。 |
| 删除 | 先启用另一方案，再删除未被应用规则绑定的方案。确认后同时清理该方案在开发版凭据库中的条目。 |

### 4C-2 个人术语库

在方案页选择「个人术语库」。每行一组，支持 `原词 = 译词` 和 `原词 → 译词`，例如：

```text
rendering = 渲染
workbench → 工作台
```

- 提示词和术语共用同一份方案草稿。切换标签不会丢掉输入；Ctrl+S 一起保存。新建时术语为空，复制后两份可以独立修改。清空后保存即可移除该方案的术语。
- 术语按原词去除首尾空格并忽略大小写检查。同一原词有多个译法、缺少分隔符或一侧为空时会提示行号。允许空行。旧方案中的自由文本备注可以原样保留，修改术语库时需要整理成词对。
- 翻译时，方案的提示词和术语可能随原文发送给对应服务。管理窗口不会主动发起翻译。

### 4C-3 应用规则

1. 进入应用页，首先显示已保存的规则。点刷新图标列出有可见窗口的应用，或点「选择应用」选取本机 EXE。选择文件不会运行程序。刷新与选择都不写配置，设置规则后才保存。预览入口只使用六个示例应用。
2. 用 Ctrl+F 按应用名或程序文件名搜索，也可筛选允许、禁止和自定义规则。默认权限影响没有单独指定权限的应用。行内开关切换回默认值时，清除该项权限覆盖，保留已选方案和划词方式。
3. 在应用行的「翻译方案」列选择固定方案，或选择「跟随当前方案」。确认时核对应用名、文件名、语言和服务。固定方案用于该应用的自动翻译，不改变全局生效方案。已绑定的方案须先解绑才能删除。
4. 在「划词方式」列选择跟随全局、点击图标、按住修饰键、选中即译或不划词。全局划词关闭、应用被禁止或处于暂停状态时，应用规则不能开启划词。设置规则不会开启复制监听、绕过仅本机限制或授予执行权限。
5. 两页的 `Profiles` 工具保留逐项确认。完整管理中心在扩大权限、切换服务或还原规则时确认，其他修改直接保存。行尾还原按钮清除该应用的权限、方案和划词方式覆盖。

应用规则使用现有 Windows 路径匹配和版本目录归并逻辑。列表只显示名称及文件名。`-Step Test` 在隔离目录内验证术语冲突、应用绑定、权限、失败恢复、凭据和历史保护，并用合成文本经本机回环核对按应用选中的术语是否进入翻译请求。

### 4D 精简管理中心

```powershell
./native/scripts/stage4.ps1 -Step Manage
```

Ctrl+1 至 Ctrl+5 依次打开概览、方案、应用、历史和设置。右上角切换深色、浅色、跟随系统和中英文。完整管理中心记住外观，普通设置选完即保存。授权、扩大数据访问范围、改用其他翻译服务和破坏性操作保留确认。

| 入口 | 行为 |
| --- | --- |
| 独立开发版 `--manage`（上面的 `Manage` 命令） | 默认进入概览，使用 `%APPDATA%\aura-translation-native-dev` 和开发版单实例锁。关闭窗口即退出。只允许本机翻译，保存触发偏好但不监听桌面、不注册全局快捷键。 |
| 独立开发版 `--listen` | 按 Stage 2 的自配服务方式启动。从托盘打开管理中心或手动输入，暂停、恢复或退出。管理窗口关闭后仍在托盘运行。联网需同时满足 `--allow-remote` 及配置授权，stdio 还须 `--approve-stdio` 和匹配的执行授权。 |
| DSH `--aura-companion` | 由宿主完成 v2 握手。`dsh-companion` 使用 `%APPDATA%\aura-translation-dsh-native-dev`，`dsh-package` 使用 `%APPDATA%\aura-translation-dsh-rune`。首次启动打开概览，授权后可从托盘重开。拒绝直接启动 `--manage`、`--profiles` 或 `--center-preview`。 |
| `-Step Manual` / `-Step Profiles` | 分别保留五页内存示例和两页持久化工具。两个入口均不会提交翻译。 |

**账号。** DSH 默认关闭账号翻译。点概览的「允许账号翻译」可查看接收方、发送内容和余额扣费说明。取消不探测、不翻译。确认后由宿主检查账号可用性，探测不带原文。请求只使用 DeepSeek Harness 的 DeepSeek Flash；账号凭据由宿主管理。设置 → 隐私与安全 → 账号翻译可立即撤销，停止相关请求和自动触发。重新开启需再次确认。授权后仍须单独开启划词或复制后翻译。

**概览和托盘。** 选择方案后，下次翻译使用该方案，应用单独绑定的方案仍优先用于自动翻译。可暂停 5 分钟、30 分钟或直到手动恢复。概览、托盘和翻译窗口共用后台线程提交的偏好和方案；编辑中的文字保留。快捷键可选 `Ctrl+Alt+T`、`Ctrl+Shift+T` 或未设置。监听模式下，新组合被占用时保留原组合，并提示改选。关闭复制后翻译时释放对应的 Windows 监听。

**历史。** 首次进入历史页或点刷新时才加载 `history.json`。用 Ctrl+F 搜索原文、译文、方案或服务，按状态和语言对筛选。Esc 清空搜索。退出历史页时释放列表和搜索内容。点「复制译文」会写入系统剪贴板。失败记录不显示服务端错误详情。历史、草稿和修复备份可能包含私人明文。

- 点「重新翻译」使用当前方案和语言方向。服务、地址、模型或 MCP 启动绑定变化时才要求额外确认。发送前复核记录、配置版本、当前服务和授权。点击取消、切换记录或离开历史页会停止本次重译。新译文可直接复制；成功后按当前历史策略保存，原记录保留至正常清理。
- 删除单条记录和清空全部均须确认。单条删除保留其他记录，包括已隐藏的记录；清空全部也删除筛选以外及已隐藏的记录。文件发生变化时拒绝覆盖，先刷新再操作。
- 历史文件损坏时只对可安全修复的文件提供入口。明确确认后，复核文件、在同一目录备份原始内容并重建空列表。新版本文件、链接和已变化的文件不自动替换。

**设置。** 提供历史保存范围、条数和期限，以及本机限制（DSH 为账号翻译）、疑似密码与密钥拦截、自动翻译长度、划词方式、修饰键和复制后翻译。自动取词的长度上限可选 500、2,000 或 5,000 字符。浏览和保存偏好不会直接清理历史；超限记录先隐藏，写入新译文或再次启动翻译服务时清理。「不保存」停止新增记录和持久化手动草稿，保留现有历史。

4D 只在当前页面或托盘提示操作结果。独立通知中心、诊断面板、配置和方案恢复向导、导入冲突处理均不在本轮范围内。

### 4E 统一译文浮窗和轻量手动输入

```powershell
./native/scripts/stage4.ps1 -Step Input
./native/scripts/stage4.ps1 -Step Input -Theme Light -Language en
```

两条命令任选一条。保留终端，用非敏感样例试用。独立版 `--input` 仅连接脚本创建的本机随机端口，返回固定示例译文，超过 100 个字符时返回长文。此入口不读取选区、不注册快捷键、不保存历史，草稿仅在内存中保留。关闭输入窗或结果浮窗结束试用。复制按钮会写系统剪贴板。

| 操作 | 常驻模式 `--listen` 或 DSH |
| --- | --- |
| 打开输入 | 托盘 → 手动输入。也可在设置 → 触发方式 → 手动输入快捷键选择 `Ctrl+Alt+I` 或 `Ctrl+Shift+I`，默认未设置。选区快捷键在概览单独管理。DSH 获得账号授权后才注册快捷键，撤权时解除注册。 |
| 编辑与提交 | 输入窗打开期间暂停自动取词、选区快捷键和复制后翻译。Enter 换行，Ctrl+Enter 或「翻译」使用当前方案提交。输入法组词期间不提交。Ctrl+N 清空，可撤销。关闭后在本次运行中重新打开，继续编辑。 |
| 保留草稿 | Ctrl+S 或保存图标保存一份草稿。允许记录历史时，符合长度及敏感内容检查的草稿明文保存在开发目录 `editor-draft.json`。选择「不保存」后只保留内存草稿。恢复文字不自动发送。 |
| 查看结果 | 提交后输入窗隐藏。手动、划词、选区快捷键和复制后翻译使用同一个不抢焦点的浮窗，仅显示译文，长文可滚动。完成后可固定、复制或关闭。手动结果的铅笔按钮可返回编辑。历史页保留原译文对照。 |
| 取消 | 生成中点 × 或重新唤起输入窗可停止请求。取消或被替换的请求不会覆盖新结果或写入历史。关闭账号翻译会停止进行中的账号请求。 |

### 4F DSH 宿主与组包

```powershell
./scripts/dsh/build.ps1 -Architecture x64
```

脚本输出本机私有包目录。按[开发与隔离安装说明](dsh-development.md#本机构建)启动回环索引或运行 Harness 的安装检查。未签名私有包版本为 `0.1.0-dev.0`，预览源码版本为 `0.1.0-preview.5`。项目公开索引、Git 标签、npm 和 Windows 安装包均单独管理。

- `dsh-package` 在 `native/` 构建 `aura-desktop`，把原版图标、桌面版本和 `aura-dsh.exe` 文件身份写入 Windows 资源。SDK 只启动与宿主进程匹配的组件。开发参数、缺失或不匹配的组件在启动或握手时即被拒绝。
- 预览版使用独立目录和单实例锁，不继承旧版账号授权、触发规则或历史。默认关闭账号请求和自动读取。旧版固定提交与回退步骤见[分发说明](dsh-distribution.md#验证公开安装入口)。
- 本地用 Windows x64 Harness `0.4.0-rc.1` 的 Node 模式、实际插件安装器和模拟账号检查启停、授权、翻译、取消及撤权。已检查 PE 依赖和运行中模块。没有卸载本机 WebView2，纯净系统、ARM64 真机和真实登录账号仍需单独验证。真实计费、签名、发布和公开索引变更须另行授权。

### 交付顺序

| 阶段 | 范围 |
| --- | --- |
| 4A | [原生视觉规范](../native/crates/aura-desktop/src/center/style.rs)与[通用控件](../native/crates/aura-desktop/src/center/controls.rs)：沿用 Workbench 的深石墨灰工作面 `#38414A`、浅蓝链接 `#8BC0FF` 和蓝色指示条 `#2880F0`。选中项叠加半透明蓝底，浅色主题加深链接文字。预览用图标和文字，确认操作用实色按钮，暂停和警告保留琥珀色。 |
| 4B | [窗口和导航](../native/crates/aura-desktop/src/center/view.rs)、[概览](../native/crates/aura-desktop/src/center/overview.rs)、其余四个目的地的可交互示例。先验收布局和操作。 |
| 4C-1 | [方案编辑](../native/crates/aura-desktop/src/center/profile_view.rs)、[草稿与离开确认](../native/crates/aura-desktop/src/center/edit.rs)、[开发目录持久化](../native/crates/aura-desktop/src/center/store.rs)。 |
| 4C-2 | [术语库编辑](../native/crates/aura-desktop/src/center/profile_view.rs)、格式和译法冲突校验。 |
| 4C-3 | [应用权限和方案绑定](../native/crates/aura-desktop/src/center/apps.rs)、[Windows 应用识别与规则](../native/crates/aura-desktop/src/center/rules.rs)。 |
| 4D | [历史浏览、重译与取消](../native/crates/aura-desktop/src/center/history.rs)、[保留策略、触发和隐私](../native/crates/aura-desktop/src/center/preferences.rs)、[账号授权与桌面联动](../native/crates/aura-desktop/src/center/live.rs)、外观与快捷键记忆。 |
| 4E | [译文浮窗](../native/crates/aura-desktop/src/overlay/bubble.rs)、[手动输入](../native/crates/aura-desktop/src/editor/input.rs)与[请求切换](../native/crates/aura-desktop/src/session.rs)。托盘和专用快捷键打开输入，支持草稿、组词、取消和迟到响应保护。 |
| 4F | 接入 DSH 宿主、构建及组包，验证安装、授权、启停、回退、完整性及无 WebView2 环境。真实账号、计费请求及对外发布另行授权。 |

## Stage 5A · 当前方案的翻译服务

独立版从「概览 → 翻译服务」编辑当前方案。支持 DeepSeek、OpenRouter、Ollama、OpenAI 兼容地址、MCP HTTP 和 stdio。地址、参数或环境变量名变化时清空新输入的密钥，原密钥不随目标迁移。保存会同步方案与系统凭据；网络代理对所有方案生效。DSH 由宿主管理账号、模型及代理。

测试连接只取模型或工具列表。试译需确认，发送固定 `Hello, world!`，不附带个人提示词、术语或历史。关闭、离开或取消会丢弃未完成的请求。`--manage` 仍只允许本机服务，开发模式 `--listen` 继续用 `--allow-remote` 和 `--approve-stdio` 限定本次运行权限。

## Stage 5B · 独立版入口和系统设置

`standalone-package` 是 Windows 独立发行特性。双击或 `--settings` 打开管理中心，`--translate` 打开手动输入，`--login` 静默进托盘。重复启动只传递打开窗口的信号。发行版拒绝开发参数，按保存的本机策略、应用权限和逐条 MCP 授权运行。

仅独立发行版使用 `%APPDATA%\aura-translation` 以及原有 `Aura Translation` 系统凭据账号。开发版和 DSH 保持隔离。沿用共享配置、方案与历史格式，缺少方案文件时先在内存建立当前方案。首次打开不会重写原配置。开机启动沿用当前用户的 Run 项并尊重 Windows 禁用状态。快捷键在「概览 → 快捷键翻译」和「设置 → 手动输入快捷键」分别录制，冲突时保留原值。

[单实例保护](../native/crates/aura-desktop/src/instance.rs)在打开数据前先检查 Rune 产品锁。重复启动 Rune 只唤起窗口。独立发行版另持有 Tauri 单实例插件使用的会话互斥量 `com.aura.translation-sim`；旧入口占用时停止启动。`v0.4.0` 发布时还没有该插件。NSIS 在写入前等待原注册目录和所选目录的程序退出，超时停止安装。此检查无法阻止用户日后手动启动另存的 `v0.4.0` 副本。

## Stage 6 · 独立版发布链切换

源码入口为 [build-windows.ps1](../scripts/build-windows.ps1) 和 [installer.nsi](../native/installer/installer.nsi)，输出到 `artifacts/windows/<target>/release`。NSIS 3.13 校验归档 SHA-256 后使用。安装器保留当前用户安装位置、卸载身份及启动项，无需 WebView2。签名前后各解包核对主程序，更新清单和签名格式保持兼容。

发行版可在设置页底部检查或下载更新。自动检查默认关闭，开启后在启动时和每 24 小时检查。下载前检查代理，校验固定仓库、架构、版本化 URL、Minisign 签名、签名版本及安装器目标。点击「退出并安装」后再次确认，手动输入仍有草稿时暂停。开发版、DSH 和 Scoop 不走安装版更新入口。

| 子项 | 约束与验收 |
| --- | --- |
| 6a 自维护 NSIS | 完整 `.nsi` 替代 `tauri bundle`，保留现有安装身份、每用户安装、目录、卸载项、启动项归属和禁止降级。沿用 [hooks.nsh](../src-tauri/installer/hooks.nsh) 的数据与凭据清理边界。升级保留数据，卸载仅经确认清理自有项。无 WebView2 可首次安装与翻译。 |
| 6b 原生更新器 | [更新器](../src-tauri/crates/aura-runtime/src/updates.rs) 和[离线验签工具](../src-tauri/crates/aura-runtime/examples/verify_update.rs) 均由共享运行库构建。固定可信源、架构、版本化 URL 和签名版本绑定。取消、代理失效、签名错误或拒绝退出均不安装。 |
| 6c 签名发布与跨代升级 | 同步替换 [windows-signing](../scripts/windows-signing.ps1) 和 [SignPath](../scripts/signpath.ps1) 的 `UNK → NSS` 假设。核对安装包内 EXE 与已批准签名程序逐字节一致。分别验证 Authenticode、时间戳与[更新签名及清单](../scripts/windows-updates.ps1)，兼容期可保留 CI 签名 CLI。 |

**两跳升级分别验收**。在隔离环境记录自动检查、下载验签、安装、重启后的版本与数据。单独手动覆盖安装不算通过。

1. **旧 Tauri → 首个 Rune NSIS**　从[现网 v0.4.0 x64](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/src-tauri/src/updates.rs) 启用自动检查，沿用 `tauri-plugin-updater`、旧 `latest.json` 格式、资产名及内置 Minisign 公钥。用户确认后由旧客户端自动下载、验签并调用新安装包。验证现网 `/P /UPDATE` 被动安装和按需传递的 `/R`、`/ARGS`，另测 `/S /UPDATE` 全静默兼容。
2. **首个 Rune → 后续 Rune**　由新更新器独立走通同一路径，分架构验证正常升级及篡改、版本不符和取消时保留旧版本。若切换受阻，暂停推广并通过正常签名发布更高版本修复包。

## Stage 7 · 旧架构清理

Windows 发行构建直接编译 Rune，移除原 Tauri 打包回调、主程序标记改写和 WebView2 引导。`standalone-package` 和 `dsh-package` 固定使用紧凑输入界面。桌面服务完成保留策略检查、重译校验及记录写入后释放历史副本，系统凭据在请求经过目的地校验后按需读取。原双栏编辑器、性能测试入口保留在开发工具中。

macOS、Linux 仍需旧界面和 Tauri 工作区。共享库、跨平台回归测试和更新签名工具继续保留，待这些用户均有替代路径后再删除。Windows 独立版 ARM64 为交叉构建；实际运行与升级演练均在 x64 上执行。

## Stage 8 · 快捷键、应用授权和中断恢复

启动与 DSH 重新授权共用快捷键恢复路径。注册失败保留已保存的组合，提示用户解决冲突。应用规则按继承后的实际触发方式判断是否需要确认即时翻译。上次密钥事务留下待处理标记时，禁止探测、试译和复用；在原服务重新输入或移除密钥并确认保存，提交成功后才恢复使用。

## Stage 9 · 诊断与安全恢复

绑定产品目录后，Rune 和 Tauri 共用 [本机日志](../src-tauri/crates/aura-runtime/src/diagnostics/log.rs) 和 panic 处理程序。仅记录时间及固定事件码，三份文件各限 256 KiB。独立安装版在手动启动失败时提供提示；登录启动不弹窗。DSH 的标准输出仍只传递协议帧。

配置或方案损坏时，交互启动进入[独立恢复窗口](../native/crates/aura-desktop/src/center/recovery.rs)，不启动翻译、历史清理或桌面监听。逐项确认后，在原目录创建并校验原始字节备份，复核两份文件的内容，再替换损坏文件。检测到版本不兼容、无法安全读取、配置与有效方案冲突时保留文件，要求人工核对。修复完成后重新启动；DSH 通过停用再启用插件重新加载。

从旧版明文密钥迁移时，保持服务表单不变并确认保存，仅更新密钥存储，保留已有授权和本机策略。用户主动选择的明文备用模式会保留到重新输入或移除密钥。静默卸载保留数据，明确确认清理时一并删除编辑器草稿和窗口状态的临时文件。参见[操作说明](windows-guide.md)。

## Stage 10 · 方案服务和高级设置

独立版「方案 → 配置服务」可在启用前配置新建或复制的方案。打开时由桌面线程按 ID 取回该方案的表单；测试和保存前复核文件版本、目标及授权。非当前方案只替换 `profiles.json` 中对应的记录和本方案凭据，不修改 `config.json`、当前方案、全局代理或首次设置状态。替换失败时回滚密钥，保留表单供重试。

输出方式沿用 `recipe.stream` 的 `""`、`"sse"`、`"json"`。超时沿用 `recipe.timeout` 的 0、45、90、180 秒；不新增配置版本。MCP 仅设置超时。旧入口的功能去向和仍缺少的交互见 [Windows 功能对照](windows-feature-parity.md)。

## Stage 11 · 资源、模块与回归

### 11A 运行开销

- [设置版本](../src-tauri/crates/aura-runtime/src/scope.rs)每次取样只检查一次共同父目录链，分别读取配置和方案文件自身的修改时间及长度。仍拒绝链接、重解析点和异常文件类型。外部工具同时保留长度和修改时间时，进行中的请求无法仅凭这两项识别变化。提交管理操作时会[另核对两份文件的内容](../native/crates/aura-desktop/src/center/tests.rs)，发现冲突即拒绝改写。
- [翻译请求](../src-tauri/crates/aura-runtime/src/translate.rs)使用创建 HTTP 客户端时实际解析的代理策略。每次轮询都检查授权，发送和重试前重新核对服务与路由；服务无响应时，50 毫秒定时器仍会触发复核。MCP 翻译在每次 HTTP 发送或 stdio 写入前复核，包括工具发现后的 `tools/call`。只有使用 Windows 系统代理的外部请求需要定期查询注册表。
- 首次取词才创建工作线程，取消时清空队列中的待取任务。确认图标和刷新选区前也复核设置版本。托盘暂停期间可由命令唤醒；手动恢复前的无限期暂停无需每秒轮询。
- 关闭管理中心和输入窗后释放绘制资源，草稿保留在编辑器状态中。浮窗高度按经过时间缓动，几何更新以约 60 Hz 为上限，新的译文增量可以随时显示。管理中心、输入窗或译文浮窗打开失败时记录 `WINDOW`，并在托盘提供可清除的提示。

### 11B 模块职责

桌面线程保留事件顺序和请求生命周期。[监听](../native/crates/aura-desktop/src/desktop/monitor.rs)管理 Windows 事件、采样与等待，[托盘](../native/crates/aura-desktop/src/desktop/tray.rs)管理菜单和快捷键。管理中心的[菜单](../native/crates/aura-desktop/src/center/menus.rs)分发操作；[全局偏好](../native/crates/aura-desktop/src/center/store/settings.rs)、[方案事务](../native/crates/aura-desktop/src/center/store/profiles.rs)与[服务配置](../native/crates/aura-desktop/src/center/store/services.rs)共用同一个 `Book`。编辑器分别管理[草稿](../native/crates/aura-desktop/src/editor/draft.rs)与[窗口生命周期](../native/crates/aura-desktop/src/editor/window.rs)。两个工作区继续共用[文件读写与原子替换](../src-tauri/crates/aura-runtime/src/config/storage.rs)。

### 11C 跨启动与跨平台回归

- [Windows 四组检查](../native/scripts/check.ps1)包括[旧版数据首次读取、服务编辑及重启](../native/crates/aura-desktop/src/center/live/tests/upgrade.rs)、DSH 快捷键撤权及重新授权、过期探测结果、流式重译中断和外观切换。测试凭据只进入隔离存储。
- 桌面线程可能早于 Rune 主循环开始运行。恢复选区与手动输入快捷键时，先等待 Rune 发出的 `Started`，再向宿主发送 `ready`。[升级检查](../scripts/test-published-upgrade.ps1)通过 Win32 确认两个自定义组合在启动前可用、启动与回托盘后被占用、进程退出后可再次注册，不注入按键。
- 在一次性 Windows x64 运行器上，[升级测试](../scripts/test-published-upgrade.ps1)检查安装后的主程序、第二实例唤起、关闭回托盘、卸载与数据保留。[DSH 启动测试](../scripts/dsh/smoke-child.mjs)分别检查首次打开、配置损坏、已有授权和已撤权时的协议帧、窗口、模块、模型访问与退出。两个产品共用[系统快捷键检查](../scripts/test-shortcuts.ps1)。不能在已有用户数据的机器上运行这些安装测试。
- [macOS 和 Linux 工作流](../.github/workflows/desktop-platforms.yml)在各自系统安装依赖，构建前端、检查 Tauri 工作区及真实平台适配器，并运行 `aura-core` 测试。实际覆盖范围见[验收记录](windows-ga-verification.md)。

## 性能判定

按[既有采样口径](dsh-footprint.md)在同机、同架构、同构建模式和固定输入下对照。独立版与 DSH 分报，排除宿主，区分原始 EXE、压缩包、安装包、额外下载、私有内存及 GPU 占用。Stage 0 记录探针开销，Stage 2 建立业务基线。历史约 140 MB 仅作参考，安装包 5 MB、托盘 25 MB 均为探索目标。

在 Windows x64 上单独运行[共享运行库基准](../src-tauri/crates/aura-runtime/src/translate/tests/active_bench.rs)和[浮窗工作负载](#stage-2-开发版验证)。避免同时编译其他程序。前者每次运行三轮，每轮核对 240 个回环 SSE 帧的完整译文。后者的[汇总脚本](../native/scripts/stage2-summary.mjs)要求首轮收到 72 次增量和 73 次呈现确认，每次确认前必须有对应的新视图。合并增量、跳过呈现或采样跨入下一次请求时，不能将该轮成本纳入对照。

`summary.json` 在 `firstStream` 中列出增量、CPU 视图调用、呈现确认、进程周期数和包围首个请求的实际采样时长。`deltaSpanMs` 为应用收到第一个至最后一个增量的时间跨度，包含模拟服务等待时间。`firstDeltaToPresentMs` 单独记录首次开窗的响应时间，`subsequentDeltaToPresentMs` 统计其余 71 次增量到对应绘制确认的延迟，不计最后的完成状态。

```powershell
cargo test --release --locked --manifest-path src-tauri/Cargo.toml -p aura-runtime --features native-updates --lib -- active_request_cost --ignored --nocapture --test-threads=1
./native/scripts/stage2.ps1 -Step 2D
```
