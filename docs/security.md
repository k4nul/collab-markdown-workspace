# Security Boundaries

- Passwords must use a maintained password hashing algorithm and must never be logged.
- Authentication cookies must be HttpOnly, SameSite, and Secure outside loopback development.
- Sessions must expire server-side and logout must revoke the active session.
- Every document REST route must verify the current user's team membership.
- Every collaboration WebSocket handshake must verify the same membership.
- Markdown rendering must sanitize scripts, event handlers, unsafe URLs, and raw HTML according to the documented product policy.
- Error responses must not reveal whether an inaccessible document exists.
- Real credentials, production hosts, public exposure, and external account provisioning require explicit owner approval.
