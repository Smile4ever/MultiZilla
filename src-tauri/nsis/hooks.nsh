; MultiZilla's additions to Tauri's NSIS installer (tauri.conf.json:
; bundle.windows.nsis.installerHooks).
;
; irc:// and ircs:// links: the installer asks once whether MultiZilla should open them
; (not in a silent install). The answer is kept in HKCU\Software\MultiZilla, so an update
; doesn't ask again; Preferences > Networks & accounts > IRC switches it later
; (src-tauri/src/links.rs writes the same keys).

!macro MZ_REGISTER_SCHEME SCHEME
  WriteRegStr HKCU "Software\Classes\${SCHEME}" "" "URL:IRC Protocol"
  WriteRegStr HKCU "Software\Classes\${SCHEME}" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\${SCHEME}\DefaultIcon" "" '"$INSTDIR\multizilla.exe",0'
  WriteRegStr HKCU "Software\Classes\${SCHEME}\shell\open\command" "" '"$INSTDIR\multizilla.exe" "%1"'
!macroend

; only when the link goes to this MultiZilla: another IRC program's registration stays
!macro MZ_UNREGISTER_SCHEME SCHEME
  ReadRegStr $R0 HKCU "Software\Classes\${SCHEME}\shell\open\command" ""
  StrCmp $R0 '"$INSTDIR\multizilla.exe" "%1"' 0 +2
  DeleteRegKey HKCU "Software\Classes\${SCHEME}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  IfSilent mz_links_done
  ReadRegStr $R0 HKCU "Software\MultiZilla" "IrcLinksAsked"
  StrCmp $R0 "1" mz_links_done
  WriteRegStr HKCU "Software\MultiZilla" "IrcLinksAsked" "1"
  MessageBox MB_YESNO|MB_ICONQUESTION "Open irc:// and ircs:// links (IRC channels on web pages) with MultiZilla?$\r$\n$\r$\nYou can change this later in Preferences > Networks & accounts > IRC." /SD IDNO IDNO mz_links_done
  !insertmacro MZ_REGISTER_SCHEME "irc"
  !insertmacro MZ_REGISTER_SCHEME "ircs"
  mz_links_done:
!macroend

; not when an update runs the old uninstaller first (/UPDATE): the links stay
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro MZ_UNREGISTER_SCHEME "irc"
    !insertmacro MZ_UNREGISTER_SCHEME "ircs"
    DeleteRegValue HKCU "Software\MultiZilla" "IrcLinksAsked"
    ; starting at sign-in (src-tauri/src/autostart.rs): only this copy's entry
    ReadRegStr $R0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MultiZilla"
    StrCmp $R0 '"$INSTDIR\multizilla.exe" --autostart' 0 +2
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MultiZilla"
    DeleteRegKey /ifempty HKCU "Software\MultiZilla"
  ${EndIf}
!macroend
