"""Pack Markit's codehl/assets from the same checkout as the wasm build."""
from pathlib import Path
import sys,json
base=Path(sys.argv[1])/'codehl/assets'
assets=[]
for path in sorted((base/'grammars').rglob('*.json')):
 data=json.loads(path.read_text(encoding='utf-8-sig'))
 scope=data['scopeName']
 ids=[path.name.split('.tmLanguage')[0],data.get('name',''),*data.get('fileTypes',[]),scope.split('.')[-1]]
 assets.append(['|'.join(sorted(set(filter(None,ids)))),scope,data])
for name in ('light-plus.json','dark-plus.json'):
 assets.append([name,'',json.loads((base/'themes'/name).read_text())])
Path('src/pages/documents/engine/codehl.json').write_text(json.dumps(assets,separators=(',',':'),ensure_ascii=False))
