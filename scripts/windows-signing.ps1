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

function Expand-AuraInstaller {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$Directory
    )
    $archive = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $tool = if ($archive) { $archive.Source } else { "$env:ProgramFiles\7-Zip\7z.exe" }
    if (!(Test-Path -LiteralPath $tool -PathType Leaf)) { throw 'Install 7-Zip to verify the actual NSIS contents.' }
    $directoryPath = (New-Item -ItemType Directory -Path $Directory).FullName
    # 7-Zip may expose NSIS's uninstaller delta as uninstall.exe.nsis when
    # the outer PE carries a certificate. Do not assume that is a standalone PE.
    & $tool x -y "-o$directoryPath" -- $Installer | Out-Null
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

# Only the standard, unsigned Tauri project files are copied. The bundle command
# runs on a scratch copy of the raw executable, never on a signed application.
function Copy-AuraBundleProject([string]$Stage, [string]$Target, [switch]$MetadataOnly) {
    $sourceRoot = Split-Path $PSScriptRoot
    $release = "src-tauri/target/$Target/release"
    $files = @('package.json','package-lock.json','src-tauri/tauri.conf.json','src-tauri/Cargo.toml',
            'src-tauri/crates/aura-core/Cargo.toml','src-tauri/crates/aura-core/src/lib.rs',
            'src-tauri/crates/aura-runtime/Cargo.toml','src-tauri/crates/aura-runtime/src/lib.rs',
            'src-tauri/Cargo.lock','src-tauri/build.rs','src-tauri/src/main.rs','src-tauri/src/lib.rs',
            'src-tauri/examples/verify_update.rs','src-tauri/installer/hooks.nsh')
    if (!$MetadataOnly) { $files += "$release/aura-translation.exe" }
    foreach ($file in $files) {
        $dest = Join-Path $stage $file
        New-Item -ItemType Directory -Path (Split-Path $dest) -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $sourceRoot $file) -Destination $dest
    }
    Copy-Item -LiteralPath "$sourceRoot/src-tauri/icons" -Destination "$stage/src-tauri/icons" -Recurse
}

function Read-AuraNsisTemplate([string]$Path) {
    # Tauri 2.12.6 declares its legacy spelling with an empty value. NSIS treats
    # that as an undefined string (6040). Resolve it to the actual localized key.
    $source = Get-Content -LiteralPath $Path -Raw
    $source.Replace('LangString choowHowToInstall 0 ""', 'LangString choowHowToInstall 0 "$(chooseHowToInstall)"')
}

function Get-AuraNsisPayloadHash([string]$Application) {
    # Latin1 maps bytes 1:1. Predict Tauri's substitution without ever
    # writing the input. The extracted NSIS payload is checked separately.
    $encoding = [Text.Encoding]::Latin1
    $raw = $encoding.GetString([IO.File]::ReadAllBytes($Application))
    $marker = '__TAURI_BUNDLE_TYPE_VAR_UNK'
    $index = $raw.IndexOf($marker, [StringComparison]::Ordinal)
    if ($index -lt 0 -or $index -ne $raw.LastIndexOf($marker, [StringComparison]::Ordinal)) {
        throw 'Expected exactly one raw UNK bundle marker.'
    }
    $expected = $raw.Replace($marker, '__TAURI_BUNDLE_TYPE_VAR_NSS')
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($encoding.GetBytes($expected)))
}
