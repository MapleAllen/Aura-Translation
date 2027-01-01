#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('2A','2B','2C','2D','Manual')][string]$Step,
    [ValidateRange(0,2147483647)][int]$SourcePid,
    [ValidateRange(330,340)][int]$Seconds=334
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
$native=Split-Path $PSScriptRoot
$root=Split-Path $native
$legacy=Join-Path $root src-tauri
$dir=(New-Item -ItemType Directory -Path "$root/artifacts/rune-stage2/$Step-$([DateTime]::UtcNow.ToString('yyyyMMdd-HHmmssfff'))-$PID").FullName
$triple='x86_64-pc-windows-msvc'
function Run([string]$name,[string]$tool,[string[]]$params) {
    $file="$dir/$name.log"
    "$tool $($params -join ' ')" | Set-Content $file
    if ($Step -eq 'Manual') {
        & $tool @params 2>&1 | Tee-Object -FilePath $file -Append | ForEach-Object { Write-Host "$_" }
    } else {
        & $tool @params 2>&1 | Tee-Object -FilePath $file -Append | Select-String 'test result:|^error|^.*error\[|FAILED|Finished|Tests  |^✔|^ℹ'
    }
    if ($LASTEXITCODE) { throw "$name failed: $file" }
    if ($tool -eq 'cargo' -and $params -contains 'test' -and !(Select-String -Path $file -Pattern '^test result: ok\. [1-9]')) {
        throw "No tests matched: $name"
    }
}
function Check-Coverage([string]$log) {
    $baseline="$root/artifacts/rune-stage1/legacy-02.log"
    if(Test-Path $baseline){ Run coverage node @("$PSScriptRoot/stage2-coverage.mjs",$baseline,$dir,$log) }
    elseif (!(Select-String "$dir/$log" -Pattern 'delayed_a_cannot_replace_b_or_expire_its_token \.\.\. ok') -or
            !(Select-String "$dir/$log" -Pattern 'destroyed_window_cancellation_and_cleanup_do_not_reach_its_replacement \.\.\. ok')) {throw 'Missing race regression'}
}
$manualPreparing=$Step -eq 'Manual'
$old=@{}
foreach ($key in 'PATH','LIB','INCLUDE','CARGO_PROFILE_DEV_DEBUG','CARGO_BUILD_JOBS','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','RUSTFLAGS') {
    $old[$key]=[Environment]::GetEnvironmentVariable($key)
}
Push-Location $legacy
try {
    if (Test-Path "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1") { & "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1" }
    $env:CARGO_TARGET_DIR=$env:CARGO_ENCODED_RUSTFLAGS=$env:RUSTFLAGS=$null
    $app=@('--locked','-p','aura-desktop','--target',$triple)
    if ($Step -eq '2A') {
        # Stage 6 retired the copied Tauri bundle project. Verify each live
        # workspace with the lockfile and toolchain used by its own build.
        Run metadata cargo @('+stable','metadata','--locked','--no-deps','--format-version','1')
        Run isolation cargo @('+stable','test','--locked','-p','aura-runtime','--features','dsh','scope::')
        Run legacy cargo @('+stable','test','--locked','--workspace')
        Check-Coverage legacy.log
        Run build cargo @('+stable','build','--locked','--bin','aura-translation')
        Set-Location $root
        Run acl node @('--test','scripts/windows-boundaries.test.mjs')
        Run i18n npm.cmd @('test','--','ui/lib/i18n.test.ts')
        Set-Location $native
        Run native-metadata cargo @('+1.99.1','metadata','--locked','--no-deps','--format-version','1')
        Run native cargo (@('+1.99.1','test')+$app)
        Run desktop cargo (@('+1.99.1','build')+$app)
    }
    if ($Step -eq '2B') {
        Run engine cargo @('+stable','test','--locked','--workspace')
        Check-Coverage engine.log
        Run host cargo @('+stable','test','--locked','-p','aura-runtime','--features','dsh','host::tests')
        Set-Location $native
        Run native cargo (@('+1.99.1','test')+$app)
        foreach($name in 'engine','native'){
            if (!(Select-String "$dir/$name.log" -Pattern 'shell_loopback_selection \.\.\. ok')){throw "Missing $name adapter test"}
        }
    }
    if ($Step -eq '2C') {
        Run events cargo @('+stable','test','--locked','--workspace','windows_events::tests')
        Run monitor cargo @('+stable','test','--locked','--workspace','clipboard_monitor::tests')
        Run rules cargo @('+stable','test','--locked','--workspace','desktop::tests')
        Set-Location $native
        Run native cargo (@('+1.99.1','test')+$app)
        Run link cargo (@('+1.99.1','build')+$app)
        if (!(Select-String "$dir/native.log" -Pattern 'windows_conflict_keeps_the_previous_rune_chord_registered \.\.\. ok')) {throw 'Windows shortcut test did not run'}
    }
    if ($Step -in '2D','Manual') {
        Set-Location $native
        if ($manualPreparing) {
            Write-Host '[1/2] 正在构建 Aura 独立版。Release 链接可能需要几分钟，期间可能没有新输出。请等到「划词监听已就绪」。'
        }
        $products=if($Step -eq 'Manual'){@('standalone')}else{@('standalone','dsh')}
        foreach($product in $products){
            $params=@('+1.99.1','build','--release')+$app
            if($product -eq 'dsh'){$params+=@('--no-default-features','--features','dsh-companion')}
            Run "link-$product" cargo $params
            $null=New-Item -ItemType Directory "$dir/$product"
            $exe="$dir/$product/aura-desktop.exe"
            Copy-Item "target/$triple/release/aura-desktop.exe" $exe
            $imports=& dumpbin.exe /nologo /dependents $exe
            if ($LASTEXITCODE -or !$imports -or ($imports -match '(VCRUNTIME\d+|WebView2Loader).*\.dll')){throw 'Unexpected direct DLL dependency'}
            $imports|Set-Content "$dir/$product/dependents.txt"
        }
        if($Step -eq 'Manual'){
            $manualPreparing=$false
            Write-Host '[2/2] 正在启动本机回环服务、托盘和划词监听…'
            & node "$PSScriptRoot/stage2-run.mjs" $exe "$dir/standalone" manual 0 "$SourcePid"
            if($LASTEXITCODE){throw "试用启动失败或异常退出（退出码 $LASTEXITCODE）。请查看上方提示。"}
            Write-Host 'Aura 试用已退出，回环服务已停止。'
            return
        }
        Run sizes python @("$PSScriptRoot/stage2-size.py",$dir)
        Run sdk node @("$PSScriptRoot/smoke-dsh.mjs",$exe,"$dir/sdk",'--stage2')
        Run disconnect node @("$PSScriptRoot/stage2-run.mjs",$exe,"$dir/eof",'eof')
        & "$PSScriptRoot/stage2-counters.ps1" -OutputDirectory $dir -Seconds $Seconds
    }
} finally {
    Pop-Location
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key,$old[$key]) }
    if ($manualPreparing) { Write-Warning '构建或检查未完成，Aura 尚未启动。请重新运行并等待就绪提示。' }
    Write-Host "Evidence: $dir"
}
