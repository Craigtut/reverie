; A running copy of the desktop executable may own a background terminal.
; Tauri's default Restart Manager macro can force-close it in silent mode.
; Replace that macro for both install and uninstall. Fail the build if the
; template stops providing it, so a CLI upgrade requires review.
!macroundef CheckIfAppIsRunning
!define REVERIE_HOST_PROTOCOL 1

!macro RequireWritablePayload path
  ; OPEN_EXISTING and GENERIC_WRITE with exclusive sharing. Never truncate
  ; or create a file. Only ERROR_FILE_NOT_FOUND is safe for a new payload.
  ; Setup can start just before the old desktop exits. Give its executable,
  ; DLL and helpers a bounded time to release their handles.
  Push $4
  StrCpy $4 30
  ${Do}
    System::Call 'kernel32::CreateFileW(w "${path}", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r0 ?e'
    Pop $1
    ${IfNot} $0 P= -1
    ${OrIf} $1 == 2
    ${OrIf} $4 == 0
      ${ExitDo}
    ${EndIf}
    IntOp $4 $4 - 1
    Sleep 100
  ${Loop}
  Pop $4
  ${If} $0 P= -1
    ${If} $1 != 2
      MessageBox MB_OK|MB_ICONEXCLAMATION "Setup cannot change ${path}. Quit Reverie from the notification area after your sessions finish, then try again. Windows error $1." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
  ${Else}
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
!macroend

!macro CheckIfAppIsRunning executablePath productName
  Push $0
  Push $1
  !insertmacro RequireWritablePayload "${executablePath}"
  !insertmacro RequireWritablePayload "$INSTDIR\ghostty-vt.dll"
  !insertmacro RequireWritablePayload "$INSTDIR\reverie-bridge.exe"
  !insertmacro RequireWritablePayload "$INSTDIR\reverie-bridge-preturn-hook.exe"
  !insertmacro RequireWritablePayload "$INSTDIR\reverie-codex-hook.exe"
  Pop $1
  Pop $0
!macroend

; Detached hosts run from private images. Their agent commands still refer
; to the installed helpers. Preserve that contract for in-place updates.
!macro NSIS_HOOK_PREINSTALL
  Var /GLOBAL RetirePeerRelay
  StrCpy $RetirePeerRelay 0
  Push $2
  Push $3
  ReadRegStr $2 SHCTX "${MANUPRODUCTKEY}" ""
  ReadRegDWORD $3 SHCTX "${UNINSTKEY}" "ReverieHostProtocol"
  ; Only an existing installation of this product owns the old relay.
  ; Check it before writing any payload. Retire it after a successful copy.
  ${If} $2 == "$INSTDIR"
  ${AndIf} $3 != ""
  ${AndIf} ${FileExists} "$INSTDIR\reverie-hosts.lock"
  ${AndIf} ${FileExists} "$INSTDIR\reverie-peer.exe"
    !insertmacro RequireWritablePayload "$INSTDIR\reverie-peer.exe"
    StrCpy $RetirePeerRelay 1
  ${EndIf}
  ${If} $2 != "$INSTDIR"
    ${If} $2 != ""
      !insertmacro RequireWritablePayload "$2\reverie-hosts.lock"
    ${EndIf}
    !insertmacro RequireWritablePayload "$INSTDIR\reverie-hosts.lock"
  ${ElseIf} $3 != ${REVERIE_HOST_PROTOCOL}
    !insertmacro RequireWritablePayload "$INSTDIR\reverie-hosts.lock"
  ${EndIf}
  Pop $3
  Pop $2
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $RetirePeerRelay == 1
    ClearErrors
    Delete "$INSTDIR\reverie-peer.exe"
    ${If} ${Errors}
      SetErrorLevel 2
      Abort "Setup could not remove the old device relay."
    ${EndIf}
  ${EndIf}
  ; Never reopen the marker for writing when a compatible host holds it.
  ClearErrors
  ${IfNot} ${FileExists} "$INSTDIR\reverie-hosts.lock"
    FileOpen $0 "$INSTDIR\reverie-hosts.lock" w
    ${IfNot} ${Errors}
      FileClose $0
    ${Else}
      Abort "Setup could not create the session host lock."
    ${EndIf}
  ${EndIf}
  WriteRegDWORD SHCTX "${UNINSTKEY}" "ReverieHostProtocol" ${REVERIE_HOST_PROTOCOL}
  ${If} ${Errors}
    Abort "Setup could not record the session host version."
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro RequireWritablePayload "$INSTDIR\reverie-hosts.lock"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  Delete "$INSTDIR\reverie-hosts.lock"
  RMDir "$INSTDIR"
!macroend
