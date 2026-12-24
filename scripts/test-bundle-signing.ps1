#Requires -Version 7.2
# Regression for Tauri restoring unsigned build inputs after signing the NSIS payload.
# Use an ephemeral certificate file only. Never modify trust stores or contact a TSA.
[CmdletBinding()]
param([ValidateSet('x64','arm64')][string]$Architecture = 'x64')
$ErrorActionPreference = 'Stop'
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:SIGNPATH_API_TOKEN) {
    throw 'Use an environment without production signing secrets.'
}
. "$PSScriptRoot/windows-signing.ps1"
# Fixture only. Production has no local signing callback.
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
    @{
        signTool = $SignTool
        arguments = $SignArguments
        payload = $Application
        sha256 = Get-AuraNsisPayloadHash $Application
        destination = $Destination
    } | ConvertTo-Json | Set-Content -LiteralPath $plan -Encoding utf8NoBOM
    $bundleConfig = Join-Path $Stage "authenticode-$Architecture.json"
    @{ bundle = @{ windows = @{ signCommand = @{
        cmd = Join-Path $PSHOME 'pwsh.exe'
        args = @('-NoProfile', '-NonInteractive', '-File', "$PSScriptRoot/sign-windows-file.ps1", '-Plan', $plan, '-Path', '%1')
    } } } } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $bundleConfig -Encoding utf8NoBOM
    return $bundleConfig
}

$root = Split-Path $PSScriptRoot
$cli = "$root/node_modules/@tauri-apps/cli/tauri.js"
$target = if ($Architecture -eq 'x64') { 'x86_64-pc-windows-msvc' } else { 'aarch64-pc-windows-msvc' }
$relative = "src-tauri/target/$target/release"
$source = "$root/$relative/aura-translation.exe"
$hash = (Get-FileHash -LiteralPath $source).Hash
$id = [guid]::NewGuid().ToString('N')
$stage = (New-Item -ItemType Directory -Path "$root/artifacts/signing fixture-$id" -Force).FullName
$rsa = [Security.Cryptography.RSA]::Create(2048)
$cert = $null
try {
    # Package a separate copy. Keep the unsigned CI binary and installer untouched.
    Copy-AuraBundleProject -Stage $stage -Target $target
    $request = [Security.Cryptography.X509Certificates.CertificateRequest]::new(
        'CN=Aura local test only', $rsa, [Security.Cryptography.HashAlgorithmName]::SHA256,
        [Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $usage = [Security.Cryptography.OidCollection]::new()
    [void]$usage.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.3'))
    $request.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($usage,$true))
    $now = [datetimeoffset]::UtcNow
    $cert = $request.CreateSelfSigned($now.AddMinutes(-1), $now.AddMinutes(20))
    $pfx = Join-Path $stage 'test.pfx'
    [IO.File]::WriteAllBytes($pfx, $cert.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pfx, 'fixture-only'))
    $app = Join-Path $stage "$relative/aura-translation.exe"
    $signed = Join-Path $stage 'captured.exe'
    $config = New-AuraSigningConfig -Stage $stage -Architecture $Architecture -Application $app -Destination $signed `
        -SignTool (Get-AuraSignTool) -SignArguments @('sign', '/f', $pfx, '/p', 'fixture-only', '/fd', 'SHA256')
    # Compare against the app actually embedded in the unsigned smoke build.
    # The raw executable on disk has had its NSIS bundle marker restored.
    $version = (Get-Content -LiteralPath "$root/package.json" -Raw | ConvertFrom-Json).version
    $reference = @(Get-Item -LiteralPath "$root/$relative/bundle/nsis/Aura Translation_${version}_${Architecture}-setup.exe")
    if ($reference.Count -ne 1) { throw 'Expected one unsigned smoke installer.' }
    $original = Expand-AuraInstaller -Installer $reference[0].FullName -Directory "$stage/reference"
    $plan = Get-Content -LiteralPath "$stage/sign-$Architecture.json" -Raw | ConvertFrom-Json
    if ($plan.sha256 -ne (Get-FileHash -LiteralPath "$original/aura-translation.exe").Hash) {
        throw 'Signing input does not match the NSIS smoke payload.'
    }
    Push-Location -LiteralPath $stage
    try {
        & node $cli bundle --ci --bundles nsis --target $target --config $config
        if ($LASTEXITCODE) { throw 'Test bundle signing failed.' }
    } finally {
        Pop-Location
    }
    $setup = @(Get-ChildItem -Path "$stage/$relative/bundle/nsis/*-setup.exe" -File)
    if ($setup.Count -ne 1) { throw 'Expected one test installer.' }
    $files = @(Expand-AuraSignedPayload -Installer $setup[0].FullName -Payload $signed -Directory "$stage/verify")
    if ($files.Count -lt 3 -or (Get-FileHash -LiteralPath $signed).Hash -eq $hash) { throw 'No signed application captured.' }
    foreach ($file in @($setup[0].FullName, $signed) + $files.FullName) {
        $signature = Get-AuthenticodeSignature -LiteralPath $file
        if ($signature.SignerCertificate.Thumbprint -ne $cert.Thumbprint -or $signature.Status -in @('Valid','HashMismatch','NotSigned')) {
            throw 'Expected an intact signature from the untrusted test certificate.'
        }
    }
    & "$PSScriptRoot/test-updater.ps1" -Installer $setup[0].FullName
    if ($LASTEXITCODE) { throw 'Installer signature smoke test failed.' }
    if ((Get-FileHash -LiteralPath $source).Hash -ne $hash) { throw 'Original build artifact changed.' }
    "PASS $Architecture captured the exact signed NSIS payload and rejected untrusted publisher status."
} finally {
    if ($cert) { $cert.Dispose() }
    $rsa.Dispose()
    $expected = [IO.Path]::GetFullPath("$root/artifacts/signing fixture-$id")
    if ((Resolve-Path -LiteralPath $stage).Path -ceq $expected -and
        !((Get-Item -LiteralPath $stage).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
