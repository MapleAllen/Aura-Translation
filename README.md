# Aura Translation

Aura Translation is a local-first desktop translator built with Tauri, Rust, and Svelte. It runs from the system tray, translates copied text through OpenAI-compatible providers, and keeps the translation bubble available only when you need it.

The app is designed for desktop reading and writing workflows: copy text, translate it with a hotkey or Aura mode, compare and edit on demand, and keep recent translation history locally.

## Features

- **Aura mode**: An optional clipboard watcher translates fresh copied text on Windows, macOS, and Linux X11.
- **Online guest trial**: Builds connected to the Aura trial service open an editable example and let you submit your own text before setting up a provider.
- **Predictable hotkey**: A configurable global hotkey translates new clipboard text; pressing it again on the same text collapses or recalls the result without re-issuing a request.
- **Streaming output**: Token-by-token translation through DeepSeek, OpenRouter, Ollama, or another OpenAI-compatible endpoint.
- **Bidirectional language pairs**: 11 languages with one-click source/target swap.
- **Floating translation bubble**: Minimal result window appears near the cursor and auto-sizes to translated text.
- **On-demand comparison**: Open the source and result side by side, or stacked in a narrow window. Pin either view to keep it visible while working in another app.
- **Inline draft composer**: Revise the source text inline and press `Cmd/Ctrl+Enter` to translate it with the current profile. Available whether or not the window is pinned.
- **Separate settings window**: Provider, language pair, hotkey, Aura mode, pin behavior, profiles, and history live outside the translation bubble.
- **Named translation profiles**: Save multiple provider/language setups and switch from Settings or the tray menu.
- **Translation-first bubble**: The translation and its copy action are the visual subject; language, model, and token usage live behind a details toggle.
- **Recent translation history**: Keep the latest 50 local results with copy, retry, delete, and clear actions.
- **Menu-bar controls**: Open the translator, toggle automatic translation, open settings, or quit straight from the tray menu. Esc collapses the bubble.
- **Aura Guard**: Optionally skips clipboard text that looks like credentials before an Aura-mode request is sent.

Source-app paste-back was intentionally removed from the supported product scope. Result actions now rely on explicit copy.

## Platform Status

| Platform | Status | Notes |
|---|---|---|
| macOS | Supported for current development | Aura mode polls the native pasteboard only while automatic translation is on; API keys use Keychain when system storage is selected. |
| Windows | Supported by project workflows | Aura mode, hotkey translation, credential storage, and installer checks are covered by Windows workflow scripts. |
| Linux | Ubuntu / Debian package | X11 supports global hotkeys and automatic clipboard translation. On Wayland, open the translation window to paste or type text. API keys use the desktop Secret Service. |

## Tech Stack

| Layer | Technology |
|---|---|
| Desktop shell | [Tauri 2](https://v2.tauri.app/) + Rust |
| Frontend | [SvelteKit](https://kit.svelte.dev/) + Svelte 5 |
| Styling | [Tailwind CSS v4](https://tailwindcss.com/) |
| Translation providers | DeepSeek, OpenRouter, Ollama, or another OpenAI-compatible endpoint |

## Repository Layout

```text
Aura-Translation/
|-- ui/                         # SvelteKit frontend
|   |-- app.css                 # Tailwind + design tokens
|   |-- app.html                # HTML shell
|   |-- lib/                    # Svelte components and UI helpers
|   |                           #   theme.ts: light/dark tokens, system fonts
|   |                           #   windowBehavior.ts: pure window decisions
|   `-- routes/                 # SvelteKit route entry
|-- src-tauri/                  # Rust backend and Tauri app shell
|   |-- src/
|   |   |-- aura_guard.rs       # Clipboard credential screening for Aura mode
|   |   |-- capabilities.rs     # Backend-reported desktop capability state
|   |   |-- config.rs           # Preferences and provider defaults
|   |   |-- history.rs          # Local translation history
|   |   |-- hotkey.rs           # Configurable hotkey parser
|   |   |-- interaction.rs      # Pure hotkey/recall/clipboard decision rules
|   |   |-- profiles.rs         # Named translation profiles
|   |   |-- readiness.rs        # Setup checklist and provider probe
|   |   |-- secrets.rs          # OS credential-store integration
|   |   |-- translate.rs        # OpenAI-compatible streaming client
|   |   `-- lib.rs              # Tray, hotkey, window, and command wiring
|   |-- capabilities/           # Tauri permission grants
|   |-- icons/
|   `-- tauri.conf.json
|-- docs/                       # Current module docs and release checklists
|-- guest-server/               # Optional, separately operated guest translation service
|-- plan/                       # Planning records and completed work archives
|-- scripts/release/            # Windows (.ps1) and macOS (.sh) release helpers
|-- .github/workflows/          # macOS and Windows CI workflows
`-- static/
    `-- favicon.png
```

## Getting Started

### Prerequisites

- [Node.js](https://nodejs.org/) 18+
- [Rust](https://rustup.rs/) stable
- Platform prerequisites from the [Tauri setup guide](https://v2.tauri.app/start/prerequisites/)

### Development

```bash
npm install
npm run tauri dev
```

On Ubuntu, install the Linux build dependencies before starting development:

```bash
sudo apt install build-essential libwebkit2gtk-4.1-dev libayatana-appindicator3-dev \
  libdbus-1-dev libxdo-dev libssl-dev librsvg2-dev
```

To build a Debian package for the current Linux architecture:

```bash
TAURI_LINUX_AYATANA_APPINDICATOR=true npm run tauri build -- --bundles deb -- --locked
```

### First-Time Setup

1. On a build connected to the guest service, launch Aura to try a translation into Simplified Chinese. Edit or replace the example, then click **试译** or press `Cmd/Ctrl+Enter`. Guest requests accept up to 500 characters.
2. Choose **使用自己的翻译服务** in the trial window or **设置** from the tray to connect your own provider. Builds without a guest service open Settings on first launch.
3. Select a provider and enter the exact model ID. Use the supplied **API 地址** or enter your provider's base URL. DeepSeek and OpenRouter require an API key. Local Ollama uses an installed model.
4. Click **保存并试译示例**. Once the example succeeds, click **开始翻译** to enter your own text.
5. Change the language pair, shortcut, or other preferences any time in Settings. Aura stores API keys in the system credential store by default.

To enable guest translation in a distribution, set `AURA_GUEST_TRIAL_URL` to the hosted HTTPS
`/v1/trial` endpoint before building. The guest release candidate workflows read the repository
variable of the same name. Leave it unset to open Settings on first launch. The build rejects
malformed endpoints, including URLs containing credentials, a query, or a fragment. The upstream
key stays on the server.
See the [guest service runbook](guest-server/README.md).

### Usage

1. Copy text with `Ctrl+C` or `Cmd+C`.
2. If Aura mode is enabled, fresh clipboard text is translated automatically when supported. Copies
   made while an editor is open, an unsent draft is retained, or a manual translation is running
   are skipped. Once that work is done, a fresh copy resumes automatic translation.
3. If Aura mode is disabled, press the configured hotkey to translate the current clipboard text.
4. Copy the translated result from the bubble when you want to use it elsewhere. In a compact
   result from your own provider, choose **新翻译** or press `Cmd/Ctrl+N` to open a blank source
   editor. Submit the new text when ready.
5. While Aura holds a translation for the same text, press the hotkey again to collapse or recall
   the bubble without issuing another request.
6. Choose **取消翻译** while a request is running to return to the same editable source. Press
   `Esc` to collapse the bubble, or click the menu-bar icon for open, automatic-translation,
   settings, and quit.
7. Choose **展开对照** to read the source beside the translation. Use **编辑原文** to revise it and
   `Cmd/Ctrl+Enter` to translate again. Pin the window to keep it visible while working elsewhere.
8. Turn automatic translation off from the menu bar to stop clipboard monitoring entirely; text
   copied while it is off is not translated when it is turned back on.

On Wayland, choose **打开翻译** in Settings or the tray, then type the source text or use
**粘贴原文** in the editor. Press `Ctrl+Enter` to translate. On Linux desktops without a tray host,
Settings remains available from the taskbar
and exposes the same translation entry. If the desktop Secret Service cannot be unlocked, the
provider settings offer an explicit plaintext fallback.

## Privacy and Security

- With a configured provider, Aura sends requests to that provider. In guest mode, Aura sends the editor text to the trial service when you submit it. Opening the window does not send the sample or read the clipboard.
- API keys default to the OS credential store on supported desktop builds. Plaintext config storage exists only as an explicit fallback.
- Preferences and recent translation history are stored locally on the user's machine.
- Aura Guard can skip clipboard text that looks like passwords, API keys, JWTs, or other credentials before an automatic Aura-mode translation starts.
- Do not commit real API keys, provider tokens, generated config files, or release artifacts.

## Scripts

```bash
npm run check
npm test
npm run build
npm run tauri build
```

The production installer is emitted under `src-tauri/target/release/bundle/`.

The regular Ubuntu 24.04 CI job installs the debug Debian package with APT and opens it under X11
with a clean profile. It checks Ollama setup and the example, submits a new translation, and
verifies the desktop clipboard and history. The test uses a simulated provider on loopback and
needs no API key. To run the smoke test locally, use a package built without a bundled guest URL
and make `xvfb-run`, `dbus-run-session`, `tauri-driver`, `WebKitWebDriver`, and `xclip` available:

```bash
smoke_dir="$(mktemp -d)"
dpkg-deb -x /path/to/aura-translation.deb "$smoke_dir"
install -d -m 700 "$smoke_dir/runtime"
XDG_RUNTIME_DIR="$smoke_dir/runtime" GDK_BACKEND=x11 XDG_SESSION_TYPE=x11 \
  dbus-run-session -- xvfb-run -a \
  python3 scripts/release/smoke-personal-desktop.py \
  --binary "$smoke_dir/usr/bin/aura-translation" --artifacts "$smoke_dir/smoke" \
  --clipboard-reader xclip
```

The Linux guest smoke uses a local simulated gateway and a clean desktop profile. With
`tauri-driver` and `WebKitWebDriver` available, run it against a package built without a bundled
guest URL:

```bash
dbus-run-session -- xvfb-run -a python3 scripts/release/smoke-guest-desktop.py \
  --binary /path/to/aura-translation --artifacts /tmp/aura-guest-smoke
```

Windows release-gate helpers live in `scripts/release/`:

```bash
npm run release:accept-install
npm run release:measure-resources
npm run release:smoke-providers
```

macOS acceptance helpers run directly on a Mac host and write JSON evidence under
`artifacts/macos-trial/`:

```bash
scripts/release/mock-translate-server.py --port 8787     # request-counting stub provider
scripts/release/accept-interaction-macos.sh              # same-text recall must not re-request
scripts/release/measure-resources-macos.sh               # CPU/memory plus a clipboard-frame check
scripts/release/measure-startup-macos.sh                 # cold start and warm recall latencies
```

The startup trace analysis has its own regression tests, because it has twice reported a wrong
number silently (process uptime as recall latency, and the wrong run dropped from the warm set):

```bash
python3 -m unittest discover -s scripts/release -p 'test_*.py'
```

`measure-startup-macos.sh` relies on `AURA_TRACE=1`, which makes the app emit timestamped
`[aura][trace]` records to stderr. Tracing is off and costs nothing otherwise.

Use [docs/Windows-Trial-Checklist.md](docs/Windows-Trial-Checklist.md) for Windows trial release sign-off and [docs/macOS-Adaptation-Checklist.md](docs/macOS-Adaptation-Checklist.md) for macOS behavior checks.

## Documentation

- [docs/README.md](docs/README.md) lists the current module descriptions, plans, and release checklists.
- [docs/Interaction-Contract](docs/Interaction-Contract/Interaction-Contract-Description.md) explains the rules behind the hotkey, recall, and clipboard decisions.
- [plan/README.md](plan/README.md) explains the planning archive used during cross-platform development.
- GitHub Releases contain user-facing builds and release notes.

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request, and use [SECURITY.md](SECURITY.md) for vulnerability reporting.

## License

Aura Translation is released under the [MIT License](LICENSE).
