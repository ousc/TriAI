#!/bin/bash
# macOS only. Use a new directory per run. Must run from the development root.
set -eu
A="$(cd "$1" && pwd)"
n="$A/va/$2"
here=tools/alignment/va
if [[ "$3" != --resume ]];then
  mkdir "$n"
  cp "$3" "$n/prod"
  shasum -a 256 "$here"/*.* "$A"/va/spec/* "$A"/eval/gold.json "$n/prod" > "$n/before"
  python3 "$here/seal.py" "$n/prod" "$A/input" "$A/baseline/observations.json" "$A/calls.json" "$A/va/cache" "$n/full" "$n/production" &
  pid=$!
else
  pid=
fi
bash "$here/compile.sh" "$n" a b c d e f g replay report
python3 "$here/isolate.py" "$A/input" "$n/full" "$n/prod" "$n/i.json" > "$n/i.log" 2>&1 &
isolation=$!
if [[ -n "$pid" ]]; then wait "$pid"; else
  while ! test -f "$n/full/receipt.json"; do sleep 5; done
fi
for k in a b c d e f g replay;do
  /usr/bin/time -l "$n/$k" "$A/input" "$n/full" "$n/prod" "$n/$k.json" >"$n/$k.log" 2>&1
done
wait "$isolation"
"$n/report" "$n"
cd "$A/va"
python3 spec/varray_score.py "$n/report.json" > "$n/score.json"
