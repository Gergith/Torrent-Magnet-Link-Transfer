; The app was called Link Relay before 0.7.0. An existing copy is updated where it
; is, so there aren't two, and Windows' firewall keeps recognizing it.
!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $0 HKCU "${WINDOWSUNINSTKEY}\Link Relay" "UninstallString"
  ${If} $0 != ""
    StrCpy $0 $0 -1 1
    ${GetParent} $0 $0
    ${If} ${FileExists} "$0\${MAINBINARYNAME}.exe"
      StrCpy $1 $INSTDIR
      StrCpy $INSTDIR $0
      SetOutPath $INSTDIR
      ; The new folder was just made. RMDir only removes it if it's empty.
      ${If} $1 != $INSTDIR
        RMDir $1
      ${EndIf}
    ${EndIf}
    ; Only if the new name isn't there yet: Rename doesn't overwrite.
    Rename "$SMPROGRAMS\Link Relay.lnk" "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Delete "$SMPROGRAMS\Link Relay.lnk"
    Rename "$DESKTOP\Link Relay.lnk" "$DESKTOP\${PRODUCTNAME}.lnk"
    Delete "$DESKTOP\Link Relay.lnk"
    ClearErrors
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DeleteRegKey HKCU "${WINDOWSUNINSTKEY}\Link Relay"
  DeleteRegKey HKCU "${MANUKEY}\Link Relay"
!macroend

; Removes what "make default" wrote to the registry (see src/defaults.rs).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ReadRegStr $0 HKCU "Software\Classes\.torrent" ""
    ${If} $0 == "LinkRelay.Torrent"
      DeleteRegValue HKCU "Software\Classes\.torrent" ""
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Classes\magnet\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\link-relay.exe" "%1"'
      DeleteRegKey HKCU "Software\Classes\magnet"
    ${EndIf}
    DeleteRegValue HKCU "Software\Classes\.torrent\OpenWithProgids" "LinkRelay.Torrent"
    DeleteRegValue HKCU "Software\RegisteredApplications" "Torrent Link Relay"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Magnet"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Torrent"
    DeleteRegKey HKCU "Software\LinkRelay"
  ${EndIf}
!macroend
