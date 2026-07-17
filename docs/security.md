# Security Boundaries

- Passwords must use a maintained password hashing algorithm and must never be logged.
- Authentication cookies must be HttpOnly, SameSite, and Secure outside loopback development.
- Sessions must expire server-side and logout must revoke the active session.
- Every document REST route must verify the current user's team membership.
- Every collaboration WebSocket handshake must verify the same membership.
- Database schemas, rows, filters, and rendered cell values must be authorized
  using the effective access of their page and referenced blocks.
- Comment and mention reads and writes must verify access to their target
  document or block. Mention lookup must return team members only.
- Block permission overrides must be enforced server-side for REST, WebSocket,
  rendering, search, comments, mentions, activity, and database references.
  A denied block must not be disclosed through counts, titles, snippets, error
  differences, or realtime updates.
- Markdown source must never be treated as trusted HTML. The persisted
  collaborative snapshot is canonical and Markdown is derived at the editor,
  save, and rendering boundaries. Rendered output must treat raw HTML as text
  and remove scripts, event handlers, and unsafe URLs. The supported link
  schemes are `https`, `http`, `mailto`, and relative URLs; `javascript:`,
  `data:`, and other unapproved schemes are unsafe.
- Sanitization must run at every rendered-output boundary; client-side
  sanitization improves safety but does not replace the server-controlled
  rendering policy.
- Error responses must not reveal whether an inaccessible document exists.
- Real credentials, production hosts, public exposure, and external account provisioning require explicit owner approval.
