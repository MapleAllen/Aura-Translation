# Security Policy

## Supported Versions

Security fixes target the latest released version of Aura Translation.

## Reporting a Vulnerability

Please do not report suspected vulnerabilities through a public issue.

Use GitHub's private vulnerability reporting or open a private security advisory for this repository. Include:

- Affected version or commit.
- Operating system and install method.
- Steps to reproduce.
- Impact and any known workaround.

## Secrets and Local Data

Aura Translation stores user preferences and recent translation history locally. API keys default to the OS credential store on supported desktop builds, with plaintext config storage available only as an explicit fallback.

For a Windows support request, start with the diagnostic summary in About. It contains the application version, processor architecture, Windows build, WebView2 version, scale and recent event codes. Aura's rotating operational log records a timestamp and a fixed code. Diagnostic collection does not upload logs.

The optional migration file is plain text. It omits credential fields, endpoints, MCP launch and authorization data, application paths and history. Prompts, glossaries, profile names, model names and executable names can still reveal private information. Review the file before sharing it and only import templates from a trusted source.

Never include real provider API keys, credential-store dumps, local config files, migration backups or private clipboard contents in public reports.
