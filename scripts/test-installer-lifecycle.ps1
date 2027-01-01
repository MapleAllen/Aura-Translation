#Requires -Version 7.2
# Exercise the rendered installer in a fresh registry and shell namespace.
[CmdletBinding()]
param(
    [string]$Template = "$PSScriptRoot/../artifacts/windows/x86_64-pc-windows-msvc/release/nsis/x64/installer.nsi",
    [string]$Compiler,
    [string]$PreviousBinary,
    [string]$CurrentBinary
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/windows-signing.ps1"
if (!$Compiler) { $Compiler = Get-AuraNsisCompiler }
$id = [guid]::NewGuid().ToString('N')
$base = "Software\AuraLifecycleTest-$id"
$root = (New-Item -ItemType Directory -Path "$env:TEMP\AuraLifecycleTest-$id").FullName
$name = "AuraFixture-$id"
$binary = "aura-fixture-$id"
$dest = "$root\test install"
$alternate = "$root\other install"
$uninstall = "$base\Uninstall\$name"
$run = "$base\Run"
$approval = "$base\Explorer\StartupApproved\Run"
$registry = [Microsoft.Win32.Registry]::CurrentUser
function Read-FixtureValue([string]$Path, [string]$Key) {
    $sub = $registry.OpenSubKey($Path)
    if (!$sub) { return }
    try { $sub.GetValue($Key) } finally { $sub.Dispose() }
}
function Invoke-Fixture([string]$Exe, [string]$Options, [int]$ExpectedExitCode = 0) {
    $result = Start-Process -FilePath $Exe -ArgumentList $Options -WindowStyle Hidden -Wait -PassThru
    if ($result.ExitCode -ne $ExpectedExitCode) {
        throw "Unexpected exit code $($result.ExitCode) running $Exe $Options"
    }
}
try {
    $templatePath = (Resolve-Path -LiteralPath $Template).Path
    $source = Get-Content -LiteralPath $templatePath -Raw
    if (!$source.Contains('RequestExecutionLevel user') -or
        !$source.Contains('${VersionCompare}') -or
        !$source.Contains('!insertmacro MUI_LANGUAGE "SimpChinese"') -or
        $source -match 'WebView2|NSISdl::') {
        throw 'Expected the unsigned, per-user, localized Windows CI installer.'
    }
    $hooks = (Get-Content -LiteralPath "$PSScriptRoot/../src-tauri/installer/hooks.nsh" -Raw).
        Replace('Software\Microsoft\Windows\CurrentVersion', $base).Replace('Aura Translation', $name).
        Replace('$APPDATA\aura-translation', "$root\data").Replace('$LOCALAPPDATA\aura-translation', "$root\local").
        Replace('AuraDeleteCredentials "profile"', ('AuraDeleteCredentials "profile:' + $id + '"')).
        Replace('AuraDeleteCredentials "provider"', ('AuraDeleteCredentials "provider:' + $id + '"'))
    $source = $source -replace '(?m)^!include "[^"\r\n]*[\\/]hooks.nsh"', '!include "hooks.nsh"'
    $source = $source.Replace('Software\Microsoft\Windows\CurrentVersion', $base).
        Replace('SOFTWARE\Microsoft\Windows\CurrentVersion', $base).
        Replace('!define MANUFACTURER "aura"', ('!define MANUFACTURER "AuraLifecycleTest-' + $id + '"')).
        Replace('Aura Translation', $name).Replace('com.aura.translation', "com.aura.fixture.$id").
        Replace('!define MAINBINARYNAME "aura-translation"', ('!define MAINBINARYNAME "' + $binary + '"')).
        Replace('$DESKTOP', "$root\desktop").Replace('$SMPROGRAMS', "$root\menu").
        Replace('$LOCALAPPDATA', "$root\local").Replace('$APPDATA', "$root\data")
    $source = $source -replace '(?m)^!define MAINBINARYSRCPATH "[^"]+"', ('!define MAINBINARYSRCPATH "' + $root + '\' + $binary + '.exe"')
    if (($hooks+$source) -match 'Software\\Microsoft\\Windows\\CurrentVersion|\$(LOCALAPPDATA|APPDATA|DESKTOP|SMPROGRAMS)|Aura Translation|com\.aura\.translation|AuraDeleteCredentials "(provider|profile)"|NSISdl::|Webview2Setup.exe' -or
        !$source.Contains('!include "hooks.nsh"') -or !$source.Contains('!define MAINBINARYSRCPATH "' + $root + '\' + $binary + '.exe"') -or
        !$source.Contains('!define MANUFACTURER "AuraLifecycleTest-' + $id + '"')) {
        throw 'Installer isolation check failed.'
    }
    $hooks | Set-Content -LiteralPath "$root\hooks.nsh" -Encoding utf8BOM
    foreach ($folder in @('menu', 'desktop', 'data')) {
        New-Item -ItemType Directory -Path "$root\$folder" | Out-Null
    }
    $candidate = (Get-Content -LiteralPath "$PSScriptRoot/../package.json" -Raw | ConvertFrom-Json).version
    if ($candidate -cnotmatch '^\d+\.\d+\.\d+(-rc\.\d+)?$' -or $candidate -eq '0.4.0') { throw 'Invalid upgrade target.' }
    $next = if ($candidate.Contains('-rc.')) { $candidate.Split('-')[0] } else { '65535.65535.65535' }
    $versions = @('0.4.0', $candidate, $next)
    $hashes = @{}
    if ($PreviousBinary -or $CurrentBinary) {
        if (!$PreviousBinary -or !$CurrentBinary) { throw 'Supply both extracted x64 installer payloads.' }
        & "$PSScriptRoot/assert-windows-binary.ps1" $PreviousBinary x64 '0.4.0'
        & "$PSScriptRoot/assert-windows-binary.ps1" $CurrentBinary x64 $candidate
        if ((Get-FileHash -LiteralPath $PreviousBinary).Hash -ne '2817C5FEC4A1F1E0C1136BAFD59A9CF5E76885FD9E88587604446084C9D239E6') {
            throw 'This is not the published x64 0.4.0 payload.'
        }
    }
    foreach ($v in $versions) {
        if ($PreviousBinary) {
            $inputFile = if ($v -eq '0.4.0') { $PreviousBinary } else { $CurrentBinary }
            Copy-Item -LiteralPath $inputFile -Destination "$root\$binary.exe" -Force
        } else {
            Set-Content -LiteralPath "$root\$binary.exe" -NoNewline -Value $v
        }
        $hashes[$v] = (Get-FileHash -LiteralPath "$root\$binary.exe").Hash
        $numeric = $v.Split('-')[0]
        $script = $source -replace '(?m)^!define VERSION "[^"]+"', "!define VERSION `"$v`""
        $script = $script -replace '(?m)^!define VERSIONWITHBUILD "[^"]+"', "!define VERSIONWITHBUILD `"$numeric.0`""
        $script = $script -replace '(?m)^!define OUTFILE "[^"]+"', "!define OUTFILE `"setup-$v.exe`""
        $script | Set-Content -LiteralPath "$root\fixture.nsi" -Encoding utf8BOM
        & $Compiler /V2 /WX "$root\fixture.nsi"
        if ($LASTEXITCODE) { throw "makensis failed for $v" }
    }
    Invoke-Fixture "$root\setup-0.4.0.exe" "/S /NS /D=$dest"
    if ((Read-FixtureValue $uninstall 'DisplayVersion') -ne '0.4.0' -or (Read-FixtureValue $run $name) -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes['0.4.0']) { throw 'Failed clean install' }
    $disabled = [byte[]](3,0,0,0,1,2,3,4,5,6,7,8)
    $k = $registry.CreateSubKey($run)
    try { $k.SetValue($name, ('"C:\Old Folder\' + $binary + '.exe" --login')) } finally { $k.Dispose() }
    $k = $registry.CreateSubKey($approval)
    try { $k.SetValue($name, $disabled) } finally { $k.Dispose() }
    Set-Content -LiteralPath "$root\data\history.json" -Value '[]' -NoNewline
    # 0.4.0 has no mutex. Simulate a running image at the registered location
    # even when the user chooses a different destination for the upgrade.
    $busy = [IO.File]::OpenRead("$dest\$binary.exe")
    try {
        Invoke-Fixture "$root\setup-$candidate.exe" "/S /NS /D=$alternate" -ExpectedExitCode 3
        Invoke-Fixture "$root\setup-$candidate.exe" '/S /UPDATE /NS' -ExpectedExitCode 3
    } finally { $busy.Dispose() }
    if ((Test-Path -LiteralPath "$alternate\$binary.exe") -or
        (Read-FixtureValue $uninstall 'DisplayVersion') -ne '0.4.0' -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes['0.4.0']) {
        throw 'Busy upgrade changed the installation.'
    }
    Invoke-Fixture "$root\setup-$candidate.exe" "/P /UPDATE /NS"
    if ((Read-FixtureValue $uninstall 'DisplayVersion') -ne $candidate -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes[$candidate] -or
        (Read-FixtureValue $run $name) -ne ('"' + $dest + '\' + $binary + '.exe" --login') -or
        ((Read-FixtureValue $approval $name) -join ',') -ne ($disabled -join ',')) { throw 'Upgrade changed startup policy or failed to repair path' }
    Invoke-Fixture "$root\setup-0.4.0.exe" "/S /NS /D=$dest" -ExpectedExitCode 2
    if ((Read-FixtureValue $uninstall 'DisplayVersion') -ne $candidate -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes[$candidate]) { throw 'Downgrade damaged installation' }
    Invoke-Fixture "$root\setup-$next.exe" "/S /UPDATE /NS"
    if ((Read-FixtureValue $uninstall 'DisplayVersion') -ne $next -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes[$next] -or
        (Read-FixtureValue $run $name) -ne ('"' + $dest + '\' + $binary + '.exe" --login') -or
        ((Read-FixtureValue $approval $name) -join ',') -ne ($disabled -join ',')) { throw 'Second upgrade failed' }
    Invoke-Fixture "$root\setup-$candidate.exe" '/S /UPDATE /NS' -ExpectedExitCode 2
    if ((Read-FixtureValue $uninstall 'DisplayVersion') -ne $next -or
        (Get-FileHash -LiteralPath "$dest\$binary.exe").Hash -ne $hashes[$next]) { throw 'Update accepted an older release' }
    Invoke-Fixture "$dest\uninstall.exe" '/S'
    if ((Read-FixtureValue $run $name) -or (Read-FixtureValue $approval $name) -or (Read-FixtureValue $uninstall 'DisplayVersion') -or
        (Test-Path -LiteralPath "$dest\$binary.exe") -or (Test-Path -LiteralPath "$dest\uninstall.exe") -or
        (Get-Content -LiteralPath "$root\data\history.json" -Raw) -ne '[]') { throw 'Uninstall failed to clean owned entries or preserve data' }
    "PASS isolated installer versions 0.4.0 -> $candidate -> $next, busy and downgrade rejection, payload hashes, disabled startup preservation, silent uninstall and data retention"
} finally {
    if ($base -ceq "Software\AuraLifecycleTest-$id") { $registry.DeleteSubKeyTree($base,$false) }
    if ($root -ceq [io.path]::GetFullPath("$env:TEMP\AuraLifecycleTest-$id")) {
        foreach ($folder in @($dest, $alternate, "$root\data", "$root\desktop", "$root\menu", $root)) {
            if (!(Test-Path -LiteralPath $folder)) { continue }
            if ((Get-Item -LiteralPath $folder).Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
            Get-ChildItem -LiteralPath $folder -File | Remove-Item -Force
            [IO.Directory]::Delete($folder, $false)
        }
    }
}
