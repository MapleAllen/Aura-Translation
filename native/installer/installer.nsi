; Per-user installation. /P /UPDATE and /S /UPDATE are also used by older clients.
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "WordFunc.nsh"
!include "@HOOKS@"
!define PRODUCTNAME "Aura Translation"
!define MANUFACTURER "aura"
!define MAINBINARYNAME "aura-translation"
!define MAINBINARYSRCPATH "@APP@"
!define VERSION "@VERSION@"
!define VERSIONWITHBUILD "@NUMERIC@"
!define OUTFILE "nsis-output.exe"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define PRODUCTKEY "Software\${MANUFACTURER}\${PRODUCTNAME}"
Name "${PRODUCTNAME}"
OutFile "${OUTFILE}"
Icon "@ICON@"
InstallDir "$LOCALAPPDATA\${PRODUCTNAME}"
InstallDirRegKey HKCU "${PRODUCTKEY}" ""
VIProductVersion "${VERSIONWITHBUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME} Setup (@ARCH@)"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Aura Translation"
Var UpdateMode
Var Passive
Var DeleteAppDataCheckboxState
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAINBINARYNAME}.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
LangString Older ${LANG_ENGLISH} "A newer version of Aura Translation is installed."
LangString Older ${LANG_SIMPCHINESE} "已安装更高版本的 Aura Translation。"
LangString Busy ${LANG_ENGLISH} "Exit Aura Translation from the tray and try again."
LangString Busy ${LANG_SIMPCHINESE} "请先从托盘退出 Aura Translation，然后重试。"

Function SkipPassive
  ${IfThen} $Passive == 1 ${|} Abort ${|}
FunctionEnd

Function .onInit
  SetRegView 64
  SetShellVarContext current
  StrCpy $UpdateMode 0
  StrCpy $Passive 0
  ${GetParameters} $R0
  ${GetOptions} $R0 "/UPDATE" $0
  ${IfNotThen} ${Errors} ${|} StrCpy $UpdateMode 1 ${|}
  ClearErrors
  ${GetOptions} $R0 "/P" $0
  ${IfNot} ${Errors}
    StrCpy $Passive 1
    SetAutoClose true
  ${EndIf}
  ClearErrors
  ReadRegStr $0 HKCU "${UNINSTKEY}" "DisplayVersion"
  ${If} $0 != ""
    ; Compare numeric components, then RC sequence. Stable follows every RC.
    ${WordFind} "$0" "-rc." "+1" $1
    ${WordFind} "${VERSION}" "-rc." "+1" $2
    ${VersionCompare} "$1" "$2" $3
    ${If} $3 == 1
      Goto older
    ${ElseIf} $3 == 0
      ${If} $2 != "${VERSION}"
        ${IfThen} $1 == $0 ${|} Goto older ${|}
        ${WordFind} "$0" "-rc." "+2" $1
        ${WordFind} "${VERSION}" "-rc." "+2" $2
        ${IfThen} $1 > $2 ${|} Goto older ${|}
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Return
  older:
    MessageBox MB_OK|MB_ICONSTOP "$(Older)" /SD IDOK
    SetErrorLevel 2
    Abort
FunctionEnd

; $2 is an installation directory. Never terminate running processes.
Function WaitForExit
  StrCpy $0 80
  wait:
    IfFileExists "$2\${MAINBINARYNAME}.exe" 0 ready
    ClearErrors
    FileOpen $1 "$2\${MAINBINARYNAME}.exe" a
    ${If} ${Errors}
      IntOp $0 $0 - 1
      ${If} $0 <= 0
        MessageBox MB_OK|MB_ICONSTOP "$(Busy)" /SD IDOK
        SetErrorLevel 3
        Abort
      ${EndIf}
      Sleep 125
      Goto wait
    ${EndIf}
    FileClose $1
  ready:
FunctionEnd

Section Install
  ; 0.4.0 predates the session mutex. A new destination still shares its data.
  ReadRegStr $2 HKCU "${PRODUCTKEY}" ""
  ${If} $2 != ""
  ${AndIf} $2 != $INSTDIR
    Call WaitForExit
  ${EndIf}
  StrCpy $2 $INSTDIR
  Call WaitForExit
  SetOutPath "$INSTDIR"
  ClearErrors
  File "${MAINBINARYSRCPATH}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${PRODUCTKEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${If} ${Errors}
    SetErrorLevel 4
    Abort
  ${EndIf}
  !insertmacro NSIS_HOOK_POSTINSTALL
  ${GetOptions} $CMDLINE "/NS" $0
  ${If} ${Errors}
    ${If} $UpdateMode != 1
      CreateShortCut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      CreateShortCut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    ${EndIf}
  ${EndIf}
SectionEnd

Function .onInstSuccess
  ${If} $UpdateMode == 1
    ${GetOptions} $CMDLINE "/R" $0
    ${IfNot} ${Errors}
      ${GetOptions} $CMDLINE "/ARGS" $0
      ${If} $0 != "--login"
      ${AndIf} $0 != "--translate"
        StrCpy $0 "--settings"
      ${EndIf}
      Exec '"$INSTDIR\${MAINBINARYNAME}.exe" $0'
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext current
  StrCpy $UpdateMode 0
  ${GetOptions} $CMDLINE "/UPDATE" $0
  ${IfNotThen} ${Errors} ${|} StrCpy $UpdateMode 1 ${|}
  ClearErrors
FunctionEnd

Section Uninstall
  ReadRegStr $0 HKCU "${PRODUCTKEY}" ""
  ${If} $0 != $INSTDIR
    SetErrorLevel 5
    Abort
  ${EndIf}
  !insertmacro NSIS_HOOK_PREUNINSTALL
  ClearErrors
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "$(Busy)" /SD IDOK
    SetErrorLevel 3
    Abort
  ${EndIf}
  ${If} $UpdateMode != 1
    ${IfThen} $AuraOwned == 1 ${|} DeleteRegValue HKCU "${AURA_RUN}" "${AURA_SERVICE}" ${|}
    Delete "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Delete "$DESKTOP\${PRODUCTNAME}.lnk"
    DeleteRegKey HKCU "${PRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "Software\${MANUFACTURER}"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTKEY}"
  StrCpy $DeleteAppDataCheckboxState 1
  !insertmacro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
