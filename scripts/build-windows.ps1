#Requires -Version 7.2
# Build a release payload without loading signing material. Packaging with
# protected credentials is a separate, tag-only job.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')][string]$Target
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
. "$PSScriptRoot/windows-signing.ps1"
$arch = if ($Target -eq 'x86_64-pc-windows-msvc') { 'x64' } else { 'arm64' }
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:SIGNPATH_API_TOKEN) {
    throw 'Build in an environment without release secrets.'
}
if ($env:VITE_AURA_GUEST_TRIAL -eq '1') { throw 'Guest trial cannot be enabled in an official build.' }
$previous = $env:CARGO_ENCODED_RUSTFLAGS
$flags = @(
    "-Ctarget-feature=+crt-static"
    "--remap-path-prefix=$root=/aura"
    "--remap-path-prefix=$env:USERPROFILE=/user"
    "--remap-path-prefix=$env:TEMP=/tmp"
)
if ($env:CARGO_HOME) { $flags += "--remap-path-prefix=$env:CARGO_HOME=/cargo" }
if ($env:RUSTUP_HOME) { $flags += "--remap-path-prefix=$env:RUSTUP_HOME=/rustup" }
Push-Location -LiteralPath $root
try {
    $version = node scripts/version.mjs
    if ($LASTEXITCODE) { throw 'Inconsistent release version.' }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    # Separate compilation from packaging so even the smoke bundle cannot
    # quietly replace the raw application or sign it with a local identity.
    Push-Location "$root/native"
    try {
        cargo +1.99.1 build --locked --release --target $Target -p aura-desktop --features standalone-package --target-dir "$root/native/target"
    } finally { Pop-Location }
    if ($LASTEXITCODE) { throw "Windows $arch build failed." }
    $release = "$root/artifacts/windows/$Target/release"
    New-Item -ItemType Directory -Path $release -Force | Out-Null
    Copy-Item "$root/native/target/$Target/release/aura-desktop.exe" "$release/aura-translation.exe" -Force
    & "$PSScriptRoot/assert-windows-binary.ps1" "$release/aura-translation.exe" $arch $version -RequireNoGuestTrial
    $raw = Get-FileHash -LiteralPath "$release/aura-translation.exe"
    if ((Get-AuthenticodeSignature -LiteralPath $raw.Path).Status -ne 'NotSigned') { throw 'Unexpected signed build input.' }
    New-AuraNsis $release $arch $version "$release/aura-translation.exe"
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $raw.Path).Hash -ne $raw.Hash) {
        throw "Unsigned $arch smoke packaging failed or changed the build input."
    }
    $setup = Get-Item -LiteralPath "$release/bundle/nsis/Aura Translation_${version}_${arch}-setup.exe"
    if ($setup.Length -lt 100000 -or (Get-AuthenticodeSignature -LiteralPath $setup.FullName).Status -ne 'NotSigned') {
        throw "Incomplete or unexpectedly signed installer for $arch."
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
