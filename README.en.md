<div align="center">

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/selection-narrow-en.webp">
  <img src="docs/images/selection-en.webp" width="100%" alt="Aura Translation · A Chinese translation appears beside the selected English sentence">
</picture>

<br />

**Translate on Windows with DeepSeek Harness or the standalone app.**

[![DSH Open](https://img.shields.io/endpoint?url=https%3A%2F%2Fdshopen.polang.workers.dev%2Fbadge%2Fdsh-aura-translation.json%3Flang%3Den&style=flat-square)](https://dshopen.org/plugins/dsh-aura-translation/)
[![Release](https://img.shields.io/github/v/release/MapleAllen/Aura-Translation?style=flat-square&label=Release&color=0f766e)](https://github.com/MapleAllen/Aura-Translation/releases/latest)
![DSH plugin for Windows](https://img.shields.io/badge/Windows%20%28DSH%29-x64%20%7C%20ARM64-123d38?style=flat-square)
[![License](https://img.shields.io/github/license/MapleAllen/Aura-Translation?style=flat-square&label=License&color=475569)](LICENSE)

<p>
  <a href="#install-as-a-dsh-plugin"><strong>DSH plugin</strong></a> ·
  <a href="#install-standalone-for-windows"><strong>Standalone</strong></a> ·
  <a href="README.md"><strong>简体中文</strong></a>
</p>

</div>

## Features

- **Lightweight.** The Windows x64 installer is under 4 MB. The DSH plugin archive is about 8 MB for x64 and ARM64 combined.
- **Translate in place.** Select text to see the translation beside your cursor.
- **Read in context.** Compare full paragraphs, edit the source, and translate again.
- **Set triggers per app.** Translate selections automatically in your browser and use a shortcut in your code editor.
- **Keep terminology consistent.** Save profiles and personal glossaries for different subjects.
- **Choose your provider.** Use your Harness account or connect the standalone app to a local model or your own service.

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura’s bilingual editor showing the English source and Chinese translation">
</picture>

*Aura’s bilingual editor with sample text*

## Quick start

### Install as a DSH Plugin

Sign in to the DeepSeek Harness (DSH) desktop app. You don’t need a separate Aura installation or an API key. If standalone Aura is running, quit it from the system tray.

> [!IMPORTANT]
> **Unsigned preview for Windows x64 and ARM64.** Requires [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/). Skip this preview if your organization requires signed software.
>
> Once you opt in, Aura sends source text, instructions, and relevant glossary terms to DeepSeek Flash. Each translation may incur a charge, including samples, automatic translations, and retries. Automatic triggers are off by default.

New to [DSH Open](https://dshopen.org/plugins/dsh-aura-translation/)? Enable *Custom plugin indexes* under *Plugins → Experimental plugins*. Open *Discover → Add index source* and paste `https://dshopen.org/index.json`.

1. Search for `dsh-aura-translation` in *Open Market* or *Discover*.
2. Install and enable **Aura Translation**. Reload or restart Harness if prompted.
3. In Aura, open *Services*, review the billing notice, and select *Enable account translation*. Set up selection translation or a shortcut under *Triggers & display*.

[Installation and compatibility](plugins/dsh-aura-translation/README.md#安装插件) · [Billing](plugins/dsh-aura-translation/README.md#第一次翻译) · [Data and permissions](plugins/dsh-aura-translation/README.md#数据与权限) (in Chinese) · [Project index](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json)

### Install Standalone for Windows

Connect to Ollama, an OpenAI-compatible API, or an MCP server. You’ll need your own model or service.

[Download v0.4.0 for x64](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [Verify SHA-256](#code-signing-policy) · [User guide (Chinese)](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [Releases](https://github.com/MapleAllen/Aura-Translation/releases)

1. The installer is unsigned. Verify its checksum, quit any running copy of Aura or disable the DSH plugin, and check that [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) is installed before running the installer.
2. Open **服务连接** (Services) to configure and test your provider. In **触发与显示** (Triggers & display), enable selection or clipboard translation, or set a shortcut. All three are off by default.

## Contributing

[Report a bug](https://github.com/MapleAllen/Aura-Translation/issues) or open a pull request. After installing the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/), run these commands from the repository root to start the standalone app.

```sh
npm ci
npm run tauri dev
```

[Contributing guide](CONTRIBUTING.md) · [Architecture](docs/architecture.md) · [Plugin development](docs/dsh-development.md) (in Chinese)

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[Download v0.4.0 x64 installer](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [Verify SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

The `v0.4.0` installer has no Windows Authenticode signature. Run `Get-FileHash -Algorithm SHA256 -LiteralPath <installer-path>` and compare the result with the matching entry in `SHA256SUMS.txt`. The `.sig` file authenticates in-app updates only.

## License and security

Licensed under the [MIT License](LICENSE). Icons by [Lucide](static/Lucide-LICENSE.txt). Report vulnerabilities or sensitive issues privately as described in [SECURITY.md](SECURITY.md).
