; Included by the Tauri Unicode NSIS template. Resolve the source directory
; while processing this include, before the macro is expanded in installer.nsi.
!define TRIAI_RUNTIME_DIR "${__FILEDIR__}\assets"
!include "${__FILEDIR__}\installed.nsh"
!include "${__FILEDIR__}\welcome.nsh"

!macro NSIS_HOOK_PREINSTALL
  Push $R0
  Push $R1
  ClearErrors
  CreateDirectory "$LOCALAPPDATA\triAI"
  FileOpen $R0 "$LOCALAPPDATA\triAI\offline-install.log" a
  IfErrors triai_no_log
  FileSeek $R0 0 END
  FileWriteUTF16LE /BOM $R0 "Starting x64 prerequisites$\r$\n"
  IfErrors triai_runtime_fail
  InitPluginsDir
  ClearErrors
  SetOutPath "$PLUGINSDIR"
  IfErrors triai_runtime_fail
  File /oname=$PLUGINSDIR\VC_redist.x64.exe "${TRIAI_RUNTIME_DIR}\VC_redist.x64.exe"
  File /oname=$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstallerX64.exe "${TRIAI_RUNTIME_DIR}\MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
  IfErrors triai_runtime_fail

  DetailPrint "$(TriAIVC)"
  FileWriteUTF16LE $R0 "Installing Visual C++ x64$\r$\n"
  ExecWait '"$PLUGINSDIR\VC_redist.x64.exe" /install /quiet /norestart' $R1
  IfErrors triai_runtime_fail
  FileWriteUTF16LE $R0 "Visual C++ exit=$R1$\r$\n"
  StrCmp $R1 3010 triai_reboot
  StrCmp $R1 0 0 triai_runtime_fail

  Call TriAIHasWebView
  StrCmp $R1 1 triai_runtime_ready
  DetailPrint "$(TriAIWeb)"
  FileWriteUTF16LE $R0 "Installing WebView2 x64$\r$\n"
  ClearErrors
  ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstallerX64.exe" /silent /install' $R1
  IfErrors triai_runtime_fail
  FileWriteUTF16LE $R0 "WebView2 exit=$R1$\r$\n"
  StrCmp $R1 0 0 triai_runtime_fail
  Call TriAIHasWebView
  StrCmp $R1 1 triai_runtime_ready triai_runtime_fail

  triai_reboot:
    FileWriteUTF16LE $R0 "Restart required; rerun installer after restart.$\r$\n"
    FileClose $R0
    StrCmp $PassiveMode 1 +2
    MessageBox MB_OK|MB_ICONINFORMATION "$(TriAIRestart)" /SD IDOK
    SetErrorLevel 3010
    Quit
  triai_runtime_fail:
    FileWriteUTF16LE $R0 "Offline prerequisite failed; application installation stopped.$\r$\n"
    FileClose $R0
  triai_no_log:
    StrCmp $PassiveMode 1 +2
    MessageBox MB_OK|MB_ICONSTOP "$(TriAIRuntimeError)" /SD IDOK
    SetErrorLevel 1
    Quit
  triai_runtime_ready:
    SetOutPath "$INSTDIR"
    IfErrors triai_runtime_fail
    FileWriteUTF16LE $R0 "WebView2 registered; prerequisites complete.$\r$\n"
    FileClose $R0
    ClearErrors
    Pop $R1
    Pop $R0
!macroend

; FileReadByte also rejects empty programs and directories. Do not execute
; installed binaries from the installer or depend on a developer PATH.
!macro TriAICheckFile NAME SIZE
  StrCpy $R2 "${NAME}"
  StrLen $R3 $INSTDIR
  StrLen $R1 $R2
  IntOp $R3 $R3 + $R1
  IntOp $R3 $R3 + 1
  IntCmp $R3 ${NSIS_MAX_STRLEN} triai_layout_fail 0 triai_layout_fail
  ClearErrors
  FileOpen $R0 "$INSTDIR\$R2" r
  IfErrors triai_layout_fail
  FileReadByte $R0 $R1
  IfErrors triai_layout_empty
  !if ${SIZE} <= 0
    !error "Missing installed file length"
  !endif
  FileSeek $R0 0 END $R1
  IfErrors triai_layout_empty
  StrCmp $R1 "${SIZE}" 0 triai_layout_empty
  FileClose $R0
!macroend

!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  DetailPrint "$(TriAIChecking)"
  !insertmacro TriAICheckFile "${MAINBINARYNAME}.exe" "$%TRIAI_HOST_BYTES%"
  !insertmacro TriAIPrograms
  Goto triai_layout_ready
  triai_layout_empty:
    FileClose $R0
  triai_layout_fail:
    ClearErrors
    FileOpen $R0 "$LOCALAPPDATA\triAI\offline-install.log" a
    IfErrors triai_layout_stop
    FileSeek $R0 0 END
    FileWriteUTF16LE /BOM $R0 "Installed file missing, unreadable or wrong size: $R2$\r$\n"
    FileClose $R0
  triai_layout_stop:
    StrCmp $PassiveMode 1 +2
    MessageBox MB_OK|MB_ICONSTOP "$(TriAILayoutError)" /SD IDOK
    SetErrorLevel 1
    Quit
  triai_layout_ready:
    ClearErrors
    Pop $R3
    Pop $R2
    Pop $R1
    Pop $R0
!macroend

Function TriAIHasWebView
  SetRegView 32
  ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  StrCmp $R1 "" triai_check_user
  StrCmp $R1 "0.0.0.0" 0 triai_webview_found
  triai_check_user:
    ReadRegStr $R1 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
    StrCmp $R1 "" triai_webview_missing
    StrCmp $R1 "0.0.0.0" triai_webview_missing
  triai_webview_found:
    StrCpy $R1 1
    Goto triai_webview_done
  triai_webview_missing:
    StrCpy $R1 0
  triai_webview_done:
    SetRegView lastused
    ClearErrors
FunctionEnd
