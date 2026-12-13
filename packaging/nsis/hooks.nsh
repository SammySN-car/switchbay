!macro NSIS_HOOK_PREINSTALL
  ; Correct Tauri's current-user default when an install path has not been supplied.
  ${If} $INSTDIR == "$LOCALAPPDATA\Switchbay"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\Switchbay"
  ${EndIf}
  ; Tauri's Install section already ran `SetOutPath $INSTDIR` before this hook, and the main
  ; binary and the payload are written relative to the output path. Move it with $INSTDIR, or
  ; Switchbay.exe lands in the data folder %LOCALAPPDATA%\Switchbay (VT-16 finding, 2026-12-13).
  SetOutPath $INSTDIR
!macroend

!include "${__FILEDIR__}\uninstall.nsh"
