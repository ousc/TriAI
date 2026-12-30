#!/usr/bin/env bash
# From project root, after cargo build --release --bin triai-alignment:
# bash tools/alignment/va/linux/run.sh DATA EMPTY_NEW_DIR BINARY OFFICIAL_SCORER [RELOCATED_AST_DIR]
# Linux x86_64. Requires Landlock ABI >= 3, libseccomp.so.2, gcc,
# /usr/bin/python3 >=3.11, GNU time, Python and the project Rust toolchain.
# The official report accepts only Darwin for isolation and budget.
set -euo pipefail
umask 077
here=$(realpath -e tools/alignment/va)
data=$(realpath -e "$1")
mkdir -p "$(dirname "$2")"
mkdir "$2"
n=$(realpath -e "$2")
cp "$3" "$n/prod"
cp "$4" "$n/varray_score.py"
mkdir "$n/checker"
cp "$here"/*.{rs,py,json,sh} "$n/checker/"
cp "$here"/linux/{launch.py,ast_archive.py,prepare.py,seal.c,check.sh,run.sh} "$n/"
chmod +x "$n/launch.py"
gcc -O2 -Wall -Wextra -Werror "$n/seal.c" -l:libseccomp.so.2 -o "$n/landlock"
sha256sum "$n"/{check.sh,run.sh} >"$n/before"
bash "$here/compile.sh" "$n" a b c d e f i report >"$n/compile.log" 2>&1
python3 "$n/prepare.py" "$n" "$data" "${5:-}"
sha256sum --check "$n/before" >"$n/verified.before"
"$n/landlock" "$n/prod" probe "$data/input/snapshot.json" "$data/calls.json" "$n/checker/b.rs" "$n/varray_score.py" /etc/passwd >"$n/probe.log"
w=$n/i.work
produce() {
  /usr/bin/time -v "$n/launch.py" --log "$1/production" "$2" build "$3/input" "$data/baseline/observations.json" "$3/calls.json" "$1/cache" "$1/$4" >"$1/production.out" 2>"$1/production.log"
}
produce "$n" "$n/prod" "$data" full &
a=$!
produce "$w" "$w/producer" "$w" result &
b=$!
rc=0
wait "$a" || rc=2
wait "$b" || rc=2
if [[ "$rc" != 0 ]];then exit "$rc";fi
bash "$n/check.sh" "$n" "$data"
