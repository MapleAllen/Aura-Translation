# 桌面端与插件共用一套源码

独立版和插件都从 `main` 开发。短期分支经 PR 审核和对应的 CI 后合入，合并后自动删除。Windows 使用[版本发布页](../RELEASING.md)，DSH 使用[固定提交的 Git 包或精确版本的 npm 包](dsh-distribution.md)。

仓库根目录是 npm 工作区。`src-tauri/` 和 `native/` 分别管理 Cargo 工作区、工具链、锁文件和构建目录。已发布的桌面应用仍使用根目录的 `package.json`、`ui/` 和 `src-tauri/`。Windows 版本校验、安装器暂存与签名沿用 `src-tauri/target` 路径。

| 位置 | 责任 |
| --- | --- |
| `src-tauri/crates/aura-core` | 根据文本选择目标语言，检查语言对和术语冲突，生成翻译与词典指令。只使用 Rust 标准库。 |
| `packages/translation-core` | 语言列表和标签、语言比较、编辑术语库时的即时校验。只返回数据和错误类别。 |
| `packages/host-sdk` | 启动随包提供的 Windows 组件、筛选环境变量、维护管道和请求生命周期。 |
| `src-tauri/crates/aura-runtime` | 两个壳共用的翻译引擎、执行器、请求注册、配置与凭据、历史、Win32 取词和事件监听。`standalone` 包含 MCP，`dsh` 包含协议 v2 和固定宿主路由。 |
| `src-tauri/src` | Tauri 窗口、IPC、触发和授权、通知、更新及 WebView2 可用性检查。 |
| `native/crates/aura-desktop` | DSH 预览版和 Windows 独立开发版的 Rune 事件循环、CPU 浮层、选区会话、托盘、快捷键与剪贴板授权。`center/` 实现五页管理中心。 |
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

Windows 独立版的分发入口继续使用 Tauri 和 Svelte。DSH 从 `0.1.0-preview.5` 起使用 [Rune 组件构建](dsh-development.md#本机构建)。两个工作区以本地路径依赖同一个 `aura-runtime`，由各自的窗口适配层提交请求并提供授权复核。详见 [Rune 迁移计划](rune-migration.md)。

[管理中心预览](rune-migration.md#stage-4-管理中心与翻译浮窗)在独立版中通过 `--center-preview` 单独启动，所有交互使用内存示例。此入口在创建 `Service` 及注册任何桌面触发器之前分流。DSH 组件保留宿主握手要求，预览开关不授予账号权限。

本地运行和各模块的测试命令见[贡献指南](../CONTRIBUTING.md#验证改动)。

向 `src-tauri/` 工作区添加成员时，同步维护 `scripts/windows-signing.ps1` 的临时打包目录清单，确保 Cargo 能发现每个成员的清单和入口文件。仅在发布流程中制作安装器。

## 接入另一个宿主

1. 在 `plugins/<包名>/` 内提供宿主清单、安装元数据和入口。参照 DSH 的 `adapter.json` 声明固定标识、界面名称、数据接收方、服务和模型。前端 `ui/lib/hosts.ts` 只展示随源码注册的目标。
2. 实现 `@aura/host-sdk` 的两个方法。`probe(signal)` 只能查询可用性。`translate({ text, instruction }, signal, emit)` 在宿主进程内调用已授权的模型，按顺序回传文本，结束时可返回用量。账号信息和原始异常留在宿主内。收到取消信号应立即停止，禁止回退到另一账号或接口。
3. 为原生端声明单独的 Cargo 特性。Rune 的 `dsh-package` 启用 `dsh-companion`，绑定内置适配器、宿主专用 `RuntimeScope` 和固定错误提示，拒绝额外开发参数。每个原生包只编入一个宿主。保留既有宿主的存储标识。
4. 由宿主在启用插件时调用 `startCompanion(import.meta.url, adapter, warn)`，在停用时等待返回的清理函数。构建时把 SDK 的 `host.js` 和 `native.js` 复制进包内，通过 `#aura-host` 本地解析。组包器将目标写入 `native.json`。Git 包使用内嵌的 `native/win32-<arch>/aura-<id>.exe`，npm 主包通过精确版本的可选依赖选择平台包。两种来源不互相回退。禁止运行时下载可执行文件。
5. 增加契约测试、隔离安装验证和独立的发布入口。账号计费与隐私文案必须与实际服务一致。普通桌面版本默认无宿主管道。

协议版本 2 使用子进程继承的标准输入输出，每行一个 UTF-8 JSON 对象。父进程发送 `hello`，子进程返回 `ready`，双方都核对版本和宿主标识。`ready` 表示管道可用，首个窗口可能尚未显示。该握手只验证兼容性，信任边界仍是用户安装的插件和本机进程。请求只允许 `probe`、`translate` 和 `cancel`，响应仅含增量、用量或固定错误码。每帧上限 2 MiB，同时最多 4 个请求。停用插件时父进程发送独立的 `shutdown` 控制消息，然后关闭输入端。父进程意外退出时由管道 EOF 触发同样的清理。SDK 保留旧 Tauri 组件的 `unavailable`（`code: webview`）处理。Rune 使用 CPU 渲染，首次管理窗口就绪信号 `AURA_CENTER_READY` 只写 stderr。
