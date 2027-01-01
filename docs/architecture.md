# 桌面端与插件共用一套源码

独立版和插件都从 `main` 开发。短期分支经 PR 审核和对应的 CI 后合入，合并后自动删除。Windows 使用[版本发布页](../RELEASING.md)，DSH 使用[固定提交的 Git 包或精确版本的 npm 包](dsh-distribution.md)。

仓库根目录是 npm 工作区。`src-tauri/` 和 `native/` 是独立的 Cargo 工作区，各自维护 `Cargo.lock` 和 `target/`。前者包含共享库与 Tauri 入口，后者构建 Windows Rune 桌面程序。[版本检查](../scripts/version.mjs)核对根目录 npm 元数据、Tauri 配置和 Rust 应用版本。Windows 安装器暂存到 `artifacts/windows/`，离线验签工具由共享库构建到 `src-tauri/target/debug/examples/`。

| 位置 | 责任 |
| --- | --- |
| `src-tauri/crates/aura-core` | 根据文本选择目标语言，检查语言对和术语冲突，生成翻译与词典指令。只使用 Rust 标准库。 |
| `packages/translation-core` | 语言列表和标签、语言比较、编辑术语库时的即时校验。只返回数据和错误类别。 |
| `packages/host-sdk` | 启动随包提供的 Windows 组件、筛选环境变量、维护管道和请求生命周期。 |
| `src-tauri/crates/aura-runtime` | 共享翻译引擎、[响应解析](../src-tauri/crates/aura-runtime/src/translate/response.rs)、请求注册与取消、配置与凭据、历史和 Win32 取词。`standalone` 包含 MCP，`native-updates` 启用原生更新器，`dsh` 包含协议 v2 和固定宿主路由。 |
| `src-tauri/src` | macOS、Linux 和旧版 Windows 的 Tauri 窗口、IPC、触发和授权、通知、更新及 WebView2 可用性检查。 |
| `native/crates/aura-desktop` | 两种 Windows 产品共用的 Rune 事件循环、CPU 渲染、托盘、快捷键与取词授权。`center/` 实现管理中心，`editor/` 处理手动输入，`overlay/` 显示译文。 |
| `native/installer/` | Windows 独立版的每用户 NSIS 安装器，复用 `src-tauri/installer/hooks.nsh` 的启动项及数据清理规则。 |
| `ui/` | Svelte 界面、交互、本地化和 Tauri 调用。 |
| `plugins/` | 各宿主的插件入口、元数据和模型适配。插件版本独立于桌面版本。 |
| `distribution/dsh/index.json` | DSH 的公开安装索引，只包含展示信息和版本定位，不存放可执行文件。 |

`aura-core` 和 `packages/translation-core` 不依赖 Tauri、Svelte、宿主账号或网络服务。编辑器要求逐行填写术语，原生层继续接受旧配置中没有分隔符的备注。原文只作为独立消息传递，提示词由指令和用户选定的术语组成。

## 平台支持

| 平台 | 独立版支持范围 |
| --- | --- |
| Windows x64 | 提供安装包，支持系统托盘、应用管理、划词与可选更新检查。取词能力取决于目标应用的辅助功能接口。 |
| Windows ARM64 | 支持交叉编译安装包和独立更新通道，尚待真机验收。详见 [Windows 验收记录](windows-ga-verification.md)。 |
| macOS | 源码包含菜单栏、辅助功能和钥匙串支持，暂无预编译安装包。 |
| Linux | 源码支持 X11 复制与可选快捷键，Wayland 以手动输入为主，暂无预编译安装包。 |

[DSH 插件](../plugins/dsh-aura-translation/README.md#安装插件)单独分发，支持 Windows x64 和 ARM64。

## 修改与验证

Windows 独立版从 `standalone-package` 构建，DSH 从 `0.1.0-preview.5` 起使用 [`dsh-package`](dsh-development.md#本机构建)。两种产品分别编译并复用同一套原生界面。`native/` 固定 Rust 1.99.1，按路径依赖兼容 Rust 1.95.0 的 `aura-runtime`。两个窗口入口通过 Aura 自有类型和事件接口调用运行库。见 [Rune 迁移说明](rune-migration.md#架构边界与隔离)。

Rune 主线程处理界面交互，桌面线程串行处理[窗口命令](../native/crates/aura-desktop/src/desktop/commands.rs)和设置变更。[手动翻译与历史重译](../native/crates/aura-desktop/src/service/manual.rs)在提交请求前复核目标和权限。共享运行库执行网络请求和取消。安装版在打开配置前取得[单实例锁](../native/crates/aura-desktop/src/instance.rs)，与启用单实例插件的 Tauri 独立版互斥。`v0.4.0` 没有该锁，升级前须退出。

独立开发版通过 `--center-preview` 打开[管理中心预览](rune-migration.md#stage-4-管理中心与翻译浮窗)，仅使用内存示例。此入口在创建 `Service` 及注册任何桌面触发器之前分流。发行版拒绝预览参数。DSH 组件启动前要求宿主握手。

本地运行和各模块的测试命令见[贡献指南](../CONTRIBUTING.md#验证改动)。

修改共享依赖时检查两个工作区的锁文件。运行 [Windows 构建脚本](../scripts/build-windows.ps1)可生成未签名测试包。正式签名与发布受[签名政策](../CODE_SIGNING_POLICY.md)约束。

## 接入另一个宿主

1. 在 `plugins/<包名>/` 内提供宿主清单、安装元数据和入口。参照 DSH 的 `adapter.json` 声明固定标识、界面名称、数据接收方、服务和模型。前端 `ui/lib/hosts.ts` 只展示随源码注册的目标。
2. 实现 `@aura/host-sdk` 的两个方法。`probe(signal)` 只能查询可用性。`translate({ text, instruction }, signal, emit)` 在宿主进程内调用已授权的模型，按顺序回传文本，结束时可返回用量。账号信息和原始异常留在宿主内。收到取消信号应立即停止，禁止回退到另一账号或接口。
3. 为原生端声明单独的 Cargo 特性。Rune 的 `dsh-package` 启用 `dsh-companion`，绑定内置适配器、宿主专用 `RuntimeScope` 和固定错误提示，拒绝额外开发参数。每个原生包只编入一个宿主。保留既有宿主的存储标识。
4. 由宿主在启用插件时调用 `startCompanion(import.meta.url, adapter, warn)`，在停用时等待返回的清理函数。构建时把 SDK 的 `host.js` 和 `native.js` 复制进包内，通过 `#aura-host` 本地解析。组包器将目标写入 `native.json`。Git 包使用内嵌的 `native/win32-<arch>/aura-<id>.exe`，npm 主包通过精确版本的可选依赖选择平台包。两种来源不互相回退。禁止运行时下载可执行文件。
5. 增加契约测试、隔离安装验证和独立的发布入口。账号计费与隐私文案必须与实际服务一致。普通桌面版本默认无宿主管道。

协议版本 2 使用子进程继承的标准输入输出，每行一个 UTF-8 JSON 对象。父进程发送 `hello`，子进程返回 `ready`，双方都核对版本和宿主标识。`ready` 表示管道可用，首个窗口可能尚未显示。该握手只验证兼容性，信任边界仍是用户安装的插件和本机进程。请求只允许 `probe`、`translate` 和 `cancel`，响应仅含增量、用量或固定错误码。每帧上限 2 MiB，同时最多 4 个请求。停用插件时父进程发送独立的 `shutdown` 控制消息，然后关闭输入端。父进程意外退出时由管道 EOF 触发同样的清理。SDK 保留旧 Tauri 组件的 `unavailable`（`code: webview`）处理。Rune 使用 CPU 渲染，首次管理窗口就绪信号 `AURA_CENTER_READY` 只写 stderr。
