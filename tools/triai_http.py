#!/usr/bin/env python3
"""Read-only MCP HTTP gateway. See triai_http.md for deployment."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import re
import secrets
from time import monotonic
from http import HTTPStatus

PROTOCOL = "2025-06-18"
MAX_BODY = 1024 * 1024
MAX_REPLY = 32 * MAX_BODY
MAX_SESSIONS = 8
MAX_INFLIGHT = 16
IDLE = 1800


class Reject(Exception):
    def __init__(self, status):
        self.status = status


def require(condition, status=400):
    if not condition:
        raise Reject(status)


class Session:
    """One stdio process owns one cursor namespace and all pending IDs."""
    def __init__(self):
        self.proc = None
        self.reader = None
        self.pending = {}
        self.write_lock = asyncio.Lock()
        self.last = monotonic()
        self.closed = False

    async def start(self, config):
        env = os.environ.copy()
        env.pop("TRIAI_HTTP_TOKEN", None)
        env.pop("TRIAI_STORE", None)
        cmd = [config.triai, "mcp"]
        if config.desktop:
            cmd += ["--desktop", config.workspace]
        else:
            env["TRIAI_STORE"] = config.store
        self.proc = await asyncio.create_subprocess_exec(
            *cmd, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL, env=env, limit=MAX_REPLY)
        self.reader = asyncio.create_task(self.read())

    async def read(self):
        try:
            while line := await self.proc.stdout.readline():
                reply = json.loads(line)
                if not isinstance(reply, dict) or reply.get("jsonrpc") != "2.0":
                    break
                waiter = self.pending.get(reply.get("id"))
                if waiter and not waiter.done():
                    waiter.set_result(line)
        except (ValueError, OSError, RecursionError, TypeError):
            pass
        finally:
            self.close()

    def close(self):
        if self.closed:
            return
        self.closed = True
        for waiter in self.pending.values():
            if not waiter.done():
                waiter.set_exception(Reject(502))
        if self.proc:
            self.proc.stdin.close()
            if self.proc.returncode is None:
                try:
                    self.proc.kill()
                except ProcessLookupError:
                    pass

    async def send(self, data):
        request_id = data.get("id")
        frame = json.dumps(data, ensure_ascii=False, allow_nan=False).encode() + b"\n"
        if request_id is not None:
            require(request_id not in self.pending, 409)
            require(len(self.pending) < MAX_INFLIGHT, 429)
            waiter = self.pending[request_id] = asyncio.get_running_loop().create_future()
        try:
            self.last = monotonic()
            async with self.write_lock:
                require(not self.closed, 404)
                self.proc.stdin.write(frame)
                await self.proc.stdin.drain()
            if request_id is None:
                return b""
            return await waiter
        finally:
            self.pending.pop(request_id, None)


class Gateway:
    def __init__(self, config):
        self.cfg = config
        self.sessions = {}
        self.connections = 0
        self.hosts = {f"127.0.0.1:{config.port}", f"localhost:{config.port}"}
        if config.public_host:
            self.hosts.add(config.public_host.lower())

    def expire(self):
        for key, session in list(self.sessions.items()):
            if session.closed or monotonic() - session.last > IDLE:
                self.sessions.pop(key).close()

    async def rpc(self, message, sid, response):
        require(isinstance(message, dict) and message.get("jsonrpc") == "2.0")
        method = message.get("method")
        params = message.get("params", {})
        require(isinstance(params, dict))
        require(method in ("initialize", "notifications/initialized", "notifications/cancelled",
                           "tools/call", "tools/list", "ping"))
        if method.startswith("notifications/"):
            require("id" not in message)
        else:
            mid = message.get("id")
            require(type(mid) is int or (isinstance(mid, str) and 0 < len(mid) <= 128))
        if method == "tools/call":
            arguments = params.get("arguments")
            require(isinstance(arguments, dict) and arguments.get("workspace") == self.cfg.workspace, 403)
        init = method == "initialize"
        if init:
            require(sid is None and params.get("protocolVersion") == PROTOCOL)
            self.expire()
            require(len(self.sessions) < MAX_SESSIONS, 503)
            sid = secrets.token_urlsafe(32)
            session = self.sessions[sid] = Session()
        else:
            session = self.sessions.get(sid)
            require(session is not None and not session.closed, 404)
        try:
            if init:
                await session.start(self.cfg)
            result = await asyncio.wait_for(session.send(message), 15 if init else 55)
        except Reject:
            if init:
                self.sessions.pop(sid, None)
                session.close()
            raise
        except BaseException:
            self.sessions.pop(sid, None)
            session.close()
            raise
        if init:
            if "result" not in json.loads(result):
                self.sessions.pop(sid, None)
                session.close()
            else:
                response["Mcp-Session-Id"] = sid
        return (200, result) if result else (202, b"")

    async def request(self, reader, response):
        raw = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), 5)
        lines = raw[:-4].decode("ascii").split("\r\n")
        method, path, protocol = lines[0].split(" ")
        require(protocol in ("HTTP/1.0", "HTTP/1.1"))
        require(path == "/mcp", 404)
        headers = {}
        for line in lines[1:]:
            name, val = line.split(":", 1)
            name = name.lower()
            require(re.fullmatch(r"[a-z0-9-]+", name) and name not in headers)
            headers[name] = val.strip()
        require(headers.get("host", "").lower() in self.hosts, 403)
        require("transfer-encoding" not in headers)
        if "origin" in headers:
            require(self.cfg.web_origin and headers["origin"] == self.cfg.web_origin, 403)
            response.update({
                "Access-Control-Allow-Origin": self.cfg.web_origin,
                "Access-Control-Allow-Methods": "POST, DELETE, OPTIONS",
                "Access-Control-Allow-Headers": "Content-Type, Authorization, MCP-Protocol-Version, Mcp-Session-Id",
                "Access-Control-Expose-Headers": "Mcp-Session-Id",
                "Vary": "Origin",
            })
        if method == "OPTIONS":
            return 204, b""
        if self.cfg.token:
            require(secrets.compare_digest(headers.get("authorization", ""), "Bearer " + self.cfg.token), 401)
        require(headers.get("mcp-protocol-version", PROTOCOL) == PROTOCOL)
        sid = headers.get("mcp-session-id")
        if method == "DELETE":
            require(sid in self.sessions, 404)
            self.sessions.pop(sid).close()
            return 204, b""
        require(method == "POST", 405)
        require(headers.get("content-type", "").split(";")[0].strip().lower() == "application/json", 415)
        length = headers.get("content-length", "")
        require(re.fullmatch("[0-9]{1,10}", length), 411)
        require(0 < int(length) <= MAX_BODY, 413)
        body = await asyncio.wait_for(reader.readexactly(int(length)), 10)
        return await self.rpc(json.loads(body.decode()), sid, response)

    async def handle(self, reader, writer):
        headers = {"Cache-Control": "no-store", "Connection": "close"}
        body = b""
        self.connections += 1
        try:
            try:
                require(self.connections <= 64, 503)
                code, body = await self.request(reader, headers)
            except Reject as rejection:
                code = rejection.status
            except asyncio.TimeoutError:
                code = 504
            except (ValueError, RecursionError, asyncio.IncompleteReadError, asyncio.LimitOverrunError):
                code = 400
            except OSError:
                code = 502
            if body:
                headers["Content-Type"] = "application/json"
            headers["Content-Length"] = str(len(body))
            start = f"HTTP/1.1 {code} {HTTPStatus(code).phrase}\r\n"
            fields = "".join(f"{key}: {val}\r\n" for key, val in headers.items())
            writer.write((start + fields + "\r\n").encode("ascii"))
            writer.write(body)
            await asyncio.wait_for(writer.drain(), 10)
        except (OSError, asyncio.TimeoutError):
            pass
        finally:
            self.connections -= 1
            writer.close()

    async def run(self):
        server = await asyncio.start_server(self.handle, "127.0.0.1", self.cfg.port, limit=16384)
        try:
            async with server:
                while True:
                    await asyncio.sleep(30)
                    self.expire()
        finally:
            for session in self.sessions.values():
                session.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--triai", required=True)
    parser.add_argument("--workspace", required=True)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--desktop", action="store_true")
    mode.add_argument("--store")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--public-host", help="Allowed Host header behind a TLS reverse proxy")
    parser.add_argument("--web-origin", help="Exact browser origin")
    config = parser.parse_args()
    config.token = os.environ.get("TRIAI_HTTP_TOKEN", "")
    if not Path(config.triai).is_absolute() or not Path(config.triai).is_file():
        parser.error("--triai requires the absolute path to the installed CLI")
    if config.store is not None and not Path(config.store).is_absolute():
        parser.error("--store requires an absolute directory")
    if not re.fullmatch(r"[A-Za-z0-9._-]{1,128}", config.workspace):
        parser.error("invalid workspace identifier")
    if config.desktop and not re.fullmatch(r"local-[0-9a-f]{64}", config.workspace):
        parser.error("invalid desktop workspace identifier")
    if not 1 <= config.port <= 65535:
        parser.error("invalid port")
    if config.web_origin and not re.fullmatch(r"http://(127\.0\.0\.1|localhost):[0-9]{1,5}|https://[a-zA-Z0-9.-]+(:[0-9]{1,5})?", config.web_origin):
        parser.error("expected one HTTP loopback or HTTPS origin without a path")
    if config.public_host and not re.fullmatch(r"[a-zA-Z0-9.-]+(:[0-9]{1,5})?", config.public_host):
        parser.error("invalid public host")
    if (config.public_host or "TRIAI_HTTP_TOKEN" in os.environ) and not re.fullmatch(r"[a-zA-Z0-9._~+/=-]{32,2048}", config.token):
        parser.error("set TRIAI_HTTP_TOKEN to a random bearer token, at least 32 characters")
    try:
        asyncio.run(Gateway(config).run())
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
