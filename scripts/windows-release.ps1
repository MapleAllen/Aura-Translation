#Requires -Version 7.2
# Package prebuilt release binaries. Signing material is never passed to the compiler.
[CmdletBinding()]
param(
    [string]$SigningKey,
    [string]$CertificateThumbprint = $env:AURA_WINDOWS_CERT_THUMBPRINT,
    [string]$TimestampUrl = $env:AURA_TIMESTAMP_URL,
    [string]$Tag = $env:GITHUB_REF_NAME,
    [string]$NotesFile,
    [ValidateSet('x64', 'arm64')][string[]]$Architectures = @('x64', 'arm64')
)
$ErrorActionPreference = 'Stop'
$key = $env:TAURI_SIGNING_PRIVATE_KEY
$password = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
$env:TAURI_SIGNING_PRIVATE_KEY = $null
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = $null
$root = Split-Path $PSScriptRoot
$config = Get-Content -LiteralPath "$root/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json
$version = $config.version
if (!$Tag) { $Tag = "v$version" }
& node "$PSScriptRoot/version.mjs" --tag $Tag | Out-Null
if ($LASTEXITCODE) { throw 'Version validation failed.' }
if (!$config.plugins.updater.requireSignedVersion) { throw 'Signed updater versions must be required.' }
if ($CertificateThumbprint -notmatch '^[a-fA-F0-9]{40}$') { throw 'Set AURA_WINDOWS_CERT_THUMBPRINT to a code signing certificate thumbprint.' }
if ($TimestampUrl -notmatch '^https?://[A-Za-z0-9.-]+(?::[0-9]+)?(?:/[\w./-]*)?$') { throw 'Provide an RFC3161 timestamp service URL.' }
if (($Architectures | Sort-Object -Unique).Count -ne $Architectures.Count) { throw 'Duplicate architecture.' }
$cert = Get-Item -LiteralPath "Cert:\CurrentUser\My\$CertificateThumbprint"
$usage = $cert.Extensions | Where-Object { $_ -is [Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension] }
if (!$usage -or $usage.EnhancedKeyUsages.Value -notcontains '1.3.6.1.5.5.7.3.3') {
    throw 'The certificate must allow code signing.'
}
if (!$cert.HasPrivateKey -or $cert.NotAfter -lt [datetime]::Now -or $cert.NotBefore -gt [datetime]::Now) {
    throw 'A currently valid certificate with a private key is required.'
}
if (!$SigningKey -and !$key) { throw 'No updater signing key provided.' }
if ($SigningKey) { $SigningKey = (Resolve-Path -LiteralPath $SigningKey).Path }
if ($SigningKey -and (Get-Content -LiteralPath "$SigningKey.pub" -Raw).Trim() -cne $config.plugins.updater.pubkey) {
    throw 'Wrong updater public key.'
}

. "$PSScriptRoot/windows-signing.ps1"
$signTool = Get-AuraSignTool
$cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
$verifier = "$root/src-tauri/target/debug/examples/verify_update.exe"
if (!(Test-Path -LiteralPath $verifier)) { throw 'Build the verify_update example before signing.' }
$artifacts = Join-Path $root 'artifacts'
$dir = Join-Path $artifacts "v$version"
if (Test-Path -LiteralPath $dir) { throw 'Release output already exists. Archive the verified files before a new run.' }
$stage = (New-Item -ItemType Directory -Path (Join-Path $artifacts ("staging-" + [guid]::NewGuid())) -Force).FullName
$publicKey = Join-Path $stage 'updater.pub'
$config.plugins.updater.pubkey | Set-Content -LiteralPath $publicKey -Encoding ascii

function Assert-AuraSigned([string]$File) {
    & $signTool verify /pa /all /tw $File | Out-Null
    if ($LASTEXITCODE) { throw "SignTool verification failed for $File." }
    $sig = Get-AuthenticodeSignature -LiteralPath $File
    if ($sig.Status -ne 'Valid' -or !$sig.TimeStamperCertificate -or $sig.SignerCertificate.Thumbprint -ne $CertificateThumbprint) {
        throw "Invalid publisher or missing timestamp for $File."
    }
}
$notes = if ($NotesFile) { (Get-Content -LiteralPath $NotesFile -Raw).Trim() } else { "Aura Translation v$version" }
$manifest = [ordered]@{
    version = $version
    notes = $notes
    pub_date = [DateTimeOffset]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
    platforms = [ordered]@{}
}
$targets = @{
    x64 = @{ triple = 'x86_64-pc-windows-msvc'; platform = 'windows-x86_64' }
    arm64 = @{ triple = 'aarch64-pc-windows-msvc'; platform = 'windows-aarch64' }
}
$files = @()
$portable = @()
Push-Location -LiteralPath $root
try {
    foreach ($arch in $Architectures) {
        $target = $targets[$arch]
        $release = "$root/src-tauri/target/$($target.triple)/release"
        $exe = "$release/aura-translation.exe"
        if (!(Test-Path -LiteralPath $exe)) { throw "Missing $arch application binary." }
        & "$PSScriptRoot/assert-windows-binary.ps1" -Path $exe -Architecture $arch -Version $version -RequireNoGuestTrial
        $appName = "Aura-Translation_${version}_${arch}-scoop.exe"
        $appPath = Join-Path $stage $appName
        $signArgs = @('sign', '/sha1', $CertificateThumbprint, '/fd', 'SHA256', '/tr', $TimestampUrl, '/td', 'SHA256')
        $bundleConfig = New-AuraSigningConfig -Stage $stage -Architecture $arch -Application $exe `
            -Destination $appPath -SignTool $signTool -SignArguments $signArgs
        # Let Tauri apply the NSIS marker before our signing callback.
        & node $cli bundle --ci --bundles nsis --target $target.triple --config $bundleConfig
        if ($LASTEXITCODE) { throw "Signed packaging failed for $arch." }
        & "$PSScriptRoot/assert-windows-binary.ps1" -Path $appPath -Architecture $arch -Version $version -RequireNoGuestTrial
        Assert-AuraSigned $appPath
        $name = "Aura-Translation_${version}_${arch}-setup.exe"
        $file = Join-Path $stage $name
        Copy-Item -LiteralPath "$release/bundle/nsis/Aura Translation_${version}_${arch}-setup.exe" -Destination $file
        Assert-AuraSigned $file
        $inside = Expand-AuraSignedPayload -Installer $file -Payload $appPath -Directory "$stage/inspection-$arch"
        foreach ($component in $inside) { Assert-AuraSigned $component.FullName }
        $files += $name
        $portable += $appName
    }
    foreach ($name in $files) {
        $file = Join-Path $stage $name
        $arch = ($name -split '_')[-1] -replace '-setup\.exe$', ''
        $signArgs = @('signer', 'sign', '--app-version', $version)
        if ($SigningKey) { $signArgs += @('-f', $SigningKey) }
        else { $env:TAURI_SIGNING_PRIVATE_KEY = $key }
        $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $password
        try {
            & node $cli @signArgs $file | Out-Null
            if ($LASTEXITCODE) { throw 'Updater signing failed.' }
        } finally {
            $env:TAURI_SIGNING_PRIVATE_KEY = $null
            $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $null
        }
        & $verifier $file "$file.sig" $publicKey $version
        if ($LASTEXITCODE) { throw 'Updater signature, version or tamper check failed.' }
        $manifest.platforms[$targets[$arch].platform] = [ordered]@{
            url = "https://github.com/MapleAllen/Aura-Translation/releases/download/v$version/$name"
            signature = (Get-Content -LiteralPath "$file.sig" -Raw).Trim()
        }
    }
    $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath "$stage/latest.json" -Encoding utf8NoBOM
    $assets = @($files) + @($portable) + @($files | ForEach-Object { "$_.sig" }) + @('latest.json')
    $hashes = foreach ($asset in $assets) {
        (Get-FileHash -LiteralPath (Join-Path $stage $asset) -Algorithm SHA256).Hash.ToLowerInvariant() + "  $asset"
    }
    $hashes | Set-Content -LiteralPath "$stage/SHA256SUMS.txt" -Encoding ascii
    $ready = (New-Item -ItemType Directory -Path (Join-Path $stage 'ready')).FullName
    foreach ($asset in $assets + 'SHA256SUMS.txt') {
        Copy-Item -LiteralPath (Join-Path $stage $asset) -Destination $ready
    }
    $rootPath = (Resolve-Path -LiteralPath $artifacts).Path
    if ((Split-Path (Split-Path (Resolve-Path -LiteralPath $ready).Path)) -ne $rootPath -or
        (Split-Path ([IO.Path]::GetFullPath($dir))) -ne $rootPath) { throw 'Unexpected release output path.' }
    [IO.Directory]::Move($ready, $dir)
    Write-Output $dir
} finally {
    Pop-Location
    $key = $password = $null
}
