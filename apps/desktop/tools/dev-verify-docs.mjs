// Bounded source witnesses only. No inference about reachability, binary
// compatibility, or conformance of the entire implementation to a document.
function valid(p) {
  return p?.repo && p.commit && p.path && Number.isSafeInteger(p.start) &&
    Number.isSafeInteger(p.end) && p.start >= 1 && p.end >= p.start && p.end - p.start <= 32
}

// Mask strings and comments before selecting lines, including a block opened
// outside the supplied range. An unterminated block hides the rest of the file.
function clean(source) {
  return source.replace(/\/\*[\s\S]*?(?:\*\/|$)|\/\/[^\n]*|"""[\s\S]*?(?:"""|$)|R"(\w*)\([\s\S]*?\)\1"|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\\n])*'/g,
    value => value.replace(/[^\n]/g, ' '))
}

function diagnostic(doc, code, last) {
  const id = last.match(/^(?:diag\.Diagnose|ParseDiagnoseRefactor)\([^;]*?\b(?:DiagKind|DiagKindRefactor)::(\w+)\s*,/)?.[1]
  if (!id) return
  const before = code.slice(0, -last.length).trim()
  switch (id) {
    case 'sema_static_members_cannot_call_members':
      if (!/static member function cannot .*call instance member functions.*super.*this/i.test(doc)) return
      if (/if \(isStaticMethod && \(re->isSuper \|\| re->isThis\)\) \{$/.test(before) &&
          /diag\.Diagnose\(\*re,/.test(last))
        return '规范禁止静态成员函数使用 super 或 this。源码在静态方法中检查这两种引用并发出 ' + id + ' 诊断。'
      if (/if \(curFuncBody && curFuncBody->TestAttr\(Attribute::STATIC\)\) \{$/.test(before))
        return '规范限制静态成员函数调用实例成员。源码检查当前函数的 STATIC 属性后发出 ' + id + ' 诊断。'
      return
    case 'sema_cfunc_cannot_capture_var': {
      const ref = before.match(/IsCapturedInCFuncLambda\(ctx, \*(\w+)\)\) \{$/)?.[1]
      if (ref && last.startsWith('diag.Diagnose(*'+ref+',') && /CFunc lambda cannot capture variables/i.test(doc))
        return '规范禁止 CFunc 闭包捕获变量。源码对捕获检查命中的同一引用发出 ' + id + ' 诊断。'
      return
    }
    case 'sema_abstract_class_can_not_be_instantiated':
      if (/abstract class cannot be instantiated/i.test(doc) &&
          /if \(cd && cd->TestAttr\(Attribute::ABSTRACT\) && !isSuper && !isThis\) \{$/.test(before))
        return '规范禁止实例化抽象类。源码在 ABSTRACT 分支排除 super 和 this 后报告实例化错误。'
      return
    case 'parse_intrinsic_function_cannot_have_body':
      if (/@Intrinsic must not have a function body/i.test(doc) &&
          /if \(decl\.TestAttr\(Attribute::INTRINSIC\)\) \{[^{}]*\{[^{}]*\} if \(fb && fb->body\) \{$/.test(before))
        return '规范禁止 @Intrinsic 函数带函数体。解析器在 INTRINSIC 分支检查函数体并报告错误。'
      return
  }
  const guard = before.lastIndexOf('if (decl.TestAnyAttr(Attribute::FOREIGN)) {')
  if (guard < 0 || !/\bforeign\b/.test(doc)) return
  const body = before.slice(guard).split('{').slice(1).join('{')
  let depth = 0
  for (const c of body) {
    if (c === '{') depth++
    if (c === '}' && --depth < 0) return
  }
  if (depth !== 1) return
  if (id === 'parse_foreign_func_should_not_be_generic' && /foreign keyword may mark only a non-generic function/.test(doc) &&
      /if \(decl\.TestAttr\(Attribute::GENERIC\)\) \{$/.test(body))
    return '规范限定 foreign 函数为非泛型。解析器在 FOREIGN 分支检查 GENERIC 属性并报告错误。'
  if (id === 'parse_foreign_function_with_body' && /foreign function is a declaration without a body/.test(doc) &&
      /if \(fb->body\) \{$/.test(body))
    return '规范要求 foreign 函数没有函数体。解析器在 FOREIGN 分支发现函数体时报告错误。'
  if (id === 'parse_foreign_func_must_declare_return_type' && /return types must be specified/.test(doc) &&
      /if \(!fb->retType\) \{[^{}]*\{[^{}]*\}[^{}]*$/.test(body))
    return '规范要求声明 foreign 函数的返回类型。解析器在 FOREIGN 分支检查返回类型是否缺失并报告错误。'
}

function contract(doc, code) {
  if (/整数类型之间的双向转换.*超出.*溢出.*抛出异常/.test(doc) &&
      /bool isOverflow = (?:CHIR::)?OverflowChecker::IsTypecastOverflowForInt<\w+, \w+>\(\w+, &res, (\w+)\); if \(isOverflow && \1 == OverflowStrategy::THROWING\) \{ Raise(?:TypeCastOverflowError|OverflowException)\([^;]*\);$/.test(code))
    return '规范描述整数转换溢出的抛异常策略。源码在整数转换检查报告溢出且同一策略为 THROWING 时调用溢出处理函数。'
  if (/除数为\s*0\s*时，抛出算术异常/.test(doc)) {
    if (/op == OpCode::BIN_DIV \|\| op == OpCode::BIN_DIV_EXC\) \{ if \(a2\.content == 0\) \{ RaiseArithmeticException\([^;]*\);$/.test(code))
      return '规范举例说明除零抛出算术异常。解释器在除法指令的第二操作数为零时调用 RaiseArithmeticException。'
    if (/func div\(thatInt: UInt64, thatArr: Array<UInt32>[^{}]*\{ if \(thatInt == 0 && thatArr\.size == 0\) \{ throw ArithmeticException\(\s*\)$/.test(code))
      return '规范举例说明除零抛出算术异常。div 在 thatInt 为零且 thatArr 为空时抛出 ArithmeticException。'
  }
  if (/索引越界/.test(doc) && /异常/.test(doc)) {
    const bound = code.match(/func (\w+)\([^()]*\bindex: Int64[^()]*\)[^{}]*\{ if \((index < 0 \|\| index >= (?:\w+\.)?size|index >= size \|\| index < 0)\) \{ throw IndexOutOfBoundsException\(\s*\)$/)
    if (bound) return '规范将索引越界列为异常情形。'+bound[1]+' 在 '+bound[2]+' 时抛出 IndexOutOfBoundsException。'
  }
  if (/Option.*getOrThrow/.test(doc) &&
      /enum Option<T> \{ Some\(T\) \| None (?:@Frozen )?public func getOrThrow\(\): T \{ match \(this\) \{ case Some\(v\) => v case None => throw NoneValueException\(\)$/.test(code))
    return '规范列出 Option.getOrThrow 解构。无参实现对 Some(v) 返回 v，对 None 抛出 NoneValueException。'
  if (/Future<T>.*get\(timeout: Duration\).*否则抛出.*TimeoutException/.test(doc) &&
      /func get\(timeout: Duration\): T \{ if \(timeout <= Duration.Zero\) \{ return get\(\) \} let isComplete = unsafe \{ futureIsComplete\(this\) \} if \(!isComplete\) \{ unsafe \{ futureWait\(this, timeout\.toNanoseconds\(\)\) \} let isCompleteAfterWait = unsafe \{ futureIsComplete\(this\) \} if \(!isCompleteAfterWait\) \{ throw TimeoutException\(\)$/.test(code))
    return '规范描述 Future.get 的等待超时异常。正超时分支调用 futureWait 后重新检查完成状态，仍未完成时抛出 TimeoutException。'
}

export async function verifyDocs(row, read) {
  const {from, to} = row
  if (!valid(from) || !valid(to) || from.repo === to.repo ||
      !/\.md(?:x|own)?$|\.markdown$/i.test(from.path) || !/\.(?:cj|cpp|cc|h|hpp)$/i.test(to.path) ||
      !['约束诊断','条款实现','异常处理'].includes(row.kind)) return
  const docFile = await read(from)
  if (typeof docFile !== 'string') return
  const lines = docFile.split(/\r?\n/)
  if (from.end > lines.length || from.end !== from.start) return
  const doc = lines[from.start-1].replaceAll('`','').trim()
  if (doc.length > 4096 || /^\s*(?:\/\/|<!--)/.test(doc)) return
  const file = await read(to)
  if (typeof file !== 'string') return
  const src = clean(file).split(/\r?\n/)
  if (to.end > src.length) return
  const last = src[to.end-1].trim()
  if (!last) return
  const code = src.slice(Math.max(0,to.end-24),to.end).join(' ').replace(/\s+/g,' ').trim()
  if (row.kind !== '异常处理' && !/\.cj$/i.test(to.path)) {
    const message = diagnostic(doc,code,last.replace(/\s+/g,' '))
    if (message) return message
  }
  if (row.kind !== '约束诊断') return contract(doc,code)
}
