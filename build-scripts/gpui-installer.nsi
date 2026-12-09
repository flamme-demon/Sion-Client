; Installeur Windows de Sion Client 2.1 (client GPUI). Construit par
; package-gpui-installer.sh, qui fournit VERSION, VERSION_NUM, OUTFILE, ICON et
; les listes générées INSTALL_LIST / UNINSTALL_LIST (fichiers, un par un).
;
; Installation par utilisateur, sans droits administrateur, dans
; %LOCALAPPDATA%\Programs\Sion Client. Les données (%APPDATA%\sion\sion-gpui)
; ne sont jamais touchées, désinstallation comprise.
;
; Sion Client 2.0 (Tauri) est désinstallé avant la copie, ses données
; gardées : le client 2.1 reprend sa session au premier lancement
; (tauri_import). Installé pour l'utilisateur, en silence ; pour tous, avec
; l'élévation que Windows demande à l'utilisateur.
;
; Mise à jour depuis le client (sion-gpui/src/updater.rs) :
;   Sion.Client_<version>_x64-setup.exe /S /PID=<pid du client>
; attend la fin de ce processus, réinstalle au même endroit puis relance Sion.
;
; Mise à jour depuis le client 2.0 (tauri-plugin-updater, mode « passive ») :
;   … /P /UPDATE /R /ARGS
; /P : progression affichée, sans page de fin ; /R : relancer Sion à la fin.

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
; Clés distinctes de celles du client 2.0 (« …\Uninstall\Sion Client »,
; « Software\sion\Sion Client ») : son désinstalleur ne touche pas aux nôtres.
!define APP_KEY "Software\Sion Client 2"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SionClient"
!define UNINSTALL_ROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
; Liens d'invitation (sion-gpui/src/deep_links.rs) : « sion: » appartient à
; Sion ; pour « matrix: », Sion se déclare parmi les choix possibles
; (Paramètres › Applications par défaut) et ne prend le schéma que si aucune
; autre application (Element, Beeper…) ne l'a déjà.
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

Var UpdatePid
Var Passive
Var Relaunch

Function SkipFinishWhenPassive
  ${If} $Passive == 1
    Abort
  ${EndIf}
FunctionEnd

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

; Désinstalle en silence une installation par utilisateur repérée par sa clé
; de désinstallation : le désinstalleur tourne sur place (_?=) pour qu'ExecWait
; l'attende vraiment, puis on retire ce qu'il ne peut effacer de lui-même.
; Les désinstalleurs NSIS ne suppriment les données qu'à la demande explicite
; (case de la page de confirmation, jamais affichée en silencieux).
!macro RemovePrevious KEY
  ReadRegStr $R2 HKCU "${UNINSTALL_ROOT}\${KEY}" "UninstallString"
  ${If} $R2 != ""
    ; La valeur est entre guillemets : « "C:\…\uninstall.exe" ».
    StrCpy $R3 $R2 1
    ${If} $R3 == '"'
      StrCpy $R2 $R2 "" 1
      StrCpy $R2 $R2 -1
    ${EndIf}
    ${GetParent} $R2 $R3
    ${If} ${FileExists} $R2
      DetailPrint "Désinstallation de ${KEY} ($R3)"
      ExecWait '"$R2" /S _?=$R3'
      Delete $R2
      RMDir $R3
    ${EndIf}
    DeleteRegKey HKCU "${UNINSTALL_ROOT}\${KEY}"
  ${EndIf}
!macroend

Function RemovePrevious
  !insertmacro RemovePrevious "Sion Client"
  ; Première publication de la 2.1.0-beta.1, sous le nom « Sion GPUI ».
  !insertmacro RemovePrevious "SionGPUI"
  ; Une mise à jour automatique ne demande jamais d'élévation.
  ${If} $UpdatePid != ""
    Return
  ${EndIf}
  ; 2.0 installée pour tous : c'est le choix par défaut de son installeur
  ; (MultiUser, niveau « Highest ») pour un administrateur. Son désinstalleur
  ; demande l'élévation à Windows ; refusée, la 2.0 reste en place.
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
    DetailPrint "Désinstallation de Sion Client 2.0 (tous les utilisateurs)"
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
  ; « /P » et « /R » seuls : « /PID=… » commence aussi par « /P ».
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
    ; SYNCHRONIZE (0x00100000) : attendre la fin du client qui nous a lancé.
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
  ; Seulement les fichiers posés par l'installeur : jamais un RMDir /r sur
  ; un dossier qui pourrait contenir autre chose.
  !include "${UNINSTALL_LIST}"
  Delete "$INSTDIR\sion-gpui.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  ; « matrix: » n'est retiré que s'il mène encore à ce Sion.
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
