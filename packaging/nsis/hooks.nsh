!macro NSIS_HOOK_PREINSTALL
  ; Correct Tauri's current-user default when an install path has not been supplied.
  ${If} $INSTDIR == "$LOCALAPPDATA\Switchbay"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Switchbay"
  ${EndIf}
!macroend

!include "${__FILEDIR__}\uninstall.nsh"
