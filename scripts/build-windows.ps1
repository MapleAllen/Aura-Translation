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
$arch = if ($Target -eq 'x86_64-pc-windows-msvc') { 'x64' } else { 'arm64' }
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:AURA_WINDOWS_PFX_BASE64) {
    throw 'Build in an environment without release secrets.'
}
if ($env:VITE_AURA_GUEST_TRIAL -eq '1') { throw 'Guest trial cannot be enabled in an official build.' }
$previous = $env:CARGO_ENCODED_RUSTFLAGS
$flags = @(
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
    npm run tauri build -- --ci --no-sign --bundles nsis --target $Target -- --locked
    if ($LASTEXITCODE) { throw "Windows $arch build failed." }
    node scripts/check-trial-bundle.mjs
    if ($LASTEXITCODE) { throw 'Unexpected guest trial code in frontend.' }
    $release = "$root/src-tauri/target/$Target/release"
    & "$PSScriptRoot/assert-windows-binary.ps1" "$release/aura-translation.exe" $arch $version -RequireNoGuestTrial
    $setup = Get-Item -LiteralPath "$release/bundle/nsis/Aura Translation_${version}_${arch}-setup.exe"
    if ($setup.Length -lt 100000) { throw "Incomplete installer for $arch." }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
    Pop-Location
}
