#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

bash "$repository_root/scripts/bootstrap-frontend-dependencies.sh"

e2e_data_directory="$repository_root/Front-End/test-results/backend-data"
if [[ "$e2e_data_directory" != "$repository_root/Front-End/test-results/backend-data" ]]; then
  echo "refusing to clean an unexpected E2E data directory" >&2
  exit 1
fi
rm -rf -- "$e2e_data_directory"
export COLLAB_E2E_DATA_DIR="$e2e_data_directory"
cd "$repository_root/Front-End"

npm run test:e2e
