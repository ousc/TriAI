#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
lake build
printf "%s\0" TriAI/*.lean | xargs -0 -n1 -P 3 lake env lean -DwarningAsError=true
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf 'import TriAI\n' > "$tmp/Audit.lean"
for file in TriAI/*.lean; do
  awk '/^namespace / {ns=$2} /^theorem / {print "#print axioms " ns "." $2}' "$file" >> "$tmp/Audit.lean"
done
lake env lean "$tmp/Audit.lean" | tee "$tmp/audit.log"
if grep -Eq 'sorryAx|^axiom |^opaque |^unsafe ' "$tmp/audit.log" TriAI/*.lean; then
  exit 1
fi
printf 'Checked %s theorem declarations.\n' "$(grep -c '^#print axioms' "$tmp/Audit.lean")"
