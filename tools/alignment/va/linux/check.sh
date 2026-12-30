#!/usr/bin/env bash
# Recheck an already sealed, immutable Linux VA1 experiment. The upstream
# assembler deliberately rejects non-Darwin process profiles.
set -euo pipefail
n=$(realpath -e "$1")
data=$(realpath -e "$2")
sha256sum --check "$n/before" >"$n/verified.after"
for file in "$n"/checker/{a,b,c,d,e,f,g,replay,report,i}.rs "$n"/checker/{isolate,seal}.py "$n"/checker/c_reference.json; do
  cmp "$file" "tools/alignment/va/${file##*/}"
done
for json in a b c d e f g replay i report;do
  test ! -e "$n/$json.json" || { echo "$json already checked" >&2; exit 2; }
done
(
  cd "$n"
  pids=()
  for name in a b c d e f g replay i;do
    /usr/bin/time -v "$n/$name" "$data/input" "$n/full" "$n/prod" "$n/$name.json" >"$name.log" 2>&1 &
    pids+=("$!")
  done
  rc=0
  for p in "${pids[@]}";do wait "$p" || rc=2;done
  exit "$rc"
)
sha256sum --check "$n/before" >"$n/verified.final"
"$n/report" "$n"
rc=0
python3 "$n/varray_score.py" "$n/report.json" >"$n/score.json" || rc=$?
echo "$rc" >"$n/score.exit"
cat "$n/score.json"
exit "$rc"
