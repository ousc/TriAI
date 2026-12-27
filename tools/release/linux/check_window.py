"""Confirm that the extracted production host maps its own window on an isolated X server."""
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time


def mapped(pid):
    tree = subprocess.check_output(["xwininfo","-root","-tree"],text=True,timeout=5)
    for window in re.findall(r'^\s*(0x[0-9a-fA-F]+) "triAI[^"]*"',tree,re.M):
        owner = subprocess.check_output(["xprop","-id",window,"_NET_WM_PID"],text=True,timeout=5)
        if owner.strip().endswith("= "+str(pid)):
            info = subprocess.check_output(["xwininfo","-id",window],text=True,timeout=5)
            if "Map State: IsViewable" in info:
                return True
    return False


if __name__=="__main__":
    if os.geteuid()==0 or not os.environ.get("DISPLAY"):
        raise SystemExit("expected a non-root X session")
    program = Path(sys.argv[1]).resolve(strict=True)
    with subprocess.Popen([program],cwd="/",start_new_session=True) as child:
        try:
            deadline = time.monotonic()+35
            while child.poll() is None and time.monotonic()<deadline:
                if mapped(child.pid):
                    time.sleep(2)
                    if child.poll() is None and mapped(child.pid):
                        print("Production host window mapped")
                        break
                time.sleep(0.3)
            else:
                raise SystemExit("no visible production host window")
        finally:
            try:
                os.killpg(child.pid,signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait(timeout=10)
