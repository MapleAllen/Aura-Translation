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
$envNames = @("CARGO_PROFILE_DEV_DEBUG", "CARGO_TARGET_DIR", "CARGO_ENCODED_RUSTFLAGS", "RUSTFLAGS")
$previous = @{}
foreach ($name in $envNames) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }

Push-Location -LiteralPath "$root/native"
try {
    $env:CARGO_PROFILE_DEV_DEBUG = "0"
    $env:CARGO_TARGET_DIR = Join-Path $root "native/target"
    $env:RUSTFLAGS = $env:CARGO_ENCODED_RUSTFLAGS = $null
    $version = & node "$root/scripts/version.mjs"
    if ($LASTEXITCODE) { throw "Inconsistent desktop version." }
    $buildArgs = @("build", "--locked", "-p", "aura-desktop", "--no-default-features", "--features", "dsh-package")
    $profile = "debug"
    if ($PreviewNative) {
        $profile = "release"
        $buildArgs += "--release"
        # CARGO_ENCODED_RUSTFLAGS overrides native/.cargo/config.toml.
        $flags = @("-Ctarget-feature=+crt-static", "--remap-path-prefix=$root=/aura", "--remap-path-prefix=$env:USERPROFILE=/user", "--remap-path-prefix=$env:TEMP=/tmp")
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    }
    foreach ($arch in $targets) {
        $triple = if ($arch -eq "x64") { "x86_64-pc-windows-msvc" } else { "aarch64-pc-windows-msvc" }
        & cargo @buildArgs --target $triple
        if ($LASTEXITCODE -ne 0) { throw "DSH native component failed to build for $arch." }
        $exe = Join-Path $env:CARGO_TARGET_DIR "$triple/$profile/aura-desktop.exe"
        & "$PSScriptRoot/../assert-windows-binary.ps1" $exe $arch $version
        & node "$root/scripts/check-trial-bundle.mjs" --binary $exe --dsh-rune
        if ($LASTEXITCODE) { throw "Invalid DSH companion." }
        if ((Get-AuthenticodeSignature -LiteralPath $exe).Status -ne "NotSigned") { throw "Unexpected signed input." }
        if ($PreviewNative) {
            $outDir = New-Item -ItemType Directory -Force -Path "$destination/dsh-native-$arch"
            Copy-Item -LiteralPath $exe -Destination (Join-Path $outDir.FullName "aura-dsh.exe")
            return
        }
    }
    $stage = Join-Path $destination ("local-" + [guid]::NewGuid().ToString("N"))
    $package = Join-Path $stage "package"
    & node "$PSScriptRoot/package.mjs" dev $package $Architecture
    if ($LASTEXITCODE) { throw "Failed to assemble the DSH package." }
    & npm.cmd pack --ignore-scripts --offline --pack-destination $stage $package
    if ($LASTEXITCODE -ne 0) { throw "Unable to create the local DSH package." }
    Write-Host "Local DSH bundle in $stage"
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Pop-Location
}
