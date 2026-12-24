; Puts Ghostify among a Windows user's apps. make-windows-setup.sh builds it.
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh

!define PROGRAM "$INSTDIR\Ghostify.exe"
!define START_MENU "$SMPROGRAMS\Ghostify.lnk"
!define DESKTOP "$DESKTOP\Ghostify.lnk"
!define APPS "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ghostify"
; The same as in src/windows/autostart.rs.
!define STARTUP_APPS "Software\Microsoft\Windows\CurrentVersion\Run"
!define APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
!define AT_LOGIN '"${PROGRAM}" --in-tray'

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

!define MUI_ICON "ghostify.ico"
!define MUI_UNICON "ghostify.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "setup_side.bmp"
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_PAGE_HEADER_TEXT "Install Ghostify"
!define MUI_PAGE_HEADER_SUBTEXT "Only for you. No administrator password needed."
!define MUI_COMPONENTSPAGE_TEXT_TOP "Ghostify will be in your Start menu. Tick Desktop shortcut to have it on your desktop too."
!define MUI_COMPONENTSPAGE_TEXT_COMPLIST "Install:"
!define MUI_FINISHPAGE_RUN "${PROGRAM}"
!define MUI_FINISHPAGE_RUN_TEXT "Open Ghostify"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Your settings and sign-in stay on this computer, in case you come back."
!insertmacro MUI_UNPAGE_CONFIRM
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

Section "Ghostify"
    SectionIn RO
    !insertmacro WaitUntilClosed
    SetOutPath "$INSTDIR"
    File "/oname=Ghostify.exe" "${OUT}/Ghostify.exe"
    File "../../LICENSE"
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateShortcut "${START_MENU}" "${PROGRAM}"
    ; The desktop section below puts it back if it is wanted.
    Delete "${DESKTOP}"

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

Section /o "Desktop shortcut" DesktopShortcut
    CreateShortcut "${DESKTOP}" "${PROGRAM}"
SectionEnd

Function .onInit
    ${IfNot} ${RunningX64}
    ${OrIfNot} ${AtLeastBuild} 19041
        MessageBox MB_OK|MB_ICONSTOP "Ghostify needs 64-bit Windows 10 (version 2004) or newer." /SD IDOK
        Abort
    ${EndIf}
    ${If} ${FileExists} "${DESKTOP}"
        !insertmacro SelectSection ${DesktopShortcut}
    ${EndIf}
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
SectionEnd
