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

The persisted server-side Yjs snapshot is the canonical document state. It
contains the rich-text editor fragment and a dedicated `markdown` shared text
type; the Markdown REST boundary reads and updates that same shared type rather
than maintaining a second content copy. Reconnect loads the snapshot before
applying local updates, and rendering uses the shared Markdown source.

The source project is read-only. Copy the smallest coherent baseline into this
repository, then make all product-specific changes here.

Databases store an ordered schema and page-backed rows. Comments and mentions
reference stable document, block, user, and thread identifiers rather than
editor positions. Block permissions inherit document access unless an explicit
override exists. REST, block WebSocket synchronization, rendered output,
search, activity, comments, and database queries all apply the same effective
access decision so hidden blocks cannot leak through a secondary path.

Document deletion is a metadata state transition, not physical removal.
`trashed_at` and `trashed_by` live beside durable document metadata; snapshots
and workspace records remain intact. Active document authorization rejects
trashed records at REST, search, and WebSocket boundaries. The dedicated trash
listing and restore transition apply the same team-membership check, and moving
a document to trash closes its existing realtime room.
