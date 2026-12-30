"""Read-only offline S14 call provenance. No grants, dispatch, or graph writes.

python3 tools/alignment/edges.py ARCHIVE RUN OUTPUT.json
ARCHIVE holds input/, calls.json, calls.receipt.json and clang/{result.json,native.ast}.
RUN contains one complete production receipt and its units and slices ledgers.
Rates describe the imported hints, never the universe of calls in the sources.
"""
import argparse
import re
from array import array
import hashlib
import json
from bisect import bisect_right
from collections import Counter, defaultdict
from functools import lru_cache
from pathlib import Path


def sha(data):
    return hashlib.sha256(data).hexdigest()


def digest(file):
    h = hashlib.sha256()
    with file.open('rb') as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def load(p):
    return json.loads(p.read_bytes())


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def location(f):
    return f['repo'], f['commit'], f['path']


def group(path):
    ext = Path(path).suffix.lower()
    if ext in {'.cc', '.cpp', '.cxx', '.cppm'}:
        return 'cpp'
    if ext in {'.h', '.hpp', '.hxx', '.hh', '.inc', '.inl', '.ipp', '.tcc', '.def'}:
        return 'header_or_fragment'
    return 'other'


def valid(data, offsets, span):
    a, b = span['start'], span['end']
    return (0 <= a < b <= len(data) and data[a:b] == span['text'].encode()
            and bisect_right(offsets, a) == span['line'])


def calls(path):
    # The frozen calls.py stream contains one pair per physical line.
    with path.open('rb') as f:
        for i, raw in enumerate(f):
            s = raw.strip()
            if i == 0:
                require(s.startswith(b'['), 'missing array')
                s = s[1:]
            require(s[-1:] in (b',', b']'), 'invalid calls stream')
            if s[:-1]:
                yield json.loads(s[:-1])


def audit(base, run):
    root = base/'input'
    nav = load(base/'calls.receipt.json')
    receipt = load(run/'receipt.json')
    require(nav['authority'] == 'candidate only', 'expected candidate-only navigation')
    snapshot = load(root/'snapshot.json')
    require(receipt['calls'] == nav['sha256'] == digest(base/'calls.json'), 'call digest')
    require(snapshot['catalog'] == digest(root/'catalog.jsonl'), 'catalog digest')
    require(receipt['inputs'] == sha(json.dumps(snapshot, sort_keys=True, ensure_ascii=False,
                                                separators=(',', ':')).encode()), 'input digest')
    for repo in snapshot['repositories']:
        original = nav['inputs'][repo['repo']]
        require(all(original[k] == repo[k] for k in ['commit','tree']), 'different pins')
    oracle = load(base/'clang/result.json')
    require(digest(base/'clang/native.ast') == oracle['clang_ast'], 'different clang AST')
    oracle_key = location(oracle['file']['file'])
    stats = defaultdict(Counter)
    scope = Counter()
    index = {}
    cuts = []
    owners = []
    with (root/'catalog.jsonl').open('rb') as rows:
        for raw in rows:
            entry = json.loads(raw)
            key = location(entry['file'])
            require(key not in index, 'duplicate unit')
            index[key] = entry
            if entry['role'] in ('source','document'):
                scope[key[0]] += 1
    with (run/'units.jsonl').open('rb') as rows:
        for raw in rows:
            unit = json.loads(raw)
            key = location(unit['file'])
            require(unit['blob'] == index[key]['hash'], 'different unit blob')
            if unit['points']:
                require(unit['start'] == (cuts[-1] if cuts else 0), 'point ledger hole')
                cuts.append(unit['start'] + unit['points'])
                owners.append(key)
    require(cuts[-1] == receipt['summary']['points'], 'missing points')
    touched = {}
    reasons = Counter()
    open_sites = set()
    examples = {}
    total = 0
    with (run/'slices.jsonl').open('rb') as rows:
        for raw in rows:
            rec = json.loads(raw)
            total += 1
            k = owners[bisect_right(cuts, rec['point'])]
            s = rec['slice']
            bucket = stats[k[0], group(k[2])]
            bucket['slices'] += 1
            for reason in set(x.partition(':')[0] for x in s['unknown']):
                reasons[reason] += 1
            for src in s['sources']:
                if src['kind'].partition(':')[0] == 'open-call':
                    site = (k,src['span']['start'],src['span']['end'])
                    if site not in open_sites:
                        open_sites.add(site)
                        bucket['open_call_tokens'] += 1
                        examples.setdefault('/'.join((k[0], group(k[2]), 'open')),
                                            {'point':rec['point'], 'file':k, 'span':src['span']})
            for c in s['calls']:
                require(not c['confirmed'], 'navigation was promoted')
                detail = (k,c['site'],location(c['callee']),c['definition'])
                prior, uses = touched.setdefault(c['id'],(detail,[]))
                require(detail == prior, 'different endpoints for one edge')
                uses.append(rec['point'])
    require(total == receipt['summary']['slices'], 'missing slices')
    require(sum(len(x[1]) for x in touched.values()) == receipt['summary']['call_edges_read'],
            'read count mismatch')
    observed = {}
    records = []
    with (root/'inputs.bin').open('rb') as files:
        @lru_cache(maxsize=3)
        def blob(k):
            row = index[k]
            files.seek(row['offset'])
            data = files.read(row['size'])
            require(sha(data) == row['hash'], 'wrong source bytes')
            return data

        @lru_cache(maxsize=3)
        def offsets(k):
            return array('Q', [0] + [m.end() for m in re.finditer(b'\n', blob(k))])

        for f, edge in calls(base/'calls.json'):
            k, dest = location(f), location(edge['callee'])
            bucket = stats[k[0],group(k[2])]
            bucket['navigation'] += 1
            if dest != k:
                bucket['cross_file'] += 1
            # Zero imported R18/R26 and approved slots follows from validating
            # every row against this closed navigation-only schema. Stop if
            # the input evolves to carry native evidence.
            require(set(edge) == {'id','callee','site','definition','confirmed'}
                    and edge['id'].startswith('navigation:') and edge['confirmed'] is False,
                    'unexpected navigation authority or evidence schema')
            if any(index[key]['role'] not in ('source','document') for key in (k,dest)):
                bucket['outside_input'] += 1
                continue
            require(valid(blob(k),offsets(k),edge['site']) and valid(blob(dest),offsets(dest),edge['definition']),
                    'wrong occurrence coordinates')
            bucket['in_scope'] += 1
            read = touched.pop(edge['id'], None)
            if read:
                require(read[0] == (k,edge['site'],dest,edge['definition']), 'changed edge')
                bucket['distinct_read'] += 1
                bucket['read_events'] += len(read[1])
            if k == oracle_key:
                observed[edge['id']] = (edge,read[1] if read else [])
        require(not touched, 'slices contain foreign calls')
        data = blob(oracle_key)
        require(oracle['file'] == index[oracle_key], 'wrong translation unit')
        counts = Counter()
        for audit in oracle['calls']:
            candidate, points = observed.pop(audit['id'])
            require(all(candidate[key] == audit[key] for key in candidate), 'AST hint mismatch')
            state = audit['audit']
            counts[state] += 1
            if points:
                counts['read_' + state] += 1
            if state == 'static_declaration_and_slots':
                for slot in audit['slots']:
                    off = slot['parameter_offset']
                    require(data[slot['start']:slot['end']] == slot['expr'].encode()
                            and data.startswith(slot['formal'].encode(), off), 'slot coordinate')
                    counts['slots'] += 1
                    if points:
                        counts['read_slots'] += 1
            records.append(dict(audit, slice_points=points))
        require(not observed, 'oracle did not audit every imported hint for this unit')

    def ratios(c):
        n = c['in_scope']
        return dict(c, distinct_read=c['distinct_read'], read_events=c['read_events'],
                    read_per_in_scope=c['distinct_read']/n if n else None)

    return dict(
        release=receipt['release'], rules=receipt['rules'], calls=receipt['calls'],
        catalog=snapshot['catalog'], snapshot=snapshot['repositories'], inputs=dict(scope),
        ledgers={x:digest(run/x) for x in ('slices.jsonl','units.jsonl','receipt.json')},
        denominator='calls.py navigation rows with both endpoints in input; not all source calls',
        cpp_extensions=['.cpp','.cc','.cxx','.cppm'], headers='separate, language not assumed',
        totals=ratios(sum(stats.values(),Counter())),
        cpp_totals=ratios(sum((v for (_,g),v in stats.items() if g=='cpp'),Counter())),
        by_repo={r:{g:ratios(stats[r,g]) for g in ('cpp','header_or_fragment','other')}
                 for r in sorted(scope)},
        open_call_definition='unique token spans marked open-call in selected slices only',
        slices_with_gap=dict(reasons), examples=examples,
        controlled_clang=dict(file=oracle['file'], ast=oracle['clang_ast'], command=oracle['command'],
                              digest=digest(base/'clang/result.json'), counts=dict(counts), rows=records),
        authority=dict(scope='imported navigation and selected slices only, no private catalog read',
                       approved_cpp_source_index=0, R18=0, R26=0, closed_parameter_slots=0,
                       explanation=[
                           'calls.py imports same-file navigation hints; alignment/engine.rs resets confirmed.',
                           'workspace/sync_language.rs accepts only .cj and .ets for the syntax verifier.',
                           'Clang results were joined offline by exact endpoint and ID. Static evidence only.',
                           'R18 needs approved target-specific R14/R10 and dispatch evidence; '
                           'R26 additionally needs R21 and formalAt on that same target and position.'
                       ]))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('archive','run','output'):
        parser.add_argument(name,type=Path)
    args = parser.parse_args()
    result = audit(args.archive,args.run)
    with args.output.open('x') as f:
        json.dump(result,f,ensure_ascii=False,indent=2,sort_keys=True)
    print(result['totals'],result['cpp_totals'],result['controlled_clang']['counts'])
