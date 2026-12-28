; Included by the Tauri Unicode NSIS template. Resolve the source directory
; while processing this include, before the macro is expanded in installer.nsi.
!define TRIAI_RUNTIME_DIR "${__FILEDIR__}\assets"
!include "${__FILEDIR__}\installed.nsh"
!include "${__FILEDIR__}\welcome.nsh"

!ifndef TRIAI_VC_MAJOR
  !error "Missing approved Visual C++ major version"
!endif
!ifndef TRIAI_VC_MINOR
  !error "Missing approved Visual C++ minor version"
!endif
!ifndef TRIAI_VC_BUILD
  !error "Missing approved Visual C++ build number"
!endif
!ifndef TRIAI_VC_REVISION
  !error "Missing approved Visual C++ revision"
!endif
!define TRIAI_VC_KEY "SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64"
!define TRIAI_VC_REQUIRED "${TRIAI_VC_MAJOR}.${TRIAI_VC_MINOR}.${TRIAI_VC_BUILD}.${TRIAI_VC_REVISION}"

; $R0 is the open prerequisite log. Return 1 in $R1 only for a complete
; machine-wide x64 registration at least as new as the approved package.
; Registry failures mean unavailable. Only a log failure sets the error flag.
Function TriAIHasVC
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  SetRegView 64
  ClearErrors
  ReadRegDWORD $R1 HKLM "${TRIAI_VC_KEY}" "Installed"
  IfErrors triai_vc_missing
  StrCmp $R1 1 0 triai_vc_missing
  ReadRegDWORD $R2 HKLM "${TRIAI_VC_KEY}" "Major"
  IfErrors triai_vc_missing
  ReadRegDWORD $R3 HKLM "${TRIAI_VC_KEY}" "Minor"
  IfErrors triai_vc_missing
  ReadRegDWORD $R4 HKLM "${TRIAI_VC_KEY}" "Bld"
  IfErrors triai_vc_missing
  ReadRegDWORD $R5 HKLM "${TRIAI_VC_KEY}" "Rbld"
  IfErrors triai_vc_missing
  IntCmpU $R2 65535 0 0 triai_vc_missing
  IntCmpU $R3 65535 0 0 triai_vc_missing
  IntCmpU $R4 65535 0 0 triai_vc_missing
  IntCmpU $R5 65535 0 0 triai_vc_missing
  FileWriteUTF16LE $R0 "Visual C++ x64 installed=$R2.$R3.$R4.$R5 required=${TRIAI_VC_REQUIRED}$\r$\n"
  IntCmpU $R2 ${TRIAI_VC_MAJOR} 0 triai_vc_old triai_vc_ready
  IntCmpU $R3 ${TRIAI_VC_MINOR} 0 triai_vc_old triai_vc_ready
  IntCmpU $R4 ${TRIAI_VC_BUILD} 0 triai_vc_old triai_vc_ready
  IntCmpU $R5 ${TRIAI_VC_REVISION} triai_vc_ready triai_vc_old triai_vc_ready
  triai_vc_missing:
    ClearErrors
    FileWriteUTF16LE $R0 "Visual C++ x64 registration missing or invalid; required=${TRIAI_VC_REQUIRED}$\r$\n"
  triai_vc_old:
    StrCpy $R1 0
    Goto triai_vc_done
  triai_vc_ready:
    StrCpy $R1 1
  triai_vc_done:
    SetRegView lastused
    Pop $R5
    Pop $R4
    Pop $R3
    Pop $R2
FunctionEnd

; $0 is a single character. Do not coerce a nonnumeric string to zero.
!macro TriAIDigit YES NO
  StrCmpS $0 "0" ${YES}
  StrCmpS $0 "1" ${YES}
  StrCmpS $0 "2" ${YES}
  StrCmpS $0 "3" ${YES}
  StrCmpS $0 "4" ${YES}
  StrCmpS $0 "5" ${YES}
  StrCmpS $0 "6" ${YES}
  StrCmpS $0 "7" ${YES}
  StrCmpS $0 "8" ${YES}
  StrCmpS $0 "9" ${YES} ${NO}
!macroend

; Check existing ancestors before extracting or running prerequisites.
; The installed host still pins handles and checks each resource itself.
Function TriAIInstallPath
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  StrCpy $R1 "$(TriAIPathError)"
  StrLen $0 $INSTDIR
  IntOp $0 $0 + ${TRIAI_MAX_INSTALLED_SUFFIX}
  IntCmp $0 ${NSIS_MAX_STRLEN} triai_check_done 0 triai_check_done
  StrCpy $R1 "$(TriAILocalPath)"
  StrCpy $0 $INSTDIR 2 1
  StrCmp $0 ":\" 0 triai_check_done
  StrCpy $0 $INSTDIR 1
  StrCpy $1 "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
  triai_drive_letter:
    StrCpy $2 $1 1
    StrCmp $2 "" triai_check_done
    StrCmpS $0 $2 triai_drive_ready
    StrCpy $1 $1 "" 1
    Goto triai_drive_letter
  triai_drive_ready:
  StrCpy $0 $INSTDIR
  System::Call 'kernel32::GetFullPathNameW(w r0, i ${NSIS_MAX_STRLEN}, w .r2, p 0)i.r1'
  IntCmp $1 3 triai_check_done triai_check_done 0
  IntCmp $1 ${NSIS_MAX_STRLEN} triai_check_done 0 triai_check_done
  StrCmp $2 $INSTDIR 0 triai_check_done
  StrCpy $0 $INSTDIR 2
  System::Call 'kernel32::QueryDosDeviceW(w r0, w .r2, i ${NSIS_MAX_STRLEN})i.r1'
  StrCmp $1 0 triai_check_done
  StrLen $1 "\Device\HarddiskVolume"
  StrCpy $0 $2 $1
  StrCmpS $0 "\Device\HarddiskVolume" 0 triai_check_done
  StrCpy $0 $2 1 $1
  triai_volume_digit:
    !insertmacro TriAIDigit triai_volume_next triai_check_done
  triai_volume_next:
    IntOp $1 $1 + 1
    StrCpy $0 $2 1 $1
    StrCmp $0 "" 0 triai_volume_digit
  StrCpy $0 $INSTDIR 3
  System::Call 'kernel32::GetDriveTypeW(w r0)i.r1'
  StrCmp $1 3 0 triai_check_done

  ; Check the entire spelling before probing the first missing directory.
  ; Reserve three directory levels for staged\assets\grammar.
  StrCpy $3 3
  StrCpy $7 0
  triai_name_start:
    IntOp $7 $7 + 1
    IntCmp $7 253 0 0 triai_check_done
    StrCpy $4 0
    StrCpy $5 ""
    StrCpy $6 0
  triai_name_char:
    StrCpy $0 $INSTDIR 1 $3
    StrCmp $0 "" triai_name_end
    StrCmp $0 "\" triai_name_end
    StrCmp $0 "/" triai_check_done
    StrCmp $0 ":" triai_check_done
    StrCmp $0 '"' triai_check_done
    StrCmp $0 "*" triai_check_done
    StrCmp $0 "?" triai_check_done
    StrCmp $0 "<" triai_check_done
    StrCmp $0 ">" triai_check_done
    StrCmp $0 "|" triai_check_done
    ; CT_CTYPE1 / C1_CNTRL. Spaces and Unicode letters remain valid.
    System::Call 'kernel32::GetStringTypeW(i 1, w r0, i 1, *i .r1)i.r2'
    StrCmp $2 0 triai_check_done
    IntOp $1 $1 & 0x20
    StrCmp $1 0 0 triai_check_done
    IntOp $4 $4 + 1
    IntCmp $4 255 0 0 triai_check_done
    StrCmp $6 1 triai_name_advance
    StrCmp $0 "." 0 triai_stem_char
    StrCpy $6 1
    Goto triai_name_advance
  triai_stem_char:
    StrCpy $5 "$5$0"
  triai_name_advance:
    IntOp $3 $3 + 1
    Goto triai_name_char
  triai_name_end:
    StrCmp $4 0 triai_check_done
    IntOp $1 $3 - 1
    StrCpy $0 $INSTDIR 1 $1
    StrCmp $0 " " triai_check_done
    StrCmp $0 "." triai_check_done
  triai_trim_stem:
    StrCpy $0 $5 1 -1
    StrCmp $0 " " 0 triai_device_name
    StrCpy $5 $5 -1
    Goto triai_trim_stem
  triai_device_name:
    StrCmp $5 "CON" triai_check_done
    StrCmp $5 "NUL" triai_check_done
    StrCmp $5 "PRN" triai_check_done
    StrCmp $5 "AUX" triai_check_done
    StrCmp $5 "CONIN$$" triai_check_done
    StrCmp $5 "CONOUT$$" triai_check_done
    StrCmp $5 "CLOCK$$" triai_check_done
    StrLen $1 $5
    StrCmp $1 4 0 triai_name_ok
    StrCpy $1 $5 3
    StrCmp $1 "COM" triai_port_digit
    StrCmp $1 "LPT" 0 triai_name_ok
  triai_port_digit:
    StrCmp $0 "¹" triai_check_done
    StrCmp $0 "²" triai_check_done
    StrCmp $0 "³" triai_check_done
    !insertmacro TriAIDigit triai_check_done triai_name_ok
  triai_name_ok:
    StrCpy $0 $INSTDIR 1 $3
    StrCmp $0 "" triai_probe_ancestors
    IntOp $3 $3 + 1
    Goto triai_name_start
  triai_probe_ancestors:
    StrCpy $3 3
  triai_next_component:
    IntOp $3 $3 + 1
    StrCpy $0 $INSTDIR 1 $3
    StrCmp $0 "" triai_component
    StrCmp $0 "\" 0 triai_next_component
  triai_component:
    StrCpy $0 $INSTDIR $3
    System::Call 'kernel32::GetFileAttributesW(w r0)i.r1 ?e'
    Pop $2
    StrCmp $1 -1 0 triai_existing
    ; Only a missing file or path is safe to create.
    StrCmp $2 2 triai_check_ok
    StrCmp $2 3 triai_check_ok triai_check_done
  triai_existing:
    IntOp $1 $1 & 0x410
    IntCmp $1 16 0 triai_check_done triai_check_done
    StrCpy $0 $INSTDIR 1 $3
    StrCmp $0 "" 0 triai_next_component
  triai_check_ok:
    StrCpy $R1 ""
  triai_check_done:
    Pop $7
    Pop $6
    Pop $5
    Pop $4
    Pop $3
    Pop $2
    Pop $1
    Pop $0
FunctionEnd

; Fixed prerequisite filename in $R1 and independently approved SHA-256 in $R2.
; Hold the verified file without write/delete sharing through ExecWait.
Function TriAIExecuteRuntime
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9
  StrCpy $8 -1
  StrCpy $0 "$PLUGINSDIR\$R1"
  StrCpy $1 -1
  ClearErrors
  ; GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING, OPEN_REPARSE_POINT.
  System::Call 'kernel32::CreateFileW(w r0,i 0x80000000,i 1,p 0,i 3,i 0x00200000,p 0)p.r1'
  StrCmp $1 -1 triai_pin_done
  StrCmp $1 0 triai_pin_done
  System::Call 'kernel32::GetFileAttributesW(w r0)i.r9'
  IntOp $9 $9 & 0x410
  StrCmp $9 0 0 triai_pin_close
  StrCpy $9 -1
  System::Call '$SYSDIR\bcrypt.dll::BCryptOpenAlgorithmProvider(*p .r2,w "SHA256",p 0,i 0)i.r9'
  StrCmp $9 0 0 triai_pin_close
  StrCpy $9 -1
  System::Call '$SYSDIR\bcrypt.dll::BCryptCreateHash(p r2,*p .r3,p 0,i 0,p 0,i 0,i 0)i.r9'
  StrCmp $9 0 0 triai_pin_provider
  System::Alloc 65536
  Pop $4
  StrCmp $4 0 triai_pin_hash
  StrCmp $4 "" triai_pin_hash
  triai_pin_read:
    StrCpy $9 0
    System::Call 'kernel32::ReadFile(p r1,p r4,i 65536,*i .r5,p 0)i.r9'
    StrCmp $9 0 triai_pin_free
    StrCmp $5 0 triai_pin_finish
    StrCpy $9 -1
    System::Call '$SYSDIR\bcrypt.dll::BCryptHashData(p r3,p r4,i r5,i 0)i.r9'
    StrCmp $9 0 triai_pin_read triai_pin_free
  triai_pin_finish:
    StrCpy $9 -1
    System::Call '$SYSDIR\bcrypt.dll::BCryptFinishHash(p r3,p r4,i 32,i 0)i.r9'
    StrCmp $9 0 0 triai_pin_free
    ; CRYPT_STRING_HEXRAW | CRYPT_STRING_NOCRLF
    StrCpy $7 65
    StrCpy $9 0
    System::Call '$SYSDIR\crypt32.dll::CryptBinaryToStringW(p r4,i 32,i 0x4000000c,w .r6,*i r7)i.r9'
    StrCmp $9 0 triai_pin_free
    StrLen $5 $6
    StrCmp $5 64 0 triai_pin_free
    StrCmp $6 $R2 0 triai_pin_free
    ClearErrors
    FileWriteUTF16LE $R0 "Verified $R1 SHA256=$R2$\r$\n"
    IfErrors triai_pin_free
    StrCmpS $R1 "VC_redist.x64.exe" 0 triai_pin_webview
    ExecWait '"$0" /install /quiet /norestart' $8
    Goto triai_pin_executed
  triai_pin_webview:
    StrCmpS $R1 "MicrosoftEdgeWebView2RuntimeInstallerX64.exe" 0 triai_pin_free
    ExecWait '"$0" /silent /install' $8
  triai_pin_executed:
    IfErrors 0 triai_pin_free
    StrCpy $8 -1
  triai_pin_free:
    System::Free $4
  triai_pin_hash:
    System::Call '$SYSDIR\bcrypt.dll::BCryptDestroyHash(p r3)i.r9'
  triai_pin_provider:
    System::Call '$SYSDIR\bcrypt.dll::BCryptCloseAlgorithmProvider(p r2,i 0)i.r9'
  triai_pin_close:
    System::Call 'kernel32::CloseHandle(p r1)i.r9'
  triai_pin_done:
    StrCmp $8 -1 0 triai_pin_return
    FileWriteUTF16LE $R0 "Offline runtime verification or launch failed: $R1$\r$\n"
  triai_pin_return:
    StrCpy $R1 $8
    Pop $9
    Pop $8
    Pop $7
    Pop $6
    Pop $5
    Pop $4
    Pop $3
    Pop $2
    Pop $1
    Pop $0
FunctionEnd

!macro NSIS_HOOK_PREINSTALL
  Push $R0
  Push $R1
  Push $R2
  StrCpy $R1 "$(TriAILogError)"
  ClearErrors
  CreateDirectory "$LOCALAPPDATA\triAI"
  FileOpen $R0 "$LOCALAPPDATA\triAI\offline-install.log" a
  IfErrors triai_install_stop
  FileSeek $R0 0 END
  FileWriteUTF16LE /BOM $R0 "Starting x64 prerequisites$\r$\n"
  IfErrors triai_log_fail
  Call TriAIInstallPath
  StrCmp $R1 "" triai_path_ready
  FileWriteUTF16LE $R0 "Installation path rejected before prerequisites.$\r$\n"
  Goto triai_install_close
  triai_path_ready:
  ClearErrors
  InitPluginsDir
  StrCmp $PLUGINSDIR "" triai_temp_fail
  ClearErrors
  SetOutPath "$PLUGINSDIR"
  IfErrors triai_temp_fail
  File /oname=$PLUGINSDIR\VC_redist.x64.exe "${TRIAI_RUNTIME_DIR}\VC_redist.x64.exe"
  File /oname=$PLUGINSDIR\MicrosoftEdgeWebView2RuntimeInstallerX64.exe "${TRIAI_RUNTIME_DIR}\MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
  IfErrors triai_temp_fail

  Call TriAIHasVC
  IfErrors triai_log_fail
  StrCmp $R1 1 triai_check_webview
  DetailPrint "$(TriAIVC)"
  FileWriteUTF16LE $R0 "Installing Visual C++ x64$\r$\n"
  IfErrors triai_log_fail
  StrCpy $R1 "VC_redist.x64.exe"
  StrCpy $R2 "${TRIAI_VC_PIN}"
  Call TriAIExecuteRuntime
  StrCmp $R1 -1 triai_runtime_fail
  FileWriteUTF16LE $R0 "Visual C++ exit=$R1$\r$\n"
  StrCmp $R1 3010 triai_reboot
  IfErrors triai_log_fail
  StrCmp $R1 0 0 triai_runtime_fail
  Call TriAIHasVC
  IfErrors triai_log_fail
  StrCmp $R1 1 0 triai_runtime_fail

  triai_check_webview:
  Call TriAIHasWebView
  StrCmp $R1 1 triai_runtime_ready
  DetailPrint "$(TriAIWeb)"
  FileWriteUTF16LE $R0 "Installing WebView2 x64$\r$\n"
  IfErrors triai_log_fail
  StrCpy $R1 "MicrosoftEdgeWebView2RuntimeInstallerX64.exe"
  StrCpy $R2 "${TRIAI_WEBVIEW_PIN}"
  Call TriAIExecuteRuntime
  StrCmp $R1 -1 triai_runtime_fail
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
    ; Prerequisites may take minutes. Recheck before SetOutPath creates
    ; any missing components or makes this the installation directory.
    Call TriAIInstallPath
    StrCmp $R1 "" triai_write_ready
    FileWriteUTF16LE $R0 "Installation path rejected after prerequisites.$\r$\n"
    Goto triai_install_close
  triai_write_ready:
    ClearErrors
    SetOutPath "$INSTDIR"
    IfErrors triai_dir_fail
    FileWriteUTF16LE $R0 "WebView2 registered; prerequisites complete.$\r$\n"
    IfErrors triai_log_fail
    FileClose $R0
    ClearErrors
    Pop $R2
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
