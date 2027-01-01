# Windows 功能对照：Tauri 与 Rune

对照范围是本仓库的 [Svelte 设置页](../ui/lib/SettingsPanel.svelte)、[翻译窗口](../ui/lib/TranslationWindowView.svelte) 和 Windows `standalone-package`。旧入口包含开发期功能，不能据此推断某个已发布版本拥有全部功能。DSH 的账号、模型和代理由宿主提供；独立版服务编辑、系统密钥和自更新入口不进入 DSH。

| 原有功能 | 状态 | Rune 中的入口或边界 |
| --- | --- | --- |
| 快捷键、复制后翻译、划词图标、修饰键、即时翻译、暂停 | 已迁移 | 「概览」和「设置」分别管理触发与快捷键。冲突时保留原组合。按继承后的实际触发方式确认自动发送权限。 |
| 应用列表、逐应用允许与拒绝、指定方案 | 已迁移 | 「应用」支持搜索、手选程序、覆盖和还原。绑定方案独立于概览中的当前方案。 |
| DeepSeek、OpenRouter、Ollama、兼容服务、MCP HTTP 与 stdio | 已迁移 | [翻译服务](../native/crates/aura-desktop/src/center/connection.rs)支持按方案设置地址、密钥、模型或工具，测试连接及确认后试译。命令、参数、环境变量和凭据来源一起核对。 |
| 方案的新建、复制、编辑、启用、删除 | 已迁移 | 「方案 → 配置服务」可在启用前编辑已保存的方案。新方案要独立配置密钥、MCP 地址与授权。对已绑定应用的方案修改服务会影响这些应用。 |
| 输出方式与请求超时 | 已迁移 | 非 MCP 服务可选自动、流式 (SSE)、非流式 (JSON)；MCP 遵循工具协议。超时可选默认、45、90、180 秒。未知旧值保留至主动改动。 |
| 系统代理、直连、自定义代理、仅本机策略 | 已迁移 | 概览的服务编辑器管理全局代理。其他方案沿用该代理，不能通过保存另一个方案更改它。回环服务直连。 |
| 系统凭据、旧密钥、明文备用 | 交互替代 | 新密钥存入 Windows 凭据管理器。旧明文密钥可单独确认迁移，保留主动选择的明文备用；不提供新建明文密钥的选项。中断的事务在原服务修复。 |
| 首选语言、自动检测、双向翻译、提示词、术语 | 已迁移 | 「方案」中按方案配置。保存前检查语言对和术语冲突。 |
| 手动输入、草稿、复制译文、固定译文 | 交互替代 | [紧凑输入窗](../native/crates/aura-desktop/src/editor/input.rs)提交原文，[译文浮窗](../native/crates/aura-desktop/src/overlay/bubble.rs)显示、固定和复制结果。方案与语言在管理中心设置。 |
| 历史查询、删除、重译、保留规则 | 交互替代 | 「历史」按需加载，使用当前方案重译，目的地改变时再次确认。历史条数与期限在写入或下次启动时清理。旧编辑器的原方案回放不作为正式入口。 |
| 配置、方案与历史的损坏恢复 | 已迁移 | [安全恢复](../native/crates/aura-desktop/src/center/recovery.rs)逐项备份并重置损坏的设置文件；历史在「历史」页恢复。两份有效文件冲突时保留原文件，需人工核对。 |
| 开机启动、单实例、检查更新、退出并安装 | 已迁移 | 独立安装版的「设置」和托盘。自动检查默认关闭。正式签名、跨版本升级和真机验收另见[验证记录](windows-ga-verification.md)。 |
| 界面语言、深浅主题 | 已迁移 | 管理中心标题栏；外观变化保留进行中的翻译和未提交的编辑。 |
| 诊断日志与 panic 记录 | 已迁移 | [共享运行库](../src-tauri/crates/aura-runtime/src/diagnostics/log.rs)仅写时间和事件码，按产品目录隔离。 |
| 复制诊断摘要、打开数据和日志目录 | 待补齐 | 共享库能提取事件码。Rune 当前可按[使用指南](windows-guide.md#本机数据)在资源管理器中查看。 |
| 脱敏备份导入导出、冲突预览、单独重置操作偏好 | 待补齐 | 未迁移旧版文件选择与预览流程。损坏恢复副本包含原始数据，不能作为脱敏导出文件分享。 |
| 单词释义与音标开关、普通翻译窗默认置顶 | 待补齐 | 共享引擎保留 `desktop.dictionary`；Rune 设置页暂无对应开关。译文浮窗可按次固定。 |
| 游客在线试译 | 有意取消 | Rune 不打包游客端点或游客词库。「试译示例」通过用户配置的服务发送固定示例，可能计费。 |
| 独立通知中心和后台通知偏好 | 有意取消 | 当前页面、译文浮窗和托盘提供反馈。 |
| 旧双栏编辑器的正式入口、WebView2 依赖 | 有意取消 | Windows 正式特性使用 Rune。双栏编辑器保留在开发与性能验证入口；其他平台继续使用 Tauri。 |

## 可重复验证

- `./native/scripts/check.ps1`：四组 Windows 构建。重点回归包括[方案复制和启用](../native/crates/aura-desktop/src/center/tests.rs)、[服务编辑、独立密钥和失败回滚](../native/crates/aura-desktop/src/center/live/tests/connections.rs)、[确认与参数校验](../native/crates/aura-desktop/src/center/connection/tests.rs)。
- 共享库的[请求测试](../src-tauri/crates/aura-runtime/src/translate/tests.rs)以回环服务验证 JSON、SSE、超时、取消与重试。[凭据事务](../src-tauri/crates/aura-runtime/src/settings_commit_tests.rs)使用隔离存储；这些测试不调用真实账号，也不启动用户配置的命令。
