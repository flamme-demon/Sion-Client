; Windows installer of Sion Client 3.0 (GPUI client). Built by
; package-gpui-installer.sh, which provides VERSION, VERSION_NUM, OUTFILE, ICON
; and the generated INSTALL_LIST / UNINSTALL_LIST (files, one by one).
;
; Installed per user, without administrator rights, in
; %LOCALAPPDATA%\Programs\Sion Client. The data (%APPDATA%\sion\sion-gpui) is
; never touched, even when uninstalling.
;
; Sion Client 2.0 (Tauri) is uninstalled before the copy, its data kept: the 3.0
; client takes its session over at the first launch (tauri_import). When it was
; installed for the user, silently; for everyone, with the elevation that
; Windows asks the user for.
;
; Update from the client (sion-gpui/src/updater.rs):
;   Sion.Client_<version>_x64-setup.exe /S /PID=<pid of the client>
; waits for the end of this process, installs in the same place then starts Sion
; again.
;
; Update from the 2.0 client (tauri-plugin-updater, "passive" mode):
;   … /P /UPDATE /R /ARGS
; /P: progress displayed, without a final page; /R: start Sion again at the end.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define PRODUCT "Sion Client"
!define EXE "sion-gpui.exe"
; Keys distinct from those of the 2.0 client ("…\Uninstall\Sion Client",
; "Software\sion\Sion Client"): its uninstaller does not touch these.
!define APP_KEY "Software\Sion Client 2"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SionClient"
!define UNINSTALL_ROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
; Invitation links (sion-gpui/src/deep_links.rs): "sion:" belongs to Sion; for
; "matrix:", Sion declares itself among the possible choices (Settings › Default
; apps) and only takes the scheme when no other application (Element, Beeper…)
; already has it.
!define CAPABILITIES "${APP_KEY}\Capabilities"
!define MATRIX_PROGID "SionClient.matrix"

!macro WriteUrlScheme KEY LABEL
  WriteRegStr HKCU "Software\Classes\${KEY}" "" "${LABEL}"
  WriteRegStr HKCU "Software\Classes\${KEY}" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\${KEY}\DefaultIcon" "" '"$INSTDIR\sion-gpui.ico"'
  WriteRegStr HKCU "Software\Classes\${KEY}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
!macroend

Name "${PRODUCT}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
InstallDirRegKey HKCU "${APP_KEY}" "InstallDir"
BrandingText "${PRODUCT} ${VERSION}"

VIProductVersion "${VERSION_NUM}"
VIAddVersionKey /LANG=0 "ProductName" "${PRODUCT}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "FileDescription" "${PRODUCT} ${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "MIT / Apache-2.0"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"

!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipFinishWhenPassive
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "English"

LangString StillRunning ${LANG_FRENCH} "${PRODUCT} est ouvert. Fermez-le puis cliquez sur Réessayer."
LangString StillRunning ${LANG_ENGLISH} "${PRODUCT} is running. Close it, then click Retry."
LangString MachineWide ${LANG_FRENCH} "Sion Client 2.0 est installé pour tous les utilisateurs de ce PC. Windows va demander l'autorisation de le désinstaller ; ses données et la session sont gardées."
LangString MachineWide ${LANG_ENGLISH} "Sion Client 2.0 is installed for all users of this PC. Windows will ask for permission to uninstall it; its data and session are kept."
LangString Removing ${LANG_FRENCH} "Désinstallation de l'ancienne version : $R3"
LangString Removing ${LANG_ENGLISH} "Uninstalling the previous version: $R3"
LangString RemovingAll ${LANG_FRENCH} "Désinstallation de Sion Client 2.0 (tous les utilisateurs)"
LangString RemovingAll ${LANG_ENGLISH} "Uninstalling Sion Client 2.0 (all users)"

Var UpdatePid
Var Passive
Var Relaunch

Function SkipFinishWhenPassive
  ${If} $Passive == 1
    Abort
  ${EndIf}
FunctionEnd

; An open client locks its executable: wait until it is free. In silent mode
; (update), wait for a few seconds then give up.
!macro EnsureClosed un
Function ${un}EnsureClosed
  ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
    Return
  ${EndIf}
  StrCpy $R1 0
  ${Do}
    ClearErrors
    FileOpen $R0 "$INSTDIR\${EXE}" a
    ${IfNot} ${Errors}
      FileClose $R0
      Return
    ${EndIf}
    ${If} ${Silent}
      IntOp $R1 $R1 + 1
      ${If} $R1 > 30
        Abort
      ${EndIf}
      Sleep 1000
    ${Else}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(StillRunning)" IDRETRY retry
      Abort
      retry:
    ${EndIf}
  ${Loop}
FunctionEnd
!macroend
!insertmacro EnsureClosed ""
!insertmacro EnsureClosed "un."

; Silently uninstalls a per-user installation found through its uninstall key:
; the uninstaller runs in place (_?=) so that ExecWait really waits for it, then
; what it cannot delete by itself is removed. The NSIS uninstallers only delete
; the data on an explicit request (box of the confirmation page, never displayed
; in silent mode).
!macro RemovePrevious KEY
  ReadRegStr $R2 HKCU "${UNINSTALL_ROOT}\${KEY}" "UninstallString"
  ${If} $R2 != ""
    ; The value is between quotes: "C:\…\uninstall.exe".
    StrCpy $R3 $R2 1
    ${If} $R3 == '"'
      StrCpy $R2 $R2 "" 1
      StrCpy $R2 $R2 -1
    ${EndIf}
    ${GetParent} $R2 $R3
    ${If} ${FileExists} $R2
      DetailPrint "$(Removing)"
      ExecWait '"$R2" /S _?=$R3'
      Delete $R2
      RMDir $R3
    ${EndIf}
    DeleteRegKey HKCU "${UNINSTALL_ROOT}\${KEY}"
  ${EndIf}
!macroend

Function RemovePrevious
  !insertmacro RemovePrevious "Sion Client"
  ; First publication of 2.1.0-beta.1, under the name "Sion GPUI".
  !insertmacro RemovePrevious "SionGPUI"
  ; An automatic update never asks for an elevation.
  ${If} $UpdatePid != ""
    Return
  ${EndIf}
  ; 2.0 installed for everyone: this is the default choice of its installer
  ; (MultiUser, "Highest" level) for an administrator. Its uninstaller asks
  ; Windows for the elevation; when refused, 2.0 stays in place.
  SetRegView 64
  ReadRegStr $R2 HKLM "${UNINSTALL_ROOT}\Sion Client" "UninstallString"
  SetRegView lastused
  ${If} $R2 != ""
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(MachineWide)" /SD IDOK IDCANCEL machine_done
    StrCpy $R3 $R2 1
    ${If} $R3 == '"'
      StrCpy $R2 $R2 "" 1
      StrCpy $R2 $R2 -1
    ${EndIf}
    DetailPrint "$(RemovingAll)"
    ExecShellWait "runas" "$R2" "/S"
    machine_done:
  ${EndIf}
FunctionEnd

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/PID=" $UpdatePid
  ${If} ${Errors}
    StrCpy $UpdatePid ""
  ${EndIf}
  ; "/P" and "/R" alone: "/PID=…" also starts with "/P".
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
  ${AndIf} $R1 == ""
    StrCpy $Passive 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
  ${AndIf} $R1 == ""
    StrCpy $Relaunch 1
  ${EndIf}
  ${If} $UpdatePid != ""
    ; SYNCHRONIZE (0x00100000): wait for the end of the client that started this.
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p.r1'
    ${If} $1 != 0
      System::Call 'kernel32::WaitForSingleObject(p r1, i 60000) i'
      System::Call 'kernel32::CloseHandle(p r1)'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  ${If} $Passive == 1
    SetAutoClose true
  ${EndIf}
  Call EnsureClosed
  Call RemovePrevious
  ; The video module and the DLLs change from one version to the next: the
  ; folder is made anew rather than keeping old files.
  RMDir /r "$INSTDIR\sion-gpui-libs"
  !include "${INSTALL_LIST}"
  SetOutPath "$INSTDIR"
  File "/oname=sion-gpui.ico" "${ICON}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\sion-gpui.ico" 0
  ; Update: do not create again a shortcut that the user removed.
  ${If} $UpdatePid == ""
    CreateShortcut "$DESKTOP\${PRODUCT}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\sion-gpui.ico" 0
  ${EndIf}

  WriteRegStr HKCU "${APP_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Sion"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\sion-gpui.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"

  !insertmacro WriteUrlScheme "sion" "URL:Sion"
  !insertmacro WriteUrlScheme "${MATRIX_PROGID}" "URL:Matrix"
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationName" "${PRODUCT}"
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationDescription" "Voice and text chat on Matrix"
  WriteRegStr HKCU "${CAPABILITIES}\URLAssociations" "matrix" "${MATRIX_PROGID}"
  WriteRegStr HKCU "${CAPABILITIES}\URLAssociations" "sion" "sion"
  WriteRegStr HKCU "Software\RegisteredApplications" "${PRODUCT}" "${CAPABILITIES}"
  ReadRegStr $0 HKCR "matrix\shell\open\command" ""
  ${If} $0 == ""
  ${OrIf} $0 == '"$INSTDIR\${EXE}" "%1"'
    !insertmacro WriteUrlScheme "matrix" "URL:Matrix"
  ${EndIf}

  ${If} $UpdatePid != ""
  ${OrIf} $Relaunch == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Call un.EnsureClosed
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$DESKTOP\${PRODUCT}.lnk"
  ; Only the files put by the installer: never an RMDir /r on a folder that may
  ; contain something else.
  !include "${UNINSTALL_LIST}"
  Delete "$INSTDIR\sion-gpui.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  ; "matrix:" is only removed when it still leads to this Sion.
  ReadRegStr $0 HKCU "Software\Classes\matrix\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${EXE}" "%1"'
    DeleteRegKey HKCU "Software\Classes\matrix"
  ${EndIf}
  DeleteRegKey HKCU "Software\Classes\sion"
  DeleteRegKey HKCU "Software\Classes\${MATRIX_PROGID}"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${PRODUCT}"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${APP_KEY}"
SectionEnd
