<div align="center">

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/selection-narrow.webp">
  <img src="docs/images/selection.webp" width="100%" alt="Aura Translation · 选中英文句子，指针旁浮现中文译文">
</picture>

<br />

**Windows 桌面翻译工具，可作为 DeepSeek Harness 插件或独立应用运行。**

[![开放插件市场](https://img.shields.io/endpoint?url=https%3A%2F%2Fdshopen.polang.workers.dev%2Fbadge%2Fdsh-aura-translation.json&style=flat-square)](https://dshopen.org/zh/plugins/dsh-aura-translation/)
[![Release](https://img.shields.io/github/v/release/MapleAllen/Aura-Translation?style=flat-square&label=Release&color=0f766e)](https://github.com/MapleAllen/Aura-Translation/releases/latest)
![Windows 插件架构](https://img.shields.io/badge/Windows%20%28DSH%29-x64%20%7C%20ARM64-123d38?style=flat-square)
[![License](https://img.shields.io/github/license/MapleAllen/Aura-Translation?style=flat-square&label=License&color=475569)](LICENSE)

<p>
  <a href="#安装-dsh-插件"><strong>安装 DSH 插件</strong></a> ·
  <a href="#安装-windows-独立版"><strong>下载独立版</strong></a> ·
  <a href="README.en.md"><strong>English</strong></a>
</p>

</div>

## 核心特性与界面

- **阅读外文**　划词后在指针旁看译文。需要上下文时，打开双语窗口对照整段，修改原文后重新翻译。
- **编写代码**　浏览器里划词即译，在「应用管理」关闭编辑器的自动翻译，需要时再按全局快捷键。
- **统一术语**　为论文和技术文档分别保存语言、提示词与术语库，给常用应用指定对应的翻译方案。

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura 双语窗口同时显示原文与译文，支持编辑原文、切换语言与翻译方案">
</picture>

*划词浮窗与双语窗口使用固定示例文本。设置截图来自使用模拟账号的 Windows x64 开发版。*

<details>
<summary>查看设置截图（服务连接、触发与显示、翻译方案）</summary>

<br />

**服务连接（DeepSeek Harness 账号授权）**

<img src="plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="服务连接页面展示 Harness 账号翻译授权与模型信息">

**触发与显示（划词、复制与全局快捷键）**

<img src="plugins/dsh-aura-translation/screenshots/triggers.jpg" width="100%" alt="触发与显示设置页面">

**翻译方案（首选语言、自定义提示词与个人术语库）**

<img src="plugins/dsh-aura-translation/screenshots/profiles.jpg" width="100%" alt="翻译方案与术语库设置页面">

</details>

## 安装与上手

### 安装 DSH 插件

登录 DeepSeek Harness（DSH）桌面版后，可授权 Aura 使用你的账号翻译，无需另装客户端或填写 API Key。停用插件时，Aura 随之退出。

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**，需安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)。组织要求代码签名时请勿安装。
>
> 授权后，原文、提示词和相关术语会发送至 DeepSeek Flash。试译、手动翻译、自动翻译和重试均可能扣减 Harness 账号余额。自动读取默认关闭。

支持 DSH 0.3 系列（从 `0.3.0-rc.2` 起）及 `0.4.0-alpha.1`、`0.4.0-rc.1`。如正在运行独立版 Aura，请先从托盘退出。

**首次使用 [DSH Open](https://dshopen.org/zh/plugins/dsh-aura-translation/) 时**，先在「插件 → 实验性插件」开启「自定义插件索引」，再到「发现 → 添加索引源」粘贴 `https://dshopen.org/index.json`。

1. 在「开放市场」或「发现」搜索 `dsh-aura-translation`。
2. 安装并启用「Aura 桌面翻译」，按 Harness 提示重载或重启。
3. 从托盘打开 Aura 的「服务连接」，阅读计费说明后选择「允许账号翻译」。先在双语窗口手动翻译一句话，再按需到「触发与显示」开启划词或设置快捷键。

<details>
<summary>可选：用命令添加开放市场</summary>

```sh
dsh plugin --profile desktop add dsh-open-market
```

该命令会添加市场索引和「开放市场」标签。仍需在市场中搜索并安装 Aura。

</details>

<details>
<summary>备选：通过项目自维护索引安装</summary>

1. 在「插件 → 实验性插件」开启「自定义插件索引」。
2. 在「发现 → 添加索引源」粘贴以下地址。

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

3. 在[项目索引](distribution/dsh/index.json)核对来源提交，安装并启用「Aura 桌面翻译（未签名预览版）」的 `0.1.0-preview.4` 版本。按提示重载或重启，再到「服务连接」授权。

</details>

[插件使用、计费与隐私](plugins/dsh-aura-translation/README.md) · [磁盘与内存实测](docs/dsh-footprint.md)

### 安装 Windows 独立版

适合使用本机模型或自有翻译服务的用户。支持 Ollama、OpenAI 兼容接口和 MCP，不附带模型或密钥。

1. 下载 [v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe)。此版本没有 Windows 发布者签名，请先[核对 SHA-256](#code-signing-policy)。退出旧版 Aura 或停用 DSH 插件，确认已安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)，再运行安装包。
2. 在「服务连接」配置并测试翻译服务。要在本机翻译，请选择可信的本机模型，在「隐私与安全」开启「仅在本机翻译」。本机服务仍可能自行转发文本。
3. 在「触发与显示」按需启用划词、复制或全局快捷键，三者默认关闭。单击托盘图标可返回设置。

[v0.4.0 使用说明](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [Windows 使用与排障指南（开发版）](docs/windows-guide.md) · [发布记录](https://github.com/MapleAllen/Aura-Translation/releases)

## 开发与文档

[架构说明](docs/architecture.md) · [DSH 插件开发](docs/dsh-development.md) · [插件发布手册](docs/dsh-distribution.md) · [发布流程](RELEASING.md) · [Windows 验收记录](docs/windows-ga-verification.md)

<details>
<summary>各平台支持范围</summary>

| 平台 | 支持情况 |
| --- | --- |
| Windows x64 | 安装包、系统托盘、应用管理、划词与可选更新检查（个别应用能否取词取决于其辅助功能接口）。 |
| Windows ARM64 | 支持交叉编译安装包及独立更新通道，尚待 ARM64 真机验收。 |
| macOS | 源码包含菜单栏、辅助功能与钥匙串支持，暂未提供预编译安装包。 |
| Linux | 源码支持 X11 复制与可选快捷键，Wayland 以手动输入为主，暂未提供预编译安装包。 |

</details>

<details>
<summary>从源码运行、测试与构建 Windows 独立版</summary>

需要 Node.js、npm、Rust stable 与 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。

```sh
npm ci
npm run tauri dev
```

```powershell
npm run version:check
node --test scripts/*.test.mjs scripts/dsh/*.test.mjs
npm run check
npm test
npm run build
cargo clippy --locked --all-targets --all-features --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
./scripts/build-windows.ps1 -Target x86_64-pc-windows-msvc
```

最后一条命令在 PowerShell 7.2+ 构建 x64 未签名测试包。双架构打包、签名与验证见 [RELEASING.md](RELEASING.md)。默认构建不包含游客在线试译。

</details>

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[下载 v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [核对 SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

历史 `v0.4.0` 未提供 Windows Authenticode 签名，请使用 `Get-FileHash -Algorithm SHA256 -LiteralPath <安装包路径>` 与同版清单逐字核对；`.sig` 仅用于应用内更新验签，无法证明 Windows 发布者身份。获批后请同时核实发布页声明、文件属性中的发布者与时间戳，详见 [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)。

## 许可与安全

代码采用 [MIT 许可](LICENSE)，界面图标使用 [Lucide](static/Lucide-LICENSE.txt)。遇到问题请在 [Issues](https://github.com/MapleAllen/Aura-Translation/issues) 反馈，涉及漏洞或敏感数据请按 [SECURITY.md](SECURITY.md) 私下报告。
