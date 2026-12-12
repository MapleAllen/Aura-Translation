# Windows x64 release

1. Use a clean Windows checkout. Update the version in both npm files, Cargo.toml, Cargo.lock and tauri.conf.json. Run the checks in the README. Use a stable three-part version.
2. Build with `npm run tauri build -- --ci --bundles nsis`. Keep signing material out of the build environment and out of Git. Verify the generated installer and its payload before signing.
3. In a separate PowerShell 7 session, make the private key password available to Tauri via `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` from a secure store. Run `./scripts/windows-release.ps1 -SigningKey <absolute-key-path>`. The corresponding .pub file must sit next to the private key. Clear the variable immediately afterward.
4. Verify the detached signature against the public key in the built client. Verify rejection of a modified file. Confirm that the installer, manifest, tag and version agree.
5. Create a draft GitHub release targeting the tested commit with the tag `v<version>`. Upload all four files in `artifacts/v<version>/` without renaming them. Check the draft assets before publishing as the latest stable release.
6. Check the public `releases/latest/download/latest.json` and installer downloads. Compare hashes against the local files and test the update from the previous installed version when available.

The updater only accepts versioned Windows x64 installers from this repository. Keep a protected backup of the signing key and password. Fork maintainers must use their own keys, release feed, application identifier and trusted installer URL policy.
