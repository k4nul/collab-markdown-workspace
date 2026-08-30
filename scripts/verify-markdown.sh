#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

bash "$repository_root/scripts/bootstrap-frontend-dependencies.sh"

cd "$repository_root/Back-End"
cargo test --offline --test workspace_api markdown_is_canonical_persisted_content_and_is_team_private

cd "$repository_root/Front-End"
npm run test -- renderMarkdown.test.ts WorkspaceTools.test.tsx
