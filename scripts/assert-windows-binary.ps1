#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Path,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Architecture,
    [Parameter(Mandatory)][string]$Version,
    [switch]$RequireNoGuestTrial
)
$ErrorActionPreference = 'Stop'
$exe = Get-Item -LiteralPath $Path
$info = $exe.VersionInfo
$numericVersion = $Version -creplace '-rc\.[1-9][0-9]*$', ''
if ($info.ProductName -cne 'Aura Translation' -or $info.ProductVersion -cne $Version -or
    $info.FileVersion -cne $Version -or
    "$($info.FileMajorPart).$($info.FileMinorPart).$($info.FileBuildPart)" -cne $numericVersion) {
    throw "Unexpected product name or file version for $Architecture."
}
$stream = [IO.File]::OpenRead($exe.FullName)
try {
    $pe = [System.Reflection.PortableExecutable.PEReader]::new($stream)
    $expected = if ($Architecture -eq 'x64') { 'Amd64' } else { 'Arm64' }
    if ($pe.PEHeaders.CoffHeader.Machine.ToString() -ne $expected -or $pe.PEHeaders.PEHeader.Subsystem.ToString() -ne 'WindowsGui') {
        throw "Expected a $Architecture Windows desktop executable."
    }
    if ($RequireNoGuestTrial) {
        & node "$PSScriptRoot/check-trial-bundle.mjs" --binary $exe.FullName --standalone-rune
        if ($LASTEXITCODE) { throw 'Guest trial check failed for the Windows application.' }
    }
    Write-Output "Verified $Architecture Windows executable $Version."
} finally {
    if ($pe) { $pe.Dispose() }
    $stream.Dispose()
}
