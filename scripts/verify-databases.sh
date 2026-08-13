#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repository_root/Back-End"

cargo test --offline --test workspace_api database_rows_enforce_all_five_property_types
cargo test --offline --test workspace_api block_permissions_filter_blocks_rows_comments_mentions_and_activity
