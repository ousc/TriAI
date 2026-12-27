"""Verify the extracted desktop and CLI outside any service session."""
import json
import os
from pathlib import Path
import platform
import re
import select
import subprocess
import tempfile
import time

TOOLS = {"triai_"+name for name in ("context","search","references","calls","trace","impact","query","explain")}
ENV = {"PATH":"/usr/bin:/bin","LANG":"C.UTF-8"}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def baseline():
    release = platform.freedesktop_os_release()
    require((release.get("ID"), release.get("VERSION_ID"), platform.machine()) ==
            ("ubuntu", "24.04", "x86_64"), "package checks require Ubuntu 24.04 x86_64")
    libc = os.confstr("CS_GNU_LIBC_VERSION")
    require(libc == "glibc 2.39", f"unexpected Ubuntu glibc baseline: {libc}")
    packages = {}
    for name in ("libc6", "libwebkit2gtk-4.1-0", "libgtk-3-0t64"):
        status, version = subprocess.check_output([
            "/usr/bin/dpkg-query", "-W", "-f=${Status}\\t${Version}", name+":amd64"
        ], text=True, env=ENV, timeout=10).split("\t")
        require(status == "install ok installed" and version, "missing runtime package: "+name)
        packages[name] = version
    return dict(system="Ubuntu 24.04", arch="x86_64", libc=libc, packages=packages)


def runtime_requirements(program):
    from pair_preflight import inspect
    elf = inspect(program, True)
    versions = {v for names in elf.needs.values() for v in names if v.startswith("GLIBC_")}
    numeric = set()
    for version in versions:
        if version == "GLIBC_ABI_DT_RELR":
            continue
        require(re.fullmatch(r"GLIBC_\d+(?:\.\d+)+",version),
                f"{program.name}: unsupported glibc requirement {version}")
        numeric.add(tuple(map(int,version[6:].split("."))))
    require(numeric, f"{program.name}: missing glibc symbol versions")
    highest = max(numeric)
    maximum = ".".join(map(str,highest))
    require(highest <= (2,39), f"{program.name}: requires glibc {maximum}, baseline is 2.39")
    return dict(needed=sorted(elf.dependencies),glibc_symbols=sorted(versions),highest_glibc=maximum)


def validate_libs(dynamic, listing, desktop):
    require(not re.search(r"\((?:RUNPATH|RPATH|AUDIT|DEPAUDIT)\)",dynamic),"embedded loader override")
    require("not found" not in listing,"missing runtime dependency")
    mapped = {}
    for name,path in re.findall(r"^\s*(\S+) => (\S+)",listing,re.M):
        require(name not in mapped and path.startswith(("/usr/lib/","/lib/","/lib64/","/usr/lib64/"))
                and Path(path).resolve().as_posix().startswith(("/usr/lib/","/lib/","/lib64/","/usr/lib64/")),
                "non-system or duplicated runtime")
        mapped[name] = path
    needed = re.findall(r"\(NEEDED\).*?\[([^]]+)\]",dynamic)
    if re.search(r"^\s*/lib64/ld-linux-x86-64\.so\.2\s+\(",listing,re.M):
        mapped["ld-linux-x86-64.so.2"] = "/lib64/ld-linux-x86-64.so.2"
    require(len(needed)==dynamic.count("(NEEDED)") and "libc.so.6" in needed and
            set(needed)<=set(mapped),"incomplete dynamic resolution")
    require(not any(name.startswith(("liblbug","libladybug")) for name in mapped),"unexpected native store")
    gui = ("libwebkit2gtk-4.1.so.","libgtk-3.so.")
    if desktop:
        require(all(any(n.startswith(prefix) for n in mapped) for prefix in gui),"missing GUI libraries")
    else:
        require(not any(n.startswith(("libwebkit","libgtk","libjavascriptcoregtk")) for n in mapped),
                "CLI linked to desktop stack")


def verify_tools(tools):
    require(isinstance(tools,list) and len(tools)==len(TOOLS) and
            {row["name"] for row in tools}==TOOLS,"unexpected MCP tool set")
    for row in tools:
        require(row["annotations"]["readOnlyHint"] is True and
                row["annotations"]["openWorldHint"] is False and
                row["inputSchema"]["additionalProperties"] is False and
                row["outputSchema"]["type"]=="object","unexpected packaged MCP permissions")


def mcp(command, directory):
    with subprocess.Popen([*command,"mcp"],cwd=directory,env=ENV,stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,bufsize=0) as proc:
        def send(message):
            proc.stdin.write(json.dumps(dict(jsonrpc="2.0",**message)).encode()+b"\n")

        def request(identifier, method, params):
            send(dict(id=identifier,method=method,params=params))
            deadline = time.monotonic()+20
            data = bytearray()
            while not data.endswith(b"\n"):
                ready,_,_ = select.select([proc.stdout],[],[],max(0,deadline-time.monotonic()))
                require(ready,"MCP timeout")
                part = os.read(proc.stdout.fileno(),65536)
                require(part and len(data)+len(part)<=4*1024*1024,"truncated or oversized MCP reply")
                data.extend(part)
            reply = json.loads(data)
            require(reply["jsonrpc"]=="2.0" and reply["id"]==identifier and "error" not in reply,
                    "unexpected MCP envelope")
            return reply["result"]

        try:
            result = request(1,"initialize",dict(protocolVersion="2025-06-18",capabilities={},
                                                 clientInfo=dict(name="internal-host-audit",version="1")))
            require(result["protocolVersion"]=="2025-06-18" and "tools" in result["capabilities"],
                    "MCP negotiation failed")
            send(dict(method="notifications/initialized"))
            verify_tools(request(2,"tools/list",{})["tools"])
            offline = request(3,"tools/call",dict(name="triai_context",arguments={}))
            require(offline["isError"] is True and offline["content"][0]["text"]=="UNAVAILABLE",
                    "unexpected service fallback")
            proc.stdin.close()
            require(proc.wait(timeout=10)==0,"MCP did not stop cleanly")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=5)


def cli(command, manifest, fixture):
    with tempfile.TemporaryDirectory() as directory:
        def invoke(*args):
            return subprocess.check_output([*command,*args],env=ENV,cwd=directory,text=True,
                                           stdin=subprocess.DEVNULL,timeout=20).strip()
        require(invoke("version")==f"triAI {manifest['version']} ({manifest['commit']})","wrong CLI revision")
        require(re.fullmatch(r"OK: [1-9]\d* predicates, [1-9]\d* column positions",invoke("self-check")),
                "missing CLI catalog")
        sample = Path(directory)/"知识.json"
        sample.write_bytes(fixture.read_bytes())
        require(invoke("offline","select",sample,"demo","R46","[0,1,null]")=="[[0,1,0]]","offline query")
        replay = Path(directory)/"honey.json"
        replay.write_text(invoke("offline","explain",sample,"demo","R69","[0,1,2]"),encoding="utf-8")
        require(invoke("offline","replay",replay)=="false","offline replay")
        mcp(command,directory)
