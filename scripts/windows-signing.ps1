#Requires -Version 7.2
# Shared by the production packaging job and the disposable signing regression test.
function Get-AuraSignTool {
    $tool = Get-Command signtool.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($tool) { return $tool.Source }
    $kits = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits/10/bin'
    $sdkTool = Get-ChildItem -Path "$kits/*/x64/signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (!$sdkTool) { throw 'Install the Windows SDK SignTool.' }
    return $sdkTool.FullName
}

function New-AuraSigningConfig {
    param(
        [Parameter(Mandatory)][string]$Stage,
        [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Architecture,
        [Parameter(Mandatory)][string]$Application,
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string]$SignTool,
        [Parameter(Mandatory)][string[]]$SignArguments
    )
    $plan = Join-Path $Stage "sign-$Architecture.json"
    # Tauri restores the raw executable after each bundle. Predict the only
    # allowed change before SignTool without rewriting the binary ourselves.
    # Latin1 maps bytes 1:1. The smoke test independently compares this digest
    # against the payload extracted from the actual unsigned NSIS installer.
    $encoding = [Text.Encoding]::Latin1
    $raw = $encoding.GetString([IO.File]::ReadAllBytes($Application))
    $expected = $raw.Replace('__TAURI_BUNDLE_TYPE_VAR_UNK', '__TAURI_BUNDLE_TYPE_VAR_NSS')
    if (!$expected.Contains('__TAURI_BUNDLE_TYPE_VAR_NSS')) { throw 'Unknown Tauri NSIS bundle marker.' }
    $digest = [Security.Cryptography.SHA256]::HashData($encoding.GetBytes($expected))
    @{
        signTool = $SignTool
        arguments = $SignArguments
        payload = $Application
        sha256 = [Convert]::ToHexString($digest)
        destination = $Destination
    } | ConvertTo-Json | Set-Content -LiteralPath $plan -Encoding utf8NoBOM
    $bundleConfig = Join-Path $Stage "authenticode-$Architecture.json"
    @{ bundle = @{ windows = @{ signCommand = @{
        cmd = Join-Path $PSHOME 'pwsh.exe'
        args = @('-NoProfile', '-NonInteractive', '-File', "$PSScriptRoot/sign-windows-file.ps1", '-Plan', $plan, '-Path', '%1')
    } } } } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $bundleConfig -Encoding utf8NoBOM
    return $bundleConfig
}

function Expand-AuraInstaller {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$Directory
    )
    $archive = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $tool = if ($archive) { $archive.Source } else { "$env:ProgramFiles\7-Zip\7z.exe" }
    if (!(Test-Path -LiteralPath $tool -PathType Leaf)) { throw 'Install 7-Zip to verify the actual NSIS contents.' }
    $directoryPath = (New-Item -ItemType Directory -Path $Directory).FullName
    & $tool x -y "-o$directoryPath" -- $Installer 'aura-translation.exe' 'uninstall.exe' '$PLUGINSDIR\*.dll' | Out-Null
    if ($LASTEXITCODE) { throw 'Could not inspect NSIS installer.' }
    return $directoryPath
}

function Expand-AuraSignedPayload {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$Payload,
        [Parameter(Mandatory)][string]$Directory
    )
    $directoryPath = Expand-AuraInstaller -Installer $Installer -Directory $Directory
    $app = Join-Path $directoryPath 'aura-translation.exe'
    if ((Get-FileHash -LiteralPath $app).Hash -ne (Get-FileHash -LiteralPath $Payload).Hash) {
        throw 'The application inside NSIS differs from the signed Scoop payload.'
    }
    Get-Item -LiteralPath $app, (Join-Path $directoryPath 'uninstall.exe')
    Get-ChildItem -LiteralPath (Join-Path $directoryPath '$PLUGINSDIR') -File -Filter '*.dll'
}
