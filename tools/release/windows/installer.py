"""Per-user Windows distribution, sharing runtime and payload checks with verification."""
from pathlib import PureWindowsPath
import re

HEADER = r'''Unicode true
RequestExecutionLevel user
Name "TriAI"
OutFile "triAI-windows-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\TriAI"
'''
WELCOME = r'''!define MUI_WELCOMEPAGE_TITLE "安装 TriAI"
!define MUI_WELCOMEPAGE_TEXT "需要 Microsoft Edge WebView2 和 Visual C++ x64 运行库。$\r$\n$\r$\n请选择新的安装目录。更新已有版本时，请先卸载旧版，工作区数据会保留。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
'''
FINISH = r'''  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\TriAI.lnk" "$INSTDIR\triai-desktop.exe"
  WriteRegStr HKCU "${REGKEY}" "DisplayName" "TriAI"
  WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\triai-desktop.exe"
  WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
SectionEnd

Section "Uninstall"
  SetRegView 64
  DeleteRegKey HKCU "${REGKEY}"
  Delete "$SMPROGRAMS\TriAI.lnk"
  Delete "$INSTDIR\Uninstall.exe"
'''


def public_setup(installer, section, expected, version):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("invalid NSIS version")
    script = [HEADER, '!define VERSION "' + version + '"\n',
              r'!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TriAI"' + '\n',
              installer, WELCOME, section, FINISH]
    folders = set()
    for name in sorted(expected):
        path = PureWindowsPath(name)
        if (not re.fullmatch(r"[A-Za-z0-9_./-]+", name) or path.is_absolute()
                or path.root or ".." in path.parts or path.as_posix() != name):
            raise ValueError("unsafe NSIS filename")
        script.append(f'  Delete "$INSTDIR\\{path}"\n')
        folders.update(p for p in path.parents if p.parts)
    # No recursive deletion. Unknown files and workspace data are retained.
    for folder in sorted(folders, key=lambda p: (-len(p.parts), str(p))):
        script.append(f'  RMDir "$INSTDIR\\{folder}"\n')
    return "".join(script) + '  RMDir "$INSTDIR"\nSectionEnd\n'
