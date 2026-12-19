#Requires -Version 7.2
# Finalize only the validated output of the two SignPath requests.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Tag,
    [Parameter(Mandatory)][string]$NotesFile
)
$ErrorActionPreference = 'Stop'
$key = $env:TAURI_SIGNING_PRIVATE_KEY
$password = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
$env:TAURI_SIGNING_PRIVATE_KEY = $null
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = $null
try {
    if (!$key -or !$password -or $env:SIGNPATH_API_TOKEN) { throw 'Expected isolated updater credentials.' }
    . "$PSScriptRoot/signpath.ps1"
    . "$PSScriptRoot/windows-updates.ps1"
    $version = Get-AuraWindowsVersion $Tag
    $root = Split-Path $PSScriptRoot
    $config = Get-Content -LiteralPath "$root/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json
    $notes = (Get-Content -LiteralPath $NotesFile -Raw).Trim()
    $work = "$root/artifacts/signpath"
    Assert-AuraSignedRelease $work $version
    New-AuraUpdateAssets -Work $work -Version $version -Notes $notes -Output "$root/artifacts" `
        -PublicKey $config.plugins.updater.pubkey -Key $key -Password $password
} finally {
    $key = $password = $null
}
