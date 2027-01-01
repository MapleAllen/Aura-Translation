#Requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('Test','Manual','Profiles','Manage','Input','Capture')][string]$Step='Manual',
    [ValidateSet('Dark','Light','System')][string]$Theme='Dark',
    [ValidateSet('zh-CN','en')][string]$Language='zh-CN'
)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
if (!$IsWindows) {throw 'Use PowerShell 7 on Windows.'}
$native=Split-Path $PSScriptRoot
$root=Split-Path $native
$dir=(New-Item -ItemType Directory -Path "$root/artifacts/rune-stage4/$Step-$([DateTime]::UtcNow.ToString('yyyyMMdd-HHmmssfff'))-$PID").FullName
$target='x86_64-pc-windows-msvc'
$old=@{}
foreach($key in 'PATH','LIB','INCLUDE','CARGO_PROFILE_DEV_DEBUG','CARGO_BUILD_JOBS','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','RUSTFLAGS'){
    $old[$key]=[Environment]::GetEnvironmentVariable($key)
}
Push-Location $native
$preparing=$Step -ne 'Test'
try {
    if(Test-Path "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"){& "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"}
    $env:CARGO_TARGET_DIR=$env:CARGO_ENCODED_RUSTFLAGS=$env:RUSTFLAGS=$null
    $app=@('--locked','--target',$target,'-p','aura-desktop')
    if($Step -eq 'Test'){
        cargo +1.99.1 test @app 2>&1 | Tee-Object "$dir/tests.log"
        if($LASTEXITCODE -or !(Select-String "$dir/tests.log" -Pattern 'center::tests::.* \.\.\. ok')){throw 'Native tests failed'}
        return
    }
    Write-Host '[1/2] 正在构建 Aura。首次链接可能需要几分钟。'
    $profile='debug'
    if($Step -ne 'Capture'){$app+='--release';$profile='release'}
    cargo +1.99.1 build @app 2>&1 | Tee-Object "$dir/build.log" | ForEach-Object {Write-Host "$_"}
    if($LASTEXITCODE){throw 'Center build failed'}
    $exe=Join-Path $dir 'aura-desktop.exe'
    Copy-Item "target/$target/$profile/aura-desktop.exe" $exe
    $dll=& dumpbin.exe /nologo /dependents $exe
    if($LASTEXITCODE -or !$dll -or ($dll -match '(VCRUNTIME\d+|WebView2Loader).*\.dll')){throw 'Unexpected runtime dependency'}
    $dll | Set-Content "$dir/dependents.txt"
    if($Step -eq 'Input'){
        Write-Host '[2/2] 打开手动输入，使用本机模拟服务。'
        $preparing=$false
        & node "$PSScriptRoot/stage2-run.mjs" $exe $dir input 0 0 $Theme.ToLowerInvariant() $Language
        if($LASTEXITCODE){throw '手动输入试用失败。'}
        return
    }
    $info=[Diagnostics.ProcessStartInfo]::new($exe)
    $info.WorkingDirectory=$dir
    $info.UseShellExecute=$false
    $info.RedirectStandardError=$true
    $info.Environment.Clear()
    $info.Environment['SystemRoot']=$info.Environment['WINDIR']=$env:SystemRoot
    $info.Environment['PATH']=Join-Path $env:SystemRoot 'System32'
    foreach($key in 'TEMP','TMP'){
        $info.Environment[$key]=(New-Item -ItemType Directory -Path "$dir/env/$key").FullName
    }
    if($Step -in 'Profiles','Manage'){
        foreach($key in 'APPDATA','LOCALAPPDATA','USERPROFILE'){
            $info.Environment[$key]=[Environment]::GetEnvironmentVariable($key)
        }
        $info.ArgumentList.Add("--$($Step.ToLowerInvariant())")
        Write-Host '[2/2] 打开原生开发版管理窗口。配置目录：%APPDATA%\aura-translation-native-dev。'
    }else{
        foreach($key in 'APPDATA','LOCALAPPDATA','USERPROFILE'){
            $info.Environment[$key]=(New-Item -ItemType Directory -Path "$dir/env/$key").FullName
        }
        $info.ArgumentList.Add('--center-preview')
        Write-Host '[2/2] 正在打开预览窗口…'
    }
    if($Step -ne 'Manage' -or $PSBoundParameters.ContainsKey('Theme')){
        $info.ArgumentList.Add("--$($Theme.ToLowerInvariant())")
    }
    if($Language -eq 'en'){$info.ArgumentList.Add('--en')}
    $preparing=$false
    $child=[Diagnostics.Process]::Start($info)
    try {
        $start=$child.StandardError.ReadLineAsync()
        if(!$start.Wait(30000) -or $start.Result -ne 'AURA_CENTER_READY' -or $child.HasExited){
            if(!$child.HasExited){$child.Kill()}
            if($start.IsCompletedSuccessfully -and $start.Result -like '*already running*'){
                throw '另一原生开发版正在运行，请先从其托盘退出或关闭方案窗口。'
            }
            if($Step -in 'Profiles','Manage'){
                if($start.IsCompletedSuccessfully -and $start.Result -like '*settings and active profile disagree*'){
                    throw '原生开发版的配置与当前方案不一致。为避免覆盖设置，已停止打开。请检查 config.json 和 profiles.json。'
                }
                throw '管理窗口未能打开，请检查原生开发目录的配置、方案文件及访问权限。'
            }
            throw '管理中心未能正常启动。'
        }
        $drain=$child.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        if($Step -eq 'Capture'){
            & "$PSScriptRoot/capture-preview.ps1" -Child $child -Directory $dir
            return
        }
        if($Step -in 'Profiles','Manage'){
            Write-Host "管理中心已就绪（PID $($child.Id)）。Ctrl+2 方案与术语库，Ctrl+3 应用管理。Ctrl+N 新建，Ctrl+S 保存。"
            Write-Host '方案名称、提示词、术语及应用规则路径以明文保存。应用页点刷新才识别当前可见应用。'
            if($Step -eq 'Manage'){
                Write-Host 'Ctrl+1 概览，Ctrl+4 历史，Ctrl+5 设置。历史可能包含明文原文及译文。复制译文会写入系统剪贴板。'
                Write-Host '此入口不监听桌面。重新翻译只允许当前方案的本机服务。全局快捷键与自动触发在 --listen 中启用。'
            }else{
                Write-Host '启用后下次启动原生开发版翻译时生效。此窗口不运行桌面监听或翻译服务。'
            }
        }else{
            Write-Host "管理中心已就绪（PID $($child.Id)）。仅使用示例数据，不连接账号、不读取选区，也不监听剪贴板。"
            Write-Host 'Ctrl+1 至 Ctrl+5 切换页面。关闭窗口即结束试用，所有示例修改均不保存。'
        }
        $child.WaitForExit()
        $null=$drain.GetAwaiter().GetResult()
        if($child.ExitCode){throw "管理窗口异常退出（$($child.ExitCode)）。"}
    } finally {
        if($Step -eq 'Capture' -and !$child.HasExited){$child.Kill();$child.WaitForExit()}
        $child.Dispose()
    }
} finally {
    Pop-Location
    foreach($key in $old.Keys){[Environment]::SetEnvironmentVariable($key,$old[$key])}
    if($preparing){Write-Warning '构建或检查未完成，预览尚未启动。'}
    Write-Host "Evidence: $dir"
}
