"""Check a frozen source export against an external public regression corpus."""
import hashlib
import json
import re
import sys
import tarfile
from pathlib import Path

def scan(archive, gold):
    cases = json.loads(gold.read_bytes())
    labels = {x['guard']['path'].split('/')[-1] for x in cases['positives']}
    labels.update(x['source']['path'].split('/')[-1] for x in cases['positives'])
    for row in cases['positives']:
        for name in ('guard','effect','decl'):
            labels.update(re.findall(r'\b(?:sema_|parse_)[a-z_]{7,}', str(row.get(name,{}))))
    rules = {'filename': '|'.join(map(re.escape, sorted(labels))), 'case_identifier':r'varray|varray_score|varray.selftest|\bVA1\b|\b[A-G][1-4]\.\d+\b', 'external_reference': r'gold\.json|ablation\.json|report\.json|diagnosis\.json|selftest\.md|tools/alignment/va'}
    found = []
    files = {}
    with tarfile.open(archive) as tf:
        for f in tf:
            if not f.name.endswith('.rs') or not ('/production/alignment/' in f.name or f.name.endswith('/bin/triai-alignment.rs')):
                continue
            body = tf.extractfile(f).read()
            files[f.name] = hashlib.sha256(body).hexdigest()
            for i,line in enumerate(body.decode().splitlines(),1):
                for kind,pattern in rules.items():
                    m=re.search(pattern,line,re.I)
                    if m:
                        found.append([f.name,i,kind,m.group()])
    if len(files)<10:
        raise RuntimeError('incomplete archive')
    return dict(scope='Lexical scan of alignment Rust modules including tests and CLI only. Cannot exclude indirect overfitting.',files=files,patterns=rules,findings=found)
if __name__=='__main__':
    print(json.dumps(scan(*map(Path,sys.argv[1:])),indent=2))
