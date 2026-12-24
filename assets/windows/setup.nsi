; Puts Ghostify among a Windows user's apps. make-windows-setup.sh builds it.
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh
!include nsDialogs.nsh

!define PROGRAM "$INSTDIR\Ghostify.exe"
!define START_MENU "$SMPROGRAMS\Ghostify.lnk"
!define DESKTOP "$DESKTOP\Ghostify.lnk"
!define APPS "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ghostify"
; The same as in src/windows/autostart.rs.
!define STARTUP_APPS "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
; The same as in src/windows/mod.rs and src/windows/sign_in.rs.
!define SETTINGS "$APPDATA\Ghostify"
!define SAVED_DATA "$LOCALAPPDATA\Ghostify"
!define SIGN_IN "Ghostify: Spotify sign-in"
!define CRED_TYPE_GENERIC 1
!define AT_LOGIN '"${PROGRAM}" --in-tray'

Var DesktopTickbox
Var WantsDesktop
Var DataTickbox
Var DeletesData

Name "Ghostify"
OutFile "${OUT}/Ghostify-Setup.exe"
; Installing for one user needs no administrator password.
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Ghostify"
; An update goes where the last version went.
InstallDirRegKey HKCU "${APPS}" "InstallLocation"
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText " "

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Ghostify"
VIAddVersionKey "FileDescription" "Ghostify Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"

; Black, because the pages are white.
!define MUI_ICON "setup.ico"
!define MUI_UNICON "setup.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "setup_side.bmp"
!define MUI_FINISHPAGE_RUN "${PROGRAM}"
!define MUI_FINISHPAGE_RUN_TEXT "Open Ghostify"
Page custom ShowChoices ReadChoices
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
UninstPage custom un.ShowChoices un.ReadChoices
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Windows won't replace or delete a program that is open.
!macro WaitUntilClosed
    ${If} ${FileExists} "${PROGRAM}"
        ${Do}
            ClearErrors
            FileOpen $0 "${PROGRAM}" a
            ${IfNot} ${Errors}
                FileClose $0
                ${Break}
            ${EndIf}
            ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Ghostify is still open. Close it, then try again. If its icon stays in the corner of the taskbar, right-click it and choose Quit." /SD IDCANCEL IDCANCEL`
                SetErrorLevel 2
                Quit
            ${EndIf}
        ${Loop}
    ${EndIf}
!macroend

Section
    !insertmacro WaitUntilClosed
    SetOutPath "$INSTDIR"
    File "/oname=Ghostify.exe" "${OUT}/Ghostify.exe"
    File "../../LICENSE"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "${START_MENU}" "${PROGRAM}"
    ${If} $WantsDesktop == ${BST_CHECKED}
        CreateShortcut "${DESKTOP}" "${PROGRAM}"
    ${Else}
        Delete "${DESKTOP}"
    ${EndIf}

    ; "Open when you log in" may still point to a copy in Downloads.
    ReadRegStr $0 HKCU "${STARTUP_APPS}" "Ghostify"
    ${If} $0 != ""
        WriteRegStr HKCU "${STARTUP_APPS}" "Ghostify" '${AT_LOGIN}'
    ${EndIf}

    WriteRegStr HKCU "${APPS}" "DisplayName" "Ghostify"
    WriteRegStr HKCU "${APPS}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${APPS}" "DisplayIcon" "${PROGRAM}"
    WriteRegStr HKCU "${APPS}" "Publisher" "ghostmikz"
    WriteRegStr HKCU "${APPS}" "URLInfoAbout" "https://github.com/ghostmikz/ghostify"
    WriteRegStr HKCU "${APPS}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${APPS}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${APPS}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
    WriteRegDWORD HKCU "${APPS}" "NoModify" 1
    WriteRegDWORD HKCU "${APPS}" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    WriteRegDWORD HKCU "${APPS}" "EstimatedSize" $0
SectionEnd

Function .onInit
    ${IfNot} ${RunningX64}
    ${OrIfNot} ${AtLeastBuild} 19041
        MessageBox MB_OK|MB_ICONSTOP "Ghostify needs 64-bit Windows 10 (version 2004) or newer." /SD IDOK
        Abort
    ${EndIf}
    ; An update keeps the shortcut if there is one.
    StrCpy $WantsDesktop ${BST_UNCHECKED}
    ${If} ${FileExists} "${DESKTOP}"
        StrCpy $WantsDesktop ${BST_CHECKED}
    ${EndIf}
FunctionEnd

Function ShowChoices
    !insertmacro MUI_HEADER_TEXT "Install Ghostify" "Only for you. No administrator password needed."
    nsDialogs::Create 1018
    Pop $0
    ${NSD_CreateLabel} 0 0 100% 12u "Ghostify will be in your Start menu."
    Pop $0
    ${NSD_CreateCheckbox} 0 18u 100% 12u "Put it on the &desktop too"
    Pop $DesktopTickbox
    ${NSD_SetState} $DesktopTickbox $WantsDesktop
    GetDlgItem $0 $HWNDPARENT 1
    SendMessage $0 ${WM_SETTEXT} 0 "STR:&Install"
    nsDialogs::Show
FunctionEnd

Function ReadChoices
    ${NSD_GetState} $DesktopTickbox $WantsDesktop
FunctionEnd

Function un.onInit
    StrCpy $DeletesData ${BST_UNCHECKED}
FunctionEnd

Function un.ShowChoices
    !insertmacro MUI_HEADER_TEXT "Uninstall Ghostify" "Remove Ghostify from your computer."
    nsDialogs::Create 1018
    Pop $0
    ${NSD_CreateLabel} 0 0 100% 12u "Unless you tick the box, your settings and sign-in stay in case you come back."
    Pop $0
    ${NSD_CreateCheckbox} 0 18u 100% 12u "&Delete my settings, sign-in and saved lyrics too"
    Pop $DataTickbox
    ${NSD_SetState} $DataTickbox $DeletesData
    GetDlgItem $0 $HWNDPARENT 1
    SendMessage $0 ${WM_SETTEXT} 0 "STR:&Uninstall"
    nsDialogs::Show
FunctionEnd

Function un.ReadChoices
    ${NSD_GetState} $DataTickbox $DeletesData
FunctionEnd

Section "Uninstall"
    !insertmacro WaitUntilClosed
    Delete "${PROGRAM}"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\Uninstall.exe"
    ; Only when empty, in case someone keeps other files there.
    RMDir "$INSTDIR"
    Delete "${START_MENU}"
    Delete "${DESKTOP}"
    ReadRegStr $0 HKCU "${STARTUP_APPS}" "Ghostify"
    ${If} $0 == '${AT_LOGIN}'
        DeleteRegValue HKCU "${STARTUP_APPS}" "Ghostify"
        DeleteRegValue HKCU "${APPROVED}" "Ghostify"
    ${EndIf}
    DeleteRegKey HKCU "${APPS}"
    ${If} $DeletesData == ${BST_CHECKED}
        RMDir /r "${SETTINGS}"
        RMDir /r "${SAVED_DATA}"
        System::Call 'advapi32::CredDeleteW(w "${SIGN_IN}", i ${CRED_TYPE_GENERIC}, i 0)'
    ${EndIf}
SectionEnd
