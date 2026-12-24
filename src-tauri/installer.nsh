; The app was called Link Relay before 0.7.0, with its own folder and program file.
; Installing over it replaces that copy. The app itself moves what it wrote to the
; registry when it starts (see src/renamed.rs and src/defaults.rs).
Var OldFolder

!macro NSIS_HOOK_PREINSTALL
  StrCpy $OldFolder ""
  ReadRegStr $0 HKCU "${WINDOWSUNINSTKEY}\Link Relay" "UninstallString"
  ${If} $0 != ""
    ; It is "folder\uninstall.exe", in quotes.
    StrCpy $0 $0 -1 1
    ${GetParent} $0 $OldFolder
    ${If} ${FileExists} "$OldFolder\link-relay.exe"
      !insertmacro CheckIfAppIsRunning "$OldFolder\link-relay.exe" "Link Relay"
    ${EndIf}
  ${EndIf}
!macroend

!macro RENAME_SHORTCUT folder
  ${If} ${FileExists} "${folder}\Link Relay.lnk"
    Delete "${folder}\Link Relay.lnk"
    CreateShortcut "${folder}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "${folder}\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $OldFolder != ""
    !insertmacro RENAME_SHORTCUT "$SMPROGRAMS"
    !insertmacro RENAME_SHORTCUT "$DESKTOP"
    Delete "$OldFolder\link-relay.exe"
    Delete "$OldFolder\uninstall.exe"
    ; Only removes it if it's empty.
    RMDir "$OldFolder"
    DeleteRegKey HKCU "${WINDOWSUNINSTKEY}\Link Relay"
    DeleteRegKey HKCU "${MANUKEY}\Link Relay"
  ${EndIf}
!macroend

; Removes what "make default" wrote to the registry (see src/defaults.rs).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ReadRegStr $0 HKCU "Software\Classes\.torrent" ""
    ${If} $0 == "LinkRelay.Torrent"
      DeleteRegValue HKCU "Software\Classes\.torrent" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\magnet\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
      DeleteRegKey HKCU "Software\Classes\magnet"
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\.torrent\OpenWithProgids" "LinkRelay.Torrent"
    DeleteRegValue HKCU "Software\RegisteredApplications" "Torrent Link Relay"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Magnet"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Torrent"
    DeleteRegKey HKCU "Software\LinkRelay"
  ${EndIf}
!macroend
