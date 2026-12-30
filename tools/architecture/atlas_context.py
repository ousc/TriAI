"""Deterministic source navigation anchors; no code, component or API claims."""
import re

SKIP=re.compile(r'(?:^|/)(?:tests?|unittests?|testdata|testsuites?|benchmarks?|fixtures?|samples?|examples?|mocks?|vendor|third[_-]party|node_modules|\.[^/]*)(?:/|$)',re.I)
SOURCES=set('c cc cpp cxx cj ets java go kt rs cs py js ts swift proto idl aidl ll'.split())
MANIFESTS={'bundle.json','cjpm.toml','Cargo.toml','package.json','CMakeLists.txt','BUILD.gn','oh-package.json5','module.json5','build.gradle','build.gradle.kts','go.mod','pyproject.toml'}


def offer(slots,file):
    path=file['path']
    if SKIP.search(path):
        return
    leaf=path.rsplit('/',1)[-1]
    parts=path.lower().split('/')
    ext=leaf.rpartition('.')[-1].lower()
    if leaf in MANIFESTS:
        role=leaf
    elif leaf.endswith('.d.ts'):
        role='declarations'
    elif ext in ('h','hpp'):
        role='public-header' if any(p in ('include','api','interfaces','public','innerkits','sdk') for p in parts) else 'header'
    elif ext in SOURCES:
        role=ext
    else:
        return
    # A representative full file for each source form in each top-level
    # subtree. No file is truncated. The reader still verifies declarations.
    key=(file['repo'],parts[0] if len(parts)>1 else '',role)
    rank=(leaf.lower().split('.')[0] not in ('main','index','mod','lib','init','api'),
          not any(p in ('src','lib','include','interfaces','api') for p in parts),len(parts),path)
    if key not in slots or rank<slots[key][0]:
        slots[key]=rank,(file['repo'],file['commit'],path)
