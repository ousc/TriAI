// Names match tree-sitter-wasms/out/tree-sitter-<name>.wasm exactly.
const extensions = {
  bash: 'sh bash bats',
  c: 'c h',
  c_sharp: 'cs csx',
  cpp: 'cc cp cpp cxx c++ hh hpp hxx h++ ipp inl tpp ixx cppm cxxm ccix cu cuh',
  css: 'css',
  dart: 'dart',
  elisp: 'el',
  elixir: 'ex exs',
  elm: 'elm',
  embedded_template: 'erb ejs rhtml',
  go: 'go',
  html: 'html htm xhtml',
  java: 'java',
  javascript: 'js jsx cjs mjs cjsx mjsx',
  json: 'json geojson webmanifest ipynb',
  kotlin: 'kt kts',
  lua: 'lua',
  objc: 'm mm',
  ocaml: 'ml mli',
  php: 'php php3 php4 php5 php7 php8 phtml phps',
  python: 'py pyw pyi pyx',
  ql: 'ql qll',
  rescript: 'res resi',
  ruby: 'rb rbw rake gemspec ru',
  rust: 'rs',
  scala: 'scala sc sbt',
  solidity: 'sol',
  swift: 'swift',
  systemrdl: 'rdl',
  tlaplus: 'tla',
  toml: 'toml',
  tsx: 'tsx mtsx ctsx',
  typescript: 'ts mts cts ets',
  vue: 'vue',
  yaml: 'yaml yml',
  zig: 'zig zon',
}
export const grammarNames: string[] = Object.keys(extensions)
const byExtension=new Map<string,string>()
for(const [grammar,suffixes] of Object.entries(extensions)){
  for(const suffix of suffixes.split(' '))byExtension.set(suffix,grammar)
}
const filenames=new Map<string,string>([
  ['.bashrc','bash'],['.bash_profile','bash'],['.bash_login','bash'],['.profile','bash'],
  ['.emacs','elisp'],['.irbrc','ruby'],['gemfile','ruby'],['rakefile','ruby'],['podfile','ruby'],
  ['vagrantfile','ruby'],['brewfile','ruby'],['guardfile','ruby'],['fastfile','ruby'],
  ['.babelrc','json'],['.eslintrc.json','json'],['.clang-format','yaml'],['.clang-tidy','yaml'],
  ['pipfile','toml'],['cargo.lock','toml'],['poetry.lock','toml'],['uv.lock','toml'],
])
export function grammarFor(path:string):string|undefined {
  const name=path.split(/[\\/]/).pop() ?? ''
  if(/\.[CH]$/.test(name))return 'cpp'
  const lower=name.toLowerCase()
  const suffix=lower.lastIndexOf('.')
  return filenames.get(lower) ?? (suffix>0 ? byExtension.get(lower.slice(suffix+1)) : undefined)
}
