# Testing Strategy

Validation is behavior-first. Management JSON parsing and file presence only
prove that the project is ready for implementation; they do not prove product
completion.

The final gate must cover:

1. frontend unit, type, lint, and production build checks;
2. backend login, expiry, team isolation, REST authorization, and WebSocket authorization tests;
3. deterministic two-client collaboration, reconnect from the persisted
   canonical snapshot, and persisted snapshot verification;
4. Markdown rendering cases that prove raw HTML is text, scripts and event
   handlers are removed, approved `https`, `http`, `mailto`, and relative URLs
   render, and `javascript:`/`data:` URLs are rejected;
5. database schema, typed property, row persistence, and access-filtering tests;
6. document/block comment reply and resolution tests plus authorized mention
   lookup, rendering, persistence, and activity creation;
7. inherited and overridden block viewer/editor permission tests across REST,
   WebSocket, rendering, search, activity, comments, and database references;
8. browser E2E for two authorized users plus anonymous and non-member denial,
   covering databases, comments, mentions, block permission changes, and
   recoverable trash/restore.

`docs/management/VALIDATION.json` provides both the aggregate regression gate
and twelve blocking behavior-level completion criteria. Focused scripts cover
realtime, databases, Markdown safety, discussions, block permissions, and the
complete Chromium workflow.

The frontend baseline, Markdown verifier, trash verifier, and browser workflow
run the lockfile-clean frontend dependency bootstrap themselves. Each command
therefore remains valid when the progress reporter executes it in a fresh,
isolated Git worktree with no pre-existing `node_modules` directory.

`bash scripts/verify-trash.sh` proves team isolation, active-boundary denial,
preservation across backend restart, content restoration, closure of an
already-open room receiver, and the frontend trash/restore interaction.

Run `bash scripts/verify-realtime.sh` to exercise a deterministic in-process
two-client relay plus persisted reconnect, followed by the live two-client
WebSocket relay. The deterministic check preserves relay and snapshot evidence
when a restricted runner cannot bind a loopback listener; the live transport
check remains required and fails explicitly when that capability is unavailable.
The verifier uses Cargo offline mode so it fails explicitly when the required
local Rust dependency cache is unavailable.

The backend `cargo test --offline` suite proves unauthenticated creation is
rejected, team isolation does not disclose a document, authenticated updates
preserve the frontend API contract, document and workspace state survive a
restart, WebSocket handshakes deny missing sessions, and the local Vite CORS preflight is
restricted to approved origins. It also contains Yrs validation coverage that
persists a real Yjs update, reloads it after restart, and completes the server
sync-step-2 plus sync-step-1 handshake that returns offline client state. It
also proves that out-of-order Yjs updates and delete sets remain durable through
restart and are applied when their predecessors arrive without duplicate journal growth, that
duplicate updates do not refresh document metadata or relay, that malformed
loopback-lookalike Host authorities are rejected, and that awareness queries return current
presence and disconnects remove it, ignores equal-clock non-null awareness
replacements, and that persistence does not follow the
legacy predictable temporary-file path. It rejects malformed or cross-connection
awareness updates before they mutate room state, and it rejects oversized Yjs
update client and nested collection counts before the decoder allocates. It also
proves formatted and link-bearing rich-text updates pass the preflight, while
invalid UTF-8 and overflowing update/delete clocks are rejected before Yrs
decodes them. The public backend boundary
tests reject short or whitespace-only admin tokens in both state constructors
and prove `serve` rejects a non-loopback address before it can bind a listener.
Durability writes sync both the temporary snapshot file and its parent directory
after the atomic rename on Unix. The live WebSocket test is mandatory and also
proves a late joiner receives retained awareness before relaying and applying a
real Yjs update, confirms that the document timestamp advances, and proves
logout closes an already-upgraded writer. Workspace integration tests cover all
five property types, durable rows and discussions, mention activity, search
filtering, block REST and WebSocket permissions, and outsider denial. Playwright
then exercises the full owner, teammate, and outsider flow in Chromium.
