#Requires -Version 7.2
# Exercise the installed NSIS hooks in a disposable per-user namespace.
[CmdletBinding()]
param([string]$Compiler)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/windows-signing.ps1"
if (!$Compiler) { $Compiler = Get-AuraNsisCompiler }
$id = [guid]::NewGuid().ToString('N')
$base = "Software\AuraInstallerTest-$id"
$service = "AuraFixture-$id"
$hooks = Get-Content -LiteralPath "$PSScriptRoot/../src-tauri/installer/hooks.nsh" -Raw
$hooks = $hooks.Replace('Software\Microsoft\Windows\CurrentVersion', $base).Replace('Aura Translation', $service).
    Replace('$APPDATA\aura-translation', '$INSTDIR\data').Replace('$LOCALAPPDATA\aura-translation', '$INSTDIR\local').
    Replace('AuraDeleteCredentials "profile"', ('AuraDeleteCredentials "profile:' + $id + '"')).
    Replace('AuraDeleteCredentials "provider"', ('AuraDeleteCredentials "provider:' + $id + '"'))
if ($hooks -match 'Software\\Microsoft|\$(LOCAL)?APPDATA|Aura Translation|AuraDeleteCredentials "(provider|profile)"') {
    throw 'The hook fixture is not isolated.'
}
# Session-only, empty credentials. No existing target names are queried.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AuraTestCredential {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Credential {
        public uint flags, type;
        public string target, comment;
        public long time;
        public uint size;
        public IntPtr blob;
        public uint persist, count;
        public IntPtr attributes;
        public string alias, user;
    }
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool CredWriteW(ref Credential value, uint flags);
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool CredReadW(string name, uint type, uint flags, out IntPtr value);
    [DllImport("advapi32.dll")] static extern void CredFree(IntPtr p);
    [DllImport("advapi32.dll", CharSet=CharSet.Unicode)]
    public static extern bool CredDeleteW(string name, uint type, uint flags);
    public static void Add(string name) {
        var c = new Credential { type=1, target=name, user="fixture", persist=1 };
        if(!CredWriteW(ref c,0)) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }
    public static bool Exists(string name) {
        IntPtr p;
        if(CredReadW(name,1,0,out p)) { CredFree(p); return true; }
        var error=Marshal.GetLastWin32Error();
        if(error!=1168) throw new System.ComponentModel.Win32Exception(error);
        return false;
    }
}
'@
$owned = @("profile:${id}:provider:mcp.$service", "profile:${id}:provider:deepseek.$service")
$other = @("profile:${id}:provider:other.$service", "profile:${id}:provider:deepseek.other-$id")
$dir = (New-Item -ItemType Directory -Path "$env:TEMP\AuraInstallerTest-$id").FullName
# Turn a cleanup warning into a test failure instead of an interactive MessageBox.
$hooks = $hooks -replace '(?m)^\s*MessageBox MB_ICONEXCLAMATION .+$', "        SetErrorLevel 21`n        Quit"
$hooks | Set-Content -LiteralPath "$dir/hooks.nsh" -Encoding utf8BOM
# The template unconditionally deletes the Run value before calling POSTUNINSTALL.
@'
Unicode true
RequestExecutionLevel user
SilentInstall silent
Name "Installer test"
OutFile "verify.exe"
!include LogicLib.nsh
!include FileFunc.nsh
!define LANG_SIMPCHINESE 2052
!define MAINBINARYNAME "aura-translation"
Var UpdateMode
Var DeleteAppDataCheckboxState
!include hooks.nsh
!macro CheckValue expected code
  ReadRegStr $R1 HKCU "${AURA_RUN}" "${AURA_SERVICE}"
  ${If} $R1 != '${expected}'
    SetErrorLevel ${code}
    Quit
  ${EndIf}
!macroend
Function SimulateUninstall
  !ifmacrodef NSIS_HOOK_PREUNINSTALL
    !insertmacro NSIS_HOOK_PREUNINSTALL
  !endif
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${AURA_RUN}" "${AURA_SERVICE}"
  ${EndIf}
  !insertmacro NSIS_HOOK_POSTUNINSTALL
FunctionEnd
Section
  StrCpy $INSTDIR "$EXEDIR"
  ${GetParameters} $0
  ${If} $0 == "/purge-fixture"
    !insertmacro AuraPurgeData
    SetErrorLevel 0
    Quit
  ${EndIf}
  !insertmacro NSIS_HOOK_POSTINSTALL
  !insertmacro CheckValue "" 11
  WriteRegStr HKCU "${AURA_RUN}" "${AURA_SERVICE}" '"C:\Old App\aura-translation.exe" --login'
  WriteRegBin HKCU "${AURA_APPROVAL}" "${AURA_SERVICE}" 030000000000000000000000
  !insertmacro NSIS_HOOK_POSTINSTALL
  !insertmacro CheckValue '"$INSTDIR\aura-translation.exe" --login' 12
  StrCpy $UpdateMode 1
  StrCpy $DeleteAppDataCheckboxState 1
  Call SimulateUninstall
  !insertmacro CheckValue '"$INSTDIR\aura-translation.exe" --login' 13
  StrCpy $UpdateMode 0
  Call SimulateUninstall
  !insertmacro CheckValue "" 14
  EnumRegValue $R1 HKCU "${AURA_APPROVAL}" 0
  ${If} $R1 != ""
    SetErrorLevel 15
    Quit
  ${EndIf}
  WriteRegStr HKCU "${AURA_RUN}" "${AURA_SERVICE}" '"C:\Other.exe" "C:\aura-translation.exe" --login'
  !insertmacro NSIS_HOOK_POSTINSTALL
  !insertmacro CheckValue '"C:\Other.exe" "C:\aura-translation.exe" --login' 16
  Call SimulateUninstall
  !insertmacro CheckValue '"C:\Other.exe" "C:\aura-translation.exe" --login' 17
  WriteRegBin HKCU "${AURA_RUN}" "${AURA_SERVICE}" ABCD0102
  Call SimulateUninstall
  SetErrorLevel 0
SectionEnd
'@ | Set-Content -LiteralPath "$dir/verify.nsi" -Encoding utf8BOM
try {
    New-Item -ItemType Directory -Path "$dir/data" | Out-Null
    Set-Content -LiteralPath "$dir/data/config.json" -Value '{}'
    $backups = @('config.json.recovery-1-0.bak', 'profiles.json.recovery-2-1.bak', 'history.json.recovery-3-0.bak')
    $editor = @('editor-draft.json', 'editor-draft.json.123.4.tmp', 'editor-window.json', 'editor-window.json.123.5.tmp')
    foreach ($file in $backups + $editor + 'other.bak' + 'other.json.123.4.tmp') { Set-Content -LiteralPath "$dir/data/$file" -Value 'test' }
    Set-Content -LiteralPath "$dir/data/unrelated.json" -Value '{}'
    Set-Content -LiteralPath "$dir/data/unrelated.pending" -Value 'other task'
    $markers = @("profile:${id}:provider:mcp", 'provider:compatible') | ForEach-Object {
        $bytes = [Text.Encoding]::UTF8.GetBytes($_)
        [Convert]::ToBase64String($bytes).TrimEnd('=').Replace('+','-').Replace('/','_') + '.pending'
    }
    foreach ($marker in $markers) { Set-Content -LiteralPath "$dir/data/$marker" -Value '' }
    foreach ($name in $owned + $other) { [AuraTestCredential]::Add($name) }
    & $Compiler /V2 /WX "$dir/verify.nsi"
    if ($LASTEXITCODE) { throw 'NSIS test failed to compile.' }
    $p = Start-Process -FilePath "$dir/verify.exe" -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode) { throw "Unexpected installer behavior, checkpoint $($p.ExitCode)." }
    $raw = [Microsoft.Win32.Registry]::GetValue("HKEY_CURRENT_USER\$base\Run", $service, $null)
    if (($raw -join ',') -ne '171,205,1,2') { throw 'An unrelated binary Run value changed.' }
    if (!(Test-Path -LiteralPath "$dir/data/config.json")) { throw 'Silent uninstall deleted user data.' }
    foreach ($file in $backups + $editor) {
        if (!(Test-Path -LiteralPath "$dir/data/$file")) { throw "Silent uninstall deleted $file." }
    }
    foreach ($name in $owned + $other) {
        if (![AuraTestCredential]::Exists($name)) { throw 'Silent uninstall removed a credential.' }
    }
    $p = Start-Process -FilePath "$dir/verify.exe" -ArgumentList '/purge-fixture' -WindowStyle Hidden -Wait -PassThru
    if ($p.ExitCode -or (Test-Path -LiteralPath "$dir/data/config.json") -or !(Test-Path -LiteralPath "$dir/data/unrelated.json")) {
        throw 'Unexpected data cleanup scope.'
    }
    if (!(Test-Path -LiteralPath "$dir/data/unrelated.pending")) { throw 'Unrelated pending file removed.' }
    if (!(Test-Path -LiteralPath "$dir/data/other.bak")) { throw 'Unrelated backup removed.' }
    if (!(Test-Path -LiteralPath "$dir/data/other.json.123.4.tmp")) { throw 'Unrelated temporary file removed.' }
    foreach ($file in $backups + $editor) {
        if (Test-Path -LiteralPath "$dir/data/$file") { throw "Aura file $file was left behind." }
    }
    foreach ($marker in $markers) {
        if (Test-Path -LiteralPath "$dir/data/$marker") { throw 'Aura credential marker was left behind.' }
    }
    foreach ($name in $owned + $other) {
        if ([AuraTestCredential]::Exists($name) -ne ($name -in $other)) { throw 'Unexpected credential cleanup scope.' }
    }
    Write-Output 'PASS selective removal of app files and Credential Manager targets.'
    Write-Output 'PASS NSIS fresh install, relocation, update, silent removal, approval and unrelated registry values.'
} finally {
    foreach ($name in $owned + $other) { [void][AuraTestCredential]::CredDeleteW($name, 1, 0) }
    if ($base -match '^Software\\AuraInstallerTest-[0-9a-f]{32}$') {
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($base, $false)
    }
    if ((Resolve-Path -LiteralPath $dir).Path -eq (Join-Path ([IO.Path]::GetFullPath($env:TEMP)) "AuraInstallerTest-$id")) {
        Remove-Item -LiteralPath $dir -Recurse -Force
    }
}
