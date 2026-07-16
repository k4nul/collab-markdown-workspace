# Security Boundaries

- Passwords must use a maintained password hashing algorithm and must never be logged.
- Authentication cookies must be HttpOnly, SameSite, and Secure outside loopback development.
- Sessions must expire server-side and logout must revoke the active session.
- Every document REST route must verify the current user's team membership.
- Every collaboration WebSocket handshake must verify the same membership.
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
