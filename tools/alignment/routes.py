"""Offline channel diagnostics. Requires the frozen public evaluator's output."""
import json
from collections import Counter, defaultdict
from pathlib import Path
import sys
import subprocess
import time

def rows(file):
    with file.open('rb') as data:
        yield from map(json.loads, data)

def measure(run):
    full = run/'full'
    ref = json.loads((run/'ablation.json').read_text())['results']
    targets = defaultdict(set)
    for key, case in ref.items():
        for w in case['witnesses']:
            if w['levels']['branch']:
                targets[w['duty'], w['point']].add(key)
    selected = Counter()
    universe = Counter()
    union = 0
    correct = defaultdict(set)
    truncated = Counter()
    ranks = defaultdict(dict)
    for q in rows(full/'tasks.jsonl'):
        if q["state"] == "grammar_production":
            continue
        union += len(q['pre'])
        available = set()
        for name,(count,entries) in q['routes'].items():
            universe[name] += count
            selected[name] += len(entries)
            truncated[name] += count > len(entries)
            for pid, position in entries:
                available.add(pid)
                for k in targets.get((q['duty'],pid),()):
                    correct[name].add(k)
                    ranks[name][k] = min(position,ranks[name].get(k,position))
        assert available == set(q['pre'])
    detail = {}
    for name in selected:
        rest = set().union(*(v for k,v in correct.items() if k != name))
        detail[name] = dict(matches_in_sample=universe[name], selected=selected[name],
                            tasks_cut=truncated[name], exclusive=sorted(correct[name]-rest),
                            branch_min_rank=ranks[name])
    gaps, status, anchors, states, origins = [Counter() for _ in range(5)]
    examples = set()
    for item in rows(full/'pairs.jsonl'):
        p = item['pair']
        gaps.update(p['gaps'])
        status[p['status']] += 1
        if item['anchor']:
            anchors['local'] += 1
            examples.update(targets.get((item['duty'],item['point']),()))
        if item['audit']:
            anchors['audited'] += 1
    for item in rows(full/'slices.jsonl'):
        s = item['slice']
        states['total'] += s['states']
        states['max'] = max(states['max'],s['states'])
        states['slices'] += 1
        origins.update(r['kind'].split(':')[0] for r in s['sources'])
    queries = []
    if targets:
        duty,point = next(k for k,v in targets.items() if v)
        for key,val in [('point',point),('duty-pairs',duty)]:
            start=time.monotonic()
            response = json.loads(subprocess.check_output([run/'prod','query',full,key,str(val),'0','2']))
            queries.append(dict(kind=key,key=val,ms=(time.monotonic()-start)*1000,total=response['total']))
    return dict(routes=detail,ranking='min raw channel rank among retained exact branches, union by public source line',
                target_count=len(ref),direct_anchor_branches=sorted(examples),matched=sum(universe.values()),
                before_dedup=sum(selected.values()),after_dedup=union,anchors=anchors,states=states,origins=origins,
                gaps=gaps,status=status,queries=queries)
if __name__=='__main__':
    print(json.dumps(measure(Path(sys.argv[1]).resolve()),indent=2,sort_keys=True))
