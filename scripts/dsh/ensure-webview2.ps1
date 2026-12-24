#Requires -Version 7.2
# Only for the short-lived x64 Windows runner. The plugin never installs software.
$ErrorActionPreference = 'Stop'
if ($env:AURA_DISPOSABLE_RUNNER -cne 'github-hosted' -or $env:GITHUB_ACTIONS -cne 'true' -or !$IsWindows) {
    throw 'WebView2 provisioning requires a disposable GitHub-hosted Windows runner.'
}

function Get-AuraWebViewRuntimeVersion {
    $client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    foreach ($key in @("HKLM:\SOFTWARE\WOW6432Node\$client", "HKCU:\SOFTWARE\$client")) {
        $pv = Get-ItemPropertyValue -LiteralPath $key -Name pv -ErrorAction SilentlyContinue
        if ($pv -and ($pv -as [version]) -gt [version]'0.0.0.0') { return $pv }
    }
}

$version = Get-AuraWebViewRuntimeVersion
if (!$version) {
    Write-Host 'No registered WebView2 runtime. Installing the signed Microsoft bootstrapper on this runner.'
    $installer = Join-Path $env:RUNNER_TEMP 'MicrosoftEdgeWebview2Setup.exe'
    Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $installer -TimeoutSec 90
    $signature = Get-AuthenticodeSignature -LiteralPath $installer
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(^|,\s*)O=Microsoft Corporation(,|$)') {
        throw 'WebView2 bootstrapper publisher verification failed.'
    }
    $process = Start-Process -FilePath $installer -ArgumentList '/silent','/install' -WindowStyle Hidden -PassThru -Wait
    $version = Get-AuraWebViewRuntimeVersion
    if (!$version) { throw "WebView2 unavailable after setup (exit $($process.ExitCode))." }
}
Write-Host "WebView2 runtime $version is registered."
