; The Tauri template calls POSTUNINSTALL only after the running app has closed.
; Preserve the Run value on /UPDATE. Never create one just because Aura was installed.
!define AURA_RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define AURA_APPROVAL "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define AURA_SERVICE "Aura Translation"

!macro AuraLoginItem action
  Push $0
  Push $1
  Push $2
  Push $3
  ReadRegStr $0 HKCU "${AURA_RUN}" "${AURA_SERVICE}"
  StrCpy $1 $0 1
  ${If} $1 == '"'
    StrLen $1 '\${MAINBINARYNAME}.exe" --login'
    IntOp $1 0 - $1
    StrCpy $2 $0 "" $1
    ${If} $2 == '\${MAINBINARYNAME}.exe" --login'
      ; Reject a different command with the Aura filename in an argument.
      StrCpy $2 1
      StrLen $1 $0
      IntOp $1 $1 - 9
      ${While} $2 < $1
        StrCpy $3 $0 1 $2
        ${IfThen} $3 == '"' ${|} ${Break} ${|}
        IntOp $2 $2 + 1
      ${EndWhile}
      StrCpy $3 $0 -9 1
      System::Call 'shlwapi::PathIsRelativeW(w r3) i.r3'
      ${If} $2 == $1
      ${AndIf} $3 == 0
        !if "${action}" == "repair"
          WriteRegStr HKCU "${AURA_RUN}" "${AURA_SERVICE}" '"$INSTDIR\${MAINBINARYNAME}.exe" --login'
        !else
          StrCpy $AuraOwned 1
        !endif
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro AuraLoginItem "repair"
!macroend

; keyring's Windows target is "<account>.<service>". Match only Aura's
; generic, known provider targets. Do not print names or inspect secret blobs.
!macro AuraDeleteProvider provider
  StrLen $8 ":provider:${provider}.${AURA_SERVICE}"
  IntOp $8 0 - $8
  StrCpy $9 $7 "" $8
  ${If} $7 == "provider:${provider}.${AURA_SERVICE}"
  ${OrIf} $9 == ":provider:${provider}.${AURA_SERVICE}"
    System::Call 'advapi32::CredDeleteW(w r7, i 1, i 0) i.r8'
    ${IfThen} $8 == 0 ${|} StrCpy $R9 1 ${|}
  ${EndIf}
!macroend

!macro AuraDeleteCredentials prefix
  System::Call 'advapi32::CredEnumerateW(w "${prefix}:*", i 0, *i .r1, *p .r2) i.r0 ?e'
  Pop $3
  ${If} $0 != 0
    StrCpy $3 $2
    ${While} $1 > 0
      System::Call '*$3(p .r4)'
      System::Call '*$4(i, i .r5, p .r6)'
      ${If} $5 == 1
        System::Call 'kernel32::lstrlenW(p r6) i.r7'
        ${If} $7 < ${NSIS_MAX_STRLEN}
          System::Call 'kernel32::lstrcpynW(w .r7, p r6, i ${NSIS_MAX_STRLEN}) p'
          !insertmacro AuraDeleteProvider "deepseek"
          !insertmacro AuraDeleteProvider "openrouter"
          !insertmacro AuraDeleteProvider "compatible"
          !insertmacro AuraDeleteProvider "mcp"
        ${EndIf}
      ${EndIf}
      IntOp $3 $3 + ${NSIS_PTR_SIZE}
      IntOp $1 $1 - 1
    ${EndWhile}
    System::Call 'advapi32::CredFree(p r2)'
  ${ElseIf} $3 != 1168 ; ERROR_NOT_FOUND
    StrCpy $R9 1
  ${EndIf}
!macroend

; Tauri's default uninstaller deletes PRODUCTNAME from Run between the two
; hooks, regardless of ownership. Inspect first, without modifying the system
; if the user later cancels the running-app prompt.
!macro NSIS_HOOK_PREUNINSTALL
  Var /GLOBAL AuraOwned
  Var /GLOBAL AuraSavedData
  Var /GLOBAL AuraSavedType
  Var /GLOBAL AuraSavedSize
  StrCpy $AuraOwned 0
  StrCpy $AuraSavedData 0
  ${If} $UpdateMode <> 1
    System::Store S
    System::Call 'advapi32::RegGetValueW(p 0x80000001, w "${AURA_RUN}", w "${AURA_SERVICE}", i 0x1000ffff, *i .r1, p 0, *i .r2) i.r0'
    ${If} $0 == 0
      ${If} $1 == 1 ; REG_SZ
        !insertmacro AuraLoginItem "inspect"
      ${EndIf}
      ${If} $AuraOwned == 0
        ; Keep the original type and bytes, including unexpanded variables.
        System::Alloc $2
        Pop $3
        ${If} $3 != 0
          System::Call 'advapi32::RegGetValueW(p 0x80000001, w "${AURA_RUN}", w "${AURA_SERVICE}", i 0x1000ffff, *i .r1, p r3, *i r2r2) i.r0'
          ${If} $0 == 0
            StrCpy $AuraSavedData $3
            StrCpy $AuraSavedType $1
            StrCpy $AuraSavedSize $2
          ${Else}
            System::Free $3
          ${EndIf}
        ${EndIf}
        ${If} $AuraSavedData == 0
          System::Store L
          Abort "Unable to preserve an unrelated Windows startup item."
        ${EndIf}
      ${EndIf}
    ${ElseIf} $0 != 2 ; ERROR_FILE_NOT_FOUND
    ${AndIf} $0 != 3 ; ERROR_PATH_NOT_FOUND
      System::Store L
      Abort "Unable to inspect Windows startup settings."
    ${EndIf}
    System::Store L
  ${EndIf}
!macroend

!macro AuraFinishLoginCleanup
  System::Store S
  System::Call 'advapi32::RegGetValueW(p 0x80000001, w "${AURA_RUN}", w "${AURA_SERVICE}", i 0x1000ffff, p 0, p 0, p 0) i.r0'
  ${If} $0 == 2
    ${If} $AuraOwned == 1
      DeleteRegValue HKCU "${AURA_APPROVAL}" "${AURA_SERVICE}"
    ${ElseIf} $AuraSavedData != 0
      StrCpy $1 $AuraSavedType
      StrCpy $2 $AuraSavedSize
      StrCpy $3 $AuraSavedData
      System::Call 'advapi32::RegSetKeyValueW(p 0x80000001, w "${AURA_RUN}", w "${AURA_SERVICE}", i r1, p r3, i r2) i.r0'
      ${If} $0 != 0
        SetErrorLevel 1
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ${If} $AuraSavedData != 0
    System::Free $AuraSavedData
    StrCpy $AuraSavedData 0
  ${EndIf}
  System::Store L
  ClearErrors
!macroend

!macro AuraPurgeData
  System::Store S
  StrCpy $R9 0
  !insertmacro AuraDeleteCredentials "profile"
  !insertmacro AuraDeleteCredentials "provider"
  ClearErrors
  ; Only remove Aura-owned files, never recursively delete a user directory.
  Delete "$APPDATA\aura-translation\config.json"
  Delete "$APPDATA\aura-translation\profiles.json"
  Delete "$APPDATA\aura-translation\history.json"
  Delete "$APPDATA\aura-translation\editor-window.json"
  Delete "$APPDATA\aura-translation\editor-draft.json"
  ; Stable Base64URL prefixes of "profile:" and "provider:" (secrets::pending_path).
  Delete "$APPDATA\aura-translation\cHJvZmlsZT*.pending"
  Delete "$APPDATA\aura-translation\cHJvdmlkZXI6*.pending"
  Delete "$APPDATA\aura-translation\config.json.*.tmp"
  Delete "$APPDATA\aura-translation\profiles.json.*.tmp"
  Delete "$APPDATA\aura-translation\history.json.*.tmp"
  Delete "$APPDATA\aura-translation\editor-window.json.*.tmp"
  Delete "$APPDATA\aura-translation\editor-draft.json.*.tmp"
  Delete "$APPDATA\aura-translation\config.json.recovery-*.bak"
  Delete "$APPDATA\aura-translation\profiles.json.recovery-*.bak"
  Delete "$APPDATA\aura-translation\history.json.recovery-*.bak"
  Delete "$LOCALAPPDATA\aura-translation\logs\aura.log"
  Delete "$LOCALAPPDATA\aura-translation\logs\aura.1.log"
  Delete "$LOCALAPPDATA\aura-translation\logs\aura.2.log"
  Delete "$LOCALAPPDATA\aura-translation\updates\aura-update.exe"
  ${If} ${Errors}
  ${OrIf} $R9 == 1
    ${If} $LANGUAGE == ${LANG_SIMPCHINESE}
      MessageBox MB_ICONEXCLAMATION "部分数据或凭据未能删除。请检查 Aura 数据目录和 Windows 凭据管理器。"
    ${Else}
      MessageBox MB_ICONEXCLAMATION "Some data could not be removed. Check the Aura folders and Windows Credential Manager."
    ${EndIf}
  ${EndIf}
  RMDir "$APPDATA\aura-translation"
  RMDir "$LOCALAPPDATA\aura-translation\logs"
  RMDir "$LOCALAPPDATA\aura-translation\updates"
  RMDir "$LOCALAPPDATA\aura-translation"
  System::Store L
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro AuraFinishLoginCleanup
    ${If} $DeleteAppDataCheckboxState = 1
    ${AndIfNot} ${Silent}
      ${If} $LANGUAGE == ${LANG_SIMPCHINESE}
        MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONEXCLAMATION "同时永久删除 Aura 的配置、方案、历史、日志和系统凭据吗？" IDNO aura_keep_data
      ${Else}
        MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONEXCLAMATION "Permanently delete Aura settings, profiles, history, logs and saved credentials too?" IDNO aura_keep_data
      ${EndIf}
      !insertmacro AuraPurgeData
      aura_keep_data:
      ClearErrors
    ${EndIf}
  ${EndIf}
!macroend
