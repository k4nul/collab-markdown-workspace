#!/usr/bin/env bash
set -Eeuo pipefail

repository_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
frontend_directory="$repository_root/Front-End"

if [[ ! -f "$frontend_directory/package-lock.json" ]]; then
  printf 'frontend dependency bootstrap requires Front-End/package-lock.json\n' >&2
  exit 1
fi

cd "$frontend_directory"
npm run deps:ci
