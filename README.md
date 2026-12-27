<h1 align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="docs/images/selection-narrow.webp">
    <img src="docs/images/selection.webp" width="100%" alt="Aura Translation · 选中描写极光的英文句子，指针旁浮现译文「松林上空，夜色泛起绿光。」">
  </picture>
</h1>

<p align="center">
  <a href="#在-dsh-中安装"><strong>安装 DSH 插件</strong></a> ·
  <a href="#开始使用-windows-独立版"><strong>下载独立版</strong></a> ·
  <a href="https://github.com/MapleAllen/Aura-Translation/issues"><strong>反馈问题</strong></a>
</p>

**Aura Translation** 是一款 Windows 桌面翻译工具。选中一句话，在指针旁看译文。需要上下文时，打开双语窗口对照整段原文。

## 为什么选 Aura

- **按应用选择触发方式。** 浏览器里划词即译，代码编辑器里只用快捷键。复制代码时不会误触翻译。
- **让专业用词保持一致。** 给论文和技术文档分别设置语言、提示词和术语库，打开常用应用就能用对应的翻译方案。
- **桌面组件随插件启停。** DeepSeek Harness（DSH）插件自带 Rust 桌面程序，复用系统 WebView2。无需另装 Aura 或填写 API Key，也不会添加独立的开机启动项。

### DSH 插件的实际占用

在 Windows 11 上实测了 **DSH 插件的 x64 单架构开发版**。测试使用模拟账号，在双语窗口完成了一次手动试译。

| 插件文件 | 首次试译后磁盘合计 | 试译后内存 |
| :---: | :---: | :---: |
| **约 11.7 MB** | **约 19.2 MB** | **约 140 MB** |

- **磁盘**合计包含插件文件、WebView2 缓存和本地数据，会随使用变化。
- **内存**取各进程私有工作集之和。显示译文和随后收回托盘时的读数接近，其中 Rust 主进程约 12 MB，其余来自 WebView2，不含 DSH 本体。停用插件后，这些进程全部退出。

目前公开的 Git 预览版仍会安装两种架构的程序，只启动匹配的一份，磁盘占用会更大。[查看两个版本的测量条件与明细](docs/dsh-footprint.md)

## 双语对照

一句话需要上下文时，把整段粘进双语窗口。对照原文和译文，直接修改原句或换一套翻译方案再试。

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura 双语窗口中，英文随笔与中文译文同时显示。可以编辑原文、调整语言、切换方案或复制译文。">
</picture>

*封面和上图使用 Aura 的划词气泡与双语窗口组件。原文和译文均为演示文本。*

## 选择安装方式

| 版本 | 翻译服务与费用 |
| --- | --- |
| [DSH 插件](plugins/dsh-aura-translation/README.md)<br>未签名预览版 | 授权后调用 DeepSeek Flash，按已登录的 Harness 账号计费。 |
| [Windows 独立版](https://github.com/MapleAllen/Aura-Translation/releases/latest)<br>x64 稳定版 | 自选 Ollama、兼容 OpenAI 的接口或 MCP 工具。可使用本机模型，费用取决于所选服务。 |

### 在 DSH 中安装

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**。使用 DSH `0.4.0-rc.1` 时，请在[项目索引](distribution/dsh/index.json)中选择 `0.1.0-preview.4`。该版也保留了 DSH 0.3 系列（从 `0.3.0-rc.2` 起）和 `0.4.0-alpha.1` 的兼容声明。请先核对来源。若组织要求签名，请勿安装。

1. 退出托盘中的独立版 Aura。在 Harness 的「插件 → 实验性插件」中打开「自定义插件索引」。
2. 到「发现 → 添加索引源」，粘贴项目维护的索引地址。

   ~~~text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ~~~

3. 安装并启用「Aura 桌面翻译（未签名预览版）」。在「服务连接」阅读计费提示，按需选择「允许账号翻译」。
4. 在「触发与显示」启用划词或快捷键。自动读取默认关闭。**试译、自动翻译和重试都可能扣减账号余额。**

[插件安装与设置截图](plugins/dsh-aura-translation/README.md) · [插件权限与隐私](plugins/dsh-aura-translation/README.md#数据与权限)

### 开始使用 Windows 独立版

1. 从[稳定版发布页](https://github.com/MapleAllen/Aura-Translation/releases/latest)下载 `v0.4.0` 的 x64 安装包。该版未提供 Windows 发布者签名，请先[核对文件](#code-signing-policy)。退出旧版 Aura 或在 DSH 中停用插件，确认已安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)。
2. 打开「服务连接」，选择翻译服务，配置模型并测试。独立版不附带模型或密钥。远程服务会收到待译文字，如需限制服务范围，可在「隐私与安全」中选择「仅在本机翻译」。
3. 打开「触发与显示」，按需启用划词、复制或快捷键。新安装默认关闭自动读取和快捷键。左击托盘图标可以返回设置。

[稳定版使用说明](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [Windows 使用与排障指南](docs/windows-guide.md) · [发布记录](https://github.com/MapleAllen/Aura-Translation/releases)

## 开发与平台支持

Windows 独立版 `1.0.0-rc.1` 仍在验证，稳定版不会自动升级到 RC。Windows ARM64 安装包尚待真机验收。

[代码结构](docs/architecture.md) · [插件本地开发](docs/dsh-development.md) · [插件发布手册](docs/dsh-distribution.md) · [Windows 验收记录](docs/windows-ga-verification.md)

<details>
<summary>查看各平台的支持范围</summary>

| 平台 | 范围 |
| --- | --- |
| Windows x64 | 安装包、系统托盘、应用管理、划词和可选的更新检查。个别应用能否取词取决于其辅助功能接口。 |
| Windows ARM64 | 支持交叉编译安装包及独立更新通道。仍需 ARM64 真机验收。 |
| macOS | 源码包含菜单栏、辅助功能和钥匙串支持。尚未在本次发布中验证或提供安装包。 |
| Linux | 源码支持 X11 复制与可选快捷键，Wayland 以手动输入为主。尚未在本次发布中验证或提供安装包。 |

</details>

<details>
<summary>从源码运行、测试与构建 Windows 独立版</summary>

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

</details>

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[下载 v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [核对该版 SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

历史 v0.4.0 未提供 Windows Authenticode 签名。用 `Get-FileHash -Algorithm SHA256 -LiteralPath <安装包路径>` 与同版清单逐字核对。`.sig` 用于应用内更新验签，无法证明 Windows 发布者身份。获批后，请同时核实发布页的签名声明、文件属性中的发布者和时间戳。详见[签名与隐私政策](CODE_SIGNING_POLICY.md)。

## 许可与安全

代码采用 [MIT 许可](LICENSE)。界面使用 [Lucide 图标](prototype/Lucide-LICENSE.txt)。涉及漏洞或敏感数据请按[安全政策](SECURITY.md)私下报告。
