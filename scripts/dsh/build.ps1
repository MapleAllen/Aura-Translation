# Build a local, self-contained DSH development plugin. No NSIS, updater or publishing.
[CmdletBinding()]
param(
    [ValidateSet("x64", "arm64", "both")]
    [string]$Architecture = [System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString().ToLowerInvariant()
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "../..")).Path
$destination = Join-Path $root "artifacts/dsh"
$targets = if ($Architecture -eq "both") { @("x64", "arm64") } else { @($Architecture) }
$envNames = @("AURA_DSH_BUILD", "VITE_AURA_GUEST_TRIAL", "CARGO_PROFILE_DEV_DEBUG", "TAURI_CONFIG", "CARGO_TARGET_DIR")
$previous = @{}
foreach ($name in $envNames) { $previous[$name] = [Environment]::GetEnvironmentVariable($name) }

Push-Location -LiteralPath $root
try {
    $env:AURA_DSH_BUILD = "1"
    $env:VITE_AURA_GUEST_TRIAL = "0"
    $env:CARGO_PROFILE_DEV_DEBUG = "0"
    $env:TAURI_CONFIG = '{"build":{"devUrl":null,"frontendDist":"../artifacts/dsh/web"}}'
    $env:CARGO_TARGET_DIR = Join-Path $root "src-tauri/target"
    & node node_modules/vite/bin/vite.js build --mode development
    if ($LASTEXITCODE -ne 0) { throw "DSH web assets failed to build." }

    foreach ($arch in $targets) {
        $triple = if ($arch -eq "x64") { "x86_64-pc-windows-msvc" } else { "aarch64-pc-windows-msvc" }
        & cargo build --locked --manifest-path src-tauri/Cargo.toml --bin aura-translation --target $triple --features "dsh-companion,tauri/custom-protocol"
        if ($LASTEXITCODE -ne 0) { throw "DSH native component failed to build for $arch." }
    }
    $stage = Join-Path $destination ("local-" + [guid]::NewGuid().ToString("N"))
    $package = Join-Path $stage "package"
    $null = New-Item -ItemType Directory -Path $package -Force
    $source = Join-Path $root "plugins/dsh-aura-translation"
    foreach ($file in @("index.js", "adapter.json", "flash.js", "cordis.patch.yml", "icon.svg", "README.md")) {
        Copy-Item -LiteralPath (Join-Path $source $file) -Destination $package
    }
    Copy-Item -LiteralPath (Join-Path $root "packages/host-sdk/index.js") -Destination (Join-Path $package "host.js")
    Copy-Item -LiteralPath (Join-Path $source "locale") -Destination $package -Recurse
    Copy-Item -LiteralPath (Join-Path $root "LICENSE") -Destination $package
    $manifest = Get-Content -Raw -LiteralPath (Join-Path $source "package.json") | ConvertFrom-Json
    $manifest.imports.'#aura-host' = "./host.js"
    $manifest.version += "-dev.0"
    $manifest.cpu = @($targets)
    $manifest | ConvertTo-Json -Depth 16 | Set-Content -Encoding utf8NoBOM -LiteralPath (Join-Path $package "package.json")
    foreach ($arch in $targets) {
        $triple = if ($arch -eq "x64") { "x86_64-pc-windows-msvc" } else { "aarch64-pc-windows-msvc" }
        $bin = Join-Path $package "native/win32-$arch"
        $null = New-Item -ItemType Directory -Path $bin -Force
        Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR "$triple/debug/aura-translation.exe") -Destination (Join-Path $bin "aura-dsh.exe")
    }
    & npm.cmd pack --ignore-scripts --offline --pack-destination $stage $package
    if ($LASTEXITCODE -ne 0) { throw "Unable to create the local DSH package." }
    Write-Host "Local DSH bundle in $stage"
} finally {
    foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Pop-Location
}
