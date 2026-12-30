"""End-to-end offline test. Usage: python3 check_contracts.py PATH_TO_TRIAI_ARCHITECTURE"""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from hook_inputs import capture_hooks, sha
from test_hook_links import contracts


def run(binary, root):
    url='https://example.org/tools/lint.git'
    cache=root/'mirrors'
    work=root/'working'
    subprocess.run(['git','init','-q',work],check=True)
    cache.mkdir()
    (cache/sha(url.encode())).symlink_to(work/'.git')
    declaration='- id: check-format\n  entry: verify\n  language: system\n'
    def commit(body):
        (work/'.pre-commit-hooks.yaml').write_text(body)
        subprocess.run(['git','-C',work,'add','.pre-commit-hooks.yaml'],check=True)
        subprocess.run(['git','-C',work,'-c','user.email=tests@example.org','-c','user.name=Test',
                        '-c','commit.gpgsign=false','-c','core.hooksPath=/dev/null','commit','-qm','contract'],check=True)
        return subprocess.check_output(['git','-C',work,'rev-parse','HEAD']).decode().strip()
    old=commit(declaration)
    duplicate=commit(declaration+declaration)
    current=commit(declaration.replace('check-format','check-comments'))
    template=f'repos:\n  - repo: {url}\n    rev: {old}\n    hooks:\n      - id: check-format\n'
    previous=[]
    def exercise(label,source,expected):
        folder=root/label
        folder.mkdir()
        data=source.encode()
        pins=[dict(repo='consumer',url='https://example.org/project/client',commit=sha(data)[:40]),
              dict(repo='linter',url=url,commit=current)]
        def entry(pin,path,offset,body):
            return dict(file=dict(repo=pin['repo'],commit=pin['commit'],path=path,config='test'),
                        role='source',offset=offset,size=len(body),hash=sha(body))
        rows=[entry(pins[0],'.pre-commit-config.yaml',0,data),entry(pins[1],'.pre-commit-hooks.yaml',len(data),
              (work/'.pre-commit-hooks.yaml').read_bytes())]
        catalog=b''.join(json.dumps(row).encode()+b'\n' for row in rows)
        (folder/'catalog.jsonl').write_bytes(catalog)
        (folder/'inputs.bin').write_bytes(data+(work/'.pre-commit-hooks.yaml').read_bytes())
        (folder/'snapshot.json').write_text(json.dumps(dict(catalog=sha(catalog),repositories=pins)))
        capture_hooks(folder,cache)
        dest=root/(label+'-full')
        standalone=root/(label+'-index')
        subprocess.run([binary,folder,dest,root/'cache',*previous],check=True)
        previous[:]=[dest]
        subprocess.run([binary,'--contracts',folder,standalone],check=True)
        result=(dest/'contracts.json').read_bytes()
        assert result==(standalone/'contracts.json').read_bytes(),label
        links=json.loads(result)['links']
        assert len(links)==expected, label
        if expected:
            ref,=contracts(source,{url[:-4]:'linter'},lambda repo,rev:declaration if rev==old else None)
            assert all(links[0][k]==v for k,v in ref.items() if k!='targetLastLine'),label
        print(label,len(links))
        return result
    first=exercise('initial',template,1)
    exercise('deleted','repos: []\n',0)
    exercise('other-revision',template.replace(old,current),0)
    exercise('duplicate',template.replace(old,duplicate),0)
    exercise('same-name-different-owner',template.replace('/tools/','/elsewhere/'),0)
    exercise('floating',template.replace(old,'main'),0)
    exercise('wrong-id',template.replace('check-format','check-comments'),0)
    exercise('commented','# '+template.replace('\n','\n# '),0)
    assert first==exercise('restored',template,1)


if __name__=='__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(sys.argv[1]).resolve(),Path(tmp))
