"""Run only in the isolated export of the pinned sources. No host file I/O in Wasm."""
from pathlib import Path
import re
def adapt(path,methods):
 p=Path(path)
 s=p.read_text()
 if 'import std.fs.' not in s:return
 s=re.sub(r'^import std\.fs\..*$', '',s,flags=re.M)
 for method,body in methods.items():
  def replace(m):
   return '' if body is None else m[1]+'\n        '+body+'\n    }'
  s,n=re.subn(r'^(    [^\n]*func '+method+r'\([^\n]+\{).*?^    }',replace,s,flags=re.M|re.S)
  assert n==1, method
 if p.read_text()!=s:p.write_text(s)
adapt('codehl/src/themes/themes.cj',{'loadThemeFile':'return None','resolveThemePath':None})
adapt('codehl/src/languages/languages.cj',{'loadGrammarAt':'return None','resolveGrammarPath':'return ""','scanGrammarDirs':'()','resolvedPath':None,'grammarDirCandidateBases':None,'collectGrammarFiles':None,'indexDiscoveredGrammar':None,'isGrammarJson':None})
adapt('mermaid4cj/src/renderer.cj',{'renderSvgFile':None})
adapt('markit/src/core/nodes/node.cj',{'writeToFile':'throw Exception("Filesystem not available")'})
p=Path('codehl/src/languages/languages.cj')
p.write_text(p.read_text().replace('Path(path).isAbsolute()', 'path.startsWith("/")'))
p=Path('markit/src/plugins/standard/block/fenced_code_block/fenced_code_block_mermaid_renderer.cj')
if 'MermaidRenderer().renderMarkitHtml(' not in p.read_text():
 raise RuntimeError("Expected upstream Mermaid renderer. Start with a clean Markit export.")
# Replace directory discovery with the host's trusted, packaged asset inventory.
p=Path('codehl/src/languages/languages.cj')
if 'func registerGrammar' not in p.read_text():
 s=p.read_text().replace('public class LanguageRegistration {','''private let assets = HashMap<String, String>()
private let scopes = HashMap<String, String>()
public func registerGrammar(ids: String, scope: String, body: String): Unit {
    assets[scope] = body
    for (id in ids.split("|")) { scopes[id] = scope }
}
public class LanguageRegistration {''')
 s=s.replace('        return None\n    }\n\n    private func externalLookup', '''        if (let Some(g) <- cache.get(path)) { return Some(g) }
        if (let Some(body) <- assets.get(path)) {
            let g = GrammarLoader().loadFromJson(body)
            cache[path] = g
            return Some(g)
        }
        return None
    }

    private func externalLookup''')
 s=s.replace('grammarDiscoveryScanned = true','''grammarDiscoveryScanned = true
        for ((scope, _) in assets) { discoveredScopes[scope] = scope }
        for ((id, scope) in scopes) { addDiscoveredGrammarId(id, scope) }''')
 assert 'GrammarLoader().loadFromJson(body)' in s
 p.write_text(s)
p=Path('codehl/src/themes/themes.cj')
if 'func registerTheme' not in p.read_text():
 s=p.read_text().replace('public class Theme {','''private let bundledThemes = HashMap<String, String>()
public func registerTheme(name: String, body: String): Unit { bundledThemes[name] = body }
public class Theme {''')
 s=s.replace('func loadThemeFile(fileName: String): ?Theme {\n        return None','''func loadThemeFile(fileName: String): ?Theme {
        return bundledThemes.get(fileName).map({ body => ThemeLoader().loadFromJson(body) })''')
 p.write_text(s)

# cjcj wasm32-js lacks the native std.deriving macro. Expand just the
# Equatable enums used here. Match both tags and payloads, never ordinal text.
def equatable(m):
 access, name, body = m.groups()
 cases = []
 for item in body.split('|'):
  tag = re.fullmatch(r'(\w+)(?:\(Int64\))?', item.strip())
  if not tag: raise ValueError(f"unsupported enum variant in {name}: {item}")
  a = name + '.' + tag[1]
  cases.append(f'            case ({a}(x), {a}(y)) => x == y' if '(' in item
               else f'            case ({a}, {a}) => true')
 return f"""{access} enum {name} <: Equatable<{name}> {{{body}
    public operator func ==(other: {name}): Bool {{
        match ((this, other)) {{
{chr(10).join(cases)}
            case _ => false
        }}
    }}
    public operator func !=(other: {name}): Bool {{ !(this == other) }}
}}"""
for path in Path('mermaid4cj/src').rglob('*.cj'):
 s = path.read_text()
 if 'import std.deriving.*' not in s: continue
 s = re.sub(r'@Derive\[Equatable\]\n(\w+) enum (\w+) \{([^{}]*)\}', equatable, s)
 if '@Derive' in s: raise ValueError(f"unexpanded macro in {path}")
 path.write_text(s.replace('import std.deriving.*',''))
