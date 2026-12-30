"""Capture literal YAML fields and raw pinned manifests. No relationship decisions."""
import json
import re
import subprocess
from freeze import sha, git, exists

CONFIG='.pre-commit-config.yaml'
MANIFEST='.pre-commit-hooks.yaml'


def parse(body):
    import yaml
    def visit(node):
        if isinstance(node,yaml.MappingNode):
            fields={}
            for k,v in node.value:
                if not isinstance(k,yaml.ScalarNode) or k.value in fields or k.value=='<<':
                    raise ValueError('ambiguous key')
                fields[k.value]=visit(v)
            return fields
        if isinstance(node,yaml.SequenceNode):
            return [visit(child) for child in node.value]
        if isinstance(node,yaml.ScalarNode) and node.tag=='tag:yaml.org,2002:str' and node.start_mark.line==node.end_mark.line:
            return [node.value,node.start_mark.line+1]
    try:
        if any(isinstance(t,yaml.tokens.AliasToken) for t in yaml.scan(body)):
            raise ValueError('alias')
        return visit(yaml.compose(body,Loader=yaml.SafeLoader))
    except (yaml.YAMLError,ValueError,RecursionError):
        return None


def capture_hooks(root,cache,online=False):
    pins=json.loads((root/'snapshot.json').read_bytes())['repositories']
    requested=set()
    inputs={}
    with (root/'inputs.bin').open('rb') as blob,(root/'catalog.jsonl').open('rb') as catalog:
        for raw in catalog:
            if CONFIG.encode() not in raw: continue
            row=json.loads(raw)
            if row['file']['path']!=CONFIG or 'offset' not in row: continue
            blob.seek(row['offset'])
            body=blob.read(row['size'])
            if sha(body)!=row['hash']: raise ValueError('config digest mismatch')
            tree=inputs[row['hash']]=parse(body)
            deps=tree.get('repos') if isinstance(tree,dict) else None
            for dep in deps if isinstance(deps,list) else []:
                if not isinstance(dep,dict): continue
                url,rev=dep.get('repo'),dep.get('rev')
                if all(isinstance(x,list) and len(x)==2 and isinstance(x[0],str) for x in (url,rev)) and re.fullmatch('[0-9a-f]{40}|[0-9a-f]{64}',rev[0]):
                    requested.add((url[0].removesuffix('.git'),rev[0]))
    manifests=[]
    for pin in pins:
        repo=cache/sha(pin['url'].encode())
        for url,rev in sorted(requested):
            if url!=pin['url'].removesuffix('.git'): continue
            try:
                if online and not exists(repo,rev):
                    git('fetch','--no-tags','--no-recurse-submodules','--depth=1',pin['url'],rev,repo=repo)
                if git('cat-file','-t',rev,repo=repo).strip()!=b'commit': continue
                text=git('cat-file','blob',rev+':'+MANIFEST,repo=repo).decode()
            except (subprocess.CalledProcessError,UnicodeError):
                continue
            manifests.append(dict(repo=pin['repo'],commit=rev,body=text,fields=parse(text)))
    with (root/'hook-inputs.json').open('x') as out:
        json.dump(dict(schema=1,configs=inputs,manifests=manifests),out,sort_keys=True,ensure_ascii=False)


if __name__=='__main__':
    import argparse
    from pathlib import Path
    cli=argparse.ArgumentParser(description='Capture pinned manifest inputs in a private snapshot copy. Offline by default.')
    cli.add_argument('snapshot',type=Path)
    cli.add_argument('cache',type=Path,help='Git object cache used by freeze.py')
    cli.add_argument('--online',action='store_true',help='Fetch missing commits from the trusted snapshot origins')
    args=cli.parse_args()
    capture_hooks(args.snapshot,args.cache,args.online)
