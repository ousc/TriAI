"""Choose Cargo and CMake concurrency for GitHub-hosted desktop jobs."""
import os
from pathlib import Path
import platform
import subprocess


def memory_bytes():
    if platform.system() == "Darwin":
        return int(subprocess.check_output(["sysctl", "-n", "hw.memsize"]))
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes

        class MemoryStatus(ctypes.Structure):
            _fields_ = [("length", wintypes.DWORD), ("load", wintypes.DWORD),
                        ("total", ctypes.c_uint64), ("remaining", ctypes.c_uint64 * 6)]

        status = MemoryStatus()
        status.length = ctypes.sizeof(status)
        if not ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):
            raise ctypes.WinError()
        return status.total
    total = os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES")
    limit = Path("/sys/fs/cgroup/memory.max")
    if limit.is_file():
        value = limit.read_text().strip()
        if value.isdecimal():
            total = min(total, int(value))
    return total


def slots(cores, ram):
    # Reserve 2 GiB for the OS and linker, then budget 2 GiB per compile.
    return max(1, min(cores, (ram // (1 << 30) - 2) // 2))


if __name__ == "__main__":
    cpu = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else (os.cpu_count() or 1)
    ram = memory_bytes()
    jobs = slots(cpu, ram)
    print(f"CPU {cpu}, RAM {ram >> 30} GiB, parallel jobs {jobs}")
    with open(os.environ["GITHUB_ENV"], "a", encoding="utf-8") as env:
        for name in ("CARGO_BUILD_JOBS", "CMAKE_BUILD_PARALLEL_LEVEL"):
            print(f"{name}={jobs}", file=env)
