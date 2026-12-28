; Talaria's installer. Based on Tauri's own template (tauri-cli 2.13.1, MIT / Apache-2.0) and still using
; its helper files, but with Talaria's pages: one to choose, one for progress, one at the end.
; Per user only: it never needs administrator rights.

Unicode {{unicode}}
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID lzma

{{#if signed_plugins_path}}
!addplugindir "{{signed_plugins_path}}"
{{else}}
{{#each additional_plugins_paths}}
!addplugindir "{{this}}"
{{/each}}
{{/if}}

!include MUI2.nsh
!include FileFunc.nsh
!include x64.nsh
!include WordFunc.nsh
!include WinMessages.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"

{{#if resources}}
!error "This template installs talaria.exe only. Add the resource files to installer.nsi."
{{/if}}

!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define BUNDLEID "{{bundle_id}}"
!define ARCH "{{arch}}"
!define INSTALLMODE "currentUser"
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
!define MINIMUMWEBVIEW2VERSION "{{minimum_webview2_version}}"
!define STARTMENUFOLDER ""
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MAILKEY "Software\Clients\Mail\${PRODUCTNAME}"
!define MAILTO "${PRODUCTNAME}.mailto"
!define FONT "Talaria Setup"
!define FILES "{{tauri_dir}}\installer"

Var InstallerArgs
Var PassiveMode    ; /P, progress only
Var UpdateMode     ; /UPDATE, started by Talaria itself
Var NoShortcutMode ; /NS
Var AppStartMenuFolder
Var WixUninstallKey
Var OldMainBinaryName
Var ExistingVersion
Var VersionCompareResult
Var InstalledSize

; What the user chose: 1 or 0
Var WantStart
Var WantDesktop
Var WantMail
Var WantData
Var WantOpen

; Controls
Var Page
Var Control
Var FolderLabel
Var StartBox
Var DesktopBox
Var MailBox
Var DataBox
Var OpenBox
Var SidebarHandle
Var TitleFont
Var TextFont

!include "console.nsh"
!include "context.nsh"
!include "dpi.nsh"
!include "process.nsh"
!include "shell.nsh"
!include "shortcuts.nsh"

Name "${PRODUCTNAME}"
Caption "${PRODUCTNAME}"
UninstallCaption "${PRODUCTNAME}"
BrandingText " "
OutFile "{{out_file}}"
!define PLACEHOLDER_INSTALL_DIR "placeholder\${PRODUCTNAME}"
InstallDir "${PLACEHOLDER_INSTALL_DIR}"
RequestExecutionLevel user
ShowInstDetails nevershow
ShowUninstDetails nevershow
SetFont "Segoe UI" 9

VIProductVersion "{{version_with_build}}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME} setup"
VIAddVersionKey "LegalCopyright" "{{copyright}}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!if "{{uninstaller_sign_cmd}}" != ""
  !uninstfinalize '{{uninstaller_sign_cmd}}'
!endif

!define MUI_ICON "{{installer_icon}}"
!define MUI_UNICON "{{installer_icon}}"
!define MUI_BGCOLOR "FFFFFF"
!define MUI_TEXTCOLOR "1D1E20"
!define MUI_INSTFILESPAGE_COLORS "1F4FA8 FFFFFF"
!define MUI_INSTFILESPAGE_PROGRESSBAR "smooth"
!ifndef SS_PATHELLIPSIS
  !define SS_PATHELLIPSIS 0x8000
!endif
!define MUI_CUSTOMFUNCTION_GUIINIT Dress
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.Dress

Page custom Choose Chosen
!define MUI_PAGE_HEADER_TEXT "Installing ${PRODUCTNAME}"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a few seconds."
!define MUI_PAGE_CUSTOMFUNCTION_SHOW Progress
!insertmacro MUI_PAGE_INSTFILES
Page custom Finish Finished

UninstPage custom un.Choose un.Chosen
!define MUI_PAGE_HEADER_TEXT "Removing ${PRODUCTNAME}"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a few seconds."
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.Progress
!insertmacro MUI_UNPAGE_INSTFILES

{{#each languages}}
!insertmacro MUI_LANGUAGE "{{this}}"
{{/each}}
{{#each language_files}}
!include "{{this}}"
{{/each}}

; ---- look, the same for both directions

!macro LOOK un
  Function ${un}Dress
    InitPluginsDir
    File "/oname=$PLUGINSDIR\regular.ttf" "${FILES}\regular.ttf"
    File "/oname=$PLUGINSDIR\bold.ttf" "${FILES}\bold.ttf"
    File "/oname=$PLUGINSDIR\sidebar.bmp" "${FILES}\sidebar.bmp"
    ; Private: only this process sees the font.
    System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\regular.ttf", i 0x10, p 0)'
    System::Call 'gdi32::AddFontResourceExW(w "$PLUGINSDIR\bold.ttf", i 0x10, p 0)'
    CreateFont $TitleFont "${FONT}" 18 700
    CreateFont $TextFont "${FONT}" 9 400
    SetCtlColors $HWNDPARENT "" "FFFFFF"
    ; The line above the buttons, and the branding text
    GetDlgItem $Control $HWNDPARENT 1035
    ShowWindow $Control 0
    GetDlgItem $Control $HWNDPARENT 1036
    ShowWindow $Control 0
    GetDlgItem $Control $HWNDPARENT 1028
    ShowWindow $Control 0
    GetDlgItem $Control $HWNDPARENT 1256
    ShowWindow $Control 0
    ; Back
    GetDlgItem $Control $HWNDPARENT 3
    ShowWindow $Control 0
    GetDlgItem $Control $HWNDPARENT 1
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    GetDlgItem $Control $HWNDPARENT 2
    SendMessage $Control ${WM_SETFONT} $TextFont 1
  FunctionEnd

  ; An empty page over the whole window, with the picture on the left.
  Function ${un}Header
    Exch $0
    ShowWindow $mui.Header.Text $0
    ShowWindow $mui.Header.SubText $0
    ShowWindow $mui.Header.Image $0
    Pop $0
  FunctionEnd

  Function ${un}Sheet
    Push ${SW_HIDE}
    Call ${un}Header
    GetDlgItem $Control $HWNDPARENT 3
    ShowWindow $Control 0
    nsDialogs::Create 1044
    Pop $Page
    SetCtlColors $Page "1D1E20" "FFFFFF"
    ${NSD_CreateBitmap} 0 0 109u 193u ""
    Pop $Control
    ${NSD_SetStretchedImage} $Control "$PLUGINSDIR\sidebar.bmp" $SidebarHandle
  FunctionEnd

  Function ${un}Title
    Exch $0
    ${NSD_CreateLabel} 124u 14u 196u 24u "$0"
    Pop $Control
    SendMessage $Control ${WM_SETFONT} $TitleFont 1
    SetCtlColors $Control "1D1E20" "FFFFFF"
    Pop $0
  FunctionEnd

  ; Gives the control in $Control the text font and a white background.
  Function ${un}Plain
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    SetCtlColors $Control "1D1E20" "FFFFFF"
  FunctionEnd
  Function ${un}Quiet
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    SetCtlColors $Control "5C5F66" "FFFFFF"
  FunctionEnd

  Function ${un}Progress
    GetDlgItem $Control $HWNDPARENT 1037
    CreateFont $0 "${FONT}" 10 700
    SendMessage $Control ${WM_SETFONT} $0 1
    GetDlgItem $Control $HWNDPARENT 1038
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    ; Nothing to press while files are copied
    GetDlgItem $Control $HWNDPARENT 1
    ShowWindow $Control ${SW_HIDE}
    GetDlgItem $Control $HWNDPARENT 3
    ShowWindow $Control ${SW_HIDE}
    FindWindow $Page "#32770" "" $HWNDPARENT
    ; Without the Windows theme the bar takes our colour (BGR)
    GetDlgItem $Control $Page 1004
    System::Call 'uxtheme::SetWindowTheme(p $Control, w " ", w " ")'
    SendMessage $Control ${PBM_SETBARCOLOR} 0 0xA84F1F
    SendMessage $Control ${PBM_SETBKCOLOR} 0 0xF2E8E2
    SetCtlColors $Page "1D1E20" "FFFFFF"
    GetDlgItem $Control $Page 1006
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    SetCtlColors $Control "5C5F66" "FFFFFF"
  FunctionEnd

  Function ${un}Close
    nsDialogs::Show
    ${NSD_FreeImage} $SidebarHandle
    Push ${SW_SHOW}
    Call ${un}Header
  FunctionEnd
!macroend

!insertmacro LOOK ""
!insertmacro LOOK "un."

!macro BUTTON id text
  GetDlgItem $Control $HWNDPARENT ${id}
  SendMessage $Control ${WM_SETTEXT} 0 "STR:${text}"
!macroend

; ---- installing

Function Choose
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  Call Sheet
  ${If} $ExistingVersion == ""
    Push "Install ${PRODUCTNAME}"
    StrCpy $1 "All your email accounts in one place. For you only, without administrator rights."
    StrCpy $2 "Install"
  ${ElseIf} $VersionCompareResult = 0
    Push "Repair ${PRODUCTNAME}"
    StrCpy $1 "Version ${VERSION} is already installed. This installs it again. Your mail and settings stay."
    StrCpy $2 "Repair"
  ${Else}
    Push "Update ${PRODUCTNAME}"
    StrCpy $1 "From version $ExistingVersion to ${VERSION}. Your mail and settings stay."
    StrCpy $2 "Update"
  ${EndIf}
  Call Title
  ${NSD_CreateLabel} 124u 41u 196u 23u "$1"
  Pop $Control
  Call Quiet

  ${NSD_CreateCheckBox} 124u 68u 196u 11u "Add to the &Start menu"
  Pop $StartBox
  StrCpy $Control $StartBox
  Call Plain
  ${NSD_SetState} $StartBox $WantStart
  ${NSD_CreateCheckBox} 124u 83u 196u 11u "Add to the &desktop"
  Pop $DesktopBox
  StrCpy $Control $DesktopBox
  Call Plain
  ${NSD_SetState} $DesktopBox $WantDesktop
  ${NSD_CreateCheckBox} 124u 98u 196u 11u "Offer ${PRODUCTNAME} as an &email app in Windows"
  Pop $MailBox
  StrCpy $Control $MailBox
  Call Plain
  ${NSD_SetState} $MailBox $WantMail
  ${NSD_CreateLabel} 135u 109u 185u 22u "For email links on web pages. Windows asks you to choose the default app yourself."
  Pop $Control
  Call Quiet

  ${NSD_CreateLabel} 124u 140u 146u 10u "Folder"
  Pop $Control
  Call Plain
  ${NSD_CreateLabel} 124u 151u 146u 11u "$INSTDIR"
  Pop $FolderLabel
  ${NSD_AddStyle} $FolderLabel ${SS_PATHELLIPSIS}
  StrCpy $Control $FolderLabel
  Call Quiet
  ${NSD_CreateButton} 274u 148u 46u 15u "&Change…"
  Pop $Control
  SendMessage $Control ${WM_SETFONT} $TextFont 1
  ${NSD_OnClick} $Control PickFolder
  ${If} $ExistingVersion != ""
    EnableWindow $Control 0
  ${EndIf}
  !insertmacro BUTTON 1 "$2"
  Call Close
FunctionEnd

Function PickFolder
  Pop $0
  ${GetParent} "$INSTDIR" $1
  nsDialogs::SelectFolderDialog "Where should ${PRODUCTNAME} be installed?" "$1"
  Pop $0
  ${If} $0 != error
    ; Always a folder of its own, so that removing it never touches anything else.
    StrCpy $INSTDIR "$0\${PRODUCTNAME}"
    ${NSD_SetText} $FolderLabel "$INSTDIR"
  ${EndIf}
FunctionEnd

Function Chosen
  ${NSD_GetState} $StartBox $WantStart
  ${NSD_GetState} $DesktopBox $WantDesktop
  ${NSD_GetState} $MailBox $WantMail
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\.write-test" w
  ${If} ${Errors}
    MessageBox MB_ICONEXCLAMATION "${PRODUCTNAME} cannot be installed in this folder. Please choose another one."
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\.write-test"
FunctionEnd

Function Finish
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  Call Sheet
  Push "${PRODUCTNAME} is ready"
  Call Title
  ${NSD_CreateLabel} 124u 41u 196u 23u "Add your first account when it opens. Your address and password are usually all it needs."
  Pop $Control
  Call Quiet
  ${NSD_CreateCheckBox} 124u 68u 196u 11u "&Open ${PRODUCTNAME} now"
  Pop $OpenBox
  StrCpy $Control $OpenBox
  Call Plain
  ${NSD_Check} $OpenBox
  ${If} $WantMail = 1
    ${NSD_CreateLabel} 124u 96u 196u 26u "To open email links with ${PRODUCTNAME}, choose it as the default for MAILTO in Windows Settings."
    Pop $Control
    Call Quiet
    ${NSD_CreateButton} 124u 126u 100u 15u "Open Windows &Settings"
    Pop $Control
    SendMessage $Control ${WM_SETFONT} $TextFont 1
    ${NSD_OnClick} $Control DefaultApps
  ${EndIf}
  !insertmacro BUTTON 1 "Finish"
  GetDlgItem $Control $HWNDPARENT 1
  ShowWindow $Control ${SW_SHOW}
  GetDlgItem $Control $HWNDPARENT 2
  ShowWindow $Control 0
  Call Close
FunctionEnd

Function DefaultApps
  Pop $0
  ExecShell "open" "ms-settings:defaultapps?registeredAppUser=${PRODUCTNAME}"
FunctionEnd

Function Finished
  ${NSD_GetState} $OpenBox $WantOpen
  ${If} $WantOpen = 1
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
  ${EndIf}
FunctionEnd

!macro FLAG name variable
  ClearErrors
  ${GetOptions} $InstallerArgs "${name}" ${variable}
  ${IfNot} ${Errors}
    StrCpy ${variable} 1
  ${EndIf}
!macroend

Function .onInit
  ${GetParameters} $InstallerArgs
  !insertmacro FLAG "/P" $PassiveMode
  !insertmacro FLAG "/NS" $NoShortcutMode
  !insertmacro FLAG "/UPDATE" $UpdateMode
  !insertmacro SetContext

  ReadRegStr $ExistingVersion HKCU "${UNINSTKEY}" "DisplayVersion"
  ${If} $INSTDIR == "${PLACEHOLDER_INSTALL_DIR}"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
    ReadRegStr $0 HKCU "${UNINSTKEY}" "InstallFolder"
    ${IfThen} $0 != "" ${|} StrCpy $INSTDIR $0 ${|}
  ${EndIf}

  StrCpy $WantStart 1
  StrCpy $WantDesktop 0
  StrCpy $WantMail 1
  ${If} $ExistingVersion != ""
    ; The mail on this PC may be in a form that an older version cannot read.
    nsis_tauri_utils::SemverCompare "${VERSION}" $ExistingVersion
    Pop $VersionCompareResult
    ${If} $VersionCompareResult = -1
      ${IfNot} ${Silent}
        MessageBox MB_ICONINFORMATION "A newer version of ${PRODUCTNAME} is already installed ($ExistingVersion)."
      ${EndIf}
      SetErrorLevel 2
      Quit
    ${EndIf}
    ; Offer what was chosen last time.
    ${IfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      StrCpy $WantStart 0
    ${EndIf}
    ${If} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
      StrCpy $WantDesktop 1
    ${EndIf}
    ReadRegStr $0 HKCU "Software\RegisteredApplications" "${PRODUCTNAME}"
    ${IfThen} $0 == "" ${|} StrCpy $WantMail 0 ${|}
  ${EndIf}
FunctionEnd

!macro REMOVE_SHORTCUT folder
  !insertmacro IsShortcutTarget "${folder}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  Pop $0
  ${If} $0 = 1
    !insertmacro UnpinShortcut "${folder}\${PRODUCTNAME}.lnk"
    Delete "${folder}\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

; Only if this installation made the entries. Windows keeps the user's choice of default app itself.
!macro REMOVE_MAIL_APP
  ReadRegStr $0 HKCU "${MAILKEY}\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${MAINBINARYNAME}.exe"'
    DeleteRegValue HKCU "Software\RegisteredApplications" "${PRODUCTNAME}"
    DeleteRegKey HKCU "${MAILKEY}"
    DeleteRegKey HKCU "Software\Classes\${MAILTO}"
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}
!macroend

!include "webview2.nsh"

Section Install
  SetOutPath $INSTDIR
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  File "{{main_binary_path}}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ; Windows checks a new program the first time it runs. This way that is over before the user opens it.
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --installed'

  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "{{manufacturer}}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "InstallFolder" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K /G=0" $InstalledSize $0 $1
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $InstalledSize

  ; An update leaves everything as the user has arranged it since.
  ${If} $UpdateMode <> 1
    ${If} $WantStart = 1
      Call CreateOrUpdateStartMenuShortcut
    ${Else}
      !insertmacro REMOVE_SHORTCUT "$SMPROGRAMS"
    ${EndIf}
    ${If} $WantDesktop = 1
      Call CreateOrUpdateDesktopShortcut
    ${Else}
      !insertmacro REMOVE_SHORTCUT "$DESKTOP"
    ${EndIf}
    ${If} $WantMail = 1
      WriteRegStr HKCU "${MAILKEY}" "" "${PRODUCTNAME}"
      WriteRegStr HKCU "${MAILKEY}\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
      WriteRegStr HKCU "${MAILKEY}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe"'
      WriteRegStr HKCU "${MAILKEY}\Capabilities" "ApplicationName" "${PRODUCTNAME}"
      WriteRegStr HKCU "${MAILKEY}\Capabilities" "ApplicationDescription" "Desktop email client"
      WriteRegStr HKCU "${MAILKEY}\Capabilities" "ApplicationIcon" "$INSTDIR\${MAINBINARYNAME}.exe,0"
      WriteRegStr HKCU "${MAILKEY}\Capabilities\URLAssociations" "mailto" "${MAILTO}"
      WriteRegStr HKCU "Software\Classes\${MAILTO}" "" "Email address"
      WriteRegStr HKCU "Software\Classes\${MAILTO}" "URL Protocol" ""
      WriteRegStr HKCU "Software\Classes\${MAILTO}\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
      WriteRegStr HKCU "Software\Classes\${MAILTO}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
      WriteRegStr HKCU "Software\RegisteredApplications" "${PRODUCTNAME}" "${MAILKEY}\Capabilities"
      System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
    ${Else}
      !insertmacro REMOVE_MAIL_APP
    ${EndIf}
  ${EndIf}
  SetAutoClose true
SectionEnd

Function .onInstSuccess
  ; Restarts Talaria after an update that the user asked for.
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ClearErrors
    ${GetOptions} $InstallerArgs "/R" $0
    ${IfNot} ${Errors}
      nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
    ${EndIf}
  ${EndIf}
FunctionEnd

; ---- removing

Function un.onInit
  !insertmacro SetContext
  ${un.GetParameters} $InstallerArgs
  !insertmacro FLAG "/P" $PassiveMode
  !insertmacro FLAG "/UPDATE" $UpdateMode
  !insertmacro FLAG "/DELETEAPPDATA" $WantData
FunctionEnd

Function un.Choose
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
  Call un.Sheet
  Push "Remove ${PRODUCTNAME}"
  Call un.Title
  ${NSD_CreateLabel} 124u 41u 196u 23u "Mail on your mail servers is not touched."
  Pop $Control
  Call un.Quiet
  ${NSD_CreateCheckBox} 124u 68u 196u 11u "Also &delete my data from this PC"
  Pop $DataBox
  StrCpy $Control $DataBox
  Call un.Plain
  ${NSD_CreateLabel} 135u 80u 185u 60u "Downloaded mail, drafts, signatures, settings and saved passwords. POP3 mail may exist only on this PC and would be lost. Leave this off to keep everything for a later installation."
  Pop $Control
  Call un.Quiet
  ${NSD_SetState} $DataBox $WantData
  !insertmacro BUTTON 1 "Remove"
  Call un.Close
FunctionEnd

Function un.Chosen
  ${NSD_GetState} $DataBox $WantData
FunctionEnd

Section Uninstall
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

  ${If} $WantData = 1
  ${AndIf} $UpdateMode <> 1
    ; Passwords are in the Windows Credential Manager. Only the data folder knows which are Talaria's.
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --forget-passwords'
    ; The browser part of the app can hold its files a moment longer.
    ${For} $1 1 20
      RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
      ${IfNot} ${FileExists} "$LOCALAPPDATA\${BUNDLEID}\*.*"
        ${Break}
      ${EndIf}
      Sleep 250
    ${Next}
    RMDir /r "$APPDATA\${BUNDLEID}"
  ${EndIf}

  ${If} $UpdateMode <> 1
    !insertmacro DeleteAppUserModelId
    !insertmacro REMOVE_SHORTCUT "$SMPROGRAMS"
    !insertmacro REMOVE_SHORTCUT "$DESKTOP"
    !insertmacro REMOVE_MAIL_APP
  ${EndIf}

  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTKEY}"
  SetAutoClose true
SectionEnd
