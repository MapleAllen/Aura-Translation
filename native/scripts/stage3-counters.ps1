#Requires -Version 7.2
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/measure.ps1" -Mode Counters
if(!('AuraEditorWindow' -as [type])){Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AuraEditorWindow {
    [DllImport("user32")] static extern int GetWindowLongW(IntPtr hwnd,int index);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out int pid);
    public static bool Pinned(IntPtr hwnd,int target) {
        int pid;
        return GetWindowThreadProcessId(hwnd,out pid)!=0 && pid==target && (GetWindowLongW(hwnd,-20)&8)!=0;
    }
}
'@}
$info=[Diagnostics.ProcessStartInfo]::new('node')
$info.UseShellExecute=$false
$info.CreateNoWindow=$true
foreach ($item in @("$PSScriptRoot/stage2-run.mjs","$Directory/aura-desktop.exe",$Directory,'editor-check')){
    $info.ArgumentList.Add($item)
}
$job=[Diagnostics.Process]::Start($info)
$watch=[Diagnostics.Stopwatch]::StartNew()
$previous=@{}
$target=0
try {
    while(!$job.HasExited){
        if($watch.Elapsed.TotalSeconds -gt 45){throw 'Editor measurement timed out'}
        if(!$target -and (Test-Path "$Directory/pid.json")){
            $target=(Get-Content "$Directory/pid.json" -Raw|ConvertFrom-Json).pid
        }
        if($target){
            $sample=Read-AuraCounters $target $previous $false
            if($sample){
                $sample.windows=@(foreach($win in $sample.windows){
                    [pscustomobject]@{hwnd=$win.hwnd;x=$win.x;y=$win.y;w=$win.w;h=$win.h;dpi=$win.dpi
                        foreground=$win.foreground;pinned=[AuraEditorWindow]::Pinned($win.hwnd,$target)}
                })
                $sample|ConvertTo-Json -Depth 6 -Compress | Add-Content "$Directory/counters.jsonl" -Encoding utf8
            }
        }
        $null=$job.WaitForExit(160)
    }
    if($job.ExitCode){throw "Editor test failed. See $Directory/telemetry.log"}
} finally {
    if(!$job.HasExited){$job.Kill($true)}
    $job.Dispose()
}
node "$PSScriptRoot/stage3-summary.mjs" $Directory
if($LASTEXITCODE){throw 'Invalid editor measurement'}
