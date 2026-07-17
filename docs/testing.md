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
   lookup, rendering, activity creation, and target-deletion behavior;
7. inherited and overridden block viewer/editor permission tests across REST,
   WebSocket, rendering, search, activity, comments, and database references;
8. browser E2E for two authorized users plus anonymous and non-member denial,
   covering databases, comments, mentions, and block permission changes.

The commands in `docs/management/VALIDATION.json` are the source of truth. A
missing implementation command is a blocker, not a reason to report progress as complete.
