# triAI MCP over HTTP

Use Python 3.10+ on the machine running the knowledge service. Start the gateway
as the same user as the service. Supply the installed CLI path, an authorized
workspace identifier and the store already served by the daemon.

```sh
python3 tools/triai_http.py --triai "$TRIAI_CLI" --workspace "$WORKSPACE" --store "$TRIAI_STORE"
```

For desktop discovery replace `--store "$TRIAI_STORE"` with `--desktop`.
Use the full desktop workspace ID beginning with `local-`. The CLI opens an
existing workspace. The daemon still checks its grant and published release.

Connect the desktop to `http://127.0.0.1:8765/mcp` with the same workspace ID.
For the [deployed web reader](../docs/install/web.md), supply its HTTPS origin. For the browser development client add `--web-origin http://127.0.0.1:5178`.
Only that exact browser origin can read responses. For a service shared with
other local users, set a bearer token even on loopback.

## Remote clients

1. Set `TRIAI_HTTP_TOKEN` in the gateway's service environment using a secret
   manager. Generate a random 32-byte token encoded as hex or base64url.
2. Add `--public-host knowledge.example.org`, substituting the public hostname
   and port as sent by the client. This option requires the bearer token.
3. Terminate HTTPS on a reverse proxy on the same machine. Restrict the proxy
   to that hostname and exact path `/mcp`. Forward to `127.0.0.1:8765` with the
   original Host, Authorization, Origin and MCP headers. Buffer POST bodies
   with Content-Length. Forward Mcp-Session-Id in responses. Disable caching
   and logging of credentials, headers and bodies. Allow 60 seconds per query.
4. Supply the public HTTPS endpoint, workspace ID and token in triAI. A token
   grants the daemon's read access for this workspace. Restart with a new token
   to revoke it and terminate all sessions.

The listener stays on loopback. Each MCP 2025-06-18 initialize request opens
one CLI process. Subsequent JSON requests and DELETE use its Mcp-Session-Id.
The gateway accepts up to eight sessions and sixteen concurrent requests per
session. Sessions close after 30 minutes of inactivity or a transport timeout.
Request and response limits are 1 MiB and 32 MiB. The transport supports JSON
responses and notifications. It does not provide SSE or subscription streams.
