; Installer for all users. Build it with build-installer.ps1, which passes
; VERSION, SOURCE_EXE, SOURCE_ICON and OUT_FILE.
; /DPER_USER builds one for the current user only, to try the script without administrator rights.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\RustUninstall"

!macro SelectScope
  SetRegView 64
  !ifdef PER_USER
    SetShellVarContext current
  !else
    SetShellVarContext all
  !endif
!macroend

!ifdef PER_USER
  RequestExecutionLevel user
!else
  RequestExecutionLevel admin
!endif

Name "RustUninstall"
OutFile "${OUT_FILE}"
Icon "${SOURCE_ICON}"
UninstallIcon "${SOURCE_ICON}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "RustUninstall"
VIAddVersionKey /LANG=1033 "FileDescription" "RustUninstall installer"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Apache-2.0"

!define MUI_ICON "${SOURCE_ICON}"
!define MUI_UNICON "${SOURCE_ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\RustUninstall.exe"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; The first language is used where Windows runs in any other.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "TradChinese"

LangString DesktopSection ${LANG_ENGLISH} "Desktop shortcut"
LangString DesktopSection ${LANG_TRADCHINESE} "桌面捷徑"
LangString AppRunning ${LANG_ENGLISH} "RustUninstall is running. Close it and try again."
LangString AppRunning ${LANG_TRADCHINESE} "RustUninstall 正在執行。請關閉後再試一次。"
LangString Needs64Bit ${LANG_ENGLISH} "RustUninstall needs 64-bit Windows."
LangString Needs64Bit ${LANG_TRADCHINESE} "RustUninstall 需要 64 位元的 Windows。"

; Windows keeps a running program's file from being written, which tells that it runs.
!macro WaitUntilClosed
  ${Do}
    ClearErrors
    ${IfNot} ${FileExists} "$INSTDIR\RustUninstall.exe"
      ${Break}
    ${EndIf}
    FileOpen $0 "$INSTDIR\RustUninstall.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(AppRunning)" /SD IDCANCEL IDRETRY +3
      SetErrorLevel 2
      Abort
  ${Loop}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "$(Needs64Bit)" /SD IDOK
    Abort
  ${EndIf}
  !insertmacro SelectScope
  ; A folder given with /D wins, then the one of an earlier installation.
  ${If} $INSTDIR == ""
    ReadRegStr $INSTDIR SHCTX "${UNINSTALL_KEY}" "InstallLocation"
  ${EndIf}
  ${If} $INSTDIR == ""
    !ifdef PER_USER
      StrCpy $INSTDIR "$LOCALAPPDATA\Programs\RustUninstall"
    !else
      StrCpy $INSTDIR "$PROGRAMFILES64\RustUninstall"
    !endif
  ${EndIf}
FunctionEnd

Section "RustUninstall"
  SectionIn RO
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "/oname=RustUninstall.exe" "${SOURCE_EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\RustUninstall.lnk" "$INSTDIR\RustUninstall.exe"

  WriteRegStr SHCTX "${UNINSTALL_KEY}" "DisplayName" "RustUninstall"
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\RustUninstall.exe"
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "Publisher" "tavricccc"
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr SHCTX "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD SHCTX "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD SHCTX "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Section /o "$(DesktopSection)"
  CreateShortcut "$DESKTOP\RustUninstall.lnk" "$INSTDIR\RustUninstall.exe"
SectionEnd

Function un.onInit
  !insertmacro SelectScope
FunctionEnd

Section "Uninstall"
  !insertmacro WaitUntilClosed
  DeleteRegKey SHCTX "${UNINSTALL_KEY}"
  Delete "$SMPROGRAMS\RustUninstall.lnk"
  Delete "$DESKTOP\RustUninstall.lnk"
  Delete "$INSTDIR\RustUninstall.exe"
  Delete "$INSTDIR\uninstall.exe"
  ; Only when empty: the user may have chosen a folder that holds other things.
  RMDir "$INSTDIR"
SectionEnd
