# 桌面端与插件共用一套源码

独立版和插件都从 `main` 开发。短期分支经 PR 审核和对应的 CI 后合入，合并后自动删除。Windows 使用[版本发布页](../RELEASING.md)，DSH 使用[固定提交的 Git 包或精确版本的 npm 包](dsh-distribution.md)。

仓库根目录是 npm 工作区，`src-tauri` 是 Cargo 工作区。桌面应用仍使用根目录的 `package.json`、`ui/` 和 `src-tauri/`。Windows 版本校验、安装器暂存与签名复用现有的锁文件和 `src-tauri/target` 路径。

| 位置 | 责任 |
| --- | --- |
| `src-tauri/crates/aura-core` | 根据文本选择目标语言，检查语言对和术语冲突，生成翻译与词典指令。只使用 Rust 标准库。 |
| `packages/translation-core` | 语言列表和标签、语言比较、编辑术语库时的即时校验。只返回数据和错误类别。 |
| `packages/host-sdk` | 启动随包提供的 Windows 组件、筛选环境变量、维护管道和请求生命周期。 |
| `src-tauri/src/host` | 原生端的管道协议、宿主身份、固定路由、模型校验和错误映射。 |
| `src-tauri/src` | Windows 窗口、取词、触发、持久化、权限、请求与取消。所有翻译路径都由这里执行最终校验。 |
| `ui/` | Svelte 界面、交互、本地化和 Tauri 调用。 |
| `plugins/` | 各宿主的插件入口、元数据和模型适配。插件版本独立于桌面版本。 |
| `distribution/dsh/index.json` | DSH 的公开安装索引，只包含展示信息和版本定位，不存放可执行文件。 |

共享库不能依赖 Tauri、Svelte、宿主账号或网络服务。编辑器要求逐行填写术语，原生层继续接受旧配置中没有分隔符的备注。原文只作为独立消息传递，提示词由指令和用户选定的术语组成。

## 修改与验证

在仓库根目录执行 `npm ci` 建立本地包链接。修改共享规则时可单独运行以下检查。

```powershell
cargo test --locked --manifest-path src-tauri/Cargo.toml -p aura-core
npm test -- ui/lib/translationCore.test.ts ui/lib/dashboard.test.ts
```

添加 Rust 工作区成员时，同步维护 `scripts/windows-signing.ps1` 的临时打包目录清单，确保 Cargo 能发现每个成员的清单和入口文件。仅在发布流程中制作安装器。

## 接入另一个宿主

1. 在 `plugins/<包名>/` 内提供宿主清单、安装元数据和入口。参照 DSH 的 `adapter.json` 声明固定标识、界面名称、数据接收方、服务和模型。前端 `ui/lib/hosts.ts` 只展示随源码注册的目标。
2. 实现 `@aura/host-sdk` 的两个方法。`probe(signal)` 只能查询可用性。`translate({ text, instruction }, signal, emit)` 在宿主进程内调用已授权的模型，按顺序回传文本，结束时可返回用量。账号信息和原始异常留在宿主内。收到取消信号应立即停止，禁止回退到另一账号或接口。
3. 为原生端声明单独的 Cargo 特性。像 `dsh-companion` 一样在 `build.rs` 启用 `aura_host`，选择一个内置适配器，绑定对应的配置序列化标识、独立数据目录和固定错误提示。每个原生包只编入一个宿主。保留既有宿主的存储标识。
4. 由宿主在启用插件时调用 `startCompanion(import.meta.url, adapter, warn)`，在停用时等待返回的清理函数。构建时把 SDK 的 `host.js` 和 `native.js` 复制进包内，通过 `#aura-host` 本地解析。组包器将目标写入 `native.json`。Git 包使用内嵌的 `native/win32-<arch>/aura-<id>.exe`，npm 主包通过精确版本的可选依赖选择平台包。两种来源不互相回退。禁止运行时下载可执行文件。
5. 增加契约测试、隔离安装验证和独立的发布入口。账号计费与隐私文案必须与实际服务一致。普通桌面版本默认无宿主管道。

协议版本 2 使用子进程继承的标准输入输出，每行一个 UTF-8 JSON 对象。父进程发送 `hello`，子进程返回 `ready`，双方都核对版本和宿主标识。该握手只验证兼容性，信任边界仍是用户安装的插件和本机进程。请求只允许 `probe`、`translate` 和 `cancel`，响应仅含增量、用量或固定错误码。每帧上限 2 MiB，同时最多 4 个请求。停用插件时父进程发送独立的 `shutdown` 控制消息，然后关闭输入端。父进程意外退出时由管道 EOF 触发同样的清理。若找不到 WebView2，子进程会在初始化前报告 `unavailable` 并退出。
