# Unified offline MCP view

Run `python3 tools/analysis/shard_mcp.py MANIFEST VIEW.db` as the command for a local stdio MCP server. One process serves one authorized snapshot. This entry point is separate from the native `triai mcp` command.

The host must provide a private, trusted manifest and a frozen, checkpointed SQLite database built and sealed by `shard_catalog.py`. Close writers and checkpoint the WAL before computing the database SHA-256. The reader only opens a read-only immutable connection. Never mount a database still in use by a writer. Keep these files outside repositories and untrusted writable directories. To revoke an active session, stop its process. A version or scope change requires a new session.

Use the catalog builder's manifest with these additional fields.

* `database_sha256` is the approved digest of the complete checkpointed database.
* `directories` maps slot names to repository-relative directory lists. For example, `{"llvm":["llvm","lldb"]}` permits exactly these two subtrees. Missing and empty lists allow the full slot. This filters access to an existing catalog. To reduce indexing cost and disk usage, also constrain the inputs before building.
* Optional `evidence` is an array of host-approved `{"path":"joint.evidence","sha256":"…"}` records. Each referenced JSON file holds an array of Rust joint inventory v11 projections with `kind`, `source`, `target`, `trace` and `status`. Endpoints include slot (null for app), commit, tree, path, blob and 1-based start/end lines. The reader checks both pins, source identities and proposal traces. Only supplied evidence is visible. Overlapping traces must agree.

The initial tools/list handshake does not load repository data. The first data call verifies the complete database digest, catalog binding, shard receipts and supplied evidence. Use `triai_catalog` for slots, pins, available observation kinds and the number of visible evidence records. Use `triai_sites` with kind and optionally exact name, prefix, slot or path for indexed observations. A spelling match alone cannot establish a call. `triai_evidence` can filter by trace, status, kind, slot, path and line. Both endpoints must be authorized. Continue a query by resending the same arguments with its `next_cursor` as `cursor` on this connection. Cursors expire after 256 more pages. Use `triai_source` with slot, path, commit, blob, start and count to verify exact pinned text. A non-null `next_start` continues the source window.

Run `python3 -B -m unittest discover -s tools/analysis -p test_shard_mcp.py` for the isolated authorization and pagination tests.
