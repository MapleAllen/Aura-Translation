<div align="center">

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/selection-narrow.webp">
  <img src="docs/images/selection.webp" width="100%" alt="Aura Translation · Instant selection popup and side-by-side bilingual editor on Windows">
</picture>

<br />

**A local-first Windows desktop translator — instant selection popups and side-by-side bilingual editing, available as a DeepSeek Harness plugin or standalone app.**

[![DSH Open](https://img.shields.io/endpoint?url=https%3A%2F%2Fdshopen.polang.workers.dev%2Fbadge%2Fdsh-aura-translation.json%3Flang%3Den&style=flat-square)](https://dshopen.org/plugins/dsh-aura-translation/)
[![Release](https://img.shields.io/github/v/release/MapleAllen/Aura-Translation?style=flat-square&label=Release&color=0f766e)](https://github.com/MapleAllen/Aura-Translation/releases/latest)
![Windows](https://img.shields.io/badge/Windows-x64%20%7C%20ARM64-123d38?style=flat-square)
[![License](https://img.shields.io/github/license/MapleAllen/Aura-Translation?style=flat-square&label=License&color=475569)](LICENSE)

<p>
  <a href="#install-as-a-dsh-plugin"><strong>DSH Plugin</strong></a> ·
  <a href="#install-standalone-for-windows"><strong>Standalone App</strong></a> ·
  <a href="#features-and-preview"><strong>Preview</strong></a> ·
  <a href="#development-and-docs"><strong>Docs</strong></a> ·
  <a href="README.md"><strong>简体中文</strong></a>
</p>

</div>

## Features and preview

- **Selection popup & bilingual editor** — Read translations right beside your cursor, or open the side-by-side editor to refine paragraphs and switch profiles.
- **Per-app trigger rules** — Auto-translate selections in browsers while keeping IDEs hotkey-only so copying code never triggers unwanted popups.
- **Profiles & personal glossaries** — Save language pairs, custom prompts, and domain glossaries per app for consistent terminology.
- **Native Rust companion** — Built with Rust and system WebView2. The DSH plugin requires no separate Aura install or API key and exits cleanly when disabled ([measured disk & memory footprint](docs/dsh-footprint.md)).

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/bilingual-narrow.webp">
  <img src="docs/images/bilingual.webp" width="100%" alt="Aura bilingual window showing source text and translation side by side">
</picture>

*Hero and bilingual preview images render Aura's native UI components with sample text.*

<details>
<summary>More UI screenshots (Service Connection / Triggers & Display / Translation Profiles)</summary>

<br />

**Service Connection (DeepSeek Harness account consent)**

<img src="plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="Service connection view showing DeepSeek Harness account authorization">

**Triggers & Display (per-app selection, clipboard, and hotkey rules)**

<img src="plugins/dsh-aura-translation/screenshots/triggers.jpg" width="100%" alt="Triggers and display settings view">

**Translation Profiles (languages, custom prompts, and glossary)**

<img src="plugins/dsh-aura-translation/screenshots/profiles.jpg" width="100%" alt="Translation profiles and glossary settings view">

</details>

## Installation

| Edition | Best for | Translation backend | Status |
| --- | --- | --- | --- |
| **DSH Plugin** (Recommended) | DeepSeek Harness users | DeepSeek Flash via your signed-in Harness account (billed after consent) | Listed on [DSH Open](https://dshopen.org/plugins/dsh-aura-translation/) · Unsigned preview |
| **Windows Standalone** | Custom providers or local-only workflows | Ollama / OpenAI-compatible APIs / MCP (bring your own model) | [`v0.4.0`](https://github.com/MapleAllen/Aura-Translation/releases/latest) x64 stable (`1.0.0-rc.1` in verification) |

### Install as a DSH Plugin

> [!IMPORTANT]
> **Unsigned Windows x64 / ARM64 preview**, compatible with DSH `0.3.0-rc.2+`, `0.4.0-alpha.1`, and `0.4.0-rc.1` (requires [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)). Automatic triggers are off by default. After you opt in, sample runs, translations, and retries may draw from your Harness account balance. Do not install if your organization requires signed binaries.

**Install from [DSH Open](https://dshopen.org/plugins/dsh-aura-translation/) (recommended):**

1. Quit standalone Aura from the system tray if it is running. Add the DSH Open marketplace plugin (or add `https://dshopen.org/index.json` under Harness *Plugins → Experimental → Custom Plugin Index*):

   ```sh
   dsh plugin --profile desktop add dsh-open-market
   ```

2. Search for **`dsh-aura-translation`** in the marketplace, install, and enable it.
3. Open Aura settings: review the billing notice and enable account translation under *Service Connection*, then enable selection or hotkey triggers under *Triggers & Display*.

<details>
<summary>Alternative: install via the project-maintained index</summary>

1. Enable *Custom Plugin Index* in Harness (*Plugins → Experimental*).
2. Add the repository index URL under *Discover → Add Index*:

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

3. Install and enable `dsh-aura-translation` (`0.1.0-preview.4`). You can inspect the pinned source commit in [distribution/dsh/index.json](distribution/dsh/index.json).

</details>

[Plugin Guide & Privacy (ZH)](plugins/dsh-aura-translation/README.md) · [DSH Open Listing](https://dshopen.org/plugins/dsh-aura-translation/) · [Footprint Measurements (ZH)](docs/dsh-footprint.md)

### Install Standalone for Windows

1. Download the `v0.4.0` x64 installer from [GitHub Releases](https://github.com/MapleAllen/Aura-Translation/releases/latest) and [verify its SHA-256 checksum](#code-signing-policy). Quit any running Aura instance or disable the DSH plugin, and ensure [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) is installed.
2. Open *Service Connection* to configure Ollama, an OpenAI-compatible endpoint, or an MCP server and test the connection. For offline-only translation, enable local-only mode under *Privacy & Security*.
3. Open *Triggers & Display* to opt in to selection, clipboard, or global hotkey triggers (all off by default). Click the tray icon anytime to reopen settings.

[Windows Guide (ZH)](docs/windows-guide.md) · [Releases](https://github.com/MapleAllen/Aura-Translation/releases)

## Development and docs

[Architecture](docs/architecture.md) · [DSH Plugin Development](docs/dsh-development.md) · [Plugin Distribution](docs/dsh-distribution.md) · [Releasing](RELEASING.md) · [Windows Verification](docs/windows-ga-verification.md)

<details>
<summary>Platform support matrix</summary>

| Platform | Scope |
| --- | --- |
| Windows x64 | NSIS installer, system tray, per-app rules, selection capture, and optional update checks (selection capture depends on each app's accessibility API). |
| Windows ARM64 | Cross-compiled installer and separate update channel; awaiting on-device verification. |
| macOS | Source includes menu bar, accessibility, and Keychain support; no prebuilt packages yet. |
| Linux | Source supports X11 clipboard and optional hotkeys; manual input on Wayland; no prebuilt packages yet. |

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
