; The installer: for this user only, so Windows asks for no administrator. Upgrades in place; settings stay when it is removed.
Unicode true
ManifestDPIAware true
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
Name "TerminalVibe"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\TerminalVibe"
InstallDirRegKey HKCU "Software\TerminalVibe" "Folder"
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 64
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "TerminalVibe"
VIAddVersionKey "FileDescription" "TerminalVibe setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "TerminalVibe"
!define UN "Software\Microsoft\Windows\CurrentVersion\Uninstall\TerminalVibe"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\terminalvibe-native.exe"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "French"

; A program that runs can't be replaced.
!macro closed un
Function ${un}closed
  again:
  ${If} ${FileExists} "$INSTDIR\terminalvibe-native.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\terminalvibe-native.exe" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "TerminalVibe is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY again
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
FunctionEnd
!macroend
!insertmacro closed ""
!insertmacro closed "un."

Section "TerminalVibe" Main
  SectionIn RO
  Call closed
  SetOutPath "$INSTDIR"
  File /r "${FROM}\*.*"
  CreateShortcut "$SMPROGRAMS\TerminalVibe.lnk" "$INSTDIR\terminalvibe-native.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\TerminalVibe" "Folder" "$INSTDIR"
  WriteRegStr HKCU "${UN}" "DisplayName" "TerminalVibe"
  WriteRegStr HKCU "${UN}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UN}" "Publisher" "TerminalVibe"
  WriteRegStr HKCU "${UN}" "DisplayIcon" "$INSTDIR\terminalvibe-native.exe"
  WriteRegStr HKCU "${UN}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UN}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UN}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UN}" "NoModify" 1
  WriteRegDWORD HKCU "${UN}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UN}" "EstimatedSize" $0
SectionEnd
Section "Shortcut on the desktop" Desk
  CreateShortcut "$DESKTOP\TerminalVibe.lnk" "$INSTDIR\terminalvibe-native.exe"
SectionEnd

; Only what was installed goes: the folder may hold something of the user's.
Section "Uninstall"
  Call un.closed
  Delete "$INSTDIR\terminalvibe-native.exe"
  Delete "$INSTDIR\terminalvibe-web.exe"
  Delete "$INSTDIR\libcef.dll"
  Delete "$INSTDIR\chrome_elf.dll"
  Delete "$INSTDIR\libEGL.dll"
  Delete "$INSTDIR\libGLESv2.dll"
  Delete "$INSTDIR\d3dcompiler_47.dll"
  Delete "$INSTDIR\dxcompiler.dll"
  Delete "$INSTDIR\dxil.dll"
  Delete "$INSTDIR\vk_swiftshader.dll"
  Delete "$INSTDIR\vulkan-1.dll"
  Delete "$INSTDIR\resources.pak"
  Delete "$INSTDIR\chrome_100_percent.pak"
  Delete "$INSTDIR\chrome_200_percent.pak"
  Delete "$INSTDIR\icudtl.dat"
  Delete "$INSTDIR\v8_context_snapshot.bin"
  Delete "$INSTDIR\vk_swiftshader_icd.json"
  Delete "$INSTDIR\LICENSE.chromium.txt"
  Delete "$INSTDIR\START-HERE.txt"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$INSTDIR\locales\*.pak"
  RMDir "$INSTDIR\locales"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\TerminalVibe.lnk"
  Delete "$DESKTOP\TerminalVibe.lnk"
  DeleteRegKey HKCU "${UN}"
  DeleteRegKey HKCU "Software\TerminalVibe"
SectionEnd
