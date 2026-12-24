# Aura 桌面翻译 · DeepSeek Harness 插件

在 Harness 中启用插件，直接在 Windows 应用里划词、按快捷键、复制或手动输入。插件内含 Aura 原生桌面组件，提供托盘、指针浮窗、双语编辑窗口、应用规则、翻译方案、词典、术语库和本地历史。用户无需另装 Aura、配置 API Key 或打开聊天会话。

当前提供本机开发预览。开发包未签名，尚未上架公共索引。首次使用需要 Windows WebView2、匹配架构的插件包以及已登录的 DeepSeek Harness 桌面版。目标宿主版本为 0.3.0-rc.2。

## 在「发现」中预览

1. 先退出正在运行的独立版 Aura。两个版本共用应用标识和单实例保护。仅关闭设置窗口可能仍会保留托盘进程。
2. 开发者在仓库根目录按下方步骤生成插件，并启动只读本机预览。复制终端中显示的索引地址。
3. 在 Harness 的「插件 → 实验性插件」打开「自定义插件索引」，再到「发现 → 添加索引源」粘贴地址。打开「Aura 桌面翻译」，核对本机来源和版本，确认安装并启用。按宿主提示重载或重启。
4. Aura 打开「服务连接」后，仔细阅读计费提示，选择「允许账号翻译」并确认。「测试连接」仅查询模型目录。「保存并试译示例」会实际调用模型，可跳过。
5. 在「触发与显示」自行启用划词、复制或快捷键。托盘打开设置，双语窗口可直接输入。退出 Harness 或停用插件后，翻译停止。手动退出 Aura 后，可在 Harness 中重新启用插件。
6. 安装完成后可以关闭预览并移除临时索引。预览进程只在本机提供该包、索引和 npm 元数据。它不参与翻译。

已有开发包时，也可以在安装了 DSH 命令行的环境中执行 `dsh plugin --profile desktop add <本地插件包的绝对路径.tgz>`，重启 Harness。请保留原始开发包供后续重装。卸载通过 Harness 的插件管理完成，用户数据保留。

## 账号、数据和权限

- 显式允许后，插件通过宿主的 [LLM 服务](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm/README.zh.md) 和[原生账号提供方](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek-account/README.zh.md) 调用 `deepseek-account / deepseek-flash`。只发一条待译文本和当前翻译指令，关闭思考，不提供工具。账号、模型或认证不可用时停止，不尝试 API Key、其他模型或其他网站。
- 原文、提示词和术语会发给 DeepSeek。根据 [Harness 用户协议](https://www.deepseek.com/harness/terms-of-use/)，官方模型使用开放平台预充值余额。示例、自动触发和重试可能产生费用，已发送请求即使中途取消也可能计费。请先检查允许自动读取的应用范围。可以在「服务连接」随时暂停新请求。
- 插件只用一次请求的独立内存 Session 记录模型输入，不读写聊天会话。Aura 的配置、方案和历史位于 `%APPDATA%\aura-translation-dsh`，诊断日志位于 `%LOCALAPPDATA%\aura-translation-dsh\logs`。历史默认仅保存手动翻译，可在「隐私与安全」关闭。远端服务另有数据处理规则。
- 导入已有 Aura 脱敏备份会保留语言、提示词和术语，所有导入方案统一使用账号 Flash，包括原本使用本机服务的方案。导入前会提示，新增应用规则默认停用。独立版原配置和凭据不变。
- 桌面组件继承宿主创建的私有标准输入和输出管道，不开放 HTTP 接口。只有插件在宿主内部调用模型。组件随插件更新，不写独立开机启动项。进程按需使用 Windows 选区、剪贴板、热键、通知和托盘权限。停用插件会取消进行中的请求并关闭组件。

## 本机构建

仓库根目录需要已安装的前端依赖、PowerShell 7、Windows Rust MSVC 工具链、Node.js 和 npm。运行以下开发命令。

```powershell
pwsh -File scripts/dsh/build.ps1
node scripts/dsh/market.mjs "<上一步输出的 local-... 目录>"
```

默认构建本机架构，`-Architecture both` 可在已有两个 MSVC 目标的环境生成双架构包。只复制源码目录缺少原生程序，不能作为插件安装。构建脚本生成带 `-dev.0` 后缀的私有包，内含 `native/win32-<arch>/aura-dsh.exe`。使用单独的 `dsh-companion` Cargo 特性，普通桌面构建不提供此通道。开发脚本不制作安装器、不签名、不发布。

## 验证与公开分发

- `node --test scripts/dsh/host.test.mjs` 覆盖私有协议、并发、取消和脱敏。
- 在仓库根目录将 `ELECTRON_RUN_AS_NODE` 临时设为 `1`，使用已安装的 `DeepSeek Harness.exe --expose-internals scripts/dsh/check-runtime.mjs <local-... 目录> --install`。该检查使用宿主自带的市场校验器、Session、流组装器和模拟模型。可选的 `--install` 仅将市场目标安装到开发包旁新建的隔离 profile。完成后恢复原环境变量。
- [DSH 市场规范](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/plugin-market.zh.md)使用索引源。公开分发前需单独审核和签名两个架构的插件专用组件，确认包内含两个原生文件，以正式版本发布完整 npm 组合包。用 `scripts/dsh/market.mjs` 导出的 `marketIndex(packageDir, manifest, 真实发布时间的Unix秒数)` 生成公开索引，托管到可信 HTTPS 地址，再按所选社区索引的要求提交。保留源码清单上的私有标志，避免误发缺少组件的源目录。开发预览地址仅当前机器可用。
