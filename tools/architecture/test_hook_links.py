"""Independent offline cross-check for pinned hook references."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

import yaml


def fields(node):
    if not isinstance(node, yaml.MappingNode):
        return {}
    result = {}
    for key, value in node.value:
        if not isinstance(key, yaml.ScalarNode) or key.value in result or key.value == '<<':
            return {}
        result[key.value] = value
    return result


def string(node):
    if isinstance(node, yaml.ScalarNode) and node.tag == 'tag:yaml.org,2002:str':
        return node.value
    return ''


def entries(node):
    return node.value if isinstance(node, yaml.SequenceNode) else []


def parse(body):
    if any(isinstance(t, yaml.tokens.AliasToken) for t in yaml.scan(body)):
        raise ValueError('alias')
    return yaml.compose(body, Loader=yaml.SafeLoader)


def contracts(body, origins, load):
    for dependency in entries(fields(parse(body)).get('repos')):
        spec = fields(dependency)
        url = string(spec.get('repo')).removesuffix('.git')
        target = origins.get(url)
        rev = string(spec.get('rev'))
        if not target or not re.fullmatch('[a-f0-9]{40}|[a-f0-9]{64}', rev):
            continue
        definition = load(target, rev)
        if not definition:
            continue
        ids = {}
        for hook in entries(parse(definition)):
            item = fields(hook)
            key = string(item.get('id'))
            if key in ids or not string(item.get('entry')) or not string(item.get('language')):
                ids[key] = None
            else:
                ids[key] = item['id'].start_mark.line
        for hook in entries(spec.get('hooks')):
            ref = fields(hook).get('id')
            name = string(ref)
            if not name or ids.get(name) is None:
                continue
            start, end, line = spec['repo'].start_mark.line, ref.start_mark.line, ids[name]
            if start > end:
                continue
            yield dict(target=target,targetCommit=rev,to='.pre-commit-hooks.yaml',line=start+1,
                       sourceLastLine=end+1,text='\n'.join(body.splitlines()[start:end+1]),
                       endLine=line+1,targetLastLine=line+1,targetText=definition.splitlines()[line],
                       kind='interface',resource='提交检查配置 · '+name,status='verified',count=1)


import unittest



class HookLinks(unittest.TestCase):
    def test_requires_explicit_pinned_manifest(self):
        rev='b'*40
        origin={'https://example.org/tooling/checks':'hooks'}
        source=f'''repos:
  - repo: https://example.org/tooling/checks.git
    rev: {rev}
    hooks:
      - id: validate
'''
        target='- id: validate\n  entry: check\n  language: python\n'
        def project(text=source, manifest=target):
            return list(contracts(text,origin,lambda repo,oid:manifest if (repo,oid)==('hooks',rev) else None))
        edge,=project()
        self.assertEqual((edge['line'],edge['sourceLastLine'],edge['endLine']),(2,5,1))
        for altered in [source.replace(rev,'master'),source.replace(rev,'c'*40),
                        source.replace('/tooling/', '/other/'),source.replace('validate','second'),
                        '# '+source.replace('\n','\n# ')]:
            self.assertEqual(project(altered),[])
        for manifest in [target+target, target.replace('entry:','not_entry:'),None]:
            self.assertEqual(project(manifest=manifest),[])


if __name__=='__main__':
    unittest.main()
