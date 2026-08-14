# Security Boundaries

- Passwords must use a maintained password hashing algorithm and must never be logged.
- Authentication cookies must be HttpOnly, SameSite, and Secure outside loopback development.
- Sessions must expire server-side and logout must revoke the active session.
- Every document REST route must verify the current user's team membership.
- Every collaboration WebSocket handshake must verify the same membership.
- Trashed documents must be absent from active lists and denied by document,
  workspace, search, and WebSocket access. Trash listing and restore must remain
  team-scoped, and moving a document to trash must close existing socket writers.
- Database schemas, rows, filters, and rendered cell values must be authorized
  using the effective access of their page and referenced blocks.
- Comment and mention reads and writes must verify access to their target
  document or block. Mention lookup must return team members only.
- Block permission overrides must be enforced server-side for REST, WebSocket,
  rendering, search, comments, mentions, activity, and database references.
  A denied block must not be disclosed through counts, titles, snippets, error
  differences, or realtime updates.
- Markdown source must never be treated as trusted HTML. The persisted
  collaborative snapshot and its `markdown` shared text type are canonical.
  Rendered output must treat raw HTML as text
  and remove scripts, event handlers, and unsafe URLs. The supported link
  schemes are `https`, `http`, `mailto`, and relative URLs; `javascript:`,
  `data:`, and other unapproved schemes are unsafe.
- Sanitization runs in the only shipped rendered-output boundary. The server
  stores source, never emits trusted rendered HTML, and limits source size.
- Error responses must not reveal whether an inaccessible document exists.
- Document data must not be physically removed by the shipped delete flow;
  authorized team members recover it through the restore endpoint.
- Real credentials, production hosts, public exposure, and external account provisioning require explicit owner approval.
