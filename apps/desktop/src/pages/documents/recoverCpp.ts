// A syntax-only projection for C++ headers and translation units. Paths may
// share blob records, so recovery depends on the extension and contents only.
// All edits replace ASCII characters in place. Never add generated identifiers.
const llvmAttributes = new Set([
  'LLVM_ATTRIBUTE_ALWAYS_INLINE', 'LLVM_ATTRIBUTE_MINSIZE', 'LLVM_ATTRIBUTE_NODEBUG',
  'LLVM_ATTRIBUTE_NOINLINE', 'LLVM_ATTRIBUTE_REINITIALIZES', 'LLVM_ATTRIBUTE_RETURNS_NOALIAS',
  'LLVM_ATTRIBUTE_RETURNS_NONNULL', 'LLVM_ATTRIBUTE_UNUSED', 'LLVM_ATTRIBUTE_USED',
  'LLVM_ATTRIBUTE_WEAK', 'LLVM_DUMP_METHOD', 'LLVM_EXTERNAL_VISIBILITY',
  'LLVM_GSL_OWNER', 'LLVM_GSL_POINTER', 'LLVM_LIBRARY_VISIBILITY', 'LLVM_NODISCARD',
  'LLVM_NO_PROFILE_INSTRUMENT_FUNCTION', 'LLVM_NO_SANITIZE_MEMORY_ATTRIBUTE',
  'LLVM_READNONE', 'LLVM_READONLY', 'LLVM_REQUIRE_CONSTANT_INITIALIZATION',
])
const libcxxAttributes = new Set([
  '_LIBCPP_EXPORTED_FROM_ABI', '_LIBCPP_TYPE_VIS', '_LIBCPP_TEMPLATE_VIS',
  '_LIBCPP_HIDE_FROM_ABI', '_LIBCPP_HIDE_FROM_ABI_AFTER_V1', '_LIBCPP_INLINE_VISIBILITY',
  '_LIBCPP_NODISCARD', '_LIBCPP_NODISCARD_EXT', '_LIBCPP_NODISCARD_AFTER_CXX17',
  '_LIBCPP_NODEBUG', '_LIBCPP_HIDDEN',
])
// Consume comments, directives (including line splices) and literals as a unit.
// Incomplete block comments and malformed raw strings must not expose their tails.
const token = /^[ \t]*#(?:\\\r?\n|[^\r\n])*|\/\*[\s\S]*?(?:\*\/|(?![\s\S]))|\/\/(?:\\\r?\n|[^\r\n])*|(?:u8|[uUL])?R"([^\s()\\]{0,16})\([\s\S]*?(?:\)\1"|(?![\s\S]))|"(?:\\(?:\r\n|[\s\S])|[^"\\\r\n])*(?:"|$)|(?<!\w)'(?:\\(?:\r\n|[\s\S])|[^'\\\r\n])*'|[\w$]+|::|->|[^\s]/gm
const binding = /^DEFINE_(?:SIMPLE|ISA|STDCXX)_CONVERSION_FUNCTIONS$/
const declaration = /^\([ \t]*[A-Za-z_][\w:]*(?:<>)?[ \t]*,[ \t]*LLVM\w+Ref[ \t]*\)[ \t]*(?=\/\/|\r?\n|$)/

export function recoverCpp(path: string, body: string): string {
  if (!/\.(?:[ch](?:pp|xx|\+\+)?|cc|hh|ipp|inl|tpp|cu|cuh)$/i.test(path)) return body
  if (!/(?:LLVM_|_LIBCPP_|COMPILER_RT_|AEABI_RTABI|_CONVERSION_FUNCTIONS|=[ \t]*\{)/.test(body)) return body
  let llvm = false, libcxx = false, libc = false, cBinding = false, runtime = false
  const disabled = new Set<string>()
  let cursor = 0, previous = '', parentheses = 0
  const chunks: string[] = []
  function replace(start: number, size: number, text = '') {
    chunks.push(body.slice(cursor, start), text.padEnd(size))
    cursor = start + size
  }
  for (const m of body.matchAll(token)) {
    const word = m[0], at = m.index!
    if (at < cursor) continue
    if (word.trimStart().startsWith('#')) {
      const include = /^\s*#\s*include\s*[<"]([^>"]+)[>"]/.exec(word)?.[1]
      if (include) {
        llvm ||= /^(?:llvm|clang|clang-c|mlir)\//.test(include)
        cBinding ||= include === 'llvm/Support/CBindingWrapping.h'
        libcxx ||= include === '__config' || include.startsWith('__config/')
        libc ||= include === 'src/__support/common.h'
        runtime ||= /(?:^|\/)(?:int_lib\.h|fp_\w+\.inc)$/.test(include)
      }
      const local = /^\s*#\s*(?:define|undef)\s+(\w+)/.exec(word)?.[1]
      if (local) disabled.add(local)
      continue
    }
    if (word.startsWith('//') || word.startsWith('/*')) continue
    if (word === '(') parentheses++
    if (word === ')') parentheses = Math.max(0, parentheses - 1)
    const end = at + word.length
    // Some C++ grammars require an expression after '=' in a parameter.
    // Project literal-only defaults to a scalar or comma expression. This
    // view is for syntax spans only. Never mask nested calls or identifiers.
    if (parentheses && word === '=' && !/\.c$/.test(path) && /^[A-Za-z_]\w*$/.test(previous) &&
        /(?:[\w>]\s+|[&*]\s*)\w+\s*$/.test(body.slice(Math.max(0, at - 128), at))) {
      const init = /^[ \t]*\{[ \t]*(?:(?:true|false|\d+)(?:[ \t]*,[ \t]*(?:true|false|\d+))*)?[ \t]*\}(?=\s*[,)])/.exec(body.slice(end, end + 512))
      if (init) {
        const open = end + init[0].indexOf('{'), close = end + init[0].length - 1
        if (/^\{[ \t]*\}$/.test(init[0].trim())) replace(open, close-open+1, '0')
        else {
          replace(open, 1, '(')
          replace(close, 1, ')')
        }
        previous = '}'
        continue
      }
    }
    if (!disabled.has(word) && !['.', '::', '->'].includes(previous)) {
      if ((llvm && llvmAttributes.has(word)) || (libcxx && libcxxAttributes.has(word)) ||
          (runtime && (word === 'COMPILER_RT_ABI' || word === 'AEABI_RTABI'))) {
        if (/^\s+(?:[A-Za-z_~]|\[\[)/.test(body.slice(end, end+256))) {
          replace(at, word.length, word === 'LLVM_ATTRIBUTE_ALWAYS_INLINE' ? 'inline' : '')
          continue
        }
      } else if (cBinding && binding.test(word) && /^[ \t]*$/.test(body.slice(body.lastIndexOf('\n', at-1)+1, at))) {
        // CBindingWrapping.h generates wrap/unwrap functions with no spelling
        // in this blob. Treat it as an empty declaration, never a call.
        const args = declaration.exec(body.slice(end, end+256))
        if (args && args[0].length < 256) {
          replace(at, word.length + args[0].length, ';')
          previous = ';'
          continue
        }
      } else if (libc && word === 'LLVM_LIBC_FUNCTION' && /^[ \t]*$/.test(body.slice(body.lastIndexOf('\n', at-1)+1, at))) {
        // LLVM_LIBC_FUNCTION(type, name, (args)) exposes type name(args).
        // Only remove the wrapper and its punctuation for simple signatures.
        const args = /^\(([\w:* \t]+),(\s*[A-Za-z_]\w*\s*),(\s*\([\w:*,\s]*\)\s*)\)(?=\s*\{)/.exec(body.slice(end, end+2048))
        if (args) {
          replace(at, word.length+1)
          const comma = end+1+args[1].length
          replace(comma, 1)
          replace(comma+1+args[2].length, 1)
          replace(end+args[0].length-1, 1)
          previous = ')'
          continue
        }
      }
    }
    previous = word
  }
  return cursor ? chunks.join('')+body.slice(cursor) : body
}
