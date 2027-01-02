#Requires -Version 7.2
param([Parameter(Mandatory)][string]$OutputDirectory,[ValidateRange(0,340)][int]$Seconds=334)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/measure.ps1" -Mode Counters
# The OS processor-time counter is coarse for short bursts. Read the same
# child process's cumulative cycles as a second, independent measurement.
if (!('AuraProcessCycles' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AuraProcessCycles {
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool QueryProcessCycleTime(IntPtr process, out ulong cycles);
    public static ulong Read(IntPtr process) {
        if (!QueryProcessCycleTime(process, out ulong cycles))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        return cycles;
    }
}
'@
}
$runs=@()
$time=[Diagnostics.Stopwatch]::StartNew()
function Start-Workload([string]$Name){
    $path=Join-Path $OutputDirectory $Name
    $exe=Join-Path $path 'aura-desktop.exe'
    if (Test-Path "$path/pid.json","$path/telemetry.log","$path/counters.jsonl" | Where-Object { $_ }) {
        throw "Use a fresh $Name measurement directory."
    }
    $info=[Diagnostics.ProcessStartInfo]::new('node')
    $info.UseShellExecute=$false
    $info.CreateNoWindow=$true
    foreach($arg in @("$PSScriptRoot/stage2-run.mjs",$exe,$path,$Name,"$Seconds")){$info.ArgumentList.Add($arg)}
    $proc=[Diagnostics.Process]::Start($info)
    [pscustomobject]@{name=$Name;directory=$path;process=$proc;app=$null;at=$time.ElapsedMilliseconds;id=0;previous=@{};next=0;finished=$false}
}
try {
    $runs+=Start-Workload standalone
    # The active workloads do not overlap. The per-PID idle tails can run together.
    while($runs.Count -ne 2 -or ($runs | Where-Object {!$_.finished})){
        if($time.Elapsed.TotalSeconds -gt ($Seconds+65)){throw 'Measurement deadline'}
        if($runs.Count -eq 1 -and $time.Elapsed.TotalSeconds -gt 18){$runs+=Start-Workload dsh}
        foreach($r in $runs){
            if($r.finished){continue}
            if($r.process.HasExited){
                $r.finished=$true
                if($r.process.ExitCode){throw "$($r.name) workload failed"}
                continue
            }
            $now=$time.ElapsedMilliseconds
            if($now -lt $r.next){continue}
            if(!$r.id){
                $file="$($r.directory)/pid.json"
                if(!(Test-Path $file)){continue}
                $r.id=(Get-Content -Raw $file|ConvertFrom-Json).pid
                if(!$r.id){continue}
                $r.app=[Diagnostics.Process]::GetProcessById($r.id)
                if ($r.app.Path -ne (Resolve-Path "$($r.directory)/aura-desktop.exe").Path) {
                    throw 'Unexpected measurement process.'
                }
            }
            if ($r.app.HasExited) { continue }
            $cycles=[AuraProcessCycles]::Read($r.app.Handle)
            $row=Read-AuraCounters $r.id $r.previous $false
            if($row){
                $row.processCycles=$cycles
                $row|ConvertTo-Json -Depth 6 -Compress|Add-Content "$($r.directory)/counters.jsonl" -Encoding utf8
            }
            $r.next=$now+$(if($now-$r.at -lt 24000){400}else{1000})
        }
        Start-Sleep -Milliseconds 32
    }
} finally {
    foreach($r in $runs){
        if(!$r.process.HasExited){$r.process.Kill($true)}
        if($r.app){$r.app.Dispose()}
        $r.process.Dispose()
    }
}
node "$PSScriptRoot/stage2-summary.mjs" $OutputDirectory $Seconds
if($LASTEXITCODE){throw 'Check the recorded telemetry and counter samples'}
