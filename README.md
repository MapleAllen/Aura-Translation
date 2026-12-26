# Aura Translation

一款本地优先的桌面翻译工具。选中文字，在指针旁查看译文。需要修改原文或对照阅读时，切换到独立双语窗口。

| 使用方式 | 安装与计费 |
| --- | --- |
| [Windows 独立版](https://github.com/MapleAllen/Aura-Translation/releases/latest) | 下载稳定版，自行配置本机或远程服务。费用取决于所选服务。 |
| [DeepSeek Harness 插件](plugins/dsh-aura-translation/README.md) | Windows x64 / ARM64 **未签名预览版**。Rust 桌面组件随插件启停。授权后调用 DeepSeek Flash，按 Harness 账号计费。 |

两种方式都支持托盘、划词、快捷键、浮窗和双语窗口。使用插件无需另装 Aura。Windows 独立版正在验证 `1.0.0-rc.1`，稳定版的检查更新不会推送 RC。

## 在 DSH 中安装

在浏览器里划词看浮窗，在编辑器里按快捷键翻译。可以为不同应用设置划词方式和翻译方案，复用自己的术语库。无需单独配置 API Key。

Git 预览版 `0.1.0-preview.2` 的 **双架构压缩包约 8.13 MB**，解压后文件合计约 21.89 MB。[查看测量方法和托盘内存占用](docs/dsh-footprint.md)。

打开「自定义插件索引」，到「发现 → 添加索引源」粘贴以下地址。此源由 Aura 项目维护，需要手动添加。插件包含未签名的 Windows 程序，安装前请核对[索引中的版本、来源和兼容范围](distribution/dsh/index.json)。

~~~text
https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
~~~

[代码结构与宿主适配](docs/architecture.md) · [插件发布手册](docs/dsh-distribution.md) · [Windows 发布记录](https://github.com/MapleAllen/Aura-Translation/releases) · [Code signing policy](CODE_SIGNING_POLICY.md) · [反馈问题](https://github.com/MapleAllen/Aura-Translation/issues)

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[下载 v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [核对该版 SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

历史 v0.4.0 未提供 Windows Authenticode 签名。用 `Get-FileHash -Algorithm SHA256 -LiteralPath <安装包路径>` 与同版清单逐字核对。`.sig` 用于应用内更新验签，无法证明 Windows 发布者身份。获批后，请同时核实发布页的签名声明、文件属性中的发布者和时间戳。详见[签名与隐私政策](CODE_SIGNING_POLICY.md)。

## 开始使用 Windows 独立版

1. 在发布页按处理器选择文件名以 `x64-setup.exe` 或 `arm64-setup.exe` 结尾的安装包。以该版本实际提供的文件为准。请先退出旧版或便携版。当前源码生成的安装包按用户安装，支持简体中文和英文。缺少 WebView2 时需要联网下载运行时。
2. 打开「服务连接」，选择兼容 OpenAI 的接口、Ollama 或你授权的 MCP 翻译工具，配置模型并测试。Aura 不附带模型或服务密钥。
3. 在「触发与显示」选择划词、复制或快捷键。新安装默认关闭自动读取和快捷键。已完成设置后，左击 Windows 托盘图标即可返回设置。

## 日常使用

- **概览**显示翻译状态、语言方向与当前方案。Aura 模式在选区附近显示译文，普通模式适合编辑、重试和对照。
- **应用管理**支持按名称搜索和为应用指定触发方式或翻译方案。Windows 下过滤常见安装和卸载程序，并归并可识别的同一应用的版本入口。
- **翻译方案**可分开保存服务、语言、提示词和术语。切换方案前请核对服务去向。删除方案会同时清理该方案各服务商的系统凭据，其他方案和旧版共用账户不受影响。
- **隐私与安全**可限制为本机翻译，历史记录可设置范围和保留时间。远程翻译会将待译文字发送给所选服务。本地服务也可能转发文字，请使用可信服务。
- **通用设置**可以切换简体中文和 English，配置网络代理、开机启动、导入导出及恢复默认偏好。任务管理器禁用启动项后，Aura 会提示你前往「启动应用」核对状态。
- **快捷键**支持修饰键配合字母、数字、F1–F12、空格或常用符号键。用录制框输入组合键。Windows 或其他应用占用时，请更换组合键。
- **窗口唤醒**在 Windows 上复用已运行的实例。再次双击会打开设置。`--settings` 显示仪表盘，`--translate` 在配置就绪后打开双语窗口，`--login` 供系统登录时静默启动。

## 网络与取词边界

「跟随系统」读取 Windows 当前用户的手动代理和例外列表，未启用手动代理时交给网络库自动选择。系统分流配置优先使用对应的 `http=`、`https=`，缺少的协议可使用 `socks=`。只写主机和端口的 SOCKS 地址默认按 SOCKS5h 处理，由代理解析域名。

也可选择直连，或填写 HTTP、HTTPS、SOCKS5、SOCKS5h 地址。代理地址中禁止携带密码、账号、路径和查询参数。只信任自己了解的代理。Windows 连接使用系统证书信任链。PAC、WPAD 和企业代理交互式登录未做支持承诺。

回环翻译服务始终绕过代理。`localhost` 仅连接 IPv4 和 IPv6 回环地址，支持仅监听 `[::1]` 的服务。「仅在本机翻译」限制翻译服务的目标，独立的更新检查仍可能访问 GitHub。离线使用时请关闭自动检查更新。

全屏演示或独占游戏期间，Windows 报告忙碌或演示状态时，Aura 暂停自动弹出与系统通知。系统权限、密码输入框、PDF 和自绘窗口都可能限制读取。请在确认内容适合发送后手动输入或复制，不需要以管理员身份运行 Aura。

## 数据迁移与诊断

- 「通用设置 → 数据与重置」导出明文 JSON，包含方案名、语言、模型、提示词、术语及程序文件名。密钥字段、服务地址、MCP 命令与授权、应用完整路径、历史和代理配置不随文件导出。自由输入的内容可能包含个人信息，分享前务必检查。
- 导入会预览新增及跳过的数量。导入的方案使用新 ID，不切换当前方案。应用规则仅匹配本机唯一的同名程序，默认停用，已有规则保留。使用前请核对方案并重新配置服务与授权。
- 若启动时发现配置、方案或历史文件损坏，请在设置页选择对应的修复按钮。确认后，Aura 先在数据目录保存原文件的 `.bak` 副本，再重置该文件。配置和方案都损坏时先修复配置。配置重置后默认只允许本机翻译，并暂停记录历史。若备份失败或文件已变更，修复会停止。运行时出现文件损坏请重启后再修复。
- **恢复副本可能含原文、译文或明文密钥。** 请妥善保管，不要作为问题附件上传。重置偏好会关闭自动触发和快捷键，保留方案、凭据、隐私与网络配置、规则和历史。普通卸载保留用户数据。交互式卸载可选择清理数据，并再次确认删除 Aura 的配置、历史、恢复副本、日志和保存的凭据。
- 「关于」可以打开数据目录、日志目录或复制脱敏诊断摘要。Windows 日志位于 `%LOCALAPPDATA%\aura-translation\logs`，最多保留 3 个 256 KiB 文件。每条记录只含时间和固定事件码。所有窗口的前端异常合计每 30 秒最多记录一次。网络和更新错误可按 `_TLS`、`_PROXY`、`_TIMEOUT` 区分。反馈时优先使用摘要，避免上传整个数据目录。

## 检查更新

Windows x64 和 ARM64 安装版用户可以在「关于」手动检查，或开启默认关闭的「自动检查更新」。开启时会检查一次，之后在启动时和每运行 24 小时检查一次。检查仅向 GitHub 请求公开版本信息，不附带翻译文本、历史记录或模型密钥。GitHub 能看到常规网络请求信息。

发现新版时，「关于」旁会出现提示。可先查看更新说明。确认后才会下载，下载中可查看进度或取消，失败后可重试。安装前会校验仓库、架构、版本化下载地址和绑定版本的 Minisign 签名。验证失败会停止安装。安装时 Aura 会退出，请先保存工作。若使用早于 0.4.0 的版本，需要手动安装一次。

本地开发与 PR 冒烟包没有正式发布者签名。正式发布脚本要求 Authenticode、时间戳和独立的更新签名全部验证通过。首次安装请按上方的签名政策核对文件。通过 Scoop 管理的版本使用 `scoop update aura-translation`。

## 从源码运行

需要 Node.js、npm、Rust stable 和 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。

```sh
npm ci
npm run tauri dev
```

```powershell
npm run version:check
node --test scripts/*.test.mjs
npm run check
npm test
npm run build
cargo clippy --locked --all-targets --all-features --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
./scripts/build-windows.ps1 -Target x86_64-pc-windows-msvc
```

最后一条命令在 PowerShell 7.2 以上构建 x64 未签名测试包。双架构打包、签名、草稿发布和验证见[发布说明](RELEASING.md)与[Windows 验收记录](docs/windows-ga-verification.md)。默认构建和正式包不包含游客在线试译。开发者可参照发布说明从源码单独启用该功能。使用自有服务试译示例不受影响。

## 平台支持

| 平台 | 范围 |
| --- | --- |
| Windows x64 | 安装包、系统托盘、应用管理、划词和可选的更新检查。个别应用能否取词取决于其辅助功能接口。 |
| Windows ARM64 | 支持交叉编译安装包及独立更新通道。仍需 ARM64 真机验收。 |
| macOS | 源码包含菜单栏、辅助功能和钥匙串支持。尚未在本次发布中验证或提供安装包。 |
| Linux | 源码支持 X11 复制与可选快捷键，Wayland 以手动输入为主。尚未在本次发布中验证或提供安装包。 |

## 许可与安全

代码采用 [MIT 许可](LICENSE)。界面使用 [Lucide 图标](prototype/Lucide-LICENSE.txt)。涉及漏洞或敏感数据请按[安全政策](SECURITY.md)私下报告。
