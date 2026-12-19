#Requires -Version 7.2
# Tauri runs this command on the app, NSIS plug-ins, uninstaller and installer.
# The signing plan is generated in a private staging directory by windows-release.ps1.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Plan,
    [Parameter(Mandatory)][string]$Path
)
$ErrorActionPreference = 'Stop'
$job = Get-Content -LiteralPath $Plan -Raw | ConvertFrom-Json
$target = (Resolve-Path -LiteralPath $Path).Path
$payload = (Resolve-Path -LiteralPath $job.payload).Path
$signer = Get-Item -LiteralPath $job.signTool
if ($signer.Name -ine 'signtool.exe' -or $job.arguments[0] -ne 'sign') { throw 'Invalid signing plan.' }
if ($target -eq $payload -and (Get-FileHash -LiteralPath $target).Hash -ne $job.sha256) {
    throw 'Application bytes changed between inspection and signing.'
}
$signArgs = @($job.arguments)
& $signer.FullName @signArgs $target | Out-Null
if ($LASTEXITCODE) { throw 'Authenticode signing failed.' }
if ($target -eq $payload) {
    # The bundler restores the original unsigned input on return. Capture the
    # exact file NSIS is about to embed while this callback still owns it.
    [IO.File]::Copy($target, $job.destination, $false)
}
