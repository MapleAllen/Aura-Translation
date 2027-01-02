#Requires -Version 7.2
# Real installers use production registration. This smoke test only runs on a
# fresh GitHub-hosted VM. Use test-installer-lifecycle.ps1 on local machines.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:AURA_DISPOSABLE_RUNNER -cne 'github-hosted' -or
    $env:RUNNER_OS -cne 'Windows' -or $env:RUNNER_ARCH -cne 'X64' -or !$env:RUNNER_TEMP) {
    throw 'Requires a disposable GitHub-hosted Windows x64 runner.'
}
$root = Split-Path $PSScriptRoot
$version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
$release = "$root/artifacts/windows/x86_64-pc-windows-msvc/release"
$setup = (Get-Item -LiteralPath "$release/bundle/nsis/Aura Translation_$($version)_x64-setup.exe").FullName
$dest = Join-Path $env:RUNNER_TEMP 'Aura Upgrade'
$binary = Join-Path $dest 'aura-translation.exe'
$data = Join-Path $env:APPDATA 'aura-translation'
$base = 'HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion'
$uninstall = "$base\Uninstall\Aura Translation"
function Assert-FreshLoginState {
    if ($null -ne [Microsoft.Win32.Registry]::GetValue("$base\Run", 'Aura Translation', $null)) {
        throw 'Unexpected startup registration.'
    }
}
function Invoke-AuraTestSetup([string]$Path, [string]$Options) {
    $process = Start-Process -FilePath $Path -ArgumentList $Options -Wait -WindowStyle Hidden -PassThru
    if ($process.ExitCode) { throw "Installer exited with code $($process.ExitCode)." }
}
function Test-AuraInstalledVersion([string]$Expected) {
    $registered = Get-ItemProperty -LiteralPath "Registry::$uninstall"
    if ($registered.DisplayVersion -cne $Expected -or $registered.InstallLocation.Trim('"') -ne $dest) {
        throw "Registration did not match $Expected."
    }
    & "$PSScriptRoot/assert-windows-binary.ps1" $binary x64 $Expected
    if (Get-Process -Name 'aura-translation' -ErrorAction SilentlyContinue) {
        throw 'Unexpected app launch during silent installation.'
    }
    Assert-FreshLoginState
}
function Test-AuraInstalledLaunch([string]$Path) {
    # Only called for the verified x64 payload on the disposable runner above.
    # No keyboard injection, model, clipboard, account, or production profile.
    $checkKeys = Join-Path $root 'scripts/test-shortcuts.ps1'
    & $checkKeys -Expected Free
    $info = [Diagnostics.ProcessStartInfo]::new($Path)
    $info.UseShellExecute = $false
    $info.RedirectStandardError = $true
    $info.ArgumentList.Add('--settings')
    $primary = [Diagnostics.Process]::Start($info)
    function Wait-AuraWindow([string]$Title) {
        $watch = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ($primary.WaitForExit(50)) { throw 'The primary instance exited.' }
            $primary.Refresh()
            if (!$Title) {
                # Rune's event loop can keep a utility HWND while both app
                # windows are closed. It must never receive CloseMainWindow.
                if ($primary.MainWindowHandle -eq [IntPtr]::Zero -or $primary.MainWindowTitle -ceq 'Rune Event Target') { return }
            } elseif ($primary.MainWindowHandle -ne [IntPtr]::Zero -and $primary.MainWindowTitle -ceq $Title) {
                return
            }
        } while ($watch.Elapsed.TotalSeconds -lt 12)
        throw "Unexpected window state: expected '$Title', found '$($primary.MainWindowTitle)'."
    }
    try {
        $ready = $primary.StandardError.ReadLineAsync()
        if (!$ready.Wait(20000) -or $ready.Result -cne 'AURA_CENTER_READY') {
            throw 'The installed Rune management center did not become ready.'
        }
        $drain = $primary.StandardError.ReadToEndAsync()
        Wait-AuraWindow 'Aura Translation'
        & $checkKeys -Expected Registered
        $modules = $primary.Modules.ModuleName
        if (!($modules -contains 'kernel32.dll') -or ($modules -match 'webview2|d3d12|vcruntime140')) {
            throw 'Unexpected native runtime dependencies.'
        }
        foreach ($option in '--translate', '--settings', '--translate') {
            if (!$primary.CloseMainWindow()) { throw 'Could not close the current window.' }
            Wait-AuraWindow ''
            $info.ArgumentList.Clear()
            $info.ArgumentList.Add($option)
            $second = [Diagnostics.Process]::Start($info)
            try {
                if (!$second.WaitForExit(8000) -or $second.ExitCode) {
                    throw 'The second launch did not hand off to the running app.'
                }
            } finally {
                if (!$second.HasExited) { $second.Kill($true) }
                $second.Dispose()
            }
            $title = if ($option -eq '--translate') { 'Aura Translation · Input' } else { 'Aura Translation' }
            Wait-AuraWindow $title
        }
        if (!$primary.CloseMainWindow()) { throw 'Could not close the input window.' }
        Wait-AuraWindow ''
        if ($primary.WaitForExit(350)) { throw 'Closing the last window exited the tray process.' }
        & $checkKeys -Expected Registered
    } finally {
        # Closing either window leaves the tray process running. Terminate only
        # this fixture before exercising the silent uninstaller.
        if (!$primary.HasExited) { $primary.Kill($true) }
        if (!$primary.WaitForExit(5000)) { throw 'Fixture process did not exit.' }
        $primary.Dispose()
    }
    & $checkKeys -Expected Free
    "PASS installed Rune startup, restored shortcuts, single-instance window reactivation and return to tray."
}
if ((Test-Path -LiteralPath $dest) -or (Test-Path -LiteralPath $data) -or
    (Test-Path -LiteralPath "Registry::$uninstall") -or
    (Get-Process -Name 'aura-translation' -ErrorAction SilentlyContinue)) {
    throw 'Expected a fresh, disposable user profile.'
}
Assert-FreshLoginState
# 0.4.0 predates version-bound signatures. Pin this exact historical installer.
# The release verifier continues to require version-bound signatures.
$old = Join-Path $env:RUNNER_TEMP 'Aura-Translation_0.4.0_x64-setup.exe'
Invoke-WebRequest -Uri 'https://github.com/MapleAllen/Aura-Translation/releases/download/v0.4.0/Aura-Translation_0.4.0_x64-setup.exe' -OutFile $old -MaximumRetryCount 2
if ((Get-FileHash -LiteralPath $old -Algorithm SHA256).Hash -ne '4A5E7CFCEC381123A51D8D27A8E05844F342C24B61E4BC2B04DBE185C1AD7548') {
    throw 'Historical installer digest mismatch.'
}
Invoke-AuraTestSetup $old "/S /NS /D=$dest"
Test-AuraInstalledVersion '0.4.0'
New-Item -ItemType Directory -Path $data -Force | Out-Null
$files = @{
    'config.json' = '{"setup_completed":false,"provider":"ollama","hotkey":"CmdOrCtrl+Shift+Alt+F9","desktop":{"version":1,"history":"none","local_only":true,"manual_hotkey":"Ctrl+Alt+Shift+F10"}}'
    'history.json' = '[]'
    'config.json.recovery-1-0.bak' = 'fixture'
}
foreach ($name in $files.Keys) { Set-Content -LiteralPath "$data/$name" -Value $files[$name] -NoNewline -Encoding utf8NoBOM }
Invoke-AuraTestSetup $setup "/S /UPDATE /NS /D=$dest"
Test-AuraInstalledVersion $version
. "$PSScriptRoot/windows-signing.ps1"
$payload = Expand-AuraInstaller -Installer $setup -Directory "$env:RUNNER_TEMP/aura-upgrade-payload"
if ((Get-FileHash -LiteralPath $binary).Hash -cne (Get-FileHash -LiteralPath "$payload/aura-translation.exe").Hash) {
    throw 'Installed bytes differ from the actual NSIS payload.'
}
Test-AuraInstalledLaunch $binary
Assert-FreshLoginState
if (Test-Path -LiteralPath "$data/profiles.json") { throw 'Startup rewrote the legacy profile.' }
Invoke-AuraTestSetup "$dest/uninstall.exe" '/S'
if ((Test-Path -LiteralPath $binary) -or (Test-Path -LiteralPath "Registry::$uninstall")) {
    throw 'Silent uninstall left the executable or app registration behind.'
}
Assert-FreshLoginState
foreach ($name in $files.Keys) {
    if ((Get-Content -LiteralPath "$data/$name" -Raw) -cne $files[$name]) { throw 'Unexpected user data change.' }
}
"PASS published 0.4.0 x64 -> $version via real NSIS installers, payload digest, uninstall, data and backup retention."
