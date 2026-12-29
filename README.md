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

## 特性

- **极致轻量**　Windows x64 独立版安装包不到 4 MB，DSH 双架构插件压缩包约 8 MB。
- **划词即译**　在指针旁查看译文，无需切换窗口。
- **双语对照**　对照整段原文与译文，随时修改原文并重新翻译。
- **按应用设置**　浏览器里划词即译，代码编辑器里只用快捷键。
- **个人术语库**　为不同领域保存翻译方案，统一专业用词。
- **自选翻译服务**　使用 Harness 账号，或在独立版中连接本机模型或自有服务。

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura 双语窗口同时显示原文与译文，支持编辑原文、切换语言与翻译方案">
</picture>

*Aura 双语窗口 · 示例译文*

## 快速开始

### 安装 DSH 插件

登录 DeepSeek Harness（DSH）桌面版即可授权翻译，无需另装 Aura 或填写 API Key。如正在运行独立版，请先从托盘退出。

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**，需要 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)。组织要求代码签名时请勿安装。
>
> 授权后，原文、提示词和相关术语会发送至 DeepSeek Flash。每次翻译都可能计费，包括试译、自动翻译和重试。自动读取默认关闭。

首次使用 [DSH Open](https://dshopen.org/zh/plugins/dsh-aura-translation/) 时，在「插件 → 实验性插件」开启「自定义插件索引」，再到「发现 → 添加索引源」粘贴 `https://dshopen.org/index.json`。

1. 在「开放市场」或「发现」搜索 `dsh-aura-translation`。
2. 安装并启用「Aura 桌面翻译」，按提示重载或重启 Harness。
3. 打开 Aura 的「服务连接」，阅读计费说明并选择「允许账号翻译」，再到「触发与显示」按需开启划词或设置快捷键。

[安装与兼容性](plugins/dsh-aura-translation/README.md#安装插件) · [计费说明](plugins/dsh-aura-translation/README.md#第一次翻译) · [数据与权限](plugins/dsh-aura-translation/README.md#数据与权限) · [项目索引](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json)

### 安装 Windows 独立版

支持 Ollama、OpenAI 兼容接口和 MCP，需自行配置模型或服务。

[下载 v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [校验 SHA-256](#code-signing-policy) · [使用指南](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [发布记录](https://github.com/MapleAllen/Aura-Translation/releases)

1. 安装包未签名，请先校验文件。退出旧版 Aura 或停用 DSH 插件，确认已安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)，再运行安装包。
2. 在「服务连接」配置并测试翻译服务，再到「触发与显示」按需启用划词、复制或快捷键，三者默认关闭。

## 参与贡献

欢迎通过 [Issues](https://github.com/MapleAllen/Aura-Translation/issues) 反馈问题，或提交 Pull Request。准备好 [Tauri 2 开发环境](https://v2.tauri.app/start/prerequisites/) 后，在仓库根目录启动独立版。

```sh
npm ci
npm run tauri dev
```

[贡献指南](CONTRIBUTING.md) · [技术架构](docs/architecture.md) · [插件开发](docs/dsh-development.md)

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[下载 v0.4.0 x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [核对 SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

`v0.4.0` 未提供 Windows Authenticode 签名。运行 `Get-FileHash -Algorithm SHA256 -LiteralPath <安装包路径>`，将结果与同版清单核对。`.sig` 仅用于应用内更新验签。

## 许可与安全

代码采用 [MIT 许可](LICENSE)，界面图标来自 [Lucide](static/Lucide-LICENSE.txt)。涉及漏洞或敏感数据，请按 [SECURITY.md](SECURITY.md) 私下报告。
