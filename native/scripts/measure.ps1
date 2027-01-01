#Requires -Version 7.2
# Only drives the local probe. Each case has a separate process, working directory and log.
[CmdletBinding()]
param(
    [ValidateSet('All','Manual','tray','cpu','dx12','only','auto','warp','Counters')]
    [string]$Mode='All',
    [ValidateSet('B','C')][string]$Profile='B',
    [ValidateRange(0,3600)][int]$HoldSeconds=335,
    [switch]$Build,
    [switch]$SampleOnly
)
$ErrorActionPreference='Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Use x64 PowerShell 7 on Windows.' }
$Native=Split-Path $PSScriptRoot
$Root=Split-Path $Native
$Archive=Join-Path $Root 'artifacts\rune-spike'
if ($Mode -ne 'Counters') {
$session=New-Item -ItemType Directory -Path (Join-Path $Archive ("0b-runs\{0}-{1}-{2}" -f [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss'),$Mode,$PID))

function Get-AuraProbeBinary([string]$Group) {
    Join-Path $Archive "0b-static\$Group\aura-spike.exe"
}

function Build-AuraProbe([string]$Group) {
    $oldPath=$env:PATH
    $oldLib=$env:LIB
    Push-Location -LiteralPath $Native
    try {
        $vswhere=Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
        if ((Test-Path -LiteralPath "$Archive\sdk-x64\um\kernel32.lib") -and (Test-Path -LiteralPath $vswhere)) {
            $compiler = & $vswhere -products '*' -prerelease -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\link.exe' | Select-Object -Last 1
            if (!$compiler) {throw 'Missing Visual C++ x64 linker'}
            $bin=Split-Path $compiler
            $vc=(Resolve-Path -LiteralPath "$bin\..\..\..").Path
            $env:PATH="$bin;$env:PATH"
            $env:LIB="$vc\lib\x64;$Archive\sdk-x64\um;$Archive\sdk-x64\ucrt"
        }
        $feature='probe-'+$Group.ToLowerInvariant()
        cargo +1.99.1 build --release --locked --no-default-features --features $feature --target x86_64-pc-windows-msvc -p aura-spike 2>&1 |
            Tee-Object -FilePath "$session\build-$Group.log" | Out-Host
        if ($LASTEXITCODE) {throw "Cargo failed for $Group"}
        $to=Get-AuraProbeBinary $Group
        New-Item -ItemType Directory -Path (Split-Path $to) -Force | Out-Null
        Copy-Item -LiteralPath 'target\x86_64-pc-windows-msvc\release\aura-spike.exe' -Destination $to
    } finally {
        Pop-Location
        $env:PATH=$oldPath
        $env:LIB=$oldLib
    }
}

function Start-AuraCase([string]$Group,[string]$Scenario,[int]$Seconds,[string]$Directory) {
    $p=[Diagnostics.ProcessStartInfo]::new((Get-AuraProbeBinary $Group))
    $p.WorkingDirectory=$Directory
    $p.UseShellExecute=$false
    $p.CreateNoWindow=$true
    $p.ArgumentList.Add($Scenario)
    $p.ArgumentList.Add($Seconds.ToString())
    foreach($key in @('WGPU_ADAPTER_NAME','WGPU_POWER_PREF','RUNE_CPU_FIRST','RUNE_GPU_BACKEND')) {
        $null=$p.Environment.Remove($key)
    }
    $p.RedirectStandardError=$true
    $p.RedirectStandardOutput=$true
    $proc=[Diagnostics.Process]::Start($p)
    [pscustomobject]@{Process=$proc;StdErr=$proc.StandardError.ReadToEndAsync();StdOut=$proc.StandardOutput.ReadToEndAsync()}
}

if ($Build -or !(Test-Path -LiteralPath (Get-AuraProbeBinary $Profile))) { Build-AuraProbe $Profile }
Write-Host "Records: $($session.FullName)"
if ($Mode -eq 'Manual') {
    $dir=New-Item -ItemType Directory -Path "$session\$Profile"
    $job=Start-AuraCase $Profile 'manual' 0 $dir.FullName
    Write-Host '点「4 秒后在指针处显示气泡」，切到记事本选择文字。气泡显示后，移入并点按按钮。关闭编辑窗口即可结束。'
    try {
        $job.Process.WaitForExit()
        $job.StdErr.Result | Set-Content -Encoding utf8 -LiteralPath "$dir\stderr.txt"
        if ($job.Process.ExitCode) { throw "Probe exit $($job.Process.ExitCode) in $dir" }
    } finally {
        $job.Process.Dispose()
    }
    return
}

}
# Inspect only this process's windows. No screenshots of the desktop or user text are saved.
if (!('AuraSpikeWindows' -as [type])) { Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class AuraSpikeWindows {
  public class Info {
    public long hwnd; public int x,y,w,h; public uint dpi;
    public bool foreground, noActivate, layered;
    public bool? printOk; public int colors,light,dark;
  }
  [StructLayout(LayoutKind.Sequential)] struct Rect {public int l,t,r,b;}
  delegate bool Visit(IntPtr w,IntPtr data);
  [DllImport("user32")] static extern bool EnumWindows(Visit callback,IntPtr arg);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr w,out int pid);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr w);
  [DllImport("user32")] static extern bool GetWindowRect(IntPtr w,out Rect r);
  [DllImport("user32")] static extern bool GetClientRect(IntPtr w,out Rect r);
  [DllImport("user32")] static extern uint GetDpiForWindow(IntPtr w);
  [DllImport("user32")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32")] static extern int GetWindowLongW(IntPtr w,int key);
  [DllImport("user32")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
  [DllImport("user32")] static extern bool PrintWindow(IntPtr w,IntPtr dc,uint flags);
  [DllImport("gdi32")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32")] static extern IntPtr CreateBitmap(int w,int h,uint planes,uint bits,IntPtr pixels);
  [DllImport("gdi32")] static extern IntPtr SelectObject(IntPtr dc,IntPtr obj);
  [DllImport("gdi32")] static extern bool DeleteObject(IntPtr obj);
  [DllImport("gdi32")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32")] static extern uint GetPixel(IntPtr dc,int x,int y);
  static void Classify(IntPtr w, Info i) {
    Rect r;
    if(!GetClientRect(w,out r) || r.r<100 || r.b<100) return;
    var dc=CreateCompatibleDC(IntPtr.Zero);
    var bitmap=CreateBitmap(r.r,r.b,1,32,IntPtr.Zero);
    var old=SelectObject(dc,bitmap);
    try {
      i.printOk=PrintWindow(w,dc,3); // PW_CLIENTONLY | PW_RENDERFULLCONTENT
      if(i.printOk!=true) return;
      var colors=new HashSet<uint>();
      for(int y=5;y<r.b-5;y+=5)for(int x=5;x<r.r-5;x+=5){
        uint c=GetPixel(dc,x,y); if(c==0xffffffff) continue;
        colors.Add(c);
        int l=(int)((c&255)+((c>>8)&255)+((c>>16)&255))/3;
        if(l>160)i.light++; if(l<96)i.dark++;
      }
      i.colors=colors.Count;
    }finally {SelectObject(dc,old);DeleteObject(bitmap);DeleteDC(dc);}
  }
  public static Info[] Read(int target,bool sample) {
    var list=new List<Info>();
    var before=SetThreadDpiAwarenessContext(new IntPtr(-4));
    try {
      EnumWindows((w,d)=>{
        int pid; GetWindowThreadProcessId(w,out pid);
        if(pid!=target || !IsWindowVisible(w))return true;
        Rect r; if(!GetWindowRect(w,out r)||r.r-r.l<40||r.b-r.t<30)return true;
        int style=GetWindowLongW(w,-20);
        var i=new Info{hwnd=w.ToInt64(),x=r.l,y=r.t,w=r.r-r.l,h=r.b-r.t,
          dpi=GetDpiForWindow(w),foreground=w==GetForegroundWindow(),
          noActivate=(style&0x08000000)!=0,layered=(style&0x80000)!=0};
        if(sample) Classify(w,i);
        list.Add(i);return true;
      },IntPtr.Zero);
    } finally {if(before!=IntPtr.Zero)SetThreadDpiAwarenessContext(before);}
    return list.ToArray();
  }
}
'@ }

# Reading whole categories keeps newly created GPU instances visible, even at cold start.
$processes=[Diagnostics.PerformanceCounterCategory]::new('Process V2')
$memory=[Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
$engines=[Diagnostics.PerformanceCounterCategory]::new('GPU Engine')
$null=$processes.ReadCategory()
$null=$memory.ReadCategory()
$null=$engines.ReadCategory()

function Read-AuraCounters([int]$ProcessId,[hashtable]$Prev,[bool]$InspectPixels) {
    $at=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $p=$processes.ReadCategory()
    $m=$memory.ReadCategory()
    $e=$engines.ReadCategory()
    $ids=[Collections.Generic.HashSet[int]]::new()
    $null=$ids.Add($ProcessId)
    $rows=$p['process id']
    if (!$rows -or !$m['dedicated usage'] -or !$m['shared usage'] -or !$e['utilization percentage']) {
        throw 'Incomplete Windows performance counter categories'
    }
    do {
        $n=$ids.Count
        foreach ($item in $rows.Keys){
            if ($ids.Contains([int]$p['creating process id'][$item].RawValue)) { $null=$ids.Add([int]$rows[$item].RawValue) }
        }
    } while($n -ne $ids.Count)
    $cpu=$null; $ws=0L; $commit=0L; $found=$false; $next=@{}
    foreach ($item in $rows.Keys) {
        $id=[int]$rows[$item].RawValue
        if (!$ids.Contains($id)) { continue }
        if($id -eq $ProcessId){$found=$true}
        $ws+=$p['working set - private'][$item].RawValue
        $commit+=$p['private bytes'][$item].RawValue
        $sample=$p['% processor time'][$item].Sample
        if ($Prev.ContainsKey($item)) { $cpu+=[double][Diagnostics.CounterSample]::Calculate($Prev[$item],$sample) }
        $next[$item]=$sample
    }
    $memoryRows=@(foreach($key in $m['dedicated usage'].Keys){
        if($key -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1])) {
            [ordered]@{instance=$key;dedicated=[long]$m['dedicated usage'][$key].RawValue;shared=[long]$m['shared usage'][$key].RawValue}
        }
    })
    $engineRows=@(foreach($key in $e['utilization percentage'].Keys){
        if($key -match '^pid_(\d+)_' -and $ids.Contains([int]$Matches[1])) {
            $sample=$e['utilization percentage'][$key].Sample
            $util=if ($Prev.ContainsKey($key)) {[double][Diagnostics.CounterSample]::Calculate($Prev[$key],$sample)}
            $next[$key]=$sample
            [ordered]@{instance=$key;utilization=$util;running100ns=[long]$sample.RawValue}
        }
    })
    $Prev.Clear()
    foreach ($entry in $next.GetEnumerator()){ $Prev[$entry.Key]=$entry.Value }
    if (!$found) {return}
    [ordered]@{
        wall_ms=$at; read_ms=([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()-$at)
        pid=$ProcessId; tree=@($ids); workingSetPrivate=$ws; privateBytes=$commit; cpuCorePct=$cpu
        memoryInstanceCount=$m['dedicated usage'].Count; engineInstanceCount=$e['utilization percentage'].Count
        memory=$memoryRows; engines=$engineRows; windows=[AuraSpikeWindows]::Read($ProcessId,$InspectPixels)
    }
}

if ($Mode -eq 'Counters') {return}
function Invoke-AuraCase([string]$Group,[string]$Scenario) {
    $dir=New-Item -ItemType Directory -Path "$session\$Group-$Scenario"
    $rest=if ($Scenario -in 'tray','cpu','dx12') {$HoldSeconds} else {2}
    $prev=@{}
    $out=[IO.StreamWriter]::new("$dir\counters.jsonl",$false,[Text.UTF8Encoding]::new($false))
    $out.AutoFlush=$true
    $start=[Diagnostics.Stopwatch]::StartNew()
    Write-Host "Start $Group/$Scenario (hold $rest s)"
    $job=Start-AuraCase $Group $Scenario $rest $dir.FullName
    $proc=$job.Process
    try {
        while (!$proc.HasExited) {
            if ($start.Elapsed.TotalSeconds -gt ($rest+85)) {throw "Timed out: $Group/$Scenario"}
            $point=$start.ElapsedMilliseconds
            $row=Read-AuraCounters $proc.Id $prev ($Scenario -eq 'warp')
            if ($row) { $out.WriteLine(($row|ConvertTo-Json -Depth 6 -Compress)) }
            $step=if($point -lt 24000){400}else{1000}
            $null=$proc.WaitForExit([Math]::Max(5,[int]($step-($start.ElapsedMilliseconds-$point))))
        }
    } finally {
        $out.Dispose()
        if(!$proc.HasExited){$proc.Kill($true)}
        $proc.WaitForExit()
        $job.StdErr.Result | Set-Content -LiteralPath "$dir\stderr.txt" -Encoding utf8
        $job.StdOut.Result | Set-Content -LiteralPath "$dir\stdout.txt" -Encoding utf8
        [ordered]@{profile=$Group;scenario=$Scenario;hold=$rest;elapsed_ms=$start.ElapsedMilliseconds
            pid=$proc.Id;exit=$proc.ExitCode;logicalProcessors=[Environment]::ProcessorCount} |
             ConvertTo-Json | Set-Content -LiteralPath "$dir\run.json" -Encoding utf8
        $code=$proc.ExitCode
        $proc.Dispose()
    }
    Write-Host "End $Group/$Scenario exit=$code"
    node "$PSScriptRoot\summarize.mjs" $dir.FullName
    if ($code -or $LASTEXITCODE) { $script:failed=$true }
}

$failed=$false
if($Mode -eq 'All'){
    foreach($scenario in 'tray','cpu','dx12','only','auto','warp'){Invoke-AuraCase $Profile $scenario}
    if(!$SampleOnly) {
        node "$PSScriptRoot\smoke-dsh.mjs" (Get-AuraProbeBinary $Profile) "$session\dsh"
        if ($LASTEXITCODE) { $failed=$true }
    }
} else {
    Invoke-AuraCase $Profile $Mode.ToLowerInvariant()
}
if ($failed) { throw "One or more probes failed. Inspect $session." }
