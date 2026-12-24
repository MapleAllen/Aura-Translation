#Requires -Version 7.2
# Build a local DSH package or one unsigned native component on CI. No NSIS or signing.
[CmdletBinding()]
param(
    [ValidateSet("x64", "arm64", "both")]
    [string]$Architecture = [System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString().ToLowerInvariant(),
    [switch]$PreviewNative
)
$ErrorActionPreference = "Stop"
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:SIGNPATH_API_TOKEN) {
    throw "Do not load release credentials in the plugin build."
}
if ($PreviewNative -and $Architecture -eq "both") { throw "Select one architecture per preview job." }
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "../..")).Path
$destination = Join-Path $root "artifacts/dsh"
$targets = if ($Architecture -eq "both") { @("x64", "arm64") } else { @($Architecture) }
$envNames = @("AURA_DSH_BUILD", "VITE_AURA_GUEST_TRIAL", "CARGO_PROFILE_DEV_DEBUG", "TAURI_CONFIG", "CARGO_TARGET_DIR", "CARGO_ENCODED_RUSTFLAGS")
$previous = @{}
foreach ($name in $envNames) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }

Push-Location -LiteralPath $root
try {
    $env:AURA_DSH_BUILD = "1"
    $env:VITE_AURA_GUEST_TRIAL = "0"
    $env:CARGO_PROFILE_DEV_DEBUG = "0"
    $env:TAURI_CONFIG = '{"build":{"devUrl":null,"frontendDist":"../artifacts/dsh/web"}}'
    $env:CARGO_TARGET_DIR = Join-Path $root "src-tauri/target"
    $mode = if ($PreviewNative) { "production" } else { "development" }
    & node node_modules/vite/bin/vite.js build --mode $mode
    if ($LASTEXITCODE -ne 0) { throw "DSH web assets failed to build." }

    & node scripts/check-trial-bundle.mjs --frontend "$destination/web"
    if ($LASTEXITCODE) { throw "Unexpected guest trial in DSH web assets." }
    $buildArgs = @()
    if ($PreviewNative) {
        $buildArgs += "--release"
        $version = & node scripts/version.mjs
        if ($LASTEXITCODE) { throw "Inconsistent desktop version." }
        $flags = @("--remap-path-prefix=$root=/aura", "--remap-path-prefix=$env:USERPROFILE=/user", "--remap-path-prefix=$env:TEMP=/tmp")
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    }
    foreach ($arch in $targets) {
        $triple = if ($arch -eq "x64") { "x86_64-pc-windows-msvc" } else { "aarch64-pc-windows-msvc" }
        & cargo build --locked --manifest-path src-tauri/Cargo.toml --bin aura-translation --target $triple --no-default-features --features "dsh-companion,tauri/custom-protocol" @buildArgs
        if ($LASTEXITCODE -ne 0) { throw "DSH native component failed to build for $arch." }
        if ($PreviewNative) {
            $exe = Join-Path $env:CARGO_TARGET_DIR "$triple/release/aura-translation.exe"
            & "$PSScriptRoot/../assert-windows-binary.ps1" $exe $arch $version -RequireNoGuestTrial
            if ((Get-AuthenticodeSignature -LiteralPath $exe).Status -ne "NotSigned") { throw "Unexpected signed input." }
            $image = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($exe))
            if (!$image.Contains("aura-host-receive") -or !$image.Contains("dsh://deepseek-account")) { throw "Missing DSH companion support." }
            $outDir = New-Item -ItemType Directory -Path "$destination/dsh-native-$arch"
            Copy-Item -LiteralPath $exe -Destination (Join-Path $outDir.FullName "aura-dsh.exe")
            return
        }
    }
    $stage = Join-Path $destination ("local-" + [guid]::NewGuid().ToString("N"))
    $package = Join-Path $stage "package"
    & node scripts/dsh/package.mjs dev $package $Architecture
    if ($LASTEXITCODE) { throw "Failed to assemble the DSH package." }
    & npm.cmd pack --ignore-scripts --offline --pack-destination $stage $package
    if ($LASTEXITCODE -ne 0) { throw "Unable to create the local DSH package." }
    Write-Host "Local DSH bundle in $stage"
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Pop-Location
}
