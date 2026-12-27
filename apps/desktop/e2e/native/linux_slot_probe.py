"""Read a fresh api-slot/1 publication via AT-SPI on a private display.

    /usr/bin/python3 -I -B linux_slot_probe.py PID [--source [--fault-fd N]]

The supervisor separately compares the receipt with the service. No checkout,
direct service queries or package reads. Only an explicitly authorized reopened
window accepts --source. Otherwise the probe requires the summary-only view.
An optional supervisor socket withholds and restores the archived application
object around a real failed read. The observer never handles the archive itself.
"""
import argparse
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import re
import select
import socket
import sys
import time

spec = importlib.util.spec_from_file_location("first", Path(__file__).with_name("linux_first_run.py"))
first = importlib.util.module_from_spec(spec)
spec.loader.exec_module(first)
ui, keyboard = first.ui, first.keyboard
require, Rejected = first.require, first.Rejected

APP = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"
TOKEN = b"lookup"
OFFSET = APP.rindex(TOKEN)  # The application call site, never the import binding.
LABEL, _ = first.declaration_labels(None, "src/main.ets", APP)
NAT = r"(0|[1-9][0-9]*)"
TARGET = re.compile("构建目标 · " + NAT)
HIT = re.compile(re.escape(LABEL) + " · " + NAT + " · 词法")
EDGE = re.compile(f"{NAT} → {NAT} {NAT}")
MISSING = "调用原文读取失败 · 归档异常"


def result(lines, buttons, rows):
    if "词法候选 · resolve" not in lines:
        return None
    hits = [s for s in lines if s.endswith(" · 词法")]
    if not hits:
        return None
    require(len(hits) == 1 and HIT.fullmatch(hits[0]), "unexpected_search_result")
    for name in ("查看调用", "查找引用"):
        require(len(buttons.get(name, [])) == 1, "ambiguous_search_action")
    owners = [text for text, actions in rows if "查看调用" in actions and "查找引用" in actions]
    require(len(owners) == 1 and hits[0] in owners[0], "wrong_search_row")
    return HIT.fullmatch(hits[0])[1]


def downstream(lines, buttons, rows, caller, target):
    if f"实体 {caller} · 发布 a" not in lines or "切换为上游调用" not in buttons:
        return None
    edges = [s for s in lines if EDGE.fullmatch(s)]
    citations = [name for name in buttons if name.startswith("查看蜜 ")]
    if not edges or not citations:
        return None
    # A proof for this direct call is not an extraction-wide guarantee.
    require("覆盖范围未知" in lines, "missing_call_coverage")
    require(len(edges) == len(citations) == 1 and len(buttons[citations[0]]) == 1
            and len(buttons.get("继续追踪", [])) == 1, "ambiguous_downstream")
    owner, callee, site = EDGE.fullmatch(edges[0]).groups()
    require(owner == caller and len({caller, callee, site}) == 3, "different_edge")
    identity = json.dumps(["w", "a", "R18", [int(target), int(site), int(callee)]], separators=(",", ":"))
    honey_id = sha256(identity.encode()).hexdigest()
    require(citations == ["查看蜜 " + honey_id], "different_citation")
    require(any(edges[0] in text and citations[0] in actions and "继续追踪" in actions
                for text, actions in rows), "wrong_call_row")
    return dict(caller=caller, callee=callee, site=site, honey_id=honey_id)


def checkpoint(fd, command, alive):
    alive()
    require(os.write(fd, command) == 1, "archive_signal_failed")
    require(select.select([fd], [], [], 15)[0] and os.read(fd, 1) == b"Y", "archive_ack_failed")
    if command == b"R":
        os.close(fd)
    alive()


def missing_controls(frame, api, rows):
    # The regular observer rejects every "读取失败". Allow only the exact
    # archive failure here, and inspect parent text too for leaked bytes.
    pending = [(frame, None)]
    buttons, lines = {}, set()
    for _ in range(1024):
        if not pending:
            break
        node, row = pending.pop()
        role = node.get_role()
        if role == api.Role.LIST_ITEM:
            row = (set(), [])
            rows.append(row)
        name = (node.get_name() or "").strip()
        if role == api.Role.PUSH_BUTTON:
            buttons.setdefault(name, []).append(node)
            if row is not None:
                row[1].append(name)
        text = node.get_text_iface()
        for raw in (name, (api.Text.get_text(text, 0, -1) or "") if text else ""):
            raw = raw.replace("\u00a0", " ")
            checked = raw.replace(MISSING, "")
            require(not any(s in checked for s in ("调用原文", "位置原文", "字节偏移", "lookup")),
                    "source_during_fault")
            require(not any(s in checked for s in ui.ERRORS + first.calls.DENIED), "unexpected_archive_error")
            for part in raw.replace("\ufffc", "\n").splitlines():
                line = part.strip()
                if role == api.Role.LIST_ITEM and line.startswith("仓库 · "):
                    continue
                lines.add(line)
                if row is not None:
                    row[0].add(line)
        require(node.get_child_count() <= 128, "oversized_node")
        pending.extend((child, row) for child in ui.children(node))
    require(not pending and not any(s.startswith(("导出", "离线回放")) for s in buttons), "unsafe_fault_view")
    return buttons, [], [], lines


def observe(pid, source=False, fault_fd=None):
    require(fault_fd is None or (source and fault_fd >= 3), "fault_requires_source_and_fd")
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and {name for _, name in socket.if_nameindex()} == {"lo"}
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "private_session_required")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "atspi_unavailable")
    context = GLib.MainContext.default()
    descriptor = os.pidfd_open(pid)
    keys = None
    stage = "overview"
    previous = None

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "host_exited")

    try:
        require((Path("/proc") / str(pid)).stat().st_uid == os.geteuid(), "foreign_host")
        keys = keyboard.Keyboard()
        deadline = time.monotonic() + (90 if fault_fd is not None else 55)
        while time.monotonic() < deadline:
            time.sleep(.2)
            alive()
            for _ in range(128):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                frame = first.window_for(pid, Atspi)
                if frame is None or (stage == "overview" and not ui.overview(frame, Atspi, "w", "a")):
                    continue
                rows = []
                if stage in ("missing", "restore"):
                    buttons, entries, regions, lines = missing_controls(frame, Atspi, rows)
                else:
                    buttons, entries, regions, lines = first.controls(frame, Atspi, rows=rows)
            except GLib.Error:
                previous = None
                continue
            alive()
            offsets = {s for s in lines if s.startswith("字节偏移 · ")}
            require(not any(s.startswith("位置原文 · ") for s in lines), "unexpected_position_source")
            if not source or stage not in ("summary", "missing", "restore", "source", "closed"):
                require(not ({"查看原文", "收起原文"} & buttons.keys()), "unexpected_source_control")
            if stage not in ("source", "closed"):
                require(not regions and not offsets and not any("lookup" in s for s in lines), "unexpected_source")
            if "取消读取" in buttons:
                previous = None
                continue
            require("加载更多" not in buttons and ("重试" not in buttons or stage in ("missing", "restore"))
                    and "仅显示部分结果" not in lines
                    and ("覆盖范围未知" not in lines or stage in ("calls", "summary")), "incomplete_result")

            def click(name):
                controls = buttons.get(name, [])
                require(len(controls) == 1 and controls[0].get_state_set().contains(Atspi.StateType.ENABLED),
                        "unavailable_action")
                alive()
                ui.SearchFlow.click(Atspi, controls[0])

            if stage == "overview":
                targets = [s for s in lines if s.startswith("构建目标 · ")]
                require(len(targets) == 1 and TARGET.fullmatch(targets[0]), "missing_single_target")
                target = TARGET.fullmatch(targets[0])[1]
                click("搜索代码")
                stage = "input"
            elif stage == "input" and len(entries) == 1 and "精确搜索" in buttons:
                entry, text = entries[0]
                require(not text, "nonempty_query")
                ui.SearchFlow.type_query(Atspi, entry, "resolve")
                stage = "mode"
            elif stage == "mode" and len(entries) == 1 and entries[0][1] == "resolve":
                keys.chord(first.TAB)
                time.sleep(.15)
                alive()
                keys.chord(keyboard.DOWN)
                stage = "submit"
            elif stage == "submit" and len(entries) == 1 and entries[0][1] == "resolve" and "词法搜索" in buttons:
                click("词法搜索")
                stage = "result"
            elif stage == "result":
                caller = result(lines, buttons, rows)
                if caller and caller == previous:
                    click("查看调用")
                    stage = "calls"
                previous = caller
            elif stage == "calls":
                receipt = downstream(lines, buttons, rows, caller, target)
                if receipt and receipt == previous:
                    click("查看蜜 " + receipt["honey_id"])
                    stage = "summary"
                previous = receipt
            elif stage in ("summary", "missing", "restore", "source", "closed"):
                expected = {"发布 a · 蜜 " + receipt["honey_id"], "关系成立", "适用范围 · 发布 a",
                            f"R18({target}, {receipt['site']}, {receipt['callee']})"}
                if not expected <= lines:
                    continue
                limited = any("仅限关系摘要" in s for s in lines)
                if not source:
                    if not limited:
                        continue
                    alive()
                    return dict(pid=pid, **receipt)
                require(not limited, "source_not_authorized")
                repos = {s for s in lines if s.startswith("仓库 · ")}
                if not repos:
                    continue
                require(repos == {"仓库 · root"}, "different_repository")
                if stage == "summary" and "查看原文" in buttons:
                    require("收起原文" not in buttons, "already_open")
                    if fault_fd is not None:
                        checkpoint(fault_fd, b"H", alive)
                    click("查看原文")
                    stage = "missing" if fault_fd is not None else "source"
                elif stage in ("missing", "restore"):
                    if stage == "missing" and "重试" not in buttons:
                        continue
                    require(len(buttons.get("重试", [])) == len(buttons.get("收起原文", [])) == 1
                            and "查看原文" not in buttons and MISSING in lines, "missing_archive_notice")
                    require(any({"仓库 · root", MISSING} <= text and {"收起原文", "重试"} <= set(actions)
                                for text, actions in rows), "wrong_retry_row")
                    if stage == "missing":
                        checkpoint(fault_fd, b"R", alive)
                        # Re-read the tree after restoration. Only the explicit
                        # retry may reveal bytes, never an automatic refresh.
                        stage = "restore"
                        continue
                    click("重试")
                    stage = "source"
                elif stage == "source" and regions and offsets and "收起原文" in buttons:
                    require(offsets == {f"字节偏移 · {OFFSET}"} and "查看原文" not in buttons,
                            "different_source_offset")
                    try:
                        box = regions[0].get_extents(Atspi.CoordType.SCREEN)
                        window = frame.get_extents(Atspi.CoordType.SCREEN)
                        raw = first.calls.region_text(regions[0], Atspi).encode("utf-8")
                    except GLib.Error:
                        continue
                    if not raw or min(box.width, box.height) <= 0 or (
                            box.x >= window.x + window.width or box.y >= window.y + window.height
                            or box.x + box.width <= window.x or box.y + box.height <= window.y):
                        continue
                    require(raw == TOKEN, "different_source_bytes")
                    click("收起原文")
                    stage = "closed"
                elif stage == "closed" and "查看原文" in buttons and "收起原文" not in buttons:
                    require(len(buttons["查看原文"]) == 1 and not regions and not offsets
                            and not any("lookup" in s for s in lines), "source_not_cleared")
                    alive()
                    report = dict(pid=pid, **receipt, source=True)
                    if fault_fd is not None:
                        report["recovered"] = True
                    return report
        raise Rejected("deadline")
    except Exception:
        print("slot stage:", stage, file=sys.stderr)
        raise
    finally:
        os.close(descriptor)
        if keys is not None:
            keys.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--source", action="store_true", help="verify and close an authorized R18 excerpt")
    parser.add_argument("--fault-fd", type=int, help="supervisor socket for recovery after archive removal")
    args = parser.parse_args()
    if args.fault_fd is not None and (not args.source or args.fault_fd < 3):
        parser.error("--fault-fd requires --source and an inherited descriptor >= 3")
    try:
        print(json.dumps(observe(args.pid, args.source, args.fault_fd)))
    except Rejected as err:
        sys.exit("slot: " + str(err))
    except Exception as err:
        sys.exit("slot: " + type(err).__name__)
