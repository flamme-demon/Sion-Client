; Installeur Windows de Sion GPUI. Construit par package-gpui-installer.sh,
; qui fournit VERSION, VERSION_NUM, OUTFILE, ICON et les listes générées
; INSTALL_LIST / UNINSTALL_LIST (fichiers du paquet, un par un).
;
; Installation par utilisateur, sans droits administrateur, dans
; %LOCALAPPDATA%\Programs\Sion GPUI. Les données (%APPDATA%\sion\sion-gpui)
; ne sont jamais touchées, désinstallation comprise.
;
; Mise à jour depuis le client (sion-gpui/src/updater.rs) :
;   Sion-GPUI-<version>-x64-setup.exe /S /PID=<pid du client>
; attend la fin de ce processus, réinstalle au même endroit puis relance Sion.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define PRODUCT "Sion GPUI"
!define EXE "sion-gpui.exe"
!define APP_KEY "Software\Sion GPUI"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SionGPUI"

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
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "English"

LangString StillRunning ${LANG_FRENCH} "${PRODUCT} est ouvert. Fermez-le puis cliquez sur Réessayer."
LangString StillRunning ${LANG_ENGLISH} "${PRODUCT} is running. Close it, then click Retry."

Var UpdatePid

; Le client ouvert verrouille son exécutable : on attend qu'il soit libre.
; En silencieux (mise à jour), quelques secondes de patience puis abandon.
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

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/PID=" $UpdatePid
  ${If} ${Errors}
    StrCpy $UpdatePid ""
  ${EndIf}
  ${If} $UpdatePid != ""
    ; SYNCHRONIZE (0x00100000) : attendre la fin du client qui nous a lancé.
    System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i $UpdatePid) p.r1'
    ${If} $1 != 0
      System::Call 'kernel32::WaitForSingleObject(p r1, i 60000) i'
      System::Call 'kernel32::CloseHandle(p r1)'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Install"
  Call EnsureClosed
  ; Le module vidéo et les DLL changent d'une version à l'autre : le dossier
  ; est repris à neuf plutôt que de garder d'anciens fichiers.
  RMDir /r "$INSTDIR\sion-gpui-libs"
  !include "${INSTALL_LIST}"
  SetOutPath "$INSTDIR"
  File "/oname=sion-gpui.ico" "${ICON}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\sion-gpui.ico" 0
  ; Mise à jour : ne pas recréer un raccourci que l'utilisateur a retiré.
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

  ${If} $UpdatePid != ""
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Call un.EnsureClosed
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  Delete "$DESKTOP\${PRODUCT}.lnk"
  ; Seulement les fichiers posés par l'installeur : jamais un RMDir /r sur
  ; un dossier qui pourrait contenir autre chose.
  !include "${UNINSTALL_LIST}"
  Delete "$INSTDIR\sion-gpui.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${APP_KEY}"
SectionEnd
