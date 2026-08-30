#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

bash "$repository_root/scripts/bootstrap-frontend-dependencies.sh"

cd "$repository_root/Back-End"
cargo test --offline --test api trash_is_team_scoped_recoverable_and_durable -- --exact
cargo test --offline --lib disconnecting_a_trashed_document_closes_existing_room_receivers

cd "$repository_root/Front-End"
npm run test -- --run src/lib/api/documents.test.ts src/pages/HomePage.test.tsx
