# SignPath Foundation application worksheet

Use the [Foundation form](https://signpath.org/apply) after reviewing its [conditions](https://signpath.org/terms). These links point to the public RC branch so reviewers can see the proposed policy and build changes before they reach the default branch. Keep them available while the application is pending.

| Form field | Suggested value |
| --- | --- |
| Project Name | Aura Translation |
| Repository URL | https://github.com/MapleAllen/Aura-Translation |
| Homepage URL | https://github.com/MapleAllen/Aura-Translation/tree/release/windows-1.0-rc |
| Download URL | https://github.com/MapleAllen/Aura-Translation/blob/release/windows-1.0-rc/README.md#code-signing-policy |
| Privacy Policy URL | https://github.com/MapleAllen/Aura-Translation/blob/release/windows-1.0-rc/CODE_SIGNING_POLICY.md#privacy-policy |
| Category | Productivity |
| Maintainer Type | Individual maintainer(s), if still accurate |
| Build System | GitHub Actions |

## Tagline

Translate selected, copied or typed text on Windows using a local or remote service of your choice.

## Description

Aura Translation is an MIT-licensed, local-first desktop translator. It lets people read translations beside selected text or edit the original and translation side by side. Users choose the translation provider and control automatic triggers, history and update checks. Settings and history stay on the device. Aura has no telemetry.

## Reputation

Aura Translation is an early-stage public project maintained by MapleAllen. Its published Windows x64 installer, update signature and checksums are available at https://github.com/MapleAllen/Aura-Translation/releases/tag/v0.4.0. The public workflow tests an upgrade from this installer, builds x64 and ARM64 and rehearses the signing pipeline. Review the runs at https://github.com/MapleAllen/Aura-Translation/actions/workflows/windows.yml?query=branch%3Arelease%2Fwindows-1.0-rc. Public asset download counts include CI downloads. We do not track installations or claim a verified user count.

## Additional technical context for the reviewer

We request free Windows code signing for Aura Translation. The MIT license is at https://github.com/MapleAllen/Aura-Translation/blob/release/windows-1.0-rc/LICENSE. Our proposed Code signing policy is at https://github.com/MapleAllen/Aura-Translation/blob/release/windows-1.0-rc/CODE_SIGNING_POLICY.md.

Only reviewed, protected version tags passing all checks on GitHub-hosted windows-2025 runners qualify. Builds receive no signing secrets. Each release uses two GitHub Actions ZIP artifacts with separate manual approvals. The first contains both Aura executables extracted from unsigned NSIS smoke builds. The second contains the two installers rebuilt with those signed applications. Upstream plugins and the generated uninstaller receive no individual project signature. We verify Windows publisher trust, RFC 3161 timestamps, artifact identity and exact embedded application hashes before creating version-bound Minisign signatures and checksums. The workflow creates a draft for human review.

The existing release is an x64 NSIS installer without Authenticode. ARM64 and standalone Windows binaries are proposed additions. We welcome scope guidance for these new formats. See https://github.com/MapleAllen/Aura-Translation/blob/release/windows-1.0-rc/RELEASING.md.

## Complete privately

Supply the applicant's actual first name, last name, email and discovery channel. Add an employer, supporting links or discovery details only when applicable. Read the terms and privacy notice before deciding on the required consents. Do not put contact details, tokens or key material in this repository. The form has no dedicated technical-notes field. Use the paragraph above in a follow-up or append a short version to Reputation if space permits.
