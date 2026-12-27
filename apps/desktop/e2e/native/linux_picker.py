"""Exercise first-run folder selection on the supervisor's private Linux Xvfb.

  /usr/bin/python3 -I -B linux_picker.py PID /absolute/path/to/repository
  /usr/bin/python3 -I -B linux_picker.py PID /original/atlas --dependency /original/library --save
  /usr/bin/python3 -I -B linux_picker.py PID /original/atlas --dependency /original/library --save --build
  /usr/bin/python3 -I -B linux_picker.py PID /original/atlas --dependency /original/library --save --connect
  /usr/bin/python3 -I -B linux_picker.py PID /original/atlas --dependency /original/library --save --reject-build
  /usr/bin/python3 -I -B linux_picker.py PID /moved/atlas --dependency /moved/library --restored
  /usr/bin/python3 -I -B linux_picker.py PID /moved/atlas --dependency /moved/library --restored --open
  /usr/bin/python3 -I -B linux_picker.py PID /moved/atlas --dependency /moved/library --restored --deny-open

Use a fresh unconfigured production host, same private D-Bus session, GTK3
file chooser (not a portal), US keymap, and one test repository with a loose
main ref. No Git command, WebView injection, clipboard or direct service access.
By default only the temporary selection is cleared. --save leaves the new
profile in the disposable session. --build additionally activates the host's
index builder once and checks its two-file receipt. --reject-build expects
an explicit failure with both selections retained and a usable retry.
--connect waits for the original window to switch to its published w/a
overview. The supervisor owns the application and configured service.
--restored normally clears the verified profile. With --open it opens the
existing w/a publication. With --deny-open it checks that neither opening
nor building is available. Both leave the profile intact. Only the observer uses the moved paths
as independent main-ref oracles. No repository contents are modified.
"""
import argparse
import ctypes as c
import importlib.util
import json
import os
from pathlib import Path
import re
import select
import socket
import sys
import time

spec = importlib.util.spec_from_file_location("keyboard", Path(__file__).with_name("linux_keyboard.py"))
keyboard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(keyboard)
ui = keyboard.ui


class Failure(Exception):
    """Diagnostics consist of fixed codes; never print paths or widget text."""


def require(ok, code):
    if not ok:
        raise Failure(code)


def main_commit(directory):
    require(directory.is_absolute() and directory.resolve(strict=True) == directory
            and re.fullmatch(r"/[A-Za-z0-9_./-]{1,512}", str(directory)), "expected_physical_test_path")
    git = directory / ".git"
    head = git / "HEAD"
    heads = git / "refs" / "heads"
    ref = heads / "main"
    require(not any(p.is_symlink() for p in (git, head, git / "refs", heads, ref))
            and git.is_dir() and head.is_file() and ref.is_file()
            and list(heads.iterdir()) == [ref] and head.read_bytes().rstrip(b"\n") == b"ref: refs/heads/main",
            "expected_single_main")
    value = ref.read_bytes().rstrip(b"\n")
    require(re.fullmatch(rb"[0-9a-f]{40}(?:[0-9a-f]{24})?", value), "invalid_main_commit")
    return value.decode("ascii")


def focus_dialog(keys, pid):
    # Xvfb has no window manager. Set focus only on the supervised GTK dialog,
    # after the chooser has been observed on the same process via AT-SPI.
    x, display = keys.x, keys.display
    word = c.c_ulong
    x.XDefaultRootWindow.restype = x.XInternAtom.restype = word

    def numbers(window, prop):
        atom = word(x.XInternAtom(display, prop, 1))
        if not atom.value:
            return []
        kind, fmt, count, rest, data = word(), c.c_int(), word(), word(), c.c_void_p()
        try:
            status = x.XGetWindowProperty(display, window, atom, c.c_long(0), c.c_long(16),
                                          0, word(0), c.byref(kind), c.byref(fmt),
                                          c.byref(count), c.byref(rest), c.byref(data))
            if status or not data or fmt.value != 32 or rest.value:
                return []
            return list(c.cast(data, c.POINTER(word))[:count.value])
        finally:
            if data:
                x.XFree(data)

    root, parent, count = word(), word(), c.c_uint()
    windows = c.POINTER(word)()
    try:
        require(x.XQueryTree(display, word(x.XDefaultRootWindow(display)), c.byref(root),
                             c.byref(parent), c.byref(windows), c.byref(count)), "x_tree")
        dialog = x.XInternAtom(display, b"_NET_WM_WINDOW_TYPE_DIALOG", 1)
        # GTK keeps a hidden dialog after the first selection. Only a
        # mapped window can receive the second selection's keystrokes.
        class Attributes(c.Structure):
            _fields_ = [
                ("geometry", c.c_int * 6), ("visual", c.c_void_p), ("root", word),
                ("properties", c.c_int * 4), ("planes", word), ("pixel", word),
                ("save_under", c.c_int), ("colormap", word), ("map_installed", c.c_int),
                ("map_state", c.c_int), ("masks", c.c_long * 3), ("override", c.c_int),
                ("screen", c.c_void_p),
            ]
        matches = []
        for index in range(count.value):
            window = word(windows[index])
            if (numbers(window, b"_NET_WM_PID") == [pid]
                    and dialog in numbers(window, b"_NET_WM_WINDOW_TYPE")):
                attrs = Attributes()
                if x.XGetWindowAttributes(display, window, c.byref(attrs)) and attrs.map_state == 2:
                    matches.append(window)
        require(len(matches) <= 1, "ambiguous_x_dialog")
        if not matches:
            return False
        x.XSetInputFocus(display, matches[0], 2, word(0))
        x.XSync(display, 0)
        current, revert = word(), c.c_int()
        x.XGetInputFocus(display, c.byref(current), c.byref(revert))
        require(current.value == matches[0].value, "dialog_not_focused")
        return True
    finally:
        if windows:
            x.XFree(windows)


def nodes(parent):
    pending = [parent]
    for _ in range(1024):
        if not pending:
            return
        node = pending.pop()
        yield node
        pending.extend(ui.children(node))
    require(not pending, "oversized_tree")


def surfaces(pid, api):
    frame = dialog = None
    for app in ui.children(api.get_desktop(0)):
        for node in ui.children(app):
            if not node.get_state_set().contains(api.StateType.SHOWING):
                continue
            role = node.get_role()
            if role not in (api.Role.FRAME, api.Role.DIALOG, api.Role.FILE_CHOOSER):
                continue
            require(app.get_process_id() == pid, "foreign_visible_window")
            if role == api.Role.FRAME and node.get_name() != "选择 Git 仓库":
                require(frame is None, "ambiguous_frame")
                frame = node
            else:
                require(node.get_name() == "选择 Git 仓库" and dialog is None, "unexpected_chooser")
                dialog = node
    return frame, dialog


def location_entry(dialog, api):
    found = []
    for node in nodes(dialog):
        state = node.get_state_set()
        if (node.get_role() in (api.Role.ENTRY, api.Role.TEXT)
                and state.contains(api.StateType.EDITABLE) and state.contains(api.StateType.FOCUSED)):
            iface = node.get_text_iface()
            if iface is not None:
                found.append(api.Text.get_text(iface, 0, -1) or "")
    require(len(found) <= 1, "ambiguous_location")
    return found[0] if found else None


def write_location(keys, path):
    keys.chord(keyboard.CTRL, ord("a"))
    for char in path:
        if char == "_" or char.isupper():
            keys.chord(0xffe1, ord("-" if char == "_" else char.lower()))
        else:
            keys.chord(ord(char))


def activate(keys, api, frame, control, alive):
    # Profile actions require real user activation. Use the center of
    # the uniquely named, enabled button within the supervisor's only frame.
    require(control.get_state_set().contains(api.StateType.ENABLED), "control_disabled")
    box = control.get_extents(api.CoordType.SCREEN)
    window = frame.get_extents(api.CoordType.SCREEN)
    x, y = box.x + box.width // 2, box.y + box.height // 2
    require(min(box.width, box.height) > 0 and x >= 0 and y >= 0
            and window.x <= x < window.x + window.width and window.y <= y < window.y + window.height,
            "control_outside_frame")
    alive()
    require(keys.xt.XTestFakeMotionEvent(keys.display, -1, x, y, c.c_ulong(0)), "motion_failed")
    for down in (1, 0):
        require(keys.xt.XTestFakeButtonEvent(keys.display, 1, down, c.c_ulong(0)), "button_failed")
    keys.x.XSync(keys.display, 0)


def saved_rows(frame, api, directory, commit, dependency, second):
    # Seeing both names and hashes somewhere on the page is insufficient:
    # require each role to carry its own name, branch and pinned commit.
    expected = {"主仓库": (directory.name, commit), "依赖仓库": (dependency.name, second)}
    checked = set()
    for group in nodes(frame):
        label = (group.get_name() or "").strip()
        if label not in expected:
            continue
        if not (group.get_attributes().get("computed-role") == "group"
                or group.get_role() in (api.Role.PANEL, getattr(api.Role, "GROUPING", None))):
            continue
        require(label not in checked, "duplicate_saved_row")
        values = set()
        for node in nodes(group):
            values.add((node.get_name() or "").strip())
            iface = node.get_text_iface()
            if iface:
                values.update(s.strip() for s in (api.Text.get_text(iface, 0, -1) or "").splitlines())
        name, sha = expected[label]
        if not {name, sha, "main"} <= values:
            return False
        require(not ({commit, second} - {sha}) & values, "swapped_saved_commit")
        checked.add(label)
    return checked == set(expected)


def setup_view(frame, api, directory, commit, dependency, second, connecting=False):
    buttons, lines = {}, set()
    document = False
    for node in nodes(frame):
        name = (node.get_name() or "").strip()
        role = node.get_role()
        document |= role == api.Role.DOCUMENT_WEB or (role == api.Role.DOCUMENT_TEXT and name == ui.TITLE)
        if role == api.Role.PUSH_BUTTON and name in ("添加仓库", "添加依赖", "清空", "保存", "构建索引", "打开知识库"):
            require(name not in buttons, "duplicate_control")
            buttons[name] = node
        iface = node.get_text_iface()
        text = (api.Text.get_text(iface, 0, -1) or "") if iface else ""
        for value in (name, text):
            require(str(directory) not in value and (not dependency or str(dependency) not in value), "absolute_path_in_webview")
            require((connecting or "当前可查发布" not in value)
                    and not any(s in value for s in ("工作区授权已撤销", "本机服务不可用")),
                    "not_unconfigured_setup")
            require(not any(s in value for s in ("不是可用的 Git 仓库", "未获仓库访问权限", "无法读取仓库",
                                                 "清空失败", "暂无本地分支", "仓库访问权限已失效",
                                                 "保存失败", "无法读取已保存的仓库", "仓库配置已变化",
                                                 "配置已变更，请重新打开窗口", "未能确认保存结果", "知识库打开失败")), "selection_rejected")
            lines.update(s.strip().replace("\u00a0", " ") for s in value.replace("\ufffc", "\n").splitlines())
    for line in lines:
        if re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", line):
            require(line in (commit, second), "different_commit")
    return document, buttons, lines


def observe(pid, directory, dependency, save=False, restored=False, build=False, reject_build=False,
            connect=False, reopen=False, deny_open=False):
    request_build = build or reject_build or connect
    require(sum((build, reject_build, connect, reopen, deny_open)) <= 1, "conflicting_actions")
    require(not request_build or save, "invalid_build_mode")
    require(not (reopen or deny_open) or restored, "invalid_reopen_mode")
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and {name for _, name in socket.if_nameindex()} == {"lo"}
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "private_session_required")
    require(not (save and restored) and (not (save or restored) or (
        dependency and directory.name != dependency.name)), "expected_two_distinct_repositories")
    commit = main_commit(directory)
    second = main_commit(dependency) if dependency else None
    require(commit != second, "duplicate_fixture_commit")
    choosing = directory
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "atspi_unavailable")
    descriptor = os.pidfd_open(pid)
    keys = None
    step = "restore" if restored else "initial"
    seen = {}
    original = None
    denied_frames = 0

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "host_exited")

    try:
        require((Path("/proc") / str(pid)).stat().st_uid == os.geteuid(), "foreign_host")
        keys = keyboard.Keyboard()
        context = GLib.MainContext.default()
        # Leave the session supervisor time to collect the receipt and shut
        # down the host before its 210s build / 85s rejection deadline.
        deadline = time.monotonic() + (195 if build or connect else 75 if reject_build or reopen else 50)
        while time.monotonic() < deadline:
            time.sleep(.14)
            alive()
            for _ in range(128):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                frame, dialog = surfaces(pid, Atspi)
                if original is not None and frame is not None:
                    require(frame == original, "replaced_setup_window")
                if dialog is not None:
                    require(not restored and step in ("dialog", "entry", "confirm", "selected"),
                            "unexpected_dialog")
                    if step == "dialog" and focus_dialog(keys, pid):
                        alive()
                        # Leave Recent, which disables the Select Folder action on GTK.
                        keys.chord(0xffe9, keyboard.HOME)
                        time.sleep(.4)
                        keys.chord(keyboard.CTRL, ord("l"))
                        step = "entry"
                    elif step == "entry" and location_entry(dialog, Atspi) is not None:
                        alive()
                        write_location(keys, str(choosing))
                        step = "confirm"
                    elif step == "confirm":
                        value = location_entry(dialog, Atspi)
                        if value in (str(choosing), str(choosing) + "/"):
                            alive()
                            keys.chord(keyboard.ENTER)
                            # GTK may consume Return to finish its inline completion.
                            time.sleep(0.65)
                            _, remaining = surfaces(pid, Atspi)
                            if remaining is not None and location_entry(remaining, Atspi) in (str(choosing), str(choosing) + "/"):
                                alive()
                                keys.chord(keyboard.ENTER)
                            step = "selected"
                    continue
                if frame is None or step in ("dialog", "entry", "confirm"):
                    continue
                connecting = (connect and step == "building") or (reopen and step == "opening")
                document, controls, lines = setup_view(frame, Atspi, directory, commit, dependency, second,
                                                       connecting=connecting)
                if not document:
                    continue
                receipts = lines & {"已保存", "配置已保存", "上次保存的配置"}
                # A save-only observation can also stop before the last step
                # of a build-capable host. Use the actual wizard mode there.
                service_mode = request_build or reopen or (
                    not deny_open and bool({"生成索引", "进入知识库"} & lines))
                expected_receipt = ("已保存" if service_mode else
                                    "上次保存的配置" if restored else "配置已保存")
                # The restored receipt stays visible while the host clears it.
                receipt_allowed = step in ("saved", "restore", "building", "opening") or (restored and step == "cleared")
                require(not receipts or (receipt_allowed and receipts == {expected_receipt}), "unexpected_save_receipt")
                seen = dict(add="添加仓库" in controls, dependency="添加依赖" in controls,
                            clear="清空" in controls, repository=directory.name in lines,
                            selector=any(s.startswith("主仓库分支") for s in lines),
                            branch="main" in lines, commit=commit in lines, save="保存" in controls,
                            saved=expected_receipt in lines, build="构建索引" in controls, open="打开知识库" in controls,
                            built=any("索引已生成" in line for line in lines), two_files="2 个文件" in lines,
                            failed=any("索引构建失败" in line for line in lines))
                require(not seen["built"] or ((build or connect) and step == "building"), "unexpected_build_receipt")
                require(not seen["failed"] or (reject_build and step == "building"), "unexpected_build_failure")
                if reopen or deny_open:
                    require(not seen["build"] and not any("构建索引" in line for line in lines),
                            "unexpected_rebuild")
                    if reopen:
                        require(not seen["clear"] and "清空" not in lines, "unexpected_clear_on_reopen")
                    if deny_open:
                        require(not seen["open"] and not any("打开知识库" in line for line in lines),
                                "unexpected_open")
                if reject_build:
                    require(not seen["two_files"], "unexpected_index_count")
                alive()
                if connecting:
                    # A transient success notice is neither required nor
                    # sufficient. Only the same frame's verified reader counts.
                    if controls or seen["saved"] or not ui.overview(frame, Atspi, "w", "a"):
                        continue
                    require(original is not None, "missing_setup_window")
                    alive()
                    return dict(observer="at-spi", pid=pid, dialog=None if reopen else "gtk", branch="main", commit=commit,
                                dependency_commit=second, repository_name_verified=True,
                                saved=True, restored=reopen, cleared=False, built=connect, connected=True)
                if step == "initial" and seen["add"]:
                    require(not any(seen[k] for k in ("dependency", "selector", "commit", "saved")),
                            "previous_selection")
                    if connect:
                        original = frame
                    step = "dialog"
                    ui.SearchFlow.click(Atspi, controls["添加仓库"])
                elif step == "selected" and all(seen[k] for k in (
                        "repository", "selector", "branch", "commit", "clear")):
                    if dependency and choosing == directory:
                        if not seen["dependency"]:
                            continue
                        choosing = dependency
                        step = "dialog"
                        ui.SearchFlow.click(Atspi, controls["添加依赖"])
                        continue
                    if dependency and (seen["dependency"] or dependency.name not in lines or second not in lines
                                       or not any(s.startswith("依赖仓库分支") for s in lines)):
                        continue
                    require(main_commit(directory) == commit, "ref_changed")
                    if save:
                        require(not seen["saved"] and main_commit(dependency) == second, "unexpected_save_state")
                        if not seen["save"]:
                            continue
                        activate(keys, Atspi, frame, controls["保存"], alive)
                        step = "saved"
                        continue
                    step = "cleared"
                    activate(keys, Atspi, frame, controls["清空"], alive)
                elif (step in ("saved", "restore", "building") and seen["saved"]
                      and (reopen or seen["clear"])):
                    if any(seen[k] for k in ("selector", "add", "dependency", "save")):
                        continue
                    if not saved_rows(frame, Atspi, directory, commit, dependency, second):
                        continue
                    alive()
                    require(main_commit(directory) == commit and main_commit(dependency) == second, "ref_changed")
                    if deny_open:
                        # Require repeated complete saved rows, not a transient
                        # loading screen without an available command.
                        original = frame
                        denied_frames += 1
                        if denied_frames < 4:
                            continue
                        return dict(observer="at-spi", pid=pid, dialog=None, branch="main", commit=commit,
                                    dependency_commit=second, repository_name_verified=True,
                                    saved=True, restored=True, cleared=False, denied=True)
                    if reopen:
                        if not seen["open"] or not controls["打开知识库"].get_state_set().contains(Atspi.StateType.ENABLED):
                            continue
                        original = frame
                        step = "opening"
                        activate(keys, Atspi, frame, controls["打开知识库"], alive)
                        continue
                    if save:
                        if request_build and step == "saved":
                            if not seen["build"] or not controls["构建索引"].get_state_set().contains(Atspi.StateType.ENABLED):
                                continue
                            # Never repeat a build click, even if WebKit replaces
                            # the accessible object during the next observation.
                            step = "building"
                            activate(keys, Atspi, frame, controls["构建索引"], alive)
                            continue
                        receipt = dict(observer="at-spi", pid=pid, dialog="gtk", branch="main", commit=commit,
                                       dependency_commit=second, repository_name_verified=True,
                                       saved=True, restored=False, cleared=False)
                        if build:
                            if "索引已生成" not in lines or not seen["two_files"] or seen["build"]:
                                continue
                            receipt["built"] = True
                        elif reject_build:
                            if not seen["failed"] or not seen["build"]:
                                continue
                            if not controls["构建索引"].get_state_set().contains(Atspi.StateType.ENABLED):
                                continue
                            receipt["built"] = False
                        return receipt
                    activate(keys, Atspi, frame, controls["清空"], alive)
                    step = "cleared"
                elif step == "cleared" and seen["add"] and not any(
                        seen[k] for k in ("repository", "selector", "branch", "commit", "clear", "dependency",
                                          "save", "saved")):
                    alive()
                    require(main_commit(directory) == commit, "ref_changed")
                    if dependency:
                        require(main_commit(dependency) == second and second not in lines
                                and dependency.name not in lines, "dependency_not_cleared")
                    receipt = dict(dependency_commit=second, observer="at-spi", pid=pid, dialog="gtk", branch="main",
                                   commit=commit, repository_name_verified=True, cleared=True)
                    if restored:
                        receipt.update(dialog=None, restored=True)
                    return receipt
            except GLib.Error:
                continue
        raise Failure("deadline")
    except Exception:
        print("picker stage:", step, json.dumps(seen, sort_keys=True), file=sys.stderr)
        raise
    finally:
        if keys is not None:
            keys.close()
        os.close(descriptor)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--dependency", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--save", action="store_true", help="save both selections and verify the receipt")
    mode.add_argument("--restored", action="store_true", help="verify the restored profile; default action clears it")
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--build", action="store_true", help="build the saved two-file index once")
    action.add_argument("--reject-build", action="store_true", help="expect a rejected, retryable build")
    action.add_argument("--connect", action="store_true", help="build and verify w/a in the same window")
    action.add_argument("--open", dest="reopen", action="store_true", help="open the saved w/a publication without building")
    action.add_argument("--deny-open", action="store_true", help="verify neither open nor build is offered")
    args = parser.parse_args()
    if (args.build or args.reject_build or args.connect) and not args.save:
        parser.error("--build, --reject-build and --connect require --save")
    if (args.reopen or args.deny_open) and not args.restored:
        parser.error("--open and --deny-open require --restored")
    if (args.save or args.restored) and args.dependency is None:
        parser.error("profile checks require --dependency")
    try:
        print(json.dumps(observe(args.pid, args.directory, args.dependency, args.save, args.restored,
                                 args.build, args.reject_build, args.connect, args.reopen, args.deny_open),
                         sort_keys=True))
    except Failure as err:
        sys.exit("picker: " + str(err))
    except Exception as err:
        sys.exit("picker: " + type(err).__name__)
