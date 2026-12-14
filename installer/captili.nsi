; Captili — per-user installer (no admin, no UAC).
;
; Build it with NSIS (https://nsis.sourceforge.io):
;   makensis captili.nsi
; (or just run build.ps1 next to this file.)
;
; Lives in installer/ inside the repo. The .nsi, build.ps1 and branding art are
; tracked; the built Captili-Setup.exe / .minisig / latest.json are git-ignored.
;
; No runtime bootstrapper: the Slint app is a single native exe, so the payload
; is just captili.exe + the ffmpeg sidecar (GIF export). Translations and icons
; are compiled into the binary.

Unicode true
; Without this the installer is bitmap-stretched on high-DPI screens (blurry
; text); the manifest makes Windows render it crisply at the real DPI.
ManifestDPIAware true

!define APP_NAME    "Captili"
!define APP_EXE     "captili.exe"
!define APP_VERSION "0.1.3"
!define PUBLISHER   "Ohgawa"
!define APP_ID      "Captili"
!define UNINST_KEY  "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"

; Source artefacts (the built release), relative to this script's folder —
; makensis resolves !include-style paths against the .nsi, so the repo builds
; from wherever it is checked out instead of one hard-coded drive. build.ps1
; passes absolute paths via -D; these are the defaults for a bare
; `makensis captili.nsi` run from installer/.
!ifndef SRC
  !define SRC    "..\target\release"
!endif
!ifndef ASSETS
  !define ASSETS "..\assets"
!endif
; The installer's own art + the build output live in this folder (installer/).
!ifndef HERE
  !define HERE   "."
!endif
; Optional native ARM64 payload: pass -DSRC_ARM64=<folder with captili.exe
; built for aarch64-pc-windows-msvc>. When given, the setup installs that
; binary on ARM64 Windows and the x64 one everywhere else. Without it the
; installer stays exactly as before (x64 payload only).
!ifdef SRC_ARM64
  !include "x64.nsh"
!endif

Name "${APP_NAME}"
; Absolute so the output always lands in installer/ regardless of makensis' cwd.
OutFile "${HERE}\Captili-Setup.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
InstallDirRegKey HKCU "Software\${APP_ID}" "InstallDir"
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show
BrandingText "Copyright (c) 2026 ${PUBLISHER}"

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_ICON   "${ASSETS}\icon.ico"
!define MUI_UNICON "${ASSETS}\icon.ico"
; Custom chrome — replaces the default blue NSIS background: a header strip on
; the inner pages and a sidebar on the
; Welcome/Finish pages, for both the installer and the uninstaller.
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP        "${HERE}\installer-header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP      "${HERE}\installer-header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP  "${HERE}\installer-sidebar.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${HERE}\installer-sidebar.bmp"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Captili"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

VIProductVersion "0.1.3.0"
VIAddVersionKey "ProductName"     "${APP_NAME}"
VIAddVersionKey "FileVersion"     "${APP_VERSION}"
VIAddVersionKey "ProductVersion"  "${APP_VERSION}"
VIAddVersionKey "CompanyName"     "${PUBLISHER}"
VIAddVersionKey "LegalCopyright"  "Copyright (c) 2026 ${PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} Setup"

; Close a running instance (and its ffmpeg child) so the files aren't locked.
!macro CloseRunning
  nsExec::Exec 'taskkill /IM ${APP_EXE} /F /T'
!macroend

Function .onInit
  ; Re-running over an existing install just updates in place: InstallDirRegKey
  ; resolves $INSTDIR to the current location and the files overwrite (settings
  ; like autostart / "open with" are kept). The modern, friction-free pattern —
  ; uninstall lives in Windows' Add/Remove Programs, where it has a real button.
  !insertmacro CloseRunning
FunctionEnd

Section "Install"
  SetOutPath "$INSTDIR"
  !ifdef SRC_ARM64
    ; One setup for both architectures: the native binary when the OS is
    ; ARM64, the x64 one otherwise (ARM64 Windows also runs the x64 build,
    ; so this is a nicety, never a requirement).
    ${If} ${IsNativeARM64}
      File /oname=${APP_EXE} "${SRC_ARM64}\${APP_EXE}"
    ${Else}
      File "${SRC}\${APP_EXE}"
    ${EndIf}
  !else
    File "${SRC}\${APP_EXE}"
  !endif
  File "${SRC}\ffmpeg.exe"

  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk"    "$INSTDIR\${APP_EXE}"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\${APP_ID}" "InstallDir" "$INSTDIR"

  ; Add/Remove Programs (per-user).
  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayName"     "${APP_NAME}"
  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayVersion"  "${APP_VERSION}"
  WriteRegStr   HKCU "${UNINST_KEY}" "Publisher"       "${PUBLISHER}"
  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayIcon"     "$INSTDIR\${APP_EXE}"
  WriteRegStr   HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr   HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  ; On a silent install (Setup.exe /S) the MUI Finish page's "run" checkbox
  ; never shows, so launch the app ourselves. (The in-app updater no longer runs
  ; the installer — it swaps captili.exe directly — so this only covers a manual /S.)
  IfSilent 0 +2
    Exec '"$INSTDIR\${APP_EXE}"'
SectionEnd

Section "Uninstall"
  !insertmacro CloseRunning

  ; Program files.
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\ffmpeg.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir  "$INSTDIR"

  ; Shortcuts.
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  ; Undo the HKCU integrations the app may have created.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Captili"
  DeleteRegValue HKCU "Software\Classes\.png\OpenWithProgids"  "Captili.Image"
  DeleteRegValue HKCU "Software\Classes\.jpg\OpenWithProgids"  "Captili.Image"
  DeleteRegValue HKCU "Software\Classes\.jpeg\OpenWithProgids" "Captili.Image"
  DeleteRegValue HKCU "Software\Classes\.gif\OpenWithProgids"  "Captili.Image"
  DeleteRegValue HKCU "Software\Classes\.webp\OpenWithProgids" "Captili.Image"
  DeleteRegValue HKCU "Software\Classes\.bmp\OpenWithProgids"  "Captili.Image"
  DeleteRegKey   HKCU "Software\Classes\Captili.Image"

  ; Our own keys. User data (%APPDATA%\Captili: settings + captures) is left intact.
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APP_ID}"
SectionEnd
