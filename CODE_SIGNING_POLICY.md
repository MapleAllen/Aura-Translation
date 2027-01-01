# Code signing policy

Aura Translation is an [MIT-licensed](LICENSE), local-first desktop translator maintained in the [public repository](https://github.com/MapleAllen/Aura-Translation). This policy covers the official Windows x64 and ARM64 builds of `com.aura.translation`.

The [DSH companion](plugins/dsh-aura-translation/README.md) is distributed separately as an **unsigned preview** through a project-maintained index. It is outside the Foundation signing pipeline. Its Git package includes the source revision, workflow run and SHA-256 checksums. No Windows installer or updater artifact is published through that channel. With explicit permission, the companion sends translation text, instructions and glossary terms to DeepSeek via the signed-in Harness account. The host manages account credentials and billing.

## Free Code Signing Attribution

**Status — application preparation.** No Aura release has yet been signed by SignPath Foundation. The [published v0.4.0 installer](https://github.com/MapleAllen/Aura-Translation/releases/tag/v0.4.0) has no Windows publisher signature. The unsigned RC and disposable CI fixtures are for testing only.

For official Windows executables and NSIS installers issued under this policy after acceptance, the attribution is

> Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

The certificate holder and Windows publisher will be **SignPath Foundation**. The project does not receive the certificate's private key. Only a release that carries the attribution and passes the checks below should be treated as Foundation-signed.

## Team Roles & Governance

| Role | Member | Responsibility |
| --- | --- | --- |
| Committers | [MapleAllen](https://github.com/MapleAllen) | Maintain the application, public source, dependency locks and build scripts. |
| Reviewers | [MapleAllen](https://github.com/MapleAllen) | Review outside contributions before merging and inspect the entire release diff, including workflows, packaging and signing rules. |
| Approvers | [MapleAllen](https://github.com/MapleAllen) | Verify the reviewed commit, tag, workflow, artifact IDs, version and scope. Manually approve or deny each of the two requests in SignPath. |

One maintainer currently fills all three roles. A dedicated CI identity can submit requests only. It cannot approve them. Team members must use multi-factor authentication on GitHub and SignPath and follow the [Foundation conditions](https://signpath.org/terms).

Only a reviewed commit on a protected `v*` release tag in the upstream repository is eligible. The tag must match the exact source version. All prerequisite checks, both builds and the signing rehearsal must pass on GitHub-hosted runners before the protected `windows-release` environment may submit a request. The approver must check the release review and origin for each batch. Forks, branch pushes, pull requests, self-hosted builds, developer binaries and manual file uploads are outside the policy. A rejected request stops the release.

## Privacy Policy

Aura includes no telemetry, analytics or automatic crash reporting. The project does not collect or upload users' private data to its maintainers. Signing happens at build time. The installed app does not send data to SignPath.

- **Local storage.** Preferences, profiles, optional history, backups and diagnostics stay on the user's device. Windows Credential Manager is the default API key store. Plaintext fallback requires explicit selection. Local recovery backups may contain private content. Users control export and deletion. See [Security](SECURITY.md) before sharing diagnostics.
- **Translation.** Only a local or remote service configured by the user receives translation requests, including the selected text, prompts, applicable glossary entries and any required provider credentials. Automatic selection and clipboard triggers are opt-in. Connection tests and model discovery use the chosen service. A user-authorized MCP tool or local server can relay requests. Check the provider's privacy policy, for example [DeepSeek](https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html), [OpenRouter](https://openrouter.ai/privacy) or [Ollama](https://ollama.com/privacy). Official builds exclude the optional online guest trial.
- **Updates.** Automatic checks are off by default. Only a manual check or an explicitly enabled schedule requests public version metadata from [GitHub](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement). Installation requires confirmation before download. GitHub receives normal network request information such as an IP address. Aura sends no translation text, history or provider keys to the update service. The local-only translation preference is independent of updates.
- **Windows components.** If WebView2 is missing, setup uses Microsoft's bootstrapper. Windows and WebView2 have their own servicing and [privacy terms](https://www.microsoft.com/en-us/privacy/privacystatement). The per-user installer supports removal from Windows Settings. Autostart is optional. Removing stored data requires separate confirmation.

## Build Integrity & Verification

The [Windows workflow](.github/workflows/windows.yml) builds both architectures from the public tagged source on GitHub-hosted `windows-2025` runners. Actions are pinned to full commit hashes. The build matrix receives no signing secrets.

1. The first GitHub Actions ZIP contains only the x64 and ARM64 Aura applications extracted from their unsigned NSIS smoke installers. The workflow checks each application byte for byte against its original Rune build.
2. After the first approval and publisher verification, NSIS embeds each signed file unchanged. The second ZIP contains only the two outer installers. The generated uninstaller and third-party NSIS plugins are covered by the installer signature, without individual Foundation signatures. See the [two artifact configurations](docs/signpath/) and [release procedure](RELEASING.md).
3. The workflow checks the Authenticode image digest against each submitted file, the Windows trust chain, approved full publisher subject and RFC 3161 timestamp. It unpacks each signed installer and compares its application byte for byte with the standalone `*-scoop.exe`. Each installer then receives a separate version-bound Minisign updater signature. A draft contains both architectures, both `.sig` files, `latest.json` and `SHA256SUMS.txt`.

Download only from [GitHub Releases](https://github.com/MapleAllen/Aura-Translation/releases). Compare the SHA-256 of the exact file with the matching release's checksum list. For a Foundation-signed release, require a valid Windows digital signature from the expected publisher and a verified timestamp. An updater signature authenticates the update to Aura independently of Authenticode. A checksum alone cannot identify a publisher. Report discrepancies privately via [SECURITY.md](SECURITY.md).

## 中文简要说明

项目正在准备申请 SignPath Foundation，尚未签发基金会签名版。历史 v0.4.0 没有 Windows 发布者签名。获批后的正式包需经过两批人工审批、发布者与时间戳校验、安装包解包比对及绑定版本的更新验签。仅从项目发布页下载并核对 SHA-256。Aura 无遥测，翻译只交给用户配置的服务。更新检查默认关闭。
