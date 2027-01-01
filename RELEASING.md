# Windows releases

The [Windows workflow](.github/workflows/windows.yml) builds x64 and ARM64 from the same public source and creates a **draft only**. The [Code signing policy](CODE_SIGNING_POLICY.md) covers the proposed SignPath Foundation release path. No Foundation-signed release has been issued. A successful branch run exercises temporary certificates and cannot publish a release.

## Apply for the Foundation program

1. Review the [Foundation conditions](https://signpath.org/terms), including the license and third-party components, prior distribution, project reputation, repository control, MFA, review obligations, metadata restrictions and approval of every signing request.
2. Use the [application worksheet](docs/signpath/APPLICATION.md) at [signpath.org/apply](https://signpath.org/apply). The policy, download page, workflow and XML are on `main`. The historical v0.4.0 release supplies an unsigned x64 NSIS installer. Disclose that ARM64 and standalone applications are new distribution targets and confirm coverage with the Foundation.
3. Keep the policy linked from the public project homepage and download pages. After approval, update the status on the reviewed release commit to reflect the actual agreement. Keep the explicit unsigned notice on historical builds. Each signed draft includes attribution and a link to the tagged policy. Do not claim Foundation signing based on test artifacts or an approval email alone.

## Configure SignPath after approval

Use the Foundation-assigned organization, certificate and permissions. If a control is managed by the Foundation, ask its administrator to confirm that setting. The example slugs below must match the actual values in the SignPath portal.

1. Enable MFA on GitHub and SignPath. Install the [SignPath GitHub App](https://github.com/apps/signpath) with access to **only** `MapleAllen/Aura-Translation`. Add the predefined **GitHub.com** trusted build system to the SignPath organization and link it to the project. See the [GitHub integration](https://docs.signpath.io/trusted-build-systems/github).
2. In [Projects](https://docs.signpath.io/projects), select or create **Aura Translation** with slug `aura-translation` and repository URL `https://github.com/MapleAllen/Aura-Translation`. Confirm that [origin verification](https://docs.signpath.io/origin-verification/) resolves this public repository and the release ref. The upstream GitHub repository ID is `1493949644`.
3. Under **Artifact Configurations → Add → Custom**, import the two XML files in the table. Use a separate configuration for each. Both require the string parameter `version`, for example `1.0.0-rc.1` without `v`. Each PE must have product name `Aura Translation` and exact matching product and file versions. Use the string values, including the RC suffix. The numeric Windows version resource alone does not distinguish the RC.
4. Create a dedicated [CI user](https://docs.signpath.io/users/) with submitter rights only. Put its token directly into the GitHub environment secret. It must have no approval or administrative privileges. Keep the interactive maintainer account separate.
5. In **Signing Policies**, select the Foundation release certificate and release purpose, for example policy `release-signing`. Allow the CI user as submitter. Require trusted GitHub builds, verified origin, GitHub-hosted runners, malware scanning and one manual approval by MapleAllen per request. Disable self-approval for submitters. Restrict allowed refs to the reviewed version tags using the ref format confirmed by the connector. GitHub uses `refs/tags/v*` here. Confirm both configurations are authorized. Never relax origin verification or allow manual uploads to resolve a mismatch.
6. Confirm that the managed Authenticode service returns SHA-256 signatures with trusted RFC 3161 timestamps. No publisher private key, local certificate import or timestamp server URL is used in release jobs. Verify the Windows-formatted subject independently using the public certificate provided for this policy.

| Suggested configuration slug | XML | GitHub artifact and exact ZIP members |
| --- | --- | --- |
| `aura-windows-apps` | [applications.xml](docs/signpath/applications.xml) | `unsigned-apps` contains `x64/aura-translation.exe` and `arm64/aura-translation.exe` |
| `aura-windows-installers` | [installers.xml](docs/signpath/installers.xml) | `unsigned-installers` contains `Aura-Translation_<version>_x64-setup.exe` and `Aura-Translation_<version>_arm64-setup.exe` at its root |

The [v1 XML schema](https://app.signpath.io/Web/artifact-configuration/v1.xsd) and [metadata examples](https://docs.signpath.io/artifact-configuration/examples) describe these restrictions. Keep the ZIP root in sync with [upload-artifact v7.0.2](https://github.com/actions/upload-artifact/blob/cf430e030ddbb5b0abf93d22962f4752f3646cd9/action.yml). Upload a directory using default archiving. Uploading an already zipped file introduces an extra ZIP level. The [SignPath v3.3 action](https://github.com/SignPath/github-action-submit-signing-request/blob/f6fab66967157cd0cb21458b70a4dcf0d0c273eb/action.yml) receives the numeric `artifact-id` as `github-artifact-id`, waits for completion and extracts the result into a dedicated directory. Its `parameters` input uses a JSON-quoted string for `version`. Both actions are pinned by commit in the workflow.

## Configure GitHub

- In **Settings → Rules → Rulesets**, activate [tag rules](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/creating-rulesets-for-a-repository) for `v*`. Restrict creation to the trusted release maintainer. Protect existing tags against updates and deletion, including accidental moves by a creator. Separate rulesets allow a creation exception without an update or deletion exception. Protect the source branch and review the full tagged diff, including CI definitions and dependency locks.
- In **Settings → Environments**, create [windows-release](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments). Select **Selected branches and tags** and add a **tag** rule for `v*` only. Set required reviewers and disable administrative bypass where available. A sole maintainer who pushes the tag needs a second eligible reviewer if GitHub's **Prevent self-review** is enabled. The CI user's two independent SignPath requests always require human approval.
- Set the following values **in this environment**. Do not use repository-wide secrets, plaintext workflow values, issue comments or pull requests. The default GitHub token needs only read access except for `draft`. No personal GitHub access token is needed.

| Kind | Exact name | Example or source |
| --- | --- | --- |
| Secret | `SIGNPATH_API_TOKEN` | API token of the dedicated SignPath CI submitter |
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | Full contents of the encrypted Tauri updater key matching `plugins.updater.pubkey` in [tauri.conf.json](src-tauri/tauri.conf.json) |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password for that same updater key |
| Variable | `SIGNPATH_ORG_ID` | Assigned organization UUID, e.g. `12345678-1234-4234-8234-123456789abc` |
| Variable | `SIGNPATH_PROJECT_SLUG` | `aura-translation` |
| Variable | `SIGNPATH_SIGNING_POLICY_SLUG` | `release-signing` |
| Variable | `SIGNPATH_APPS_CONFIG_SLUG` | `aura-windows-apps` |
| Variable | `SIGNPATH_INSTALLERS_CONFIG_SLUG` | `aura-windows-installers` |
| Variable | `SIGNPATH_EXPECTED_SUBJECT` | Example only — `CN=SignPath Foundation, O=SignPath Foundation, L=Lewes, S=Delaware, C=US`. Confirm the full value from the assigned public certificate. |

Read the actual subject from a verified public certificate on Windows. This does not install it.

```powershell
$path = (Resolve-Path -LiteralPath .\approved-publisher.cer).Path
[System.Security.Cryptography.X509Certificates.X509Certificate2]::new($path).Subject
```

The workflow compares the complete subject with ordinal case-insensitive equality. It rejects wildcards, abbreviations or substrings as matches. Rotation with an unchanged subject does not require pinning a new certificate. If the subject changes, verify it independently with the Foundation and review the environment change. Preserve protected backups of the existing updater key. Replacing it without a client migration will strand installed versions.

## Prepare and test without release credentials

Use a clean Windows checkout, PowerShell 7.4 or later, Node.js 24, npm, stable Rust for the shared workspace, Rust 1.99.1 for Rune, the Windows SDK with SignTool, MSVC x64 and ARM64 build tools and [7-Zip](https://www.7-zip.org/download.html). Start with no signing credentials in the shell. The build downloads NSIS 3.13 into `artifacts/tools` and checks its pinned archive digest.

```powershell
rustup toolchain install 1.99.1 --profile minimal --component rustfmt,clippy --target x86_64-pc-windows-msvc,aarch64-pc-windows-msvc
npm ci
npm run version:check
node --test scripts/*.test.mjs
npm run check
npm test
npm run build
node scripts/check-trial-bundle.mjs
cargo fmt --all --check --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --workspace --all-targets --features guest-trial --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo clippy --locked --workspace --all-targets --no-default-features --features dsh-companion --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo clippy --locked -p aura-runtime --all-targets --features native-updates --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --manifest-path src-tauri/Cargo.toml -p aura-runtime --features native-updates
./native/scripts/check.ps1 -Product Standalone
cargo test --locked --workspace --lib --manifest-path src-tauri/Cargo.toml
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml --features guest-trial guest_
cargo build --locked -p aura-runtime --features native-updates --example verify_update --manifest-path src-tauri/Cargo.toml
./scripts/test-updater.ps1
```

Keep the Windows identifier `com.aura.translation` for upgrades and single-instance identity. The current candidate is `1.0.0-rc.1`. Use `npm run version:check -- --tag v1.0.0-rc.1` to check the intended tag without creating it. For a later candidate, `npm run version:set -- <version>` updates the npm manifest and lock, Tauri configuration, Cargo manifest and lock. Review the diff. Use `X.Y.Z` for stable releases and `X.Y.Z-rc.N` for candidates. Each number must fit a Windows version field and N starts at 1.

```powershell
foreach ($target in 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc') {
    ./scripts/build-windows.ps1 -Target $target
}
./scripts/test-installer.ps1
./scripts/test-installer-lifecycle.ps1
./scripts/test-bundle-signing.ps1 -Architecture x64
./scripts/test-bundle-signing.ps1 -Architecture arm64
./scripts/test-signpath-pipeline.ps1
```

The first installer test uses temporary registry entries, session-only test credentials and dummy files. The lifecycle test exercises the rendered x64 template with isolated registry entries and shell folders. Pass `-PreviousBinary` and `-CurrentBinary` together to exercise known extracted x64 payloads. The separate `test-published-upgrade.ps1` runs **only** in a disposable GitHub-hosted VM. It checks the published x64 v0.4.0 installer hash, installs it, upgrades to the candidate, verifies the installed bytes and uninstalls while checking data retention. The stable updater skips RC versions. Before promotion, test the original client and the next Rune update with signed assets in disposable user profiles.

`test-bundle-signing.ps1` signs an isolated copy and verifies that NSIS embeds it unchanged. [test-signpath-pipeline.ps1](scripts/test-signpath-pipeline.ps1) rehearses both GitHub ZIP layouts with temporary certificates, a loopback RFC 3161 responder, the real NSIS compiler and a disposable updater key. No root certificate is installed. CMS, Windows PE digests and timestamp signatures are checked against the ephemeral identities. The real release trust gate must reject them. The test checks both final installers, both standalone copies, version binding, altered bytes and all seven checksums, then removes its fixtures. To validate both XML files against a downloaded official schema as well, pass `-Schema .\v1.xsd`. Run `actionlint .github/workflows/windows.yml` and check the [native acceptance list](docs/windows-ga-verification.md) separately.

### Optional guest trial for source builds

Official builds omit the online guest service, its startup path, IPC commands and guest permissions. The sample request against the user's configured provider remains available. To develop the guest feature, use a separate shell with both build flags and an authorized HTTPS endpoint whose path is exactly `/v1/trial`. Replace the placeholder before testing. Never point a development build at production user data or use private text as a sample.

```powershell
$env:VITE_AURA_GUEST_TRIAL = '1'
$env:AURA_GUEST_TRIAL_URL = 'https://service.example.invalid/v1/trial'
npm run tauri dev -- --features guest-trial
```

Close that shell before running the unsigned or signed release build. The frontend check takes `--enabled` for a deliberate opt-in. Add `--binary <path>` to check the Windows GUI executable separately.

## Release execution and approvals

1. **Build and prepare.** Merge the candidate into `main` through a reviewed pull request with passing CI. Confirm the green run for that exact commit on `main` before authorizing a matching protected tag. A tag push reruns the checks. `check` builds the offline verifier. The `build` matrix remaps local paths, compiles the Rune `standalone-package` feature and builds unsigned NSIS installers under `artifacts/windows/<target>/release/bundle/nsis`. It checks the version, architecture, GUI subsystem, unchanged raw EXE and absence of guest assets. `prepare` inspects both smoke installers and combines their embedded applications in one artifact. It downloads that ZIP by ID, checks the layout and hashes against a fresh extraction and runs the disposable signing tests. None of these jobs receives release secrets.
2. **First approval.** For a protected upstream tag, authorize `sign` in `windows-release`. It has `actions: read` and `contents: read`. It re-renders each NSIS template from a separate copy of the raw unsigned build and verifies its payload against the first artifact. Check the source, tag, CI result, version parameter, GitHub artifact ID, XML slug and two filenames in SignPath. Approve request 1 for the two applications. The action waits up to 90 minutes per request.
3. **Second approval.** The job verifies both returned images, then runs `makensis /WX` directly with the already signed application path. It verifies the source file stayed unchanged and checks the extracted payload before submitting both outer installers. Review the same origin and version, the second artifact ID and installer configuration before approving request 2. Inspect the signed installer contents again. If the request expires or is denied, review the failure before retrying. Do not submit a partial artifact or replace a protected tag.
4. **Finalize.** Authorize the separate `draft` job. It alone has `contents: write`. It downloads the two original batches and the signed result by immutable ID in the same run. [windows-release.ps1](scripts/windows-release.ps1) repeats the publisher and extraction checks. Only the updater signing step receives the updater secrets. Only the two submit actions receive the SignPath token. The script uses the exact signed application bytes for Scoop and signs each final installer with `--app-version`. The [Rust verifier](src-tauri/crates/aura-runtime/examples/verify_update.rs) checks the configured public key, exact version and rejection of a one-byte change. `requireSignedVersion` must stay enabled. The script refuses an existing `artifacts/v<version>`. Discard scratch files from failed runs. Never distribute intermediate workflow artifacts.

### What is signed and why the application is preserved

The checked-in [NSIS source](native/installer/installer.nsi) packages the Rune executable verbatim. The first batch uses the application extracted from the smoke installer after checking its full SHA-256 against the original build. Recompile the same installer source with the approved executable and verify the extracted bytes again. Keep the signed file description `Aura Translation Setup (<arch>)`: the native updater checks it alongside the version-bound signature.

Only Aura's two application images and two outer NSIS installers receive Foundation signatures. NSIS generates the uninstaller, which 7-Zip can expose as a delta inside the signed installer. The uninstaller has no separate publisher signature. The `System` and `nsDialogs` plugins are excluded from the signing requests. Their SHA-256 values are pinned in [signpath.ps1](scripts/signpath.ps1). Review their upstream origins and update the allowlist intentionally on toolchain changes. The outer installer signature protects the packaged bytes, including these components. Windows can display an unknown publisher for a separately extracted unsigned uninstaller.

For each returned image the signed PE digest must match the submitted image. The workflow requires a single embedded signature, [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) `verify /pa /all /tw` with zero exit status, `Get-AuthenticodeSignature` reporting `Valid`, the expected full subject and a matching RFC 3161 timestamp token verified against the signer. It repeats verification on the extracted app and compares its full SHA-256 with the actual `*-scoop.exe`.

## Verify the draft

Pull requests and pushes to `main` run checks and two Windows builds without release keys. Changes limited to the [DSH index](docs/dsh-distribution.md) have their own validation. A matching protected upstream release tag also invokes signing and creates a **draft** after all gates pass. An RC draft is marked as a prerelease with `--latest=false`. The workflow skips package manager manifests for this channel. Review the tag commit, notes and all eight files in `artifacts/v<version>/`.

| Count | Asset | Use |
| --- | --- | --- |
| 2 | `Aura-Translation_<version>_{x64,arm64}-setup.exe` | NSIS installers |
| 2 | Installer name plus `.sig` | Detached updater signatures |
| 2 | `Aura-Translation_<version>_{x64,arm64}-scoop.exe` | Standalone Scoop binaries |
| 1 | `latest.json` | Version, plain-text notes, publication date, `windows-x86_64` and `windows-aarch64` |
| 1 | `SHA256SUMS.txt` | SHA-256 values for the other seven files |

Check that all seven digests match after re-downloading the draft and that each URL points to the matching tagged installer. Do not rename or re-sign files after creating the signatures. Verify initial installation, default data retention, a prior-version update, download cancellation, failed-signature rejection and an unsaved editor draft. For an RC, verify the stable feed stays unchanged. Once the RC passes acceptance, run `npm run version:set -- 1.0.0`, check the stable tag and repeat checks and signing for that version. Never rename an RC or reuse its signatures. Check the public `releases/latest/download/latest.json` and both installer URLs after stable publication. An Authenticode signature alone does not establish a particular SmartScreen reputation.

## Package managers

For a stable tag only, the `distribution-manifests` workflow artifact contains four WinGet manifests and a Scoop bucket entry. `node scripts/distribution.mjs` regenerates them from the verified release directory and rejects version, URL, signature and hash mismatches. The [validation script](scripts/validate-distribution.ps1) uses `winget validate` on hosts with App Installer. Otherwise it uses Ruby’s safe YAML loader and the pinned Microsoft schemas on `windows-2025`. It also checks the Scoop JSON against the pinned official schema. A validation failure blocks the draft. Review the manifests after the tag assets become public. Validate with `winget validate --manifest <version-folder>` and test both architectures on clean hosts. Follow the [WinGet submission process](https://learn.microsoft.com/en-us/windows/package-manager/package/repository) and [Scoop manifest guidance](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests) for external publication.

Scoop installs the standalone executable as `aura-translation-scoop.exe`. Keep that name so the app defers updates to Scoop and avoids a version-specific login entry. Check upgrades and uninstall with the app closed. The NSIS installation and Scoop package share user data. Avoid mixing the two on one account.
