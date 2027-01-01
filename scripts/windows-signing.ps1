#Requires -Version 7.2
# Shared by the production packaging job and the disposable signing regression test.
function Get-AuraSignTool {
    $tool = Get-Command signtool.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($tool) { return $tool.Source }
    $kits = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits/10/bin'
    $sdkTool = Get-ChildItem -Path "$kits/*/x64/signtool.exe" -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (!$sdkTool) { throw 'Install the Windows SDK SignTool.' }
    return $sdkTool.FullName
}

function Expand-AuraInstaller {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$Directory
    )
    $archive = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $tool = if ($archive) { $archive.Source } else { "$env:ProgramFiles\7-Zip\7z.exe" }
    if (!(Test-Path -LiteralPath $tool -PathType Leaf)) { throw 'Install 7-Zip to verify the actual NSIS contents.' }
    $directoryPath = (New-Item -ItemType Directory -Path $Directory).FullName
    # 7-Zip may expose NSIS's uninstaller delta as uninstall.exe.nsis when
    # the outer PE carries a certificate. Do not assume that is a standalone PE.
    & $tool x -y "-o$directoryPath" -- $Installer | Out-Null
    if ($LASTEXITCODE) { throw 'Could not inspect NSIS installer.' }
    return $directoryPath
}

function Expand-AuraSignedPayload {
    param(
        [Parameter(Mandatory)][string]$Installer,
        [Parameter(Mandatory)][string]$Payload,
        [Parameter(Mandatory)][string]$Directory
    )
    $directoryPath = Expand-AuraInstaller -Installer $Installer -Directory $Directory
    $app = Join-Path $directoryPath 'aura-translation.exe'
    if ((Get-FileHash -LiteralPath $app).Hash -ne (Get-FileHash -LiteralPath $Payload).Hash) {
        throw 'The application inside NSIS differs from the signed Scoop payload.'
    }
    Get-Item -LiteralPath $app, (Join-Path $directoryPath 'uninstall.exe')
    Get-ChildItem -LiteralPath (Join-Path $directoryPath '$PLUGINSDIR') -File -Filter '*.dll'
}

function Get-AuraNsisCompiler {
    $tools = (New-Item -ItemType Directory -Force "$PSScriptRoot/../artifacts/tools").FullName
    $zip = "$tools/nsis-3.13.zip"
    if (!(Test-Path -LiteralPath $zip)) {
        Invoke-WebRequest 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip' -OutFile $zip -MaximumRetryCount 2
    }
    if ((Get-FileHash $zip).Hash -ne 'BA63DFFC4410EE89193E1CB5A41989991BD77C61068DA17E3156D136B7B0B3D8') {
        throw 'Unexpected NSIS toolchain digest.'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath $tools -Force
    return "$tools/nsis-3.13/makensis.exe"
}

function New-AuraNsis([string]$Release, [string]$Arch, [string]$Version, [string]$Application) {
    $root = Split-Path $PSScriptRoot
    $app = (Resolve-Path -LiteralPath $Application).Path
    if ($Version -cnotmatch '^\d+\.\d+\.\d+(-rc\.\d+)?$' -or $Arch -cnotin @('x64','arm64') -or
        (Split-Path $app -Leaf) -cne 'aura-translation.exe' -or ($app+$root) -match '[$"\r\n]') {
        throw 'Invalid NSIS input.'
    }
    $compiler = Get-AuraNsisCompiler
    $dir = (New-Item -ItemType Directory -Force "$Release/nsis/$Arch").FullName
    $out = (New-Item -ItemType Directory -Force "$Release/bundle/nsis").FullName
    $template = Get-Content -LiteralPath "$root/native/installer/installer.nsi" -Raw
    $template.Replace('@VERSION@',$Version).Replace('@NUMERIC@',($Version.Split('-')[0]+'.0')).
        Replace('@ARCH@',$Arch).Replace('@ICON@',"$root\src-tauri\icons\icon.ico").
        Replace('@HOOKS@',"$root\src-tauri\installer\hooks.nsh").Replace('@APP@',$app) |
        Set-Content "$dir/installer.nsi" -Encoding utf8BOM
    & $compiler /V2 /WX "$dir\installer.nsi"
    if ($LASTEXITCODE) { throw "NSIS compilation failed for $Arch." }
    Copy-Item "$dir/nsis-output.exe" "$out/Aura Translation_${Version}_${Arch}-setup.exe" -Force
}
