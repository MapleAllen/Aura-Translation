# Security Policy

## Supported Versions

Security fixes target the latest released version of Aura Translation.

## Code signing policy

Read the [Code signing policy](CODE_SIGNING_POLICY.md) for the proposed SignPath Foundation publisher, roles, privacy policy and release checks. No Foundation-signed version is available yet. The historical v0.4.0 installer has no Authenticode signature. Its legacy updater signature predates signed version binding. Only download it from the [original release](https://github.com/MapleAllen/Aura-Translation/releases/tag/v0.4.0) and compare its SHA-256 with that release's `SHA256SUMS.txt`. A test certificate, checksum or updater `.sig` cannot establish the Windows publisher.

For future releases advertised as signed, verify the Windows trust chain, full publisher subject, timestamp and matching release checksum. Do not run a file with a missing or unexpected signature. Report suspected signing incidents privately with the release URL, filename and SHA-256. Never send the signing key, an API token or a credential export.

## Unsigned DSH preview

The [DeepSeek Harness plugin](plugins/dsh-aura-translation/README.md) includes unsigned x64 and ARM64 Windows executables. Review the Git origin and pinned commit in the [project index](https://github.com/MapleAllen/Aura-Translation/tree/dsh-index) before installing. Compare the package contents with the checksums and build recorded for that commit. Checksums identify files but do not authenticate the publisher. If you require trusted signatures, skip the preview. Never disable platform protections to run it.

Account translation starts only with explicit consent and can incur charges. Source text, instructions and glossary terms go to DeepSeek through the host. Never include text, account tokens or full translation logs in public reports.

## Reporting a Vulnerability

Please do not report suspected vulnerabilities through a public issue.

Use GitHub's private vulnerability reporting or open a private security advisory for this repository. Provide the following information.

- Affected version or commit.
- Operating system and install method.
- Steps to reproduce.
- Impact and any known workaround.

## Secrets and Local Data

Aura Translation stores user preferences and recent translation history locally. API keys default to the OS credential store on supported desktop builds, with plaintext config storage available only as an explicit fallback.

Deleting a profile removes its provider-specific entries from the credential store. Unrelated profiles and legacy shared provider accounts are preserved. The settings window manages credentials. The translation editor receives an opaque reference tied to the current process, profile, provider, endpoint and key. Translation requests are sent by the native client. The WebView connection policy limits frontend network access to the local app and IPC.

For a Windows support request, start with the diagnostic summary in About. It contains the application version, processor architecture, Windows build, WebView2 version, scale and recent event codes. Aura's rotating operational log records a timestamp and a fixed code. All windows share a limit of one frontend error event per 30 seconds. Network and updater errors can identify a timeout, TLS failure or proxy problem without recording the request or response. Diagnostic collection does not upload logs.

If a local file is unreadable at startup, Settings may offer a backup and reset. The original file is preserved byte for byte under a `.recovery-*.bak` suffix before replacement. These local backups can contain source text, translations, settings and plaintext fallback keys. Keep them private. The optional uninstall data purge includes these backups.

The optional migration file is plain text. It omits credential fields, endpoints, MCP launch and authorization data, application paths and history. Prompts, glossaries, profile names, model names and executable names can still reveal private information. Review the file before sharing it and only import templates from a trusted source.

Never include real provider API keys, credential-store dumps, local config files, migration backups or private clipboard contents in public reports.
