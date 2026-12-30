; CapsLockX NSIS Installer
; Built by CI — do not edit manually

!include "MUI2.nsh"

; ── Metadata ──────────────────────────────────────────────────────────────────
!define PRODUCT_NAME "CapsLockX"
!define PRODUCT_PUBLISHER "snomiao"
!define PRODUCT_WEB_SITE "https://github.com/snolab/CapsLockX"
; VERSION is injected by CI via /DVERSION=...
!ifndef VERSION
  !define VERSION "2.1.2"
!endif

Name "${PRODUCT_NAME} ${VERSION}"
OutFile "CapsLockX-setup-x86_64.exe"
InstallDir "$LOCALAPPDATA\${PRODUCT_NAME}"
InstallDirRegKey HKCU "Software\${PRODUCT_NAME}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

; ── UI ────────────────────────────────────────────────────────────────────────
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; ── Install ───────────────────────────────────────────────────────────────────
Section "Install"
  SetOutPath "$INSTDIR"

  ; Kill running instance
  nsExec::ExecToLog 'taskkill /IM clx.exe /F'

  ; Copy files
  File "clx.exe"
  ; One that runs cannot be replaced, but it can be renamed: a script, or an agent that
  ; listens for CLX+M. The next start of clx deletes it.
  System::Call 'kernel32::GetTickCount() i .r0'
  Rename "$INSTDIR\clx-do.exe" "$INSTDIR\clx-do.exe.old-$0"
  Delete "$INSTDIR\clx-do.exe.old-$0"
  ClearErrors
  File "clx-do.exe"
  ; The Slint prefs/prompt windows are linked into clx.exe (97e5f914).
  ; sherpa-rs runtime DLLs — only present when the `stt` feature is
  ; enabled (currently disabled on Windows because whisper-rs doesn't
  ; compile there). /nonfatal lets the installer build succeed when
  ; the wildcard matches nothing; clx.exe runs as a STT-stub in that
  ; case (Space+V no-op).
  File /nonfatal "*.dll"

  ; Create uninstaller
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Start Menu shortcut
  CreateDirectory "$SMPROGRAMS\${PRODUCT_NAME}"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk" "$INSTDIR\clx.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall.lnk" "$INSTDIR\uninstall.exe"

  ; Add to PATH
  EnVar::AddValue "PATH" "$INSTDIR"

  ; Registry (for Add/Remove Programs)
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "URLInfoAbout" "${PRODUCT_WEB_SITE}"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}" \
    "NoRepair" 1
  WriteRegStr HKCU "Software\${PRODUCT_NAME}" "InstallDir" "$INSTDIR"
SectionEnd

; ── Uninstall ─────────────────────────────────────────────────────────────────
Section "Uninstall"
  ; Kill running instance, and the agents that listen for CLX+M
  nsExec::ExecToLog 'taskkill /IM clx.exe /F'
  nsExec::ExecToLog 'taskkill /IM clx-do.exe /F'
  ; Windows can hold the files for a moment after the program ended.
  Sleep 1000

  ; Remove files
  Delete "$INSTDIR\clx.exe"
  Delete "$INSTDIR\clx-do.exe"
  Delete "$INSTDIR\clx-do.exe.old-*"
  Delete "$INSTDIR\clx-do.old"
  ; what clx writes
  Delete "$LOCALAPPDATA\${PRODUCT_NAME}\clx-ipc"
  Delete "$LOCALAPPDATA\${PRODUCT_NAME}\crash.log"
  ; shipped by installers that predate the single-executable build
  Delete "$INSTDIR\clx-screen-reader.exe"
  Delete "$INSTDIR\clx-prefs-slint.exe"
  Delete "$INSTDIR\clx-prompt-slint.exe"
  Delete "$INSTDIR\clx-prefs-slint.exe"
  Delete "$INSTDIR\clx-prompt-slint.exe"
  Delete "$INSTDIR\*.dll"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  RMDir "$LOCALAPPDATA\${PRODUCT_NAME}"

  ; Remove Start Menu
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\${PRODUCT_NAME}.lnk"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}\Uninstall.lnk"
  RMDir "$SMPROGRAMS\${PRODUCT_NAME}"

  ; Remove from PATH
  EnVar::DeleteValue "PATH" "$INSTDIR"

  ; Remove registry
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_NAME}"
  DeleteRegKey HKCU "Software\${PRODUCT_NAME}"
SectionEnd
