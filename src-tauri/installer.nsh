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
    DeleteRegValue HKCU "Software\RegisteredApplications" "Link Relay"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Magnet"
    DeleteRegKey HKCU "Software\Classes\LinkRelay.Torrent"
    DeleteRegKey HKCU "Software\LinkRelay"
  ${EndIf}
!macroend
