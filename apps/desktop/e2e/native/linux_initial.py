"""Check a detached two-repository publication in an existing Linux window.

  /usr/bin/python3 -I -B apps/desktop/e2e/native/linux_initial.py PID [--position [--source [--fault-fd N]]]

Run on the supervisor's private Xvfb / D-Bus display, on a fresh published
overview (TRIAI_WORKSPACE=w, TRIAI_RELEASE=a by default). The supervisor
owns the isolated host and service. Only the real UI is queried; no checkout,
profile, service request, WebView injection or direct index access is used.
--position expands and closes each occurrence's R04 ownership summary. The
supervisor compares the resulting identities against its own service read.
Only a separately authorized reopened window accepts --source. Without it
the position check rejects source controls as well as exposed code.
With --fault-fd the supervisor temporarily removes the root archive on H
and restores it on R. Each operation must finish before it acknowledges Y.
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
QUERY = "resolve"
# Build both supported renderings from linux_setup's independent fixture.
# Neither result order nor numeric identifiers are fixed by the producer.
LABELS = {
    label: (slot, style)
    for slot, path, body in (
        (None, "src/main.ets", b"export function resolve(): number { return 42 }\n"),
        ("api", "api/lib.ets", b"export function resolve(): number { return 7 }\n"),
    )
    for style, label in enumerate(first.declaration_labels(slot, path, body))
}


def results(lines, buttons, rows, *, waiting_for_fault=False):
    if "词法候选 · " + QUERY not in lines or "取消读取" in buttons:
        return None
    require("加载更多" not in buttons and (waiting_for_fault or "重试" not in buttons)
            and not ({"仅显示部分结果", "覆盖范围未知"} & lines), "incomplete_result")
    # Never combine a compact rendering with a legacy one, or count a second
    # representation of the same accessibility node as another declaration.
    entities = {}
    styles = set()
    labels = set()
    for line in lines:
        if not line.endswith(" · 词法"):
            continue
        prefix, _, entity = line.removesuffix(" · 词法").rpartition(" · ")
        require(prefix in LABELS and re.fullmatch(r"0|[1-9][0-9]*", entity), "unrecognised_occurrence")
        slot, style = LABELS[prefix]
        styles.add(style)
        labels.add(line)
        require(entity not in entities, "duplicate_entity")
        entities[entity] = slot
    calls = len(buttons.get("查看调用", []))
    refs = len(buttons.get("查找引用", []))
    require(max(len(entities), calls, refs) <= 2, "extra_result")
    if len(entities) != 2 or calls != 2 or refs != 2:
        return None
    require(len(styles) == 1, "mixed_result_formats")
    require(set(entities.values()) == {None, "api"}, "missing_repository")
    # The two pairs must belong to the two different result list items.
    # Counting buttons globally would also pass a row missing both actions.
    owners = [text & labels for text, actions in rows
              if actions.count("查看调用") == 1 and actions.count("查找引用") == 1]
    require(len(owners) == 2 and all(len(owned) == 1 for owned in owners)
            and (owners[0] | owners[1]) == labels, "wrong_row_actions")
    return entities


POSITION = re.compile(r"R04 · 文件 (0|[1-9][0-9]*) · 位置 (0|[1-9][0-9]*)")
HANDLE = re.compile(r"蜜 ([0-9a-f]{64})")


def row_owner(atspi, button):
    owner = button.get_parent()
    for _ in range(8):
        if owner is not None and owner.get_role() == atspi.Role.LIST_ITEM:
            return owner
        if owner is None:
            break
        owner = owner.get_parent()
    raise Rejected("unowned_position_button")


def row_control(atspi, buttons, action, label):
    # Both controls have the same accessible name. Bind by their real parent
    # list item, never by global enumeration order or a cached remote node.
    matches = []
    for button in buttons.get(action, []):
        owner = row_owner(atspi, button)
        local, _, _, text = first.controls(owner, atspi)
        if label in text:
            require(len(local.get(action, [])) == 1, "ambiguous_position_button")
            matches.append(button)
    require(len(matches) == 1, "wrong_position_button")
    return matches[0]


def check_source(atspi, button, entity):
    # The query field itself also contains resolve. Only the exact bytes in
    # the active result's named region count, without trimming whitespace.
    pending = [row_owner(atspi, button)]
    regions = []
    for _ in range(128):
        if not pending:
            break
        node = pending.pop()
        if node.get_name() == "位置原文 · " + entity:
            regions.append(node)
        pending.extend(ui.children(node))
    require(not pending and len(regions) == 1, "ambiguous_position_source")
    raw = first.calls.region_text(regions[0], atspi).encode("utf-8")
    require(raw == QUERY.encode("utf-8"), "wrong_position_source_bytes")


def signal_archive(fd, command, alive):
    alive()
    require(os.write(fd, command) == 1, "archive_signal_failed")
    require(select.select([fd], [], [], 15)[0] and os.read(fd, 1) == b"Y", "archive_ack_failed")
    if command == b"R":
        os.close(fd)
    alive()


def check_missing(rows, lines):
    # The search field itself contains resolve; the two compact result rows
    # must not expose it (even in concatenated text) before the explicit retry.
    require(not any(s.startswith("位置原文 · ") for s in lines)
            and not any(QUERY in s or s.startswith("位置原文 · ") for text, _ in rows for s in text),
            "source_visible_during_fault")


class PositionWalk:
    def __init__(self, workspace, release, entities, lines, source=False, fault_fd=None):
        self.workspace = workspace
        self.release = release
        self.entities = entities
        self.labels = {}
        for line in lines:
            if line.endswith(" · 词法"):
                prefix, _, entity = line.removesuffix(" · 词法").rpartition(" · ")
                require(LABELS[prefix][1] == 0, "expected_compact_position_label")
                self.labels[entity] = line
        self.order = sorted(entities, key=lambda key: entities[key] is not None)
        self.index = 0
        self.receipts = []
        self.source = source
        self.fault_fd = fault_fd
        self.recovered = False
        self.verified_sources = set()
        self.pending = None
        self.step = "open"

    def advance(self, atspi, buttons, rows, lines, alive):
        if self.step == "missing":
            check_missing(rows, lines)
        indexed = {}
        for entity, label in self.labels.items():
            matches = [(text, actions) for text, actions in rows if label in text]
            require(len(matches) == 1, "missing_position_row")
            indexed[entity] = matches[0]
        active = self.order[self.index]
        for entity, (text, actions) in indexed.items():
            if entity == active:
                continue
            require(actions.count("位置蜜") == 1 and "收起位置蜜" not in actions
                    and QUERY not in text and not ({"查看原文", "收起原文"} & set(actions))
                    and not any(s.startswith(("R04 · 文件 ", "位置蜜 · ", "查看蜜 ", "位置原文 · ")) or HANDLE.fullmatch(s)
                                for s in text),
                    "cross_row_expansion")
        text, actions = indexed[active]
        if self.step not in ("source", "source_closed", "missing"):
            require(QUERY not in text and "收起原文" not in buttons
                    and not any(s.startswith("位置原文 · ") for s in lines), "premature_position_source")
        closed = (actions.count("位置蜜") == 1 and "收起位置蜜" not in actions
                  and "查看原文" not in buttons
                  and len(buttons.get("位置蜜", [])) == 2 and "收起位置蜜" not in buttons
                  and not any(s.startswith(("R04 · 文件 ", "位置蜜 · ", "查看蜜 ")) or HANDLE.fullmatch(s)
                              for s in lines))
        if self.step == "closed":
            if closed:
                if len(self.receipts) == 2:
                    return True
                self.index += 1
                self.step = "open"
            return False
        if self.step == "open":
            require(closed, "premature_position_summary")
            button = row_control(atspi, buttons, "位置蜜", self.labels[active])
            alive()
            ui.SearchFlow.click(atspi, button)
            self.step = "summary"
            return False
        if "收起位置蜜" not in actions:
            return False
        require(actions.count("收起位置蜜") == 1 and len(buttons.get("收起位置蜜", [])) == 1,
                "multiple_expanded_positions")
        args = [m.groups() for s in text if (m := POSITION.fullmatch(s))]
        handles = [m[1] for s in text if (m := HANDLE.fullmatch(s))]
        if not args or not handles:
            return False
        require(len(args) == len(handles) == 1, "ambiguous_position_receipt")
        file, entity = args[0]
        require(entity == active and "位置蜜 · " + entity in text, "wrong_position_entity")
        wire = json.dumps([self.workspace, self.release, "R04", [int(file), int(entity)]],
                          ensure_ascii=False, separators=(",", ":")).encode()
        honey_id = handles[0]
        require(sha256(wire).hexdigest() == honey_id, "wrong_position_handle")
        require([a for a in actions if a.startswith("查看蜜 ")] == ["查看蜜 " + honey_id],
                "wrong_position_citation")
        require(all(r["file"] != file and r["honey_id"] != honey_id for r in self.receipts),
                "duplicate_position_receipt")
        receipt = dict(file=file, entity=entity, honey_id=honey_id)
        if self.source:
            if self.step == "summary":
                if "查看原文" not in actions:
                    return False
                require(len(buttons.get("查看原文", [])) == 1, "ambiguous_source_control")
                button = row_control(atspi, buttons, "查看原文", self.labels[entity])
                alive()
                self.pending = receipt
                if self.fault_fd is not None and self.index == 0:
                    require(self.entities[entity] is None, "fault_requires_root")
                    signal_archive(self.fault_fd, b"H", alive)
                    self.step = "missing"
                else:
                    self.step = "source"
                ui.SearchFlow.click(atspi, button)
                return False
            require(self.pending == receipt, "changed_position_receipt")
            if self.step == "missing":
                require(self.index == 0 and self.fault_fd is not None, "wrong_fault_row")
                if "重试" not in buttons:
                    return False
                require("原文不可用" in text and "收起原文" in actions
                        and actions.count("重试") == 1 and len(buttons["重试"]) == 1,
                        "unexpected_position_failure")
                button = row_control(atspi, buttons, "重试", self.labels[entity])
                require(button.get_state_set().contains(atspi.StateType.ENABLED), "disabled_source_retry")
                signal_archive(self.fault_fd, b"R", alive)
                self.step = "source"
                ui.SearchFlow.click(atspi, button)
                return False
            if self.step == "source":
                if "收起原文" not in actions or "位置原文 · " + entity not in text:
                    return False
                require("查看原文" not in buttons and len(buttons.get("收起原文", [])) == 1,
                        "ambiguous_close_control")
                button = row_control(atspi, buttons, "收起原文", self.labels[entity])
                check_source(atspi, button, entity)
                if self.fault_fd is not None and self.index == 0:
                    require("原文不可用" not in text, "stale_source_failure")
                    self.recovered = True
                alive()
                ui.SearchFlow.click(atspi, button)
                self.step = "source_closed"
                return False
            if (self.step != "source_closed" or "查看原文" not in actions or "收起原文" in buttons
                    or QUERY in text or any(s.startswith("位置原文 · ") for s in lines)):
                return False
            self.verified_sources.add(entity)
        button = row_control(atspi, buttons, "收起位置蜜", self.labels[entity])
        alive()
        ui.SearchFlow.click(atspi, button)
        self.receipts.append(receipt)
        self.pending = None
        self.step = "closed"
        return False


def observe(pid, position=False, source=False, fault_fd=None):
    require(not source or position, "source_requires_position")
    require(fault_fd is None or (source and fault_fd >= 3), "fault_requires_source_and_fd")
    require(sys.platform == "linux" and pid > 1 and os.geteuid() != 0
            and {name for _, name in socket.if_nameindex()} == {"lo"}
            and os.environ.get("DISPLAY", "").startswith(":")
            and os.environ.get("DBUS_SESSION_BUS_ADDRESS"), "private_session_required")
    workspace = os.environ.get("TRIAI_WORKSPACE", "w")
    release = os.environ.get("TRIAI_RELEASE", "a")
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib
    require(Atspi.init() == 0, "atspi_unavailable")
    context = GLib.MainContext.default()
    descriptor = os.pidfd_open(pid)
    keys = None
    stage = "overview"
    counts = {}
    previous = None
    walk = None

    def alive():
        require(not select.select([descriptor], [], [], 0)[0], "host_exited")

    try:
        require((Path("/proc") / str(pid)).stat().st_uid == os.geteuid(), "foreign_host")
        keys = keyboard.Keyboard()
        deadline = time.monotonic() + (100 if position else 45)
        while time.monotonic() < deadline:
            time.sleep(.2)
            alive()
            for _ in range(128):
                if not context.pending():
                    break
                context.iteration(False)
            try:
                frame = first.window_for(pid, Atspi)
                if frame is None:
                    continue
                if stage == "overview" and not ui.overview(frame, Atspi, workspace, release):
                    continue
                rows = []
                buttons, entries, _, lines = first.controls(frame, Atspi, rows=rows)
            except GLib.Error:
                previous = None
                continue
            alive()
            if position and not source:
                require(not ({"查看原文", "收起原文"} & buttons.keys())
                        and not any(s.startswith("位置原文 · ") for s in lines)
                        and not any(QUERY in text for text, _ in rows), "unexpected_position_source")
            counts = dict(inputs=len(entries), text_mode="词法搜索" in buttons,
                          calls=len(buttons.get("查看调用", [])), references=len(buttons.get("查找引用", [])))
            if stage == "overview":
                require(len(buttons.get("搜索代码", [])) == 1, "missing_search")
                ui.SearchFlow.click(Atspi, buttons["搜索代码"][0])
                stage = "input"
            elif stage == "input" and len(entries) == 1 and "精确搜索" in buttons:
                entry, text = entries[0]
                require(not text, "nonempty_query")
                ui.SearchFlow.type_query(Atspi, entry, QUERY)
                stage = "choose_text"
            elif stage == "choose_text" and len(entries) == 1 and entries[0][1] == QUERY:
                # The native search mode select directly follows the input.
                keys.chord(first.TAB)
                time.sleep(.15)
                alive()
                keys.chord(keyboard.DOWN)
                stage = "submit"
            elif stage == "submit" and len(entries) == 1 and entries[0][1] == QUERY:
                submit = buttons.get("词法搜索", [])
                require(len(submit) <= 1, "ambiguous_text_search")
                if submit and submit[0].get_state_set().contains(Atspi.StateType.ENABLED):
                    ui.SearchFlow.click(Atspi, submit[0])
                    stage = "results"
            elif stage == "results":
                current = results(lines, buttons, rows)
                if current and current == previous:
                    alive()
                    if not position:
                        return dict(pid=pid, hits=len(current), query=QUERY)
                    walk = PositionWalk(workspace, release, current, lines, source, fault_fd)
                    stage = "positions"
                previous = current
            elif stage == "positions":
                waiting = walk.step == "missing"
                if waiting:
                    # Check loading frames even when results() defers them.
                    check_missing(rows, lines)
                current = results(lines, buttons, rows, waiting_for_fault=waiting)
                if not current:
                    continue
                require(current == walk.entities, "changed_search_results")
                counts.update(position_step=walk.step, verified=len(walk.receipts))
                try:
                    done = walk.advance(Atspi, buttons, rows, lines, alive)
                except GLib.Error:
                    # The WebView can replace the button while a row renders.
                    # Do not retain or reuse its parent across observations.
                    continue
                if done:
                    alive()
                    report = dict(pid=pid, hits=len(current), query=QUERY, positions=walk.receipts)
                    if source:
                        require(walk.verified_sources == set(current), "unverified_position_sources")
                        report["sources"] = len(walk.verified_sources)
                    if fault_fd is not None:
                        require(walk.recovered, "unverified_source_recovery")
                        report["recovered"] = True
                    return report
        raise Rejected("deadline")
    except Exception:
        print("initial stage:", stage, json.dumps(counts, sort_keys=True), file=sys.stderr)
        raise
    finally:
        os.close(descriptor)
        if keys:
            keys.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int)
    parser.add_argument("--position", action="store_true", help="check both R04 ownership summaries")
    parser.add_argument("--source", action="store_true", help="verify and close each authorized source excerpt")
    parser.add_argument("--fault-fd", type=int, help="inherited supervisor socket for root archive removal and recovery")
    args = parser.parse_args()
    if args.source and not args.position:
        parser.error("--source requires --position")
    if args.fault_fd is not None and (not args.source or args.fault_fd < 3):
        parser.error("--fault-fd requires --position --source and an inherited descriptor >= 3")
    try:
        print(json.dumps(observe(args.pid, args.position, args.source, args.fault_fd)))
    except Rejected as err:
        sys.exit("initial: " + str(err))
    except Exception as err:
        sys.exit("initial: " + type(err).__name__)
