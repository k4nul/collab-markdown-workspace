# Collab Markdown Workspace

A private, team-only collaborative Markdown workspace built from the proven
realtime editing boundaries in the local `web/google-docs-clone` project.

The first product goal is deliberately narrow: invited team members sign in,
open a shared page, write Markdown together in real time, and see safe rendered
output. Anonymous users and users outside the configured team must not be able
to read documents, mutate documents, or join collaboration WebSocket rooms.

## Product Scope

- team-member login, logout, session expiry, and access control
- shared Markdown pages with safe rendered output
- realtime multi-user editing, awareness, and reconnect behavior
- document list, create, rename, open, recoverable trash, and restore flows
- persisted collaborative snapshots and automatic save
- structured page databases with table views and typed properties
- document and block comment threads with replies and resolution
- team-member mentions in documents and comments
- inherited document access with explicit per-block viewer/editor overrides
- browser-level proof with two authenticated users and one denied outsider

The secure collaborative Markdown core, typed databases, comments, mentions,
activity inbox, and block-level permissions are implemented as one private team
workflow and covered by focused integration plus Chromium evidence.

## Reuse Boundary

`/home/k4nul/git/web/google-docs-clone` is a read-only implementation reference.
Its React/Tiptap/Yjs and Rust/Axum/Yrs collaboration model may be imported into
this repository, but automation must not modify the source project. Product
changes, authentication, Markdown behavior, tests, and documentation belong in
this repository.

## Current Backend Baseline

`Back-End/` provides the minimum Rust/Axum collaboration baseline required by
the frontend: health, document list/create/detail/update routes, per-document
server-side team sessions, durable local metadata/snapshots, and an authorization-first Yjs/Yrs
WebSocket synchronization endpoint. It validates bounded sync messages,
decoder-facing UTF-8 and rich-text JSON fields, plus update clock arithmetic, writes
compact snapshots atomically before broadcasting updates, retains only bounded
unresolved out-of-order Yjs updates until their predecessors arrive, ignores
duplicate updates, and returns/removes
validated, connection-owned room awareness state for joining and disconnecting
clients. State writes use a new private temporary file, sync its contents, and
sync the parent directory after replacement on Unix, so an acknowledged
snapshot rename is crash-durable and an existing predictable temporary path
cannot be followed. The public state constructors reject empty, whitespace-only,
and shorter-than-32-character admin tokens; `serve` itself rejects non-loopback
binds before opening a listener, while the HTTP layer only accepts exact
loopback Host authorities with an optional numeric port. The service allows only the local Vite development origins for
direct browser and WebSocket requests. The WebSocket transport
rejects frames and messages larger than 256 KiB before application handling, and
persisted content changes refresh document metadata used by the frontend's
recent-document ordering.
Session login, document REST, and WebSocket upgrades share the same team
authorization decision; logout and expiry revoke open socket writers. Run its
focused checks with `cd Back-End && cargo test --offline` when the local Cargo
cache is available.

The canonical Markdown source is a named shared text type inside the same Yjs
snapshot used by realtime collaboration. Typed database rows, comment threads,
mention activity, and block overrides persist in the same atomic state file.
Restricted blocks are filtered from REST, search, comments, activity, database
references, and their dedicated realtime socket.
Trashed documents are retained with their snapshots and workspace data, hidden
from active REST, search, and WebSocket access, and available only through the
team-scoped trash list and restore endpoints. Moving a document to trash closes
its already-open collaboration room.

Run `bash scripts/run-e2e.sh` for the complete owner, teammate, and outsider
browser workflow. The other focused commands are listed in
`docs/management/VALIDATION.json`.

## Delivery Rules

- workspace-maintainer runs one implementation task at a time for this target
- shared contracts are established before changing both frontend and backend
- no real credentials, production deployment, or public internet exposure
- completion requires executable frontend, backend, realtime, and browser E2E evidence

Project direction and strict progress gates live under `docs/management/`.
