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
$files = @{'config.json' = '{"setup_completed":false}'; 'history.json' = '[]'; 'config.json.recovery-1-0.bak' = 'fixture'}
foreach ($name in $files.Keys) { Set-Content -LiteralPath "$data/$name" -Value $files[$name] -NoNewline -Encoding utf8NoBOM }
Invoke-AuraTestSetup $setup "/S /UPDATE /NS /D=$dest"
Test-AuraInstalledVersion $version
. "$PSScriptRoot/windows-signing.ps1"
$payload = Expand-AuraInstaller -Installer $setup -Directory "$env:RUNNER_TEMP/aura-upgrade-payload"
if ((Get-FileHash -LiteralPath $binary).Hash -cne (Get-FileHash -LiteralPath "$payload/aura-translation.exe").Hash) {
    throw 'Installed bytes differ from the actual NSIS payload.'
}
Invoke-AuraTestSetup "$dest/uninstall.exe" '/S'
if ((Test-Path -LiteralPath $binary) -or (Test-Path -LiteralPath "Registry::$uninstall")) {
    throw 'Silent uninstall left the executable or app registration behind.'
}
Assert-FreshLoginState
foreach ($name in $files.Keys) {
    if ((Get-Content -LiteralPath "$data/$name" -Raw) -cne $files[$name]) { throw 'Unexpected user data change.' }
}
"PASS published 0.4.0 x64 -> $version via real NSIS installers, payload digest, uninstall, data and backup retention."
