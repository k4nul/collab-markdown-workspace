# Backend Collaboration Baseline

This Rust/Axum service is the minimum working collaboration baseline used by
the existing frontend. It provides health, document list/create/detail/update,
per-document credentials, durable local document snapshots, and an
authorization-first WebSocket endpoint compatible with the frontend's Yjs/Yrs
sync messages. Each binary sync update is decoded and applied before a compact
snapshot is atomically persisted and then relayed to peers. Updates received
before their Yjs predecessors are retained as one canonical, deduplicated
pending update across restart and replayed once a predecessor arrives. Duplicate
updates do not refresh document metadata, persist state, or relay to peers. Rooms also retain current awareness for
late joiners, send that retained snapshot immediately after each successful
upgrade, and broadcast an awareness removal when a connection closes. Awareness
updates must match the frontend's bounded editor/user schema; each connection
can own one awareness client id and cannot update or remove another connection's
presence. Retained presence follows Yjs clock ordering: a non-null update must
advance its clock, while an equal-clock removal is accepted.

It intentionally does **not** yet implement team login or server-side sessions.
Those are subsequent plan milestones and must replace the bootstrap credential
boundary before production use.

Run locally with loopback-only defaults:

```bash
cd Back-End
API_TOKEN="$(openssl rand -hex 32)" cargo run
```

The server rejects non-loopback `HOST` values, including `0.0.0.0`, and rejects
non-loopback HTTP `Host` headers. Startup fails unless `API_TOKEN` is explicitly
configured with at least 32 characters; it never supplies a predictable default.
Malformed `HOST` or `PORT` values also fail startup rather than panicking or
silently selecting the default port.
Only direct Vite requests and WebSocket upgrades from `http://localhost:5173`
or `http://127.0.0.1:5173` are accepted. `COLLAB_DATA_DIR` defaults to `./data`
and stores metadata, document credentials, compact validated Yjs snapshots, and
any bounded unresolved Yjs updates, including delete sets that arrive before
their referenced structs. Delete journals are pruned once those structs arrive,
so a reconnect or restart converges without retaining resolved delete ranges.
New data directories are created with owner-only Unix permissions;
an existing directory's permissions are never changed. Each atomic state write
uses a fresh owner-only temporary file, preventing a pre-created predictable
temporary path from being truncated or followed. WebSocket frames and messages
are rejected by the transport above 256 KiB before application handling. Before
Yrs decodes a message, state-vector, update block/container, and awareness
counts are structurally bounded to prevent an authenticated client from forcing
oversized decoder allocations. Decoder-facing strings are checked as UTF-8, and
rich-text format and embed payloads are checked as JSON before Yrs sees them;
update and delete-range clocks are checked for overflow. Retained awareness is also capped per room, and
a temporarily full peer queue drops only that payload rather than unregistering
the connected client.
Still treat this as local application data until the planned team/session store
replaces it.

Run the baseline tests:

```bash
cargo test
```

Run the focused realtime evidence gate from the repository root:

```bash
bash scripts/verify-realtime.sh
```
