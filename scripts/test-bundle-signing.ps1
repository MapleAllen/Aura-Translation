#Requires -Version 7.2
# Local-only certificate, no trust store changes, release credentials or external TSA.
[CmdletBinding()]
param([ValidateSet('x64','arm64')][string]$Architecture = 'x64')
$ErrorActionPreference = 'Stop'
if ($env:TAURI_SIGNING_PRIVATE_KEY -or $env:TAURI_SIGNING_PRIVATE_KEY_PATH -or
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -or $env:SIGNPATH_API_TOKEN) {
    throw 'Use an environment without production signing secrets.'
}
. "$PSScriptRoot/signpath.ps1"
. "$PSScriptRoot/test-signpath-fixtures.ps1"
$version = Get-AuraWindowsVersion
$root = Split-Path $PSScriptRoot
$source = "$root/artifacts/windows/$($AuraTargets[$Architecture].triple)/release/aura-translation.exe"
$digest = (Get-FileHash -LiteralPath $source).Hash
$stage = (New-Item -ItemType Directory -Path "$root/artifacts/signing fixture-$([guid]::NewGuid())").FullName
$cert = New-AuraFixtureCertificate 'bundle' '1.3.6.1.5.5.7.3.3'
try {
    $pfx = "$stage/test.pfx"
    [IO.File]::WriteAllBytes($pfx, $cert.Export('Pfx', 'fixture-only'))
    $app = "$stage/aura-translation.exe"
    Copy-Item -LiteralPath $source -Destination $app
    $sign = Get-AuraSignTool
    & $sign sign /f $pfx /p fixture-only /fd SHA256 $app | Out-Null
    if ($LASTEXITCODE) { throw 'Fixture signature failed.' }
    New-AuraNsis $stage $Architecture $version $app
    $setup = "$stage/bundle/nsis/Aura Translation_${version}_${Architecture}-setup.exe"
    & $sign sign /f $pfx /p fixture-only /fd SHA256 $setup | Out-Null
    if ($LASTEXITCODE) { throw 'Fixture installer signature failed.' }
    Assert-AuraSetupPayload $setup $app "$stage/verify" $Architecture $version
    foreach ($file in $app, $setup, "$stage/verify/aura-translation.exe") {
        $signature = Get-AuthenticodeSignature -LiteralPath $file
        if ($signature.SignerCertificate.Thumbprint -ne $cert.Thumbprint -or
            $signature.Status -in @('Valid','HashMismatch','NotSigned')) {
            throw 'Expected an intact signature from the untrusted test certificate.'
        }
    }
    & "$PSScriptRoot/test-updater.ps1" -Installer $setup
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $source).Hash -ne $digest) {
        throw 'Installer verification failed or original binary changed.'
    }
} finally {
    $cert.Dispose()
    if (!((Get-Item -LiteralPath $stage).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
