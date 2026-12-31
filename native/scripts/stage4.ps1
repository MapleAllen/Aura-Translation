#Requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('Test','Manual')][string]$Step='Manual',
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
$preparing=$Step -eq 'Manual'
try {
    if(Test-Path "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"){& "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"}
    $env:CARGO_TARGET_DIR=$env:CARGO_ENCODED_RUSTFLAGS=$env:RUSTFLAGS=$null
    $app=@('--locked','--target',$target,'-p','aura-desktop')
    if($Step -eq 'Test'){
        cargo +1.99.1 test @app --bin aura-desktop center:: 2>&1 | Tee-Object "$dir/tests.log"
        if($LASTEXITCODE -or !(Select-String "$dir/tests.log" -Pattern 'center::tests::.* \.\.\. ok')){throw 'Center tests failed'}
        return
    }
    Write-Host '[1/2] 正在构建 Aura 管理中心预览。首次 Release 链接可能需要几分钟。'
    cargo +1.99.1 build --release @app 2>&1 | Tee-Object "$dir/build.log" | ForEach-Object {Write-Host "$_"}
    if($LASTEXITCODE){throw 'Center build failed'}
    $exe=Join-Path $dir 'aura-desktop.exe'
    Copy-Item "target/$target/release/aura-desktop.exe" $exe
    $dll=& dumpbin.exe /nologo /dependents $exe
    if($LASTEXITCODE -or !$dll -or ($dll -match '(VCRUNTIME\d+|WebView2Loader).*\.dll')){throw 'Unexpected runtime dependency'}
    $dll | Set-Content "$dir/dependents.txt"
    $info=[Diagnostics.ProcessStartInfo]::new($exe)
    $info.WorkingDirectory=$dir
    $info.UseShellExecute=$false
    $info.RedirectStandardError=$true
    $info.Environment.Clear()
    $info.Environment['SystemRoot']=$info.Environment['WINDIR']=$env:SystemRoot
    $info.Environment['PATH']=Join-Path $env:SystemRoot 'System32'
    foreach($key in 'APPDATA','LOCALAPPDATA','TEMP','TMP','USERPROFILE'){
        $info.Environment[$key]=(New-Item -ItemType Directory -Path "$dir/env/$key").FullName
    }
    $info.ArgumentList.Add('--center-preview')
    $info.ArgumentList.Add("--$($Theme.ToLowerInvariant())")
    if($Language -eq 'en'){$info.ArgumentList.Add('--en')}
    Write-Host '[2/2] 正在打开预览窗口…'
    $preparing=$false
    $child=[Diagnostics.Process]::Start($info)
    try {
        $start=$child.StandardError.ReadLineAsync()
        if(!$start.Wait(30000) -or $start.Result -ne 'AURA_CENTER_READY' -or $child.HasExited){
            if(!$child.HasExited){$child.Kill()}
            throw '管理中心未能正常启动。'
        }
        $drain=$child.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        Write-Host "管理中心已就绪（PID $($child.Id)）。仅使用示例数据，不连接账号、不读取选区，也不监听剪贴板。"
        Write-Host 'Ctrl+1 至 Ctrl+5 切换页面。关闭窗口即结束试用，所有示例修改均不保存。'
        $child.WaitForExit()
        $null=$drain.GetAwaiter().GetResult()
        if($child.ExitCode){throw "预览异常退出（$($child.ExitCode)）。"}
    } finally {
        $child.Dispose()
    }
} finally {
    Pop-Location
    foreach($key in $old.Keys){[Environment]::SetEnvironmentVariable($key,$old[$key])}
    if($preparing){Write-Warning '构建或检查未完成，预览尚未启动。'}
    Write-Host "Evidence: $dir"
}
