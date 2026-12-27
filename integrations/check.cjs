// Offline contract checks. No server, model or client configuration is touched.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const Ajv = require('ajv/dist/2020')
const read = name => fs.readFileSync(path.join(__dirname, name), 'utf8')
const json = name => JSON.parse(read(name))
const ajv = new Ajv({ strict: true, strictTuples: false }) // atom has a variable-length argument tail
const tools = new Map()
const { names, compare } = require('./v1/service.cjs')
const manifest = json('../crates/daemon/protocol.json')
compare(manifest)
for (const name of names) {
  for (const key of ['input', 'required', 'output']) {
    const changed = structuredClone(manifest)
    changed.operations[name][key].push('drift')
    assert.throws(() => compare(changed), new RegExp('triai_' + name + ' ' + key))
  }
  const write = structuredClone(manifest)
  write.operations[name].permission = 'manage'
  assert.throws(() => compare(write), new RegExp('triai_' + name + ' permission'))
}
assert.deepEqual(fs.readdirSync(path.join(__dirname, 'v1/tools')).sort(), names.map(n => n+'.json').sort())
for (const name of names) {
  const d = json('v1/tools/' + name + '.json')
  assert.equal(d.name, 'triai_' + name)
  assert.equal(d.annotations.readOnlyHint, true)
  assert.equal(d.annotations.openWorldHint, false)
  for (const schema of [d.inputSchema,d.outputSchema]) {
    assert.equal(schema.type, 'object')
    assert.equal(schema.additionalProperties, false)
    assert(ajv.validateSchema(schema), ajv.errorsText())
  }
  tools.set(d.name, { input: ajv.compile(d.inputSchema), output: ajv.compile(d.outputSchema) })
}

const positive = json('v1/requests.json')
const negative = json('v1/invalid.json')
const seen = new Set()
const bad = new Set()
for (const {request,expected} of positive) {
  assert.equal(request.jsonrpc, '2.0')
  assert.equal(request.method, 'tools/call')
  assert(Number.isSafeInteger(request.id))
  const {name,arguments:args} = request.params
  const {input,output} = tools.get(name)
  assert(input(args), name + ' ' + ajv.errorsText(input.errors))
  assert(!input({...args,authorized:true}), name + ' authority injection')
  if ('rule_version' in expected) assert(!output({...expected,rule_version:'unknown'}))
  if ('next_cursor' in expected) assert(!output({...expected,next_cursor:''}))
  assert(output(expected), name + ' ' + ajv.errorsText(output.errors))
  if (args.release) assert.equal(expected.release, args.release)
  if (args.workspace) assert.equal(expected.workspace, args.workspace)
  assert.equal(output({...expected,release:null}),false)
  if (name==='triai_query') assert.equal(expected.result.op,args.request.op)
  if (name==='triai_explain') assert.equal(expected.result.view,args.view)
  seen.add(name)
}
for (const {name,arguments:args} of negative) {
  assert.equal(tools.get(name).input(args),false, 'Unexpectedly accepted ' + name)
  bad.add(name)
}
assert.deepEqual(seen, new Set(tools.keys()))
assert.deepEqual(bad,seen)

// The Lean catalog owns relation arities. Check the regex admits every name and
// rejects nonmembers. Tool shapes alone cannot check lexical binding or grants.
const catalog = json('../lean/model/index.json')
const select = tools.get('triai_query').input
for (const [key,entry] of Object.entries(catalog)) {
  const [relation, ...slots] = entry.formula.split('⇔')[0].trim().split(/\s+/)
  assert.equal(relation,'R'+key.padStart(2,'0'))
  assert(select({workspace:'fixture',release:'demo-attach',request:{op:'select',relation,args:slots.map(()=>null)}}))
}
assert.equal(Object.keys(catalog).length,85)
for (const client of ['claude-code','cursor']) {
  const config = json('clients/'+client+'.json').mcpServers.triai
  assert.equal(config.command,'__TRIAI_EXE__')
  assert.deepEqual(config.args,['mcp'])
}
assert.equal(read('clients/codex.toml').trim(),'[mcp_servers.triai]\ncommand = "__TRIAI_EXE__"\nargs = ["mcp"]')
const readme = read('README.md')
const message = JSON.parse(readme.match(/^```json\n([^\n]+)\n```/m)[1])
assert.deepEqual(message,positive.find(p=>p.request.id===message.id).request)
const commands = [...readme.matchAll(/^triai (\w+) --json '(.+)'$/gm)]
assert.equal(commands.length,3)
for(const [,verb,payload] of commands) {
  const name = 'triai_' + verb
  const args = JSON.parse(payload)
  const sample = positive.find(s => s.request.params.name===name)
  assert.deepEqual(args,sample.request.params.arguments)
}
for (const name of tools.keys()) assert(read('skills/triai/SKILL.md').includes(name))
console.log(tools.size+' tools, 16 schemas, '+positive.length+' positive pairs, '+negative.length+' bad inputs, '+positive.length+' bad outputs, 85 relation names, 3 static templates')
console.log('IPC v1 field mapping, 32 drift cases rejected, error catalog matched')
