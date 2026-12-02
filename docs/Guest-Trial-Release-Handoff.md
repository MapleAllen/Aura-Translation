# Guest Trial Release Handoff

## Current blocker

As of 2026-12-02, work on the public guest trial is paused until the next joint session. The
repository has no confirmed production gateway, and the GitHub Actions repository variable
`AURA_GUEST_TRIAL_URL` is unset. The rollout changes through `caf34ba` are local. The current
public release is still `v0.3.1`, which predates the guest trial.
[GitHub release](https://github.com/MapleAllen/Aura-Translation/releases/tag/v0.3.1)

To resume, agree on one of these options.

- Use an existing, authorized public HTTPS `/v1/trial` endpoint that returns translations.
- Deploy the relay on an authorized host with HTTPS. Choose an OpenAI-compatible upstream
  provider and model, and agree on a daily guest request cap. Keep the upstream API key in the
  gateway's private service environment. [Gateway deployment runbook](../guest-server/README.md#deploy-behind-https)

## Verification so far

| Platform | Evidence and remaining verification |
| --- | --- |
| Linux | The packaged app passed native first-launch, explicit submission, and clipboard checks through a local HTTPS gateway with a simulated upstream. The candidate workflow can check the production endpoint once it is configured. |
| macOS | Workflow syntax passed local checks, and Linux fixtures exercised the archive script. The candidate still needs a hosted Mac run. On a real Mac, verify that a downloaded, signed and notarized package opens from Finder, then submit a translation and copy the result. [macOS guest trial checklist](macOS-Adaptation-Checklist.md#guest-trial-release-check) |
| Windows | The existing installer checks cover installation, process startup, and uninstall. First-launch guest translation still needs a native test before publishing a guest-enabled Windows installer. [Windows trial checklist](Windows-Trial-Checklist.md) |

## Resume and release

1. Verify the authorized gateway with a synthetic sentence and confirm the upstream model and daily cap.
2. Push the rollout commits when ready and set the GitHub Actions repository variable
   `AURA_GUEST_TRIAL_URL` to the full public HTTPS endpoint. Build the candidates for the platforms
   being released.
3. On a clean profile, launch the package, replace the sample with synthetic text, submit it, and
   confirm that the result can be copied without configuring a personal API key. Confirm that
   opening the guest window alone sends no translation request.
4. Publish the packages that pass their release checks and record the corresponding build and smoke
   results. [Release verification commands](../guest-server/README.md#verify-a-guest-enabled-release)
