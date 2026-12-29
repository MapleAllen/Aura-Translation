<div align="center">

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/selection-narrow.webp">
  <img src="docs/images/selection.webp" width="100%" alt="Aura Translation · 选中英文句子，指针旁浮现中文译文">
</picture>

<br />

**Windows 桌面翻译工具 · 划词即译，整段双语对照。支持 DeepSeek Harness 插件与独立桌面版。**

[![开放插件市场](https://img.shields.io/endpoint?url=https%3A%2F%2Fdshopen.polang.workers.dev%2Fbadge%2Fdsh-aura-translation.json&style=flat-square)](https://dshopen.org/zh/plugins/dsh-aura-translation/)
[![Release](https://img.shields.io/github/v/release/MapleAllen/Aura-Translation?style=flat-square&label=Release&color=0f766e)](https://github.com/MapleAllen/Aura-Translation/releases/latest)
![Windows](https://img.shields.io/badge/Windows-x64%20%7C%20ARM64-123d38?style=flat-square)
[![License](https://img.shields.io/github/license/MapleAllen/Aura-Translation?style=flat-square&label=License&color=475569)](LICENSE)

<p>
  <a href="#安装-dsh-插件"><strong>安装 DSH 插件</strong></a> ·
  <a href="#安装-windows-独立版"><strong>下载独立版</strong></a> ·
  <a href="#核心特性与界面"><strong>界面预览</strong></a> ·
  <a href="#开发与文档"><strong>文档</strong></a> ·
  <a href="README.en.md"><strong>English</strong></a>
</p>

</div>

## 核心特性与界面

- **划词浮窗 & 双语对照** — 短句在指针旁即看译文；需要上下文时打开双语窗口，直接修改原文或切换方案重译。
- **按应用控制触发** — 浏览器划词即译，代码编辑器只走快捷键，日常复制代码不误触翻译。
- **翻译方案与术语库** — 为论文、技术文档或常用应用绑定独立语言、提示词与个人术语库，保持专业用词一致。
- **轻量原生，随宿主启停** — Rust + 系统 WebView2 构建；DSH 插件无需另装客户端或填写 API Key，停用即彻底退出（[磁盘与内存实测](docs/dsh-footprint.md)）。

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura 双语窗口同时显示原文与译文，支持编辑原文、切换语言与翻译方案">
</picture>

*以上展示 Aura 划词气泡与双语窗口组件，示例文字为演示文本。*

<details>
<summary>查看更多界面截图（服务连接 / 触发与显示 / 翻译方案）</summary>

<br />

**服务连接（DeepSeek Harness 账号授权）**

<img src="plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="服务连接页面展示 Harness 账号翻译授权与模型信息">

**触发与显示（按应用控制划词、复制与快捷键）**

<img src="plugins/dsh-aura-translation/screenshots/triggers.jpg" width="100%" alt="触发与显示设置页面">

**翻译方案（首选语言、自定义提示词与个人术语库）**

<img src="plugins/dsh-aura-translation/screenshots/profiles.jpg" width="100%" alt="翻译方案与术语库设置页面">

</details>

## 安装与上手

| 版本 | 适用场景 | 翻译服务与费用 | 当前状态 |
| --- | --- | --- | --- |
| **DSH 插件**（推荐） | 已使用 DeepSeek Harness | 授权后直连 DeepSeek Flash，按 Harness 账号计费 | 已上架 [DSH Open](https://dshopen.org/zh/plugins/dsh-aura-translation/) · 未签名预览版 |
| **Windows 独立版** | 自配模型或纯本地离线 | Ollama / OpenAI 兼容接口 / MCP（无内置模型） | [`v0.4.0`](https://github.com/MapleAllen/Aura-Translation/releases/latest) x64 稳定版（`1.0.0-rc.1` 验证中） |

### 安装 DSH 插件

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**，适配 DSH `0.3.0-rc.2+`、`0.4.0-alpha.1` 与 `0.4.0-rc.1`，需系统已安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)。自动读取默认关闭；授权后发起的试译、自动翻译与重试均可能扣减 Harness 账号余额。若组织要求代码签名，请勿安装。

**通过 [DSH Open 开放插件市场](https://dshopen.org/zh/plugins/dsh-aura-translation/)安装（推荐）：**

1. 若正在运行独立版 Aura，请先从托盘退出。安装开放市场插件（或在 Harness 的「插件 → 实验性插件 → 自定义插件索引」中添加索引源 `https://dshopen.org/index.json`）：

   ```sh
   dsh plugin --profile desktop add dsh-open-market
   ```

2. 在「开放市场」或「发现」中搜索 **`dsh-aura-translation`**（Aura 桌面翻译）并安装启用。
3. 打开 Aura 设置：在「服务连接」阅读计费提示并按需选择「允许账号翻译」，再于「触发与显示」开启划词或快捷键。

<details>
<summary>备选：通过项目自维护索引源安装</summary>

1. 在 Harness 的「插件 → 实验性插件」中开启「自定义插件索引」。
2. 前往「发现 → 添加索引源」，粘贴项目维护的索引地址：

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

3. 选择「Aura 桌面翻译（未签名预览版）」的 `0.1.0-preview.4` 版本安装启用。安装前可在[项目索引](distribution/dsh/index.json)核对来源提交。

</details>

[插件完整说明与权限隐私](plugins/dsh-aura-translation/README.md) · [DSH Open 详情页](https://dshopen.org/zh/plugins/dsh-aura-translation/) · [磁盘与内存实测](docs/dsh-footprint.md)

### 安装 Windows 独立版

1. 从 [GitHub Releases](https://github.com/MapleAllen/Aura-Translation/releases/latest) 下载 `v0.4.0` x64 安装包并[核对 SHA-256](#code-signing-policy)。确认已退出旧版 Aura 或停用 DSH 插件，且已安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)。
2. 打开「服务连接」，配置 Ollama、OpenAI 兼容接口或 MCP 服务并测试连接；如需纯本地离线翻译，可在「隐私与安全」中勾选「仅在本机翻译」。
3. 打开「触发与显示」，按需启用划词、复制或快捷键（默认关闭）。左击托盘图标可随时返回设置。

[Windows 使用与排障指南](docs/windows-guide.md) · [v0.4.0 使用说明](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [发布记录](https://github.com/MapleAllen/Aura-Translation/releases)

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
