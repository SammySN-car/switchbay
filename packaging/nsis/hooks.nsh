!macro NSIS_HOOK_PREINSTALL
  ; Correct Tauri's current-user default when an install path has not been supplied.
  ${If} $INSTDIR == "$LOCALAPPDATA\Switchbay"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Switchbay"
  ${EndIf}
!macroend

!macro SwitchbayShutdown ARGS
  StrCpy $0 1
  ClearErrors
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --shutdown-daemon ${ARGS}' $0
  ${If} ${Errors}
    StrCpy $0 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; NSIS removes the old UI during an updater install. Its daemon stays alive.
  ${If} $UpdateMode != 1
    !insertmacro SwitchbayShutdown ""
    ${If} $0 == 15
      ${If} ${Silent}
        SetErrorLevel 1
        Abort
      ${EndIf}
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Switchbay still has live sessions. Stop them and uninstall?" IDYES +2
      Abort
      !insertmacro SwitchbayShutdown "--force"
    ${EndIf}
    ${If} $0 != 0
      ${IfNot} ${Silent}
        MessageBox MB_OK|MB_ICONEXCLAMATION "Switchbay could not stop its daemon. Close it and try again."
      ${EndIf}
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode != 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "SwitchbayDaemon"
    ${IfNot} ${Silent}
    ${AndIf} ${FileExists} "$LOCALAPPDATA\Switchbay\*.*"
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete Switchbay session history, logs and settings?" IDNO +2
      RMDir /r "$LOCALAPPDATA\Switchbay"
    ${EndIf}
  ${EndIf}
!macroend
