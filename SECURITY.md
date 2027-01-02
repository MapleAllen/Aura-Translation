# Security Policy

## Supported Versions

Security fixes target the latest released version of Aura Translation.

## Code signing policy

Read the [Code signing policy](CODE_SIGNING_POLICY.md) for the proposed SignPath Foundation publisher, roles, privacy policy and release checks. No Foundation-signed version is available yet. The historical v0.4.0 installer has no Authenticode signature. Its legacy updater signature predates signed version binding. Only download it from the [original release](https://github.com/MapleAllen/Aura-Translation/releases/tag/v0.4.0) and compare its SHA-256 with that release's `SHA256SUMS.txt`. A test certificate, checksum or updater `.sig` cannot establish the Windows publisher.

For future releases advertised as signed, verify the Windows trust chain, full publisher subject, timestamp and matching release checksum. Do not run a file with a missing or unexpected signature. Report suspected signing incidents privately with the release URL, filename and SHA-256. Never send the signing key, an API token or a credential export.

## Unsigned DSH preview

The [DeepSeek Harness plugin](plugins/dsh-aura-translation/README.md) includes unsigned x64 and ARM64 Windows executables. Review the Git origin and pinned commit in the [project index](distribution/dsh/index.json) before installing. Compare the package contents with the checksums and build recorded for that commit. Checksums identify files but do not authenticate the publisher. If you require trusted signatures, skip the preview. Never disable platform protections to run it.

Account translation starts only with explicit consent and can incur charges. Source text, instructions and glossary terms go to DeepSeek through the host. Never include text, account tokens or full translation logs in public reports.

## Reporting a Vulnerability

Please do not report suspected vulnerabilities through a public issue.

Use GitHub's private vulnerability reporting or open a private security advisory for this repository. Provide the following information.

- Affected version or commit.
- Operating system and install method.
- Steps to reproduce.
- Impact and any known workaround.

## Secrets and Local Data

The standalone Windows Rune app reuses the existing Aura profile, history and Windows Credential Manager accounts. Exit older builds before upgrading. The published v0.4.0 client lacks a single-instance lock, so do not run a separate copy alongside Rune. Rune development builds and the Rune DSH preview have separate data directories. DSH account credentials stay with the host.

In Rune, manage the active profile's service under **Overview → Translation service**. Use **Profiles → Set up service** to review another saved profile before activating it. Apps assigned to that profile will use its new service even when another profile is active. Copying a profile does not copy its credentials or MCP execution approval. New API keys are saved in Windows Credential Manager. Changing destinations requires reviewing the new destination and supplying any required key. Deleting a profile removes its provider-specific credentials and preserves unrelated profiles and legacy shared provider accounts. Existing files may still contain keys saved using an older plaintext fallback.

Connection tests query the selected service for models or tools. A confirmed test translation sends the fixed sample `Hello, world!` and can incur charges. Review MCP commands, arguments and credential sources before approval. Arguments are stored in plaintext. A local service or tool may forward requests elsewhere.

Preferences, saved drafts and optional translation history stay on the device. History and drafts contain plaintext. Local diagnostics contain timestamps and event codes only. Rune stops normal startup on invalid settings or inconsistent profiles. On an interactive launch, safe recovery can back up and reset a damaged file after individual confirmation. Conflicting valid settings and profiles require manual review. The history page handles recovery of history separately. Treat recovery copies (`.recovery-*.bak`) as sensitive. Silent uninstall preserves data; the optional data purge requires confirmation.

The Rune standalone app prompts for confirmation when saving a service with a legacy plaintext key. You can move an explicitly selected plaintext fallback to Windows Credential Manager by re-entering and saving the key. If a previous key transaction was interrupted, re-enter or remove the key at the original destination and confirm the save. Do not delete pending markers manually.

For Rune support, include the version, architecture, installation method and steps using synthetic text. The WebView2 diagnostics in About apply to older Windows Tauri builds. The Tauri WebView connection policy limits frontend network access to the local app and IPC. The translation editor receives an opaque credential reference. Optional migration files omit credentials and history, but can reveal prompts, glossaries, profile names, model names and executable names. Review them before sharing and only import templates from a trusted source.

Never include real provider API keys, credential-store dumps, local config files, migration backups or private clipboard contents in public reports.
