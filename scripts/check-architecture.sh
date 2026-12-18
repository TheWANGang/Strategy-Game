#!/usr/bin/env bash
# Checks that workspace crates only depend on what
# [workspace.metadata.architecture] in Cargo.toml allows.
# Dev-dependencies are not checked, so tests can pull in helpers.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo metadata --format-version 1 --no-deps | jq -r '
  .metadata.architecture as $rules
  | [.packages[].name] as $members
  | .packages[]
  | .name as $crate
  | if $rules[$crate] == null then
      "\($crate): not listed in [workspace.metadata.architecture]"
    else
      .dependencies[]
      | select(.kind != "dev")
      | .name as $dep
      | if ($members | index($dep)) != null then
          select(($rules[$crate].deps | index($dep)) == null)
          | "\($crate) -> \($dep): workspace dependency not allowed"
        elif $rules[$crate].external != null then
          select(($rules[$crate].external | index($dep)) == null)
          | "\($crate) -> \($dep): external dependency not on the allowlist"
        else empty end
    end
' > "${TMPDIR:-/tmp}/arch-violations.txt"

if [[ -s "${TMPDIR:-/tmp}/arch-violations.txt" ]]; then
  echo "Architecture check failed:" >&2
  sed 's/^/  /' "${TMPDIR:-/tmp}/arch-violations.txt" >&2
  exit 1
fi
echo "Architecture check passed."
