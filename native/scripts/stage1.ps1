#Requires -Version 7.2
# Tests are isolated. Only the Manual action launches a selection listener.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('Selection','Overlay','Race','I18n','Manual')]
    [string]$Step,
    [ValidateRange(0,5000)][int]$DelayMs = 380,
    [ValidateRange(1,2147483647)][int]$SourcePid,
    [switch]$Long,
    [switch]$Dark,
    [switch]$English
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Stage 1 requires x64 Windows PowerShell 7.' }
$native=Split-Path $PSScriptRoot
$root=Split-Path $native
$records=Join-Path $root 'artifacts\rune-stage1'
$dir=New-Item -ItemType Directory -Path (Join-Path $records ("{0}-{1}-{2}" -f [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmssfff'),$Step,$PID))
$log=Join-Path $dir.FullName 'result.log'
$target='x86_64-pc-windows-msvc'
$oldPath=$env:PATH
$oldLib=$env:LIB
$oldColor=$env:CARGO_TERM_COLOR

function Invoke-AuraValidation([string]$CommandName,[string[]]$Parameters) {
    "$CommandName $($Parameters -join ' ')" | Tee-Object -FilePath $log -Append
    & $CommandName @Parameters 2>&1 | Tee-Object -FilePath $log -Append
    if ($LASTEXITCODE) {throw "$Step failed with code $LASTEXITCODE. See $log"}
}

Push-Location -LiteralPath $native
try {
    $env:CARGO_TERM_COLOR='never'
    # A complete VS installation needs no overrides. Reuse the isolated 0A
    # import libraries on development machines where only MSVC is installed.
    $sdk=Join-Path $root 'artifacts\rune-spike\sdk-x64'
    $vswhere=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $linker = & $vswhere -products '*' -prerelease -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\link.exe' | Select-Object -Last 1
        if ($linker) {
            $bin=Split-Path $linker
            $vc=(Resolve-Path -LiteralPath "$bin\..\..\..").Path
            $env:PATH="$bin;$oldPath"
            if (Test-Path -LiteralPath "$sdk\um\kernel32.lib") {
                $env:LIB="$vc\lib\x64;$sdk\um;$sdk\ucrt"
            }
        }
    }

    $common=@('--release','--locked','--target',$target,'--package','aura-desktop','--bin','aura-desktop')
    if ($Step -ne 'Manual') {
        if ($Step -eq 'Selection') {
            $shared=Join-Path $root 'src-tauri\crates\aura-runtime\src\selection'
            $bad=Get-ChildItem -LiteralPath $shared -Filter '*.rs' -File -Recurse |
                Select-String -Pattern '\b(tauri|rune)::|\bAppHandle\b'
            if ($bad) {throw "Shared selection code references an app: $bad"}
        }
        $filter=$Step.ToLowerInvariant()+'::'
        Invoke-AuraValidation 'cargo' (@('+1.99.1','test')+$common+@($filter))
        if (!(Select-String -LiteralPath $log -Pattern '^test result: ok\. [1-9]\d* passed')) {
            throw "No Rust tests matched $filter"
        }
        if ($Step -eq 'I18n') {
            Set-Location -LiteralPath $root
            Invoke-AuraValidation 'npm.cmd' @('test','--','ui/lib/i18n.test.ts')
        }
        return
    }
    Invoke-AuraValidation 'cargo' (@('+1.99.1','build')+$common)
    $exe=Join-Path $native "target\$target\release\aura-desktop.exe"
    $imports=& dumpbin.exe /nologo /dependents $exe
    if ($LASTEXITCODE -or !$imports) {throw 'Cannot inspect executable imports.'}
    $imports | Set-Content -Encoding utf8 -LiteralPath "$dir\dependents.txt"
    if ($imports -match '(VCRUNTIME\d+|WebView2Loader).*\.dll') {throw 'Unexpected dynamic runtime dependency.'}

    # Keep the running application independent of cargo's next link step.
    $copy=Join-Path $dir 'aura-desktop.exe'
    Copy-Item -LiteralPath $exe -Destination $copy
    $info=[Diagnostics.ProcessStartInfo]::new($copy)
    $info.UseShellExecute=$false
    $info.CreateNoWindow=$true
    $info.WorkingDirectory=$dir.FullName
    $info.ArgumentList.Add('--listen')
    $info.ArgumentList.Add('--mock')
    $info.ArgumentList.Add("--delay-ms=$DelayMs")
    if ($PSBoundParameters.ContainsKey('SourcePid')) {
        $info.ArgumentList.Add("--source-pid=$SourcePid")
    }
    if ($Long) { $info.ArgumentList.Add('--long') }
    if ($Dark) { $info.ArgumentList.Add('--dark') }
    if ($English) { $info.ArgumentList.Add('--en') }
    foreach ($key in @('APPDATA','LOCALAPPDATA')) {
        $info.Environment[$key]=(New-Item -ItemType Directory -Path "$dir\$key\aura-translation-native-dev" -Force).FullName
    }
    $proc=[Diagnostics.Process]::Start($info)
    if ($proc.WaitForExit(1300)) {throw "Stage 1 exited at startup. Check for another running Stage 1 instance."}
    "Aura Stage 1 (PID $($proc.Id)) · 划词后点图标，仅显示模拟译文。托盘可切换主题、语言、长译文和退出。" |
        Tee-Object -FilePath $log -Append
    $proc.Dispose()
} finally {
    Pop-Location
    $env:PATH=$oldPath
    $env:LIB=$oldLib
    $env:CARGO_TERM_COLOR=$oldColor
    Write-Host "Logs: $log"
}
