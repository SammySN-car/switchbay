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
    ; Close the UI first so its reconnect loop cannot start another daemon.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ${If} ${Silent}
      !insertmacro SwitchbayShutdown "--force"
    ${Else}
      !insertmacro SwitchbayShutdown ""
      ${If} $0 == 15
        MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Switchbay still has live sessions. Stop them and uninstall?" IDYES +2
        Abort
        !insertmacro SwitchbayShutdown "--force"
      ${EndIf}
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
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\${BUNDLEID}"
    ${If} ${Silent}
      ${un.GetParameters} $1
      ClearErrors
      ${GetOptions} $1 "/PURGE" $2
      ${IfNot} ${Errors}
        RMDir /r "$LOCALAPPDATA\Switchbay"
      ${EndIf}
    ${ElseIf} ${FileExists} "$LOCALAPPDATA\Switchbay\*.*"
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete Switchbay session history, logs and settings?" IDNO +2
      RMDir /r "$LOCALAPPDATA\Switchbay"
    ${EndIf}
    SetErrorLevel 0
  ${EndIf}
!macroend
