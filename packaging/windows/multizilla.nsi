; Installer for MultiZilla on Windows (NSIS 3).
;
; Build the program first, then this script:
;     pyinstaller --noconfirm packaging/multizilla.spec
;     makensis /DVERSION=0.3 packaging/windows/multizilla.nsi
;
; Result: dist/MultiZilla-<version>-setup.exe
; Installs per user (no admin rights needed) in %LOCALAPPDATA%\Programs\MultiZilla.
; Settings and session are kept separately in %APPDATA%\MultiZilla and survive an update.
; The installer speaks English, or Dutch on a Dutch Windows (NSIS picks the system language).

Unicode true
SetCompressor /SOLID lzma

!ifndef VERSION
  !define VERSION "0.3"
!endif
!define APPNAME   "MultiZilla"
!define PUBLISHER "Geoffrey De Belie"
!define ROOT      "${__FILEDIR__}\..\.."
!define SRC       "${ROOT}\dist\MultiZilla"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}"

Name "${APPNAME} ${VERSION}"
OutFile "${ROOT}\dist\${APPNAME}-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\${APPNAME}"
InstallDirRegKey HKCU "Software\${APPNAME}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APPNAME} ${VERSION}"

!ifndef VIVERSION
  !define VIVERSION "${VERSION}.0.0"   ; must be four numbers, e.g. 0.3.0.0
!endif
VIProductVersion "${VIVERSION}"
VIAddVersionKey /LANG=1033 "ProductName"     "${APPNAME}"
VIAddVersionKey /LANG=1033 "FileDescription" "${APPNAME} setup"
VIAddVersionKey /LANG=1033 "CompanyName"     "${PUBLISHER}"
VIAddVersionKey /LANG=1033 "LegalCopyright"  "GNU GPL v3 or later"
VIAddVersionKey /LANG=1033 "FileVersion"     "${VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion"  "${VERSION}"

!include "MUI2.nsh"

!define MUI_ICON   "${ROOT}\multizilla\multizilla.ico"
!define MUI_UNICON "${ROOT}\multizilla\multizilla.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\MultiZilla.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(RunNow)"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${ROOT}\COPYING"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

; the first language is the default; Dutch on a Dutch Windows
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Dutch"

LangString RunNow      ${LANG_ENGLISH} "Start MultiZilla now"
LangString RunNow      ${LANG_DUTCH}   "MultiZilla nu starten"
LangString DesktopLink ${LANG_ENGLISH} "Shortcut on the desktop"
LangString DesktopLink ${LANG_DUTCH}   "Snelkoppeling op het bureaublad"
LangString RemoveData  ${LANG_ENGLISH} "Also remove settings, login (session) and cache"
LangString RemoveData  ${LANG_DUTCH}   "Ook instellingen, aanmelding (sessie) en cache wissen"


Section "MultiZilla" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  ; remove the files of a previous version, so no old libraries are left behind
  RMDir /r "$INSTDIR\_internal"
  File /r "${SRC}\*.*"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APPNAME}.lnk" "$INSTDIR\MultiZilla.exe"

  WriteRegStr HKCU "Software\${APPNAME}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName"     "${APPNAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion"  "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher"       "${PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout"    "https://itsafeature.org"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon"     "$INSTDIR\MultiZilla.exe"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  SectionGetSize ${SecMain} $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" $0
SectionEnd

Section "$(DesktopLink)" SecDesktop
  CreateShortcut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\MultiZilla.exe"
SectionEnd


Section "un.MultiZilla" UnSecMain
  SectionIn RO
  Delete "$SMPROGRAMS\${APPNAME}.lnk"
  Delete "$DESKTOP\${APPNAME}.lnk"
  ; only our own files: not the whole folder blindly, in case someone chose a shared folder
  Delete "$INSTDIR\MultiZilla.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\_internal"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APPNAME}"
SectionEnd

; Off by default: whoever reinstalls MultiZilla later is then still logged in.
Section /o "un.$(RemoveData)" UnSecData
  RMDir /r "$APPDATA\${APPNAME}"
  RMDir /r "$LOCALAPPDATA\${APPNAME}"
SectionEnd
