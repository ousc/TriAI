; Included by the Tauri Unicode NSIS template. Resolve the source directory
; while processing this include, before the macro is expanded in installer.nsi.
!define TRIAI_RUNTIME_DIR "${__FILEDIR__}\assets"
!include "${__FILEDIR__}\installed.nsh"
!include "${__FILEDIR__}\welcome.nsh"

!macro NSIS_HOOK_PREINSTALL
  Push $R0
  Push $R1
  StrCpy $R1 "$(TriAILogError)"
  ClearErrors
  CreateDirectory "$LOCALAPPDATA\triAI"
  FileOpen $R0 "$LOCALAPPDATA\triAI\offline-install.log" a
  IfErrors triai_install_stop
  FileSeek $R0 0 END
  FileWriteUTF16LE /BOM $R0 "Starting x64 prerequisites$\r$\n"
  IfErrors triai_log_fail
  InitPluginsDir
  StrCmp $PLUGINSDIR "" triai_temp_fail
  ClearErrors
  SetOutPath "$PLUGINSDIR"
  IfErrors triai_temp_fail
  File /oname=$PLUGINSDIR\VC_redist.x64.exe "${TRIAI_RUNTIME_DIR}\VC_redist.x64.exe"
  File /oname=$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstallerX64.exe "${TRIAI_RUNTIME_DIR}\MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
  IfErrors triai_temp_fail

  DetailPrint "$(TriAIVC)"
  FileWriteUTF16LE $R0 "Installing Visual C++ x64$\r$\n"
  ExecWait '"$PLUGINSDIR\VC_redist.x64.exe" /install /quiet /norestart' $R1
  IfErrors triai_runtime_fail
  FileWriteUTF16LE $R0 "Visual C++ exit=$R1$\r$\n"
  StrCmp $R1 3010 triai_reboot
  IfErrors triai_log_fail
  StrCmp $R1 0 0 triai_runtime_fail

  Call TriAIHasWebView
  StrCmp $R1 1 triai_runtime_ready
  DetailPrint "$(TriAIWeb)"
  FileWriteUTF16LE $R0 "Installing WebView2 x64$\r$\n"
  IfErrors triai_log_fail
  ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstallerX64.exe" /silent /install' $R1
  IfErrors triai_runtime_fail
  FileWriteUTF16LE $R0 "WebView2 exit=$R1$\r$\n"
  IfErrors triai_log_fail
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
  triai_log_fail:
    StrCpy $R1 "$(TriAILogError)"
    Goto triai_install_close
  triai_temp_fail:
    StrCpy $R1 "$(TriAITempError)"
    FileWriteUTF16LE $R0 "Cannot prepare runtime files in the temporary folder.$\r$\n"
    Goto triai_install_close
  triai_dir_fail:
    StrCpy $R1 "$(TriAIInstallDirError)"
    FileWriteUTF16LE $R0 "Cannot access the installation folder.$\r$\n"
    Goto triai_install_close
  triai_runtime_fail:
    StrCpy $R1 "$(TriAIRuntimeError)"
    FileWriteUTF16LE $R0 "Offline prerequisite failed; application installation stopped.$\r$\n"
  triai_install_close:
    FileClose $R0
  triai_install_stop:
    StrCmp $PassiveMode 1 +2
    MessageBox MB_OK|MB_ICONSTOP "$R1" /SD IDOK
    SetErrorLevel 1
    Quit
  triai_runtime_ready:
    ClearErrors
    SetOutPath "$INSTDIR"
    IfErrors triai_dir_fail
    FileWriteUTF16LE $R0 "WebView2 registered; prerequisites complete.$\r$\n"
    IfErrors triai_log_fail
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
  IntCmp $R3 ${NSIS_MAX_STRLEN} triai_path_fail 0 triai_path_fail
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
  triai_path_fail:
    StrCpy $R3 "$(TriAIPathError)"
    StrCpy $R1 "Installation path too long: $R2"
    Goto triai_layout_log
  triai_layout_empty:
    FileClose $R0
  triai_layout_fail:
    StrCpy $R3 "$(TriAILayoutError)"
    StrCpy $R1 "Installed file missing, unreadable or wrong size: $R2"
  triai_layout_log:
    ClearErrors
    FileOpen $R0 "$LOCALAPPDATA\triAI\offline-install.log" a
    IfErrors triai_layout_stop
    FileSeek $R0 0 END
    FileWriteUTF16LE /BOM $R0 "$R1$\r$\n"
    FileClose $R0
  triai_layout_stop:
    StrCmp $PassiveMode 1 +2
    MessageBox MB_OK|MB_ICONSTOP "$R3" /SD IDOK
    SetErrorLevel 1
    Quit
  triai_layout_ready:
    ClearErrors
    Pop $R3
    Pop $R2
    Pop $R1
    Pop $R0
!macroend

; $R1 in: EdgeUpdate pv. Out: 1 for four decimal version components
; (each 0..65535) with at least one nonzero digit, otherwise 0.
Function TriAIValidWebViewVersion
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  Push $R6
  Push $R7
  StrCpy $R2 0 ; character offset
  StrCpy $R3 0 ; completed components
  StrCpy $R7 0 ; any nonzero digit
  triai_pv_component:
    StrCpy $R5 0
    StrCpy $R6 0
  triai_pv_read:
    StrCpy $R4 $R1 1 $R2
    StrCmpS $R4 "" triai_pv_separator
    StrCmpS $R4 "." triai_pv_separator
    StrCmpS $R4 "0" triai_pv_digit
    StrCmpS $R4 "1" triai_pv_digit
    StrCmpS $R4 "2" triai_pv_digit
    StrCmpS $R4 "3" triai_pv_digit
    StrCmpS $R4 "4" triai_pv_digit
    StrCmpS $R4 "5" triai_pv_digit
    StrCmpS $R4 "6" triai_pv_digit
    StrCmpS $R4 "7" triai_pv_digit
    StrCmpS $R4 "8" triai_pv_digit
    StrCmpS $R4 "9" triai_pv_digit triai_pv_invalid
  triai_pv_digit:
    IntOp $R6 $R6 + 1
    IntCmp $R6 5 0 0 triai_pv_invalid
    IntOp $R5 $R5 * 10
    IntOp $R5 $R5 + $R4
    IntCmp $R5 65535 0 0 triai_pv_invalid
    IntOp $R7 $R7 | $R4
    IntOp $R2 $R2 + 1
    Goto triai_pv_read
  triai_pv_separator:
    StrCmp $R6 0 triai_pv_invalid
    IntOp $R3 $R3 + 1
    StrCmpS $R4 "" triai_pv_end
    StrCmp $R3 4 triai_pv_invalid
    IntOp $R2 $R2 + 1
    Goto triai_pv_component
  triai_pv_end:
    StrCmp $R3 4 0 triai_pv_invalid
    StrCmp $R7 0 triai_pv_invalid
    StrCpy $R1 1
    Goto triai_pv_done
  triai_pv_invalid:
    StrCpy $R1 0
  triai_pv_done:
    Pop $R7
    Pop $R6
    Pop $R5
    Pop $R4
    Pop $R3
    Pop $R2
FunctionEnd

Function TriAIHasWebView
  SetRegView 32
  ClearErrors
  ReadRegStr $R1 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  IfErrors triai_check_user
  Call TriAIValidWebViewVersion
  StrCmp $R1 1 triai_webview_done
  triai_check_user:
    ClearErrors
    ReadRegStr $R1 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
    IfErrors triai_webview_missing
    Call TriAIValidWebViewVersion
    Goto triai_webview_done
  triai_webview_missing:
    StrCpy $R1 0
  triai_webview_done:
    SetRegView lastused
    ClearErrors
FunctionEnd
