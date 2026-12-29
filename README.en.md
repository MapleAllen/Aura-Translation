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

## Features and preview

- **Read in context.** See translations beside your cursor. Open the bilingual editor to compare full paragraphs, edit the source, and translate again.
- **Choose when to translate.** Translate selections automatically in your browser. In *Apps*, turn off automatic translation for your code editor and use the global shortcut instead.
- **Keep terminology consistent.** Save language pairs, prompts, and glossaries in profiles for different subjects. Assign a profile to each app.

<picture>
  <source media="(max-width: 860px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura’s bilingual editor showing the English source and Chinese translation">
</picture>

*The pop-up and editor show sample text. The settings screenshots use a test account in a Windows x64 development build.*

<details>
<summary>View settings screenshots (Chinese interface)</summary>

<br />

**Services (服务连接) — DeepSeek Harness account access**

<img src="plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="Services panel showing DeepSeek Harness account authorization">

**Triggers & display (触发与显示) — selection, clipboard, and global shortcut**

<img src="plugins/dsh-aura-translation/screenshots/triggers.jpg" width="100%" alt="Selection, clipboard, and global shortcut settings">

**Translation profiles (翻译方案) — languages, prompts, and glossary**

<img src="plugins/dsh-aura-translation/screenshots/profiles.jpg" width="100%" alt="Translation profiles and glossary settings view">

</details>

## Installation

### Install as a DSH Plugin

Sign in to the DeepSeek Harness (DSH) desktop app to translate with your account. You don’t need a separate Aura installation or an API key. Disabling the plugin closes Aura.

> [!IMPORTANT]
> **Unsigned preview for Windows x64 and ARM64.** Requires [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/). Skip this preview if your organization requires signed software.
>
> Once you opt in, Aura sends source text, instructions, and relevant glossary terms to DeepSeek Flash. Each translation may incur a charge, including samples, automatic translations, and retries. Automatic triggers are off by default.

Supports DSH 0.3.x starting with `0.3.0-rc.2`, plus `0.4.0-alpha.1` and `0.4.0-rc.1`. If standalone Aura is running, quit it from the system tray first.

**New to [DSH Open](https://dshopen.org/plugins/dsh-aura-translation/)?** Enable *Custom plugin indexes* under *Plugins → Experimental plugins*. Then open *Discover → Add index source* and paste `https://dshopen.org/index.json`.

1. Search for `dsh-aura-translation` in *Open Market* or *Discover*.
2. Install and enable **Aura Translation**. Reload or restart Harness if prompted.
3. Open Aura from the system tray. In *Services*, review the billing notice and select *Enable account translation*. Try a sentence in the bilingual editor. To translate selections or set a shortcut, open *Triggers & display*.

<details>
<summary>Optional: add Open Market from the command line</summary>

```sh
dsh plugin --profile desktop add dsh-open-market
```

This adds the market index and the *Open Market* tab. Search for Aura there to install it.

</details>

<details>
<summary>Alternative: install from the project’s own index</summary>

1. Turn on *Custom plugin indexes* under *Plugins → Experimental plugins*.
2. Open *Discover → Add index source* and paste this URL.

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

3. Check the source commit against the [project index](distribution/dsh/index.json). Install and enable **Aura Translation (unsigned preview)** `0.1.0-preview.4`. Reload or restart if prompted, then enable account translation in *Services*.

</details>

[Plugin guide, billing, and privacy (Chinese)](plugins/dsh-aura-translation/README.md) · [Disk and memory usage (Chinese)](docs/dsh-footprint.md)

### Install Standalone for Windows

Choose this edition to use a local model or your own translation service. Aura supports Ollama, OpenAI-compatible APIs, and MCP. Bring your own model or credentials.

1. Download the [v0.4.0 x64 installer](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe). This release has no Windows publisher signature. [Verify its SHA-256 checksum](#code-signing-policy), quit any running copy of Aura or disable the DSH plugin, and check that [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) is installed before running the installer.
2. In the Chinese interface, open **服务连接** (Services) to configure and test your provider. For local translation, choose a trusted local model and enable **仅在本机翻译** (Local translation only) under **隐私与安全** (Privacy & security). A local service can still forward text elsewhere.
3. Under **触发与显示** (Triggers & display), turn on selection or clipboard translation, or set a global shortcut. All three are off by default. Click the tray icon to reopen settings.

[v0.4.0 guide (Chinese)](https://github.com/MapleAllen/Aura-Translation/blob/v0.4.0/README.md) · [Windows development build guide (Chinese)](docs/windows-guide.md) · [Releases](https://github.com/MapleAllen/Aura-Translation/releases)

## Development and docs

[Architecture](docs/architecture.md) · [DSH Plugin Development](docs/dsh-development.md) · [Plugin Distribution](docs/dsh-distribution.md) · [Releasing](RELEASING.md) · [Windows Verification](docs/windows-ga-verification.md)

<details>
<summary>Platform support matrix</summary>

| Platform | Scope |
| --- | --- |
| Windows x64 | NSIS installer, system tray, per-app rules, selection capture, and optional update checks (selection capture depends on each app's accessibility API). |
| Windows ARM64 | Cross-compiled installer and separate update channel. On-device verification is pending. |
| macOS | Source supports the menu bar, accessibility, and Keychain. No prebuilt packages yet. |
| Linux | X11 supports clipboard access and optional shortcuts. Use manual input on Wayland. No prebuilt packages yet. |

</details>

<details>
<summary>Run, test, and build from source</summary>

Requires Node.js, npm, Rust stable, and [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/).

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

The final command builds an unsigned x64 package in PowerShell 7.2+. See [RELEASING.md](RELEASING.md) for dual-architecture packaging and signing. Official builds exclude the optional online guest trial.

</details>

## Code signing policy

Aura Translation is a local-first Windows translator for selected, copied or typed text. The [code signing policy](CODE_SIGNING_POLICY.md) describes the proposed free code signing service from [SignPath.io](https://signpath.io/) with a certificate held by [SignPath Foundation](https://signpath.org/). **No Foundation-signed release has been issued yet.**

[Download v0.4.0 x64 installer](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe) · [Verify SHA256SUMS.txt](https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/SHA256SUMS.txt)

The published `v0.4.0` installer has no Windows Authenticode signature. Verify its hash with `Get-FileHash -Algorithm SHA256 -LiteralPath <installer-path>` against `SHA256SUMS.txt`. The `.sig` file authenticates in-app updates only and does not prove Windows publisher identity. Once approved, also verify the release notice, Windows publisher subject, and timestamp as detailed in [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).

## License and security

Licensed under the [MIT License](LICENSE). Icons from [Lucide](static/Lucide-LICENSE.txt). Report bugs via [Issues](https://github.com/MapleAllen/Aura-Translation/issues) and security concerns privately per [SECURITY.md](SECURITY.md).
