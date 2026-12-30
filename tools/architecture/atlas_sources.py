"""Collect offline text only for files with citations, preserving evidence commits."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys


def collect(folder, history, output):
    catalog = json.loads((folder/'zoom-preview.json').read_bytes())
    catalog['links'] += json.loads((folder/'calls-links.json').read_bytes()) + json.loads((folder/'docs-links.json').read_bytes())
    texts=source_text(folder/'input',history,catalog)
    output.write_text(json.dumps(texts,ensure_ascii=False))
    print(len(texts),'versioned sources')


def source_text(folder, history, catalog):
    pins = {r['repo']:r['commit'] for r in catalog['repositories']}
    wanted = set(map(tuple,catalog.get('support',[])))
    for row in catalog['links']:
        for side, path in [('source','from'),('target','to')]:
            repo = row[side]
            wanted.add((repo,row.get(side+'Commit',pins[repo]),row[path]))
    for fact in catalog.get('architecture',[]):
        for item in fact['evidence']:
            wanted.add(tuple(item['file'][k] for k in ('repo','commit','path')))
    texts = {}
    def store(key, body):
        texts['/'.join(key)] = body.decode().replace('\r\n','\n')
        wanted.remove(key)
    with (folder/'catalog.jsonl').open('rb') as index, (folder/'inputs.bin').open('rb') as blob:
        for raw in index:
            item = json.loads(raw)
            key = tuple(item['file'][k] for k in ('repo','commit','path'))
            if key in wanted:
                blob.seek(item['offset'])
                body = blob.read(item['size'])
                if hashlib.sha256(body).hexdigest()!=item['hash']:
                    raise ValueError(key)
                store(key,body)
    archive=folder/'hook-inputs.json'
    if archive.exists():
        for item in json.loads(archive.read_bytes())['manifests']:
            key=(item['repo'],item['commit'],'.pre-commit-hooks.yaml')
            if key in wanted:
                store(key,item['body'].encode())
    for repo in sorted({k[0] for k in wanted}):
        with subprocess.Popen(['git','-C',str(history/repo),'cat-file','--batch'],
                              stdin=subprocess.PIPE,stdout=subprocess.PIPE) as proc:
            for key in sorted(wanted):
                if key[0]!=repo:
                    continue
                proc.stdin.write((key[1]+':'+key[2]+'\n').encode())
                proc.stdin.flush()
                oid,kind,size=proc.stdout.readline().split()
                if kind!=b'blob':
                    raise ValueError(key)
                body=proc.stdout.read(int(size))
                if proc.stdout.read(1)!=b'\n' or hashlib.sha1(b'blob '+size+b'\0'+body).hexdigest().encode()!=oid:
                    raise ValueError(key)
                store(key,body)
    if wanted:
        raise ValueError(len(wanted))
    return texts


if __name__=='__main__':
    collect(*map(Path,sys.argv[1:]))
