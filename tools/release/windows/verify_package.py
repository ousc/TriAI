"""Full Windows client for a private verification run. No signing or release receipts."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from internal_build import HOST, REPO, _windows_reader, load, preflight, require
from resources import integration_index, static_ssl, verify_validation_resources
from stage_bundle import COMPLETE_PROGRAMS, _stage_snapshot, binary
from verify_artifacts import check_commit, digest, snapshot
from windows import artwork, imports

TARGET = "x86_64-pc-windows-msvc"
OUTPUT = "triAI-windows-x64.exe"


def check_resources(stage, pin, version, *, distribution=False):
    manifest = stage / "resources.json"
    entries = load(manifest)
    assets = stage / "assets"
    if distribution:
        from resources import verify_distribution_resources
        index = verify_distribution_resources(assets, entries, pin, TARGET, version)
    else:
        require(digest(manifest) == pin and entries and all(
            row["redistribute"] is False and row["kind"] != "model" for row in entries),
            "only non-distributable verification resources are allowed")
        verify_validation_resources(assets, entries, pin)
        index = integration_index(assets, entries)
        require(index["target"] == TARGET and index["version"] == version,
                "wrong component inventory")
    static_ssl.check_libraries(TARGET, Path(os.environ["OPENSSL_DIR"]).resolve(strict=True),
                               index["static_openssl"])
    files = {"resources.json": pin}
    for row in entries:
        for field, checksum in (("path", "sha256"), ("license", "license_sha256")):
            key = "assets/" + row[field]
            require(files.setdefault(key, row[checksum]) == row[checksum], "resource collision")
    check_tree(stage, files)
    syntax = "assets/grammar/triai-syntax.exe"
    require(imports.verify(stage / syntax)["sha256"] == files[syntax], "changed grammar")
    return files


def check_tree(folder, expected):
    before = _stage_snapshot(folder, set(expected))
    for name, sha in expected.items():
        require(digest(folder / name) == sha, "unexpected file digest: " + name)
    require(before == _stage_snapshot(folder, set(expected)), "changed directory")


def assemble(work, stage, version, *, distribution=False):
    bins = preflight(TARGET, {"version": version}, package_only=False)
    pin = os.environ["DISTRIBUTION_PIN" if distribution else "VERIFICATION_RESOURCE_PIN"]
    assets = check_resources(stage, pin, version, distribution=distribution)
    reader = _windows_reader(work, TARGET)
    env = dict(os.environ, TRIAI_INSTALLED_READER_SHA256=reader)
    if not distribution:
        env["TRIAI_VALIDATION_RESOURCES_SHA256"] = pin
    payload = work / "payload"
    payload.mkdir()
    shutil.copytree(stage, payload / "staged", symlinks=True)
    expected = {"staged/" + key: value for key, value in assets.items()}

    def include(name, program):
        binary(program, TARGET)
        key = name + ".exe"
        expected[key] = imports.verify(program)["sha256"]
        shutil.copyfile(program, payload / key)
        require(digest(payload / key) == expected[key], "program changed: " + name)

    include("triai-reader", work / "pair/triai-reader.exe")
    require(expected["triai-reader.exe"] == reader, "reader changed before build")
    for name in COMPLETE_PROGRAMS:
        if name == "triai-reader":
            continue
        command = ["cargo", "build", "--release", "--locked", "--target", TARGET,
                   "--target-dir", work / "native", "-p", bins[name], "--bin", name]
        if name in ("triai-daemon", "triai-bootstrap"):
            command.extend(["--features", "native,repository-sync,search-text"])
        subprocess.run(command, cwd=REPO, env=env, check=True)
        include(name, work / "native" / TARGET / "release" / (name + ".exe"))
    env.update(TRIAI_INSTALLED_RESOURCES_SHA256=pin,
               TRIAI_INSTALLED_BOOTSTRAP_SHA256=expected["triai-bootstrap.exe"],
               TRIAI_INSTALLED_DAEMON_SHA256=expected["triai-daemon.exe"],
               TRIAI_INSTALLED_CLI_SHA256=expected["triai.exe"])
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", TARGET,
                    "--target-dir", work / "desktop", "--features", "custom-protocol",
                    "--bin", "triai-desktop"], cwd=HOST, env=env, check=True)
    include("triai-desktop", work / "desktop" / TARGET / "release/triai-desktop.exe")
    check_tree(payload, expected)
    require(check_resources(payload / "staged", pin, version, distribution=distribution) == assets,
            "resource inputs changed during compilation")
    return expected


VERIFY_HEADER = r'''
Unicode true
RequestExecutionLevel user
Name "TriAI · 个人验证版"
OutFile "triAI-windows-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\triAI Verification"
'''
INSTALLER = r'''SetCompressor /SOLID lzma
CRCCheck force
!include "MUI2.nsh"
!include "x64.nsh"
!define MUI_ICON "icon.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "sidebar.bmp"
'''
VERIFY_TITLE = r'''!define MUI_WELCOMEPAGE_TITLE "安装 TriAI 个人验证版"
!define MUI_WELCOMEPAGE_TEXT "此版本仅供本人验证，未经签名，不可分发。$\r$\n$\r$\n安装前需要 WebView2 和 Visual C++ x64 运行库。请选择新的安装目录。"
'''
INSTALL_SECTION = r'''!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"
!include "webview.nsh"

Section
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "需要 64 位 Windows。" /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
  ReadRegDWORD $0 HKLM "SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64" "Installed"
  StrCmp $0 1 +3
    MessageBox MB_OK|MB_ICONSTOP "请先安装 Visual C++ x64 运行库。" /SD IDOK
    Abort
  Call TriAIHasWebView
  StrCmp $R1 1 +3
    MessageBox MB_OK|MB_ICONSTOP "请先安装 Microsoft Edge WebView2 运行库。" /SD IDOK
    Abort
  IfFileExists "$INSTDIR\." 0 +3
    MessageBox MB_OK|MB_ICONSTOP "此目录已存在，请选择新的安装目录。" /SD IDOK
    Abort
  SetOverwrite off
  !include "payload.nsh"
  SetOutPath "$INSTDIR"
'''
VERIFY_END = r'''  IfSilent done
  CreateShortcut "$SMPROGRAMS\TriAI 个人验证版.lnk" "$INSTDIR\triai-desktop.exe"
done:
SectionEnd
'''


SCRIPT = VERIFY_HEADER + INSTALLER + VERIFY_TITLE + INSTALL_SECTION + VERIFY_END


def package(work, expected, commit, version, *, distribution=False):
    artwork.sidebar(work / "sidebar.bmp")
    shutil.copyfile(HOST / "generated/icon.ico", work / "icon.ico")
    # Emit literal install paths. No wildcard copying or dynamic NSIS variables
    # in file names, even if the stage changes between auditing and compression.
    with (work / "payload.nsh").open("x", encoding="ascii") as out:
        for name in sorted(expected):
            require(re.fullmatch(r"[A-Za-z0-9_./-]+", name), "unsafe NSIS filename")
            path = Path(name)
            suffix = "" if not path.parent.parts else "\\" + str(path.parent)
            print(f'SetOutPath "$INSTDIR{suffix}"', file=out)
            print(f'File "payload\\{path}"', file=out)
    # Use the same machine/user WebView registration and version checks as
    # the offline installer, without copying its protected runtime payload.
    hooks = Path(__file__).with_name("runtimes.nsh").read_text(encoding="utf-8")
    functions = []
    for name in ("TriAIValidWebViewVersion", "TriAIHasWebView"):
        start = hooks.index("Function " + name + "\n")
        functions.append(hooks[start:hooks.index("\nFunctionEnd", start)] + "\nFunctionEnd\n")
    (work / "webview.nsh").write_text("\n".join(functions), encoding="utf-8-sig")
    script = SCRIPT
    if distribution:
        from windows.installer import public_setup
        script = public_setup(INSTALLER, INSTALL_SECTION, expected, version)
    (work / "setup.nsi").write_text(script, encoding="utf-8-sig")
    nsis = Path(os.environ["ProgramFiles(x86)"]) / "NSIS/makensis.exe"
    seven = Path(os.environ["ProgramFiles"]) / "7-Zip/7z.exe"
    subprocess.run([nsis, "/NOCONFIG", "/V3", "setup.nsi"], cwd=work, check=True)
    installer = work / OUTPUT
    snapshot(installer)
    sha = digest(installer)
    # The hosted runner need not have WebView2 installed. Read the actual
    # NSIS archive back, excluding only installer UI plug-ins, not app files.
    extracted = work / "解包"
    subprocess.run([seven, "x", "-tNSIS", "-y", "-o" + str(extracted),
                    "-x!$PLUGINSDIR", installer], cwd=work, check=True)
    if distribution:
        # NSIS synthesizes the uninstaller from the compiled setup script.
        # 7-Zip versions differ in whether they reconstruct that extra file.
        uninstaller = extracted / "Uninstall.exe"
        if uninstaller.is_file():
            snapshot(uninstaller)
            expected = {**expected, uninstaller.name: digest(uninstaller)}
    check_tree(extracted, expected)
    system = Path(os.environ["SystemRoot"])
    env = {"SystemRoot": str(system), "PATH": str(system / "System32")}
    for program, flag, identity in (
            ("triai-daemon.exe", "--verify-reader-pair", None),
            ("triai.exe", "version", f"triAI {version} ({commit})"),
            ("triai-analyzer.exe", "--version", f"triai-analyzer {version}")):
        output = subprocess.check_output([extracted / program, flag], cwd=extracted, env=env,
                                         stdin=subprocess.DEVNULL, timeout=30, text=True)
        require(identity is None or output.strip() == identity, "wrong installed " + program)
    check_tree(extracted, expected)
    require(digest(installer) == sha, "installer changed during verification")
    return installer, sha


def main():
    require(os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("GITHUB_EVENT_NAME") == "push"
            and os.environ.get("GITHUB_REF_TYPE") == "branch"
            and re.fullmatch(r"refs/heads/verification/triai-[A-Za-z0-9._-]+",
                             os.environ.get("GITHUB_REF", "")),
            "verification branch required")
    require(not any(key.upper().startswith(("TRIAI_INSTALLED_", "TRIAI_LOCAL_", "TRIAI_SIGNING_",
                "TAURI_SIGNING_", "WINDOWS_SIGNING_", "CSC_", "WIN_CSC_", "AZURE_CODESIGN_"))
                or key in {"TRIAI_VALIDATION_RESOURCES_SHA256", "TRIAI_INITIAL_HOST", "TAURI_CONFIG",
                           "TRIAI_COMMIT"} for key in os.environ), "unexpected overrides")
    commit = os.environ["GITHUB_SHA"]
    check_commit(commit)
    require(subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
            == commit, "wrong verification checkout")
    version = load(HOST / "tauri.conf.json")["version"]
    temp = Path(os.environ["RUNNER_TEMP"])
    snapshot(temp, folder=True)
    with tempfile.TemporaryDirectory(dir=temp, prefix="nsis-") as folder:
        work = Path(folder)
        expected = assemble(work, temp / "resources" / TARGET, version)
        installer, checksum = package(work, expected, commit, version)
        out = temp / "verification-installer"
        out.mkdir()
        installer.rename(out / OUTPUT)
        check_tree(out, {OUTPUT: checksum})
        print("Private verification only:", OUTPUT, checksum)


if __name__ == "__main__":
    main()
