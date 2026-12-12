# Run with PowerShell 7 after building a clean, tested NSIS release.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$SigningKey)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
$config = Get-Content -LiteralPath "$root/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json
if ($version -notmatch '^\d+\.\d+\.\d+$' -or $config.version -ne $version) {
    throw 'The app and installer must use the same stable version.'
}
if ((Get-Content -LiteralPath "$SigningKey.pub" -Raw).Trim() -cne $config.plugins.updater.pubkey) {
    throw 'The public key does not match this build.'
}
$source = "$root/src-tauri/target/release/bundle/nsis/Aura Translation_${version}_x64-setup.exe"
if (!(Test-Path -LiteralPath $source)) { throw 'Build the Windows x64 NSIS installer first.' }
$dir = "$root/artifacts/v$version"
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$name = "Aura-Translation_${version}_x64-setup.exe"
$file = Join-Path $dir $name
Copy-Item -LiteralPath $source -Destination $file -Force
& "$root/node_modules/.bin/tauri.cmd" signer sign -f $SigningKey $file | Out-Null
if ($LASTEXITCODE) { throw 'Signing failed.' }
$signature = (Get-Content -LiteralPath "$file.sig" -Raw).Trim()
if (!$signature) { throw 'Missing signature.' }
$manifest = [ordered]@{
    version = $version
    pub_date = [DateTimeOffset]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
    platforms = @{
        'windows-x86_64' = @{
            url = "https://github.com/MapleAllen/Aura-Translation/releases/download/v$version/$name"
            signature = $signature
        }
    }
}
$manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath "$dir/latest.json" -Encoding utf8NoBOM
$hashes = foreach ($item in @($name,"$name.sig",'latest.json')) {
    (Get-FileHash -LiteralPath (Join-Path $dir $item) -Algorithm SHA256).Hash.ToLowerInvariant() + "  $item"
}
$hashes | Set-Content -LiteralPath "$dir/SHA256SUMS.txt" -Encoding ascii
Write-Output $dir
