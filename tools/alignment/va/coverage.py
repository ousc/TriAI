"""Aggregate provenance and migration without grading, labeling or creating edges."""
from collections import Counter, defaultdict
import json,sys
from pathlib import Path
def lines(f):
    with f.open('rb') as r:
        for l in r:
            yield json.loads(l)
def coverage(root,src):
    receipt=json.loads((root/'receipt.json').read_bytes())
    docs={r['file']['path']:Counter() for r in lines(src/'catalog.jsonl') if r['role']=='document'}
    units=defaultdict(Counter)
    for row in lines(root/'units.jsonl'):
        c=units[row['file']['repo']]
        c.update(files=1,points=row['points'])
    assert sum(x['points'] for x in units.values())==receipt['summary']['points']
    seen=set()
    for row in lines(root/'observations.jsonl'):
        docs[row['file']['path']]['observations']+=1
    duties={}
    for row in lines(root/'duties.jsonl'):
        duties[row['id']]=row['file']['path']
        docs[row['file']['path']]['duties']+=1
    for row in lines(root/'tasks.jsonl'):
        docs[duties[row['duty']]]['task_'+row['state']]+=1
    gaps=Counter()
    for row in lines(root/'pairs.jsonl'):
        c=docs[duties[row['duty']]]
        c[row['pair']['status']]+=1
        gaps.update(row['pair']['gaps'])
        if row.get('anchor'):
            c['source_locations']+=1
            if row['duty'] not in seen:
                seen.add(row['duty'])
                c['duties_with_location']+=1
    migration=defaultdict(Counter)
    observed=set()
    for row in lines(root/'migration.jsonl'):
        assert row['observation'] not in observed
        observed.add(row['observation'])
        migration[row['before']][row['state']]+=1
    return dict(receipt=receipt,by_document=docs,units=units,gaps=gaps.most_common(),
                original=len(observed),transition=migration,
                bytes={p.name:p.stat().st_size for p in root.iterdir() if p.is_file()})
if __name__=='__main__':
    print(json.dumps(coverage(Path(sys.argv[1]),Path(sys.argv[2])),indent=2,ensure_ascii=False))
