#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repository_root/Back-End"

cargo test --offline --test workspace_api block_permissions_filter_blocks_rows_comments_mentions_and_activity
cargo test --offline --test workspace_api only_document_owner_can_set_valid_team_block_permissions
cargo test --offline --test workspace_api block_websocket_rechecks_edit_permission_and_relays_authorized_updates
