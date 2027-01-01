#Requires -Version 7.2
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Test','Manual','Measure')][string]$Step)
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$false
$native=Split-Path $PSScriptRoot
$root=Split-Path $native
$dir=(New-Item -ItemType Directory -Path "$root/artifacts/rune-stage3/$Step-$([DateTime]::UtcNow.ToString('yyyyMMdd-HHmmssfff'))-$PID").FullName
$target='x86_64-pc-windows-msvc'
$old=@{}
$preparing=$Step -eq 'Manual'
foreach($k in 'PATH','LIB','INCLUDE','CARGO_PROFILE_DEV_DEBUG','CARGO_BUILD_JOBS','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','RUSTFLAGS'){
    $old[$k]=[Environment]::GetEnvironmentVariable($k)
}
Push-Location $native
try {
    if(Test-Path "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"){& "$root/artifacts/sdk/Use-AuraWindowsToolchain.ps1"}
    $env:CARGO_TARGET_DIR=$env:CARGO_ENCODED_RUSTFLAGS=$env:RUSTFLAGS=$null
    $app=@('--locked','--target',$target,'-p','aura-desktop')
    if($Step -eq 'Test'){
        cargo +1.99.1 test @app 2>&1 | Tee-Object "$dir/native.log"
        if($LASTEXITCODE -or !(Select-String "$dir/native.log" -Pattern 'editor::tests::.* \.\.\. ok')){throw 'Native editor tests failed'}
        Set-Location "$root/src-tauri"
        cargo +stable test --locked --workspace 2>&1 | Tee-Object "$dir/legacy.log" | Select-String -CaseSensitive 'test result:|FAILED|error\[|^error:'
        if($LASTEXITCODE){throw 'Runtime regression failed'}
        $baseline="$root/artifacts/rune-stage1/legacy-02.log"
        if(Test-Path $baseline){
            node "$PSScriptRoot/stage2-coverage.mjs" $baseline $dir legacy.log
            if($LASTEXITCODE){throw 'Missing legacy tests'}
        }
        return
    }
    Write-Host '[1/2] 正在构建双语编辑窗口，Release 链接可能需要几分钟。'
    cargo +1.99.1 build --release @app 2>&1 | Tee-Object "$dir/build.log" | ForEach-Object {Write-Host "$_"}
    if($LASTEXITCODE){throw 'Editor build failed'}
    $exe="$dir/aura-desktop.exe"
    Copy-Item "target/$target/release/aura-desktop.exe" $exe
    $dll=& dumpbin.exe /nologo /dependents $exe
    if($LASTEXITCODE -or !$dll -or ($dll -match '(VCRUNTIME\d+|WebView2Loader).*\.dll')){throw 'Unexpected runtime dependency'}
    $dll | Set-Content "$dir/dependents.txt"
    Write-Host '[2/2] 启动本机回环服务和 Rune 编辑窗口…'
    if($Step -eq 'Manual'){
        $preparing=$false
        node "$PSScriptRoot/stage2-run.mjs" $exe $dir editor
        if($LASTEXITCODE){throw 'Editor trial failed'}
        Write-Host '编辑器已退出，本机回环服务已停止。'
    }else{
        Write-Host '测量期间合成样例窗口将临时置顶约 11 秒。请勿操作该窗口。'
        & "$PSScriptRoot/stage3-counters.ps1" -Directory $dir
    }
} finally {
    Pop-Location
    foreach($k in $old.Keys){[Environment]::SetEnvironmentVariable($k,$old[$k])}
    if($preparing){Write-Warning '构建或检查未完成，编辑窗口尚未启动。请重新运行并等待就绪提示。'}
    Write-Host "Evidence: $dir"
}
