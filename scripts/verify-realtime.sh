#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
backend_directory="$repository_root/Back-End"

if [[ ! -f "$backend_directory/Cargo.toml" ]]; then
  printf 'realtime verification requires Back-End/Cargo.toml\n' >&2
  exit 1
fi

cd "$backend_directory"

# This deterministic check covers the same two-client relay and persisted
# reconnect path without requiring a process to bind a loopback socket.
cargo test --offline two_in_process_clients_relay_updates_and_reconnect_from_persisted_snapshot

# The API test opens two authenticated loopback WebSocket clients, relays a
# Yjs update between them, and checks that persisted metadata advances.
cargo test --offline --test api authorized_websocket_clients_receive_yjs_updates_from_the_same_document_room -- --exact

# The library test restarts the snapshot store, requests a Yjs sync step, and
# proves the restored update includes both persisted and offline contributions.
cargo test --offline valid_yjs_updates_are_compacted_and_restored_after_restart
