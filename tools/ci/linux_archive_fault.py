"""Temporarily withhold the primary checkout's archived bytes in a disposable Linux run."""
from contextlib import ExitStack
import ctypes
from hashlib import sha256
import os
from pathlib import Path
import secrets
import signal
import socket
import stat
import subprocess
import time


_BODY = b"export function resolve(): number { return 42 }\n"
_SLOT_BODY = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"


def _directory(stack, name, parent=None):
    fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
    stack.callback(os.close, fd)
    meta = os.fstat(fd)
    if meta.st_uid != os.geteuid() or stat.S_IMODE(meta.st_mode) != 0o700:
        raise ValueError("expected private fixture directory")
    return fd


def _identity(directory, name, body):
    fd = os.open(name, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW, dir_fd=directory)
    try:
        meta = os.fstat(fd)
        if (not stat.S_ISREG(meta.st_mode) or meta.st_nlink != 1 or meta.st_uid != os.geteuid()
                or meta.st_size != len(body) or os.read(fd, len(body) + 1) != body):
            raise ValueError("unexpected primary archive object")
        return meta.st_dev, meta.st_ino, meta.st_mtime_ns, meta.st_mode
    finally:
        os.close(fd)


def _move(source, name, target, destination):
    # Linux only. Ordinary os.rename could destroy a concurrent replacement
    # even after an existence check. Fail closed on unsupported filesystems.
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    if rename(source, os.fsencode(name), target, os.fsencode(destination), 1):  # RENAME_NOREPLACE
        code = ctypes.get_errno()
        raise OSError(code, os.strerror(code))


def run(root, command, env, *, api_slot=False):
    """Synchronize H/Y and R/Y with the same window and return the probe's raw stdout."""
    if type(api_slot) is not bool:
        raise ValueError("expected an explicit boolean archive mode")
    # Never infer the profile from filenames or fall back to another object.
    body = _SLOT_BODY if api_slot else _BODY
    key = sha256(body).hexdigest()
    deadline = time.monotonic() + 120

    def remaining():
        left = deadline - time.monotonic()
        if left <= 0:
            raise TimeoutError("archive probe deadline")
        return left

    root = Path(root)
    if not root.is_absolute() or root.resolve(strict=True) != root or "--fault-fd" in command:
        raise ValueError("unexpected archive probe configuration")
    with ExitStack() as stack:
        base = _directory(stack, root)
        store = _directory(stack, "store-new", base)
        objects = _directory(stack, "objects", store)
        original = _identity(objects, key, body)
        # Do not use an auto-deleting temporary directory. On a conflicting
        # replacement the original must remain recoverable without clobbering it.
        held = ".triai-held-" + secrets.token_hex(16)
        hidden = False

        def verify(directory, name):
            if _identity(directory, name, body) != original:
                raise ValueError("archive object identity changed")

        def restore():
            nonlocal hidden
            verify(base, held)
            _move(base, held, objects, key)
            hidden = False
            verify(objects, key)

        local, remote = socket.socketpair()
        stack.enter_context(local)
        stack.enter_context(remote)
        fd = remote.fileno()
        argv = [*command, "--fault-fd", str(fd)]
        proc = subprocess.Popen(argv, env=env, cwd="/", pass_fds=(fd,), start_new_session=True,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
        try:
            remote.close()
            for expected in (b"H", b"R"):
                local.settimeout(remaining())
                if local.recv(2) != expected:
                    raise ValueError("missing or out-of-order archive checkpoint")
                if expected == b"H":
                    verify(objects, key)
                    _move(objects, key, base, held)
                    hidden = True
                    verify(base, held)
                else:
                    restore()
                local.settimeout(remaining())
                local.sendall(b"Y")
            output, _ = proc.communicate(timeout=remaining())
            if proc.returncode:
                raise subprocess.CalledProcessError(proc.returncode, argv, output=output)
            local.settimeout(remaining())
            if local.recv(1):
                raise ValueError("extra archive checkpoint")
            verify(objects, key)
            return output
        finally:
            try:
                if proc.poll() is None:
                    try:
                        os.killpg(proc.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    proc.wait()
                proc.stdout.close()
            finally:
                if hidden:
                    restore()
