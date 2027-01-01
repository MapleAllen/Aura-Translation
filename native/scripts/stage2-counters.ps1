#Requires -Version 7.2
param([Parameter(Mandatory)][string]$OutputDirectory,[ValidateRange(0,340)][int]$Seconds=334)
$ErrorActionPreference='Stop'
. "$PSScriptRoot/measure.ps1" -Mode Counters
$runs=@()
$time=[Diagnostics.Stopwatch]::StartNew()
function Start-Workload([string]$Name){
    $path=Join-Path $OutputDirectory $Name
    $exe=Join-Path $path 'aura-desktop.exe'
    $info=[Diagnostics.ProcessStartInfo]::new('node')
    $info.UseShellExecute=$false
    $info.CreateNoWindow=$true
    foreach($arg in @("$PSScriptRoot/stage2-run.mjs",$exe,$path,$Name,"$Seconds")){$info.ArgumentList.Add($arg)}
    $proc=[Diagnostics.Process]::Start($info)
    [pscustomobject]@{name=$Name;directory=$path;process=$proc;at=$time.ElapsedMilliseconds;id=0;previous=@{};next=0;finished=$false}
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
            }
            $row=Read-AuraCounters $r.id $r.previous $false
            if($row){$row|ConvertTo-Json -Depth 6 -Compress|Add-Content "$($r.directory)/counters.jsonl" -Encoding utf8}
            $r.next=$now+$(if($now-$r.at -lt 24000){400}else{1000})
        }
        Start-Sleep -Milliseconds 32
    }
} finally {
    foreach($r in $runs){
        if(!$r.process.HasExited){$r.process.Kill($true)}
        $r.process.Dispose()
    }
}
node "$PSScriptRoot/stage2-summary.mjs" $OutputDirectory $Seconds
if($LASTEXITCODE){throw 'Check the recorded telemetry and counter samples'}
