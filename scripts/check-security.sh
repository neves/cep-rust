#!/usr/bin/env bash
set -euo pipefail

./scripts/audit.sh
cargo machete

# Scope the license policy to dependencies without changing publishing settings.
metadata=$(mktemp)
trap 'rm -f "$metadata"' EXIT
cargo metadata --locked --all-features --format-version 1 | bun -e '
const data = await Bun.stdin.json();
const workspace = new Set(data.workspace_members);
for (const pkg of data.packages) {
  if (workspace.has(pkg.id)) pkg.publish = [];
}
await Bun.write(Bun.stdout, JSON.stringify(data));
' > "$metadata"
cargo deny --workspace --metadata-path "$metadata" check bans licenses sources
