#Requires -Version 7.2
# Run from the native workspace so rustup and Cargo see its pinned toolchain
# and static CRT configuration. Each product owns a different feature set.
[CmdletBinding()]
param([ValidateSet('All', 'Standalone', 'DSH')][string]$Product = 'All')
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'The Rune desktop checks require Windows.' }

$features = switch ($Product) {
    'Standalone' { 'standalone', 'standalone-package' }
    'DSH' { 'dsh-companion', 'dsh-package' }
    'All' { 'standalone', 'standalone-package', 'dsh-companion', 'dsh-package' }
}
Push-Location (Split-Path $PSScriptRoot)
try {
    cargo fmt --all --check
    if ($LASTEXITCODE) { throw 'Native formatting failed.' }
    foreach ($feature in $features) {
        Write-Host "Checking aura-desktop ($feature)"
        $flags = @('--locked', '-p', 'aura-desktop', '--target', 'x86_64-pc-windows-msvc',
            '--no-default-features', '--features', $feature)
        cargo clippy @flags --all-targets -- -D warnings
        if ($LASTEXITCODE) { throw "Clippy failed for $feature." }
        cargo test @flags
        if ($LASTEXITCODE) { throw "Tests failed for $feature." }
    }
} finally {
    Pop-Location
}
