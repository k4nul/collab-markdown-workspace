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
- document list, create, rename, open, and delete flows
- persisted collaborative snapshots and automatic save
- structured page databases with table views and typed properties
- document and block comment threads with replies and resolution
- team-member mentions in documents and comments
- inherited document access with explicit per-block viewer/editor overrides
- browser-level proof with two authenticated users and one denied outsider

Delivery remains phased: the secure collaborative Markdown core is implemented
and verified first, followed by databases, comments, mentions, and block-level
permissions. These features are required before the product is complete.

## Reuse Boundary

`/home/k4nul/git/web/google-docs-clone` is a read-only implementation reference.
Its React/Tiptap/Yjs and Rust/Axum/Yrs collaboration model may be imported into
this repository, but automation must not modify the source project. Product
changes, authentication, Markdown behavior, tests, and documentation belong in
this repository.

## Delivery Rules

- workspace-maintainer runs one implementation task at a time for this target
- shared contracts are established before changing both frontend and backend
- no real credentials, production deployment, or public internet exposure
- completion requires executable frontend, backend, realtime, and browser E2E evidence

Project direction and strict progress gates live under `docs/management/`.
