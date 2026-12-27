// Only this allowlist is exported. Connection control and management stay private.
const assert = require('node:assert/strict')
const names = 'context search references calls trace impact query explain'.split(' ')
const definitions = Object.fromEntries(names.map(n => [n, require('./tools/' + n + '.json')]))
const errors = 'BAD_PROTOCOL BAD_FRAME DUPLICATE_REQUEST UNAUTHORIZED FORBIDDEN NO_RELEASE BAD_QUERY BAD_CURSOR INDEX_NOT_READY BUSY TIMEOUT CANCELLED BAD_PACKAGE BAD_SOURCE INVALID_BASE STALE_PARENT DUPLICATE_RELEASE REPLAY_MISMATCH INTERNAL'.split(' ')
function compare(manifest) {
  assert.equal(manifest.protocol, 1, 'IPC protocol')
  assert.deepEqual([...manifest.errors].sort(), [...errors].sort(), 'IPC error codes')
  for (const [name, { inputSchema, outputSchema }] of Object.entries(definitions)) {
    const entry = manifest.operations[name]
    assert.equal(entry?.permission, 'read', 'triai_' + name + ' permission')
    for (const [key, expected] of Object.entries({
      input: Object.keys(inputSchema.properties), required: inputSchema.required,
      output: Object.keys(outputSchema.properties)
    })) {
      assert(Array.isArray(entry[key]), 'triai_' + name + ' ' + key)
      assert.deepEqual([...entry[key]].sort(), [...expected].sort(), 'triai_' + name + ' ' + key)
    }
  }
}
module.exports = { names, definitions, compare, errors }
