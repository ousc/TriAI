"""AR1 isolated Darwin run. Read-only input and executable, private cache and output."""
import argparse
from pathlib import Path
import runpy
import json
import sys
sys.dont_write_bytecode=True
seal=runpy.run_path(str(Path(__file__).resolve().parents[1]/"alignment/va/seal.py"))
def main():
    p=argparse.ArgumentParser()
    for arg in ("binary","archive","destination","cache"):
        p.add_argument(arg,type=lambda x:Path(x).resolve())
    p.add_argument("--previous",type=lambda x:Path(x).resolve())
    a=p.parse_args()
    source=a.archive
    binary=a.binary
    dest=a.destination
    cache=a.cache
    prior=[a.previous] if a.previous else []
    for path in [source,*prior,binary]:
        if path.is_symlink() or not path.exists(): raise ValueError(path)
    paths=[source,dest,cache,*prior]
    if any(x==y or x in y.parents for i,x in enumerate(paths) for j,y in enumerate(paths) if i!=j):
        raise ValueError('separate input, cache and output required')
    if any(x.is_symlink() for x in source.iterdir()):raise ValueError('symlink')
    dest.mkdir(parents=True)
    cache.mkdir(parents=True,exist_ok=True)
    ids=lambda:{str(x):seal['digest'](x) for x in [binary,source/'catalog.jsonl',source/'inputs.bin',source/'snapshot.json',*source.glob('hook-inputs.json')]}
    before=ids()
    (dest/'freeze.json').write_text(json.dumps(before,indent=2))
    seal['run'](binary,[source,*prior],[dest,cache],[source,dest,cache,*prior],dest/'production')
    if before!=ids(): raise ValueError('input changed')
    print((dest/'stats.json').read_text())
if __name__=='__main__':main()
