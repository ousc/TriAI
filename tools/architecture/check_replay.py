"""Compare the regular AR1 pipeline on manifest inputs with a full catalog replay.
Usage: check_replay.py CLI INPUT NEW_WORK_DIRECTORY
"""
from collections import Counter
from pathlib import Path
import json
import shutil
import subprocess
import sys

from hook_inputs import CONFIG, MANIFEST, sha


def verify(cli, src, work):
    folder=work/'manifest-source'
    folder.mkdir(parents=True)
    snap=json.loads((src/'snapshot.json').read_bytes())
    counts=Counter()
    with (folder/'catalog.jsonl').open('xb') as index, (folder/'inputs.bin').open('xb') as raw, (src/'inputs.bin').open('rb') as blob, (src/'catalog.jsonl').open('rb') as catalog:
        for line in catalog:
            row=json.loads(line)
            path=row['file']['path']
            if not (path.endswith('.gn') or path.split('/')[-1]=='bundle.json' or path in (CONFIG,MANIFEST)):
                continue
            counts[row['role']]+=1
            if 'offset' in row:
                blob.seek(row['offset'])
                body=blob.read(row['size'])
                if sha(body)!=row['hash']: raise ValueError(path)
                row['offset']=raw.tell()
                raw.write(body)
            index.write(json.dumps(row).encode()+b'\n')
    snap.update(catalog=sha((folder/'catalog.jsonl').read_bytes()),counts=dict(counts))
    (folder/'snapshot.json').write_text(json.dumps(snap))
    if (src/'hook-inputs.json').exists():
        shutil.copyfile(src/'hook-inputs.json',folder/'hook-inputs.json')
    main=work/'main'
    queued=work/'cached'
    replay=work/'replay'
    subprocess.run([cli,folder,main,work/'cache'],check=True)
    subprocess.run([cli,folder,queued,work/'cache',main],check=True)
    subprocess.run([cli,'--contracts',src,replay],check=True)
    def get(folder):
        return (folder/'contracts.json').read_bytes()
    if get(main)!=get(queued): raise ValueError('warm-cache output changed')
    a,b=map(json.loads,(get(main),get(replay)))
    for field in ('links','open','rules','inputs'):
        if a[field]!=b[field]: raise ValueError('replay mismatch in '+field)
    summary=dict(files=sum(counts.values()),contracts=sha(get(replay)),rules=b['rules'],
                 verified=Counter(row['kind'] for row in b['links']),unresolved=len(b['open']),
                 cache_hits=json.loads((queued/'stats.json').read_bytes())['hits'])
    (work/'proof.json').write_text(json.dumps(summary,indent=2))
    print(summary)


if __name__=='__main__':
    verify(*map(Path,sys.argv[1:]))
