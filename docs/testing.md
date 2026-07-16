# Testing Strategy

Validation is behavior-first. Management JSON parsing and file presence only
prove that the project is ready for implementation; they do not prove product
completion.

The final gate must cover:

1. frontend unit, type, lint, and production build checks;
2. backend login, expiry, team isolation, REST authorization, and WebSocket authorization tests;
3. deterministic two-client collaboration, reconnect, and persisted snapshot verification;
4. Markdown sanitization cases for scripts, event handlers, unsafe links, and raw HTML;
5. browser E2E for two authorized users plus anonymous and non-member denial.

The commands in `docs/management/VALIDATION.json` are the source of truth. A
missing implementation command is a blocker, not a reason to report progress as complete.
