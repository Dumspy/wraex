; Wraex's Windows installer: an assisted (not one-click) per-user NSIS 3 setup of one
; packaged release directory (`tools/package/package.py --installer`, which is what
; `.github/workflows/release.yml` runs on its Linux runner):
;
;     makensis -DVERSION=0.1.0 \
;              -DSTAGE_DIR=dist/wraex-0.1.0-x86_64-pc-windows-msvc \
;              -DICON_FILE=/tmp/wraex.ico \
;              -DOUT_FILE=dist/wraex-0.1.0-x86_64-pc-windows-msvc-setup.exe \
;              tools/package/installer.nsi
;
; `-D` (not `/D`) because makensis on POSIX reads `/` as a path; values may contain
; spaces, but must not be quoted (NSIS keeps the quotes as characters).
;
; It matches upstream's electron-builder setup (`ref/apt/main/electron-builder.yml`:
; `nsis: {oneClick: false, allowToChangeInstallationDirectory: true}`):
;
; * assisted: welcome, install directory, components, progress, finish, with the
;   directory page enabled and the app offered to be started afterwards;
; * per-user, like electron-builder's default `perMachine: false`: the default is
;   `%LOCALAPPDATA%\Programs\Wraex`, no elevation (`RequestExecutionLevel user`), and
;   the Start menu and desktop entries are the current user's;
; * the packaged directory is installed under `app-<version>\`: `wraex_core::assets`
;   looks for `assets/` next to the executable, so the app's `wraex.exe`, `assets/`
;   and `licences/` stay siblings inside that directory. The launcher from the package
;   (`wraex-launcher.exe`) becomes `$INSTDIR\wraex.exe`, and that is what the shortcuts,
;   the finish page and later updates run;
; * uninstalling removes the program files but not the user's settings and log in
;   `%APPDATA%\Wraex` (config.json, wraex.log), so a reinstall keeps them.
;
; This setup is only the *first* install: shortcuts, Add/Remove Programs and the
; launcher. Updates arrive as the release zip, which the launcher unpacks itself into a
; new `app-<version>\` and starts from there; a newer setup is not the update path and
; would only compete with the launcher for the install root. The fixed layout is:
;
;     wraex.exe                 the launcher (staged as wraex-launcher.exe)
;     app-<version>\wraex.exe   the app, beside app-<version>\assets\ and \licences\
;     wraex.ico                 shortcut and Add/Remove Programs icon
;     Uninstall.exe
;
; At runtime the launcher adds entries this setup never writes, so the uninstaller also
; sweeps `app-*`: an `app-<version>.partial\` while it unpacks, an `app-<version>.failed`
; marker when an unpack fails, and older `app-<version>\` directories. It deletes
; `wraex.exe.old` too, which is the previous launcher image after a self-update.
;
; `InstallDirRegKey` below: re-running the setup, or a scripted `/S` run, reinstalls over
; the previous directory instead of the default, because the installer starts from the
; `InstallLocation` value of its own Add/Remove Programs entry before the (unshown)
; directory page. An explicit `/D=<dir>` still wins over the registry. It also keeps a
; repair run from scattering a second copy next to the launcher's install root.
;
; The desktop-shortcut choice is remembered in `HKCU\Software\Wraex`, because a silent
; run has no components page to ask again; an absent value is a first install.

Unicode true
; electron-builder's NSIS target compresses the same way.
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "Sections.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!ifndef STAGE_DIR
  !error "pass -DSTAGE_DIR=<dist/wraex-<version>-<target>> (tools/package/package.py --installer does)"
!endif
!ifndef VERSION
  !error "pass -DVERSION=<version>"
!endif
!ifndef ICON_FILE
  !error "pass -DICON_FILE=<multi-size .ico> (tools/package/package.py --installer converts assets/poe1/icon.png)"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "${__FILEDIR__}\wraex-setup.exe"
!endif

!define APP_NAME "Wraex"
!define APP_EXE "wraex.exe"
; The staged launcher. It is installed *as* ${APP_EXE} in $INSTDIR, so every shortcut
; and update entry point below goes through the launcher.
!define APP_LAUNCHER "wraex-launcher.exe"
!define APP_ICON "wraex.ico"
!define APP_PUBLISHER "Wraex contributors"
!define REG_UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_NAME}"
!define REG_SETTINGS "Software\${APP_NAME}"

Name "${APP_NAME} ${VERSION}"
BrandingText "${APP_NAME} ${VERSION}"
OutFile "${OUT_FILE}"
; electron-builder's per-user default: %LOCALAPPDATA%\Programs\<product name>.
InstallDir "$LOCALAPPDATA\Programs\${APP_NAME}"
; Read by the directory page and by a silent install; kept in sync by the sections
; below. This is what makes `setup.exe /S` an in-place upgrade.
InstallDirRegKey HKCU "${REG_UNINSTALL}" "InstallLocation"
; No administrator rights: the install, its registry keys and its shortcuts are the
; current user's, which also means no UAC prompt and no HKLM writes.
RequestExecutionLevel user

VIProductVersion "${VI_VERSION}"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP_NAME} setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT; see licences\NOTICES.md"

!define MUI_ABORTWARNING
!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"

!define MUI_WELCOMEPAGE_TITLE "Welcome to the ${APP_NAME} ${VERSION} setup"
!define MUI_WELCOMEPAGE_TEXT "This installs ${APP_NAME} ${VERSION} for your user account only, so no administrator rights are needed.$\r$\n$\r$\n${APP_NAME} is installed with the game data, images and licences it reads at runtime. Your settings and log in %APPDATA%\${APP_NAME} are kept when you uninstall.$\r$\n$\r$\nClick Next to continue."

!define MUI_DIRECTORYPAGE_TEXT_TOP "${APP_NAME} is installed for the current user. The default is a per-user directory under %LOCALAPPDATA%; choose another one if you prefer."

!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Run ${APP_NAME}"

!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes ${APP_NAME} ${VERSION} from the directory below. Your settings and log in %APPDATA%\${APP_NAME} are kept."

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

; English only, like the app for now (PLAN.md phase 5).
!insertmacro MUI_LANGUAGE "English"

Section "${APP_NAME} (required)" SEC_APP
  SectionIn RO

  SetOutPath "$INSTDIR"
  ; A running Wraex keeps its own executable open, which would make the `File` below
  ; fail with a write error. Both copies have the image name ${APP_EXE}: the launcher in
  ; $INSTDIR, and the app in app-<version>\. Deleting each before writing covers either
  ; of them still running; retry until they are gone. Cancelling here changes nothing,
  ; because they are the first files written.
  retry_install_exe:
    ClearErrors
    Delete "$INSTDIR\${APP_EXE}"
    ; Guarded: a first install has no app-<version>\ directory, and `Delete` on a path
    ; whose directory is missing can set the error flag that the check below reads.
    ${If} ${FileExists} "$INSTDIR\app-${VERSION}\${APP_EXE}"
      Delete "$INSTDIR\app-${VERSION}\${APP_EXE}"
    ${EndIf}
    ${IfNot} ${Errors}
      Goto install_exe_ready
    ${EndIf}
    ; A MessageBox would wait forever here, so fail with exit code 2 and let the caller
    ; quit Wraex first and retry.
    ${If} ${Silent}
      SetErrorLevel 2
      Abort "${APP_EXE} is still running; close ${APP_NAME} and retry."
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 \
      "${APP_NAME} is still running. Quit it from its tray icon and choose Retry." \
      IDRETRY retry_install_exe
    SetErrorLevel 1
    Abort "The installation was cancelled: ${APP_EXE} is still running."
  install_exe_ready:

  ; 0.1/0.2 installed assets/ and licences/ flat in $INSTDIR. The app reads them from
  ; app-<version>\ now, so the old copies are only dead weight; drop them without a
  ; prompt (their flat wraex.exe is overwritten by the launcher below). Below the retry
  ; label, so a retry after the user quits an old build removes them too.
  RMDir /r "$INSTDIR\assets"
  RMDir /r "$INSTDIR\licences"

  ; The app and the data it reads live in the directory the launcher starts and
  ; replaces, so `wraex_core::assets` still finds assets/ beside the app's own exe.
  SetOutPath "$INSTDIR\app-${VERSION}"
  File "${STAGE_DIR}\${APP_EXE}"
  File /r "${STAGE_DIR}\assets"
  File /r "${STAGE_DIR}\licences"

  ; The launcher goes in the install root under the app's name: that is what the
  ; shortcuts, the finish page and the launcher's own update path expect.
  SetOutPath "$INSTDIR"
  File "/oname=${APP_EXE}" "${STAGE_DIR}\${APP_LAUNCHER}"
  ; A shortcut target and the Add/Remove Programs icon; the executable itself has no
  ; embedded icon yet (that would be a Windows resource in rust/crates/app's build).
  File "/oname=${APP_ICON}" "${ICON_FILE}"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; `SetOutPath "$INSTDIR"` above is what gives each shortcut its working directory, and
  ; the launcher resolves app-<version>\ relative to it. Keep it in effect around every
  ; CreateShortcut.
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_ICON}" 0
  CreateShortcut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\${APP_ICON}" 0

  ; Add/Remove Programs (Settings > Apps) reads HKCU of the installing user. The
  ; InstallLocation value is what a later setup run's InstallDirRegKey reads back.
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "DisplayIcon" "$INSTDIR\${APP_ICON}"
  WriteRegStr HKCU "${REG_UNINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REG_UNINSTALL}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${REG_UNINSTALL}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "NoRepair" 1
  ; Apps & Features shows this size in KiB; IntFmt keeps it from going negative.
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${REG_UNINSTALL}" "EstimatedSize" "$0"
SectionEnd

Section "Desktop shortcut" SEC_DESKTOP
  ; $OUTDIR is the shortcut's working directory, and the launcher needs $INSTDIR. Set
  ; it here rather than relying on the app section having ended in $INSTDIR.
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_ICON}" 0
SectionEnd

; Not shown as a component: records the choice above for the next run of this setup, and
; removes a shortcut the user just unticked.
Section "-Desktop shortcut choice"
  SectionGetFlags ${SEC_DESKTOP} $0
  IntOp $0 $0 & ${SF_SELECTED}
  ${If} $0 == ${SF_SELECTED}
    WriteRegDWORD HKCU "${REG_SETTINGS}" "DesktopShortcut" 1
  ${Else}
    Delete "$DESKTOP\${APP_NAME}.lnk"
    WriteRegDWORD HKCU "${REG_SETTINGS}" "DesktopShortcut" 0
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_APP} "The launcher, the application, the game data, images and licences it reads, and the uninstaller (required)."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_DESKTOP} "A ${APP_NAME} shortcut on the desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ; The program files go first: a running Wraex locks wraex.exe, and cancelling here
  ; leaves the installation untouched rather than half removed. Every version the
  ; launcher can start has the image name ${APP_EXE}, so this walks the launcher in
  ; $INSTDIR and the copy in each app-* directory. $2 records a lock, because the check
  ; below clears and re-reads the error flag for every file it tries to delete.
  retry_uninstall_exe:
    StrCpy $2 0
    ClearErrors
    Delete "$INSTDIR\${APP_EXE}"
    ${If} ${Errors}
      StrCpy $2 1
    ${EndIf}
    FindFirst $0 $1 "$INSTDIR\app-*"
    find_locked_exe:
      StrCmp $1 "" find_locked_exe_done
      ${If} ${FileExists} "$INSTDIR\$1\*.*"
        ClearErrors
        Delete "$INSTDIR\$1\${APP_EXE}"
        ${If} ${Errors}
          StrCpy $2 1
        ${EndIf}
      ${EndIf}
      FindNext $0 $1
      Goto find_locked_exe
    find_locked_exe_done:
    FindClose $0
    ${If} $2 == 0
      Goto uninstall_exe_ready
    ${EndIf}
    ; `QuietUninstallString` (/S): no MessageBox, so an unattended run cannot hang.
    ${If} ${Silent}
      SetErrorLevel 2
      Abort "${APP_EXE} is still running; close ${APP_NAME} and retry."
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION|MB_DEFBUTTON2 \
      "${APP_NAME} is still running. Quit it from its tray icon and choose Retry." \
      IDRETRY retry_uninstall_exe
    MessageBox MB_OK|MB_ICONINFORMATION "Nothing was removed. Run the uninstaller again once ${APP_NAME} has quit."
    SetErrorLevel 1
    Quit
  uninstall_exe_ready:

  ; Left behind when the launcher updates itself: it replaces wraex.exe and renames the
  ; previous image aside first.
  Delete "$INSTDIR\wraex.exe.old"
  ; The launcher's own files: its log, the lock it holds while updating, and the folder a
  ; release zip is downloaded into before it is unpacked.
  Delete "$INSTDIR\launcher.log"
  Delete "$INSTDIR\launcher.lock"
  RMDir /r "$INSTDIR\packages"
  Delete "$INSTDIR\${APP_ICON}"
  Delete "$INSTDIR\Uninstall.exe"
  ; Delete only paths staged into this installer. RMDir preserves nonempty directories.
  !include "${REMOVE_FILES}"
  ; `RMDir /r` takes no wildcards, so also walk what the launcher wrote at runtime: this
  ; install's app-<version>\, an app-<version>.partial\ from an interrupted unpack, an
  ; app-<version>.failed marker, and versions left behind by earlier app updates.
  FindFirst $0 $1 "$INSTDIR\app-*"
  remove_app_entries:
    StrCmp $1 "" remove_app_entries_done
    ; A directory and a marker file share the app-* prefix; $1\*.* matches only the
    ; former, so markers are deleted and directories removed recursively.
    ${If} ${FileExists} "$INSTDIR\$1\*.*"
      RMDir /r "$INSTDIR\$1"
    ${Else}
      Delete "$INSTDIR\$1"
    ${EndIf}
    FindNext $0 $1
    Goto remove_app_entries
  remove_app_entries_done:
  FindClose $0
  ; Deliberately not $APPDATA: settings, the log and the config imported from
  ; Awakened PoE Trade stay, so uninstalling and reinstalling loses nothing.
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKCU "${REG_UNINSTALL}"
  DeleteRegKey HKCU "${REG_SETTINGS}"
SectionEnd

; Below the sections because `${SEC_DESKTOP}` only exists once they are declared.

Function .onInit
  ; $SMPROGRAMS, $DESKTOP and $APPDATA are the current user's; the explicit context
  ; keeps a later `SetShellVarContext all` in some included macro from leaking in.
  SetShellVarContext current

  ; `InstallDirRegKey` hands NSIS the stored path with a trailing backslash. Drop it
  ; (unless it is a drive root) so the `"$INSTDIR\file"` paths below do not end up as
  ; `...\Wraex\\wraex.exe` in shortcuts and the registry on an upgrade.
  StrCpy $1 $INSTDIR 1 -1
  ${If} $1 == "\"
    StrCpy $1 $INSTDIR -1
    ${If} $1 != ":"
      StrCpy $INSTDIR $1
    ${EndIf}
  ${EndIf}

  ; Honour the desktop-shortcut choice from a previous install, because a silent
  ; upgrade never shows the components page. An absent value means a first install,
  ; which leaves the section's default (ticked); 0 means the user unticked it.
  ReadRegDWORD $0 HKCU "${REG_SETTINGS}" "DesktopShortcut"
  ${If} $0 == 0
    SectionSetFlags ${SEC_DESKTOP} 0
  ${EndIf}
FunctionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd
