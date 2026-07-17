# Architecture Direction

Reuse the local Google Docs Clone collaboration core instead of rebuilding
realtime synchronization. Preserve the React/Tiptap/Yjs frontend boundary and
Rust/Axum/Yrs backend boundary unless executable evidence shows a smaller change
is necessary.

Replace development-wide API and per-document browser tokens with a real
server-side login session and team membership checks. REST and WebSocket access
must share the same authorization decision. Markdown source and collaborative
state must have one documented canonical representation so reconnect and
rendering cannot silently diverge.

For the MVP, the persisted server-side collaborative snapshot is the canonical
document state. Markdown source is derived deterministically from that state at
the editor, save, and rendering boundaries; no separately mutable Markdown copy
may be treated as authoritative. Reconnect must load the persisted snapshot
before applying local updates, and rendering must use the derived source rather
than unsynchronized browser state.

The source project is read-only. Copy the smallest coherent baseline into this
repository, then make all product-specific changes here.

Add the extended product capabilities only after the collaboration core is
verified. Databases store an ordered schema and page-backed rows. Comments and
mentions reference stable document, block, user, and thread identifiers rather
than editor positions. Block permissions inherit document access unless an
explicit override exists. REST, WebSocket synchronization, rendered output,
search, activity, and database queries must all use the same effective-access
decision so hidden blocks cannot leak through a secondary path.
