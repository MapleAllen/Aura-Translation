# Windows releases

The [Windows workflow](.github/workflows/windows.yml) produces a draft for the upstream repository. A tag must match the tested source version. Publishing the draft and submitting external package manifests are separate maintainer actions.

## Prepare a candidate

Use a clean Windows checkout, PowerShell 7.2 or later, Node.js 24, npm, stable Rust, the Windows SDK with SignTool, the Visual Studio MSVC x64 and ARM64 build tools, and [7-Zip](https://www.7-zip.org/download.html) for NSIS inspection. Follow the [Tauri Windows setup guide](https://v2.tauri.app/distribute/windows-installer/) for the host toolchain. Install both Rust targets.

```powershell
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
npm ci
npm run version:check
node --test scripts/*.test.mjs
npm run check
npm test
npm run build
node scripts/check-trial-bundle.mjs
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --all-targets --all-features --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml --features guest-trial guest_
cargo build --locked --example verify_update --manifest-path src-tauri/Cargo.toml
./scripts/test-updater.ps1
```

Keep the Windows identifier `com.aura.translation` for the existing product and single-instance identity. For a new candidate, use `npm run version:set -- 1.0.0-rc.1` before testing. This updates `package.json`, both root entries in `package-lock.json`, `src-tauri/tauri.conf.json`, the Cargo package and its lock entry. Review the diff. Check the intended tag with `npm run version:check -- --tag v1.0.0-rc.1`. Use `X.Y.Z` for stable releases and `X.Y.Z-rc.N` for candidates. Each number must fit a Windows version field and N starts at 1.

First push the candidate to a `release/**` branch for checks and unsigned builds. Create a tag only when the signing environment is ready and the commit has been reviewed. The hosted x64 job installs the published 0.4.0 installer after checking its pinned SHA-256, upgrades with the newly built NSIS package, compares the installed payload with the extracted binary and uninstalls while checking data retention. The job uses the real app registration in a disposable GitHub-hosted VM. Do not run it on a personal desktop. The stable updater accepts only stable versioned assets. Test the transition to an RC through its installer.

Keep signing material out of builds and PR jobs. Reproduce the two unsigned smoke builds using the commands below.

```powershell
foreach ($target in 'x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc') {
    ./scripts/build-windows.ps1 -Target $target
}
./scripts/test-installer.ps1
./scripts/test-installer-lifecycle.ps1
./scripts/test-bundle-signing.ps1 -Architecture x64
./scripts/test-bundle-signing.ps1 -Architecture arm64
```

The build script remaps local build paths, verifies the frontend and native trial exclusions, and checks the processor, GUI subsystem and version. The first installer test uses temporary registry entries, session-only test credentials and dummy files. The second exercises the generated x64 template with isolated shell folders and registry entries. It uses inert payloads by default. Pass `-PreviousBinary` and `-CurrentBinary` together to verify extracted x64 applications from the historical and candidate installers. It skips provisioning WebView2. Run both tests on the same host as the x64 smoke build. The two signing tests package separate copies with disposable, untrusted test certificates. They exercise the real SignTool callback without a production key, trust-store changes or a timestamp service. Check the [native acceptance list](docs/windows-ga-verification.md) on separate disposable machines, including a clean VM without WebView2.

The workflow shares the small offline verifier from the check job with each Windows build. The installer signing test signs a disposable copy of the exact Authenticode test bundle with a temporary updater key. It verifies the version, rejects a changed version and changed bytes, then checks the source installer hash. No test key or test signature is published.

### Optional guest trial for source builds

Official builds omit the online guest service, its startup path, IPC commands and guest permissions. The sample request against the user's configured provider remains available. To develop the guest feature, use a separate shell with both build flags and an authorized HTTPS endpoint whose path is exactly `/v1/trial`. Replace the placeholder before testing. Never point a development build at production user data or use private text as a sample.

```powershell
$env:VITE_AURA_GUEST_TRIAL = '1'
$env:AURA_GUEST_TRIAL_URL = 'https://service.example.invalid/v1/trial'
npm run tauri dev -- --features guest-trial
```

Close that shell before running the unsigned or signed release build. The frontend check takes `--enabled` for a deliberate opt-in. Add `--binary <path>` to check the Windows GUI executable separately.

## Configure signing

Protect the `v*` tag pattern and the [GitHub Actions environment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) named `windows-release`. Restrict it to reviewed release tags and require a reviewer where available. Review the commit, workflow, dependencies and scripts before authorizing access. Only the draft job needs write access to repository contents.

| Environment name | Kind | Value |
| --- | --- | --- |
| `AURA_WINDOWS_PFX_BASE64` | Secret | Base64-encoded password-protected code signing PFX authorized for this runner |
| `AURA_WINDOWS_PFX_PASSWORD` | Secret | PFX import password |
| `AURA_WINDOWS_CERT_THUMBPRINT` | Variable | 40 hexadecimal characters identifying the intended code signing certificate |
| `AURA_TIMESTAMP_URL` | Variable | Issuer-approved RFC 3161 timestamp service URL |
| `TAURI_SIGNING_PRIVATE_KEY` | Secret | Tauri signing key file contents matching `plugins.updater.pubkey` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Secret | Tauri signing key password |

Use this workflow only with a certificate approved for PFX import on the chosen runner. If the key is hardware-backed or cloud-managed, integrate the issuer's signing tool and validate the result before using the draft job. Keep protected backups of the updater key and password. A fork needs its own updater key, feed, installer URL policy, identifier, package names and signing configuration.

The signing job downloads the tested Windows GUI executables and verifier. It imports the certificate into the runner's current-user store and removes the private key in cleanup. Tauri reapplies its NSIS bundle-type marker before signing each executable. The callback checks the expected payload hash, independently compared in CI to the application extracted from the unsigned smoke build. The [custom signing command](https://v2.tauri.app/distribute/sign/windows/) invokes [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool) with SHA-256 and a timestamp. The signing callback captures the signed application before the bundler restores its unsigned input. This exact copy is used for Scoop. The script extracts the NSIS payload and compares the two application hashes. It verifies the application, installer, uninstaller and bundled DLLs against the expected publisher thumbprint, trust chain and timestamp. It then creates version-bound Minisign signatures for the installers. A second verifier checks the configured key, signed version and rejection of altered bytes. A missing or invalid signing input fails the job.

For local signing, start a separate PowerShell 7 session after the tests. Provide the certificate with private key in `Cert:\CurrentUser\My` and set `AURA_WINDOWS_CERT_THUMBPRINT` and `AURA_TIMESTAMP_URL`. Supply the updater password from a secure store. Set `TAURI_SIGNING_PRIVATE_KEY` in that session or supply `-SigningKey` with an absolute key file path and its adjacent `.pub` file. Keep these files outside the repository.

```powershell
$version = (Get-Content -LiteralPath package.json -Raw | ConvertFrom-Json).version
./scripts/windows-release.ps1 -Tag "v$version"
node scripts/distribution.mjs
```

The script refuses to replace an existing `artifacts/v<version>` directory. Archive the verified set before retrying. A failed run may leave a partial staging directory or signed target files. Rebuild from clean inputs before retrying a failed sign. Never distribute staging files.

## Verify the draft

Pull requests and pushes to `main` or `release/**` run checks and two Windows builds without release keys. A matching upstream release tag also invokes signing and creates a **draft**. An RC draft is marked as a prerelease with `--latest=false`. The workflow skips package manager manifests for this channel. Review the tag commit, notes and all eight files in `artifacts/v<version>/`.

| Count | Asset | Use |
| --- | --- | --- |
| 2 | `Aura-Translation_<version>_{x64,arm64}-setup.exe` | NSIS installers |
| 2 | Installer name plus `.sig` | Detached updater signatures |
| 2 | `Aura-Translation_<version>_{x64,arm64}-scoop.exe` | Standalone Scoop binaries |
| 1 | `latest.json` | Version, plain-text notes, publication date, `windows-x86_64` and `windows-aarch64` |
| 1 | `SHA256SUMS.txt` | SHA-256 values for the other seven files |

Check that all seven digests match after re-downloading the draft and that each URL points to the matching tagged installer. Do not rename or re-sign files after creating the signatures. Verify initial installation, default data retention, a prior-version update, download cancellation, failed-signature rejection and an unsaved editor draft. For an RC, verify the stable feed stays unchanged. Once the RC passes acceptance, run `npm run version:set -- 1.0.0`, check the stable tag and repeat checks and signing for that version. Never rename an RC or reuse its signatures. Check the public `releases/latest/download/latest.json` and both installer URLs after stable publication. An Authenticode signature alone does not establish a particular SmartScreen reputation.

## Package managers

The `distribution-manifests` workflow artifact contains four WinGet manifests and a Scoop bucket entry. `node scripts/distribution.mjs` regenerates them from the verified release directory and rejects version, URL, signature and hash mismatches. Review the manifests after the tag assets become public. Validate with `winget validate --manifest <version-folder>` and test both architectures on clean hosts. Follow the [WinGet submission process](https://learn.microsoft.com/en-us/windows/package-manager/package/repository) and [Scoop manifest guidance](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests) for external publication.

Scoop installs the standalone executable as `aura-translation-scoop.exe`. Keep that name so the app defers updates to Scoop and avoids a version-specific login entry. Check upgrades and uninstall with the app closed. The NSIS installation and Scoop package share user data. Avoid mixing the two on one account.
