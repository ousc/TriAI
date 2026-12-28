'use strict';

// Input operations have already been checked by control.cjs. A syntactic
// allocation alone never proves uniqueness across invocations or iterations.
function project({ ts, program, file, checker, span, whole, flow, control, calls, natural, requireInput }) {
  requireInput(flow.program === program && flow.file === file && control.program === program &&
    control.file === file && program.getTypeChecker() === checker &&
    typeof flow.identify === 'function' && typeof flow.complete === 'boolean' &&
    (flow.prove === undefined || typeof flow.prove === 'function'), 'foreign ETS flow');
  const events = [];
  const anchors = [];
  const methods = new Map();
  const sites = new Map();
  const values = new Map();
  const fields = new Map();
  const fieldIds = new Map();
  const slots = new Set();
  const allocations = new Set();
  const key = r => r.start + ':' + r.end;
  function bind(map, k, v) {
    requireInput(!map.has(k) || map.get(k) === v, 'conflicting flow identity');
    map.set(k, v);
  }
  function emit(range, event, operation = null, proof = null) {
    requireInput(events.length < 262144, 'oversize ETS flow');
    events.push({ span: range, event });
    anchors.push(operation ? { op: operation.id, syntax: operation.node.kind,
      role: operation.role, proof } : null);
  }
  function missing(range) { emit(range, 'Unknown'); }
  for (const { span: range, event } of calls) {
    if (event.Method) {
      const { declaration, parameters } = event.Method;
      bind(methods, key(range), declaration.id);
      for (const [param] of parameters) {
        bind(values, key(param.span), param.id);
        emit(param.span, { Input: { method: declaration.id, value: param.id } });
      }
    } else if (event.Call) {
      bind(sites, key(range), event.Call.site.id);
      for (const arg of event.Call.expanded) bind(values, key(arg.value.span), arg.value.id);
    }
  }
  const usedSites = new Set(sites.values());
  const lowered = new Set(control.operations.map(op => op.node));
  function identify(kind, node, symbol) {
    const id = flow.identify({ kind, node, symbol, span: span(node) });
    if (id == null) return null;
    requireInput(natural(id) && id !== control.fileId && id !== control.target, 'invalid flow ID');
    return id;
  }
  // One slot per written call, even when several callers select the same method.
  function collect(node) {
    // A statement-level graph cannot certify the absence of an omitted
    // assignment or allocation inside that statement.
    const writeTarget = ts.isPropertyAccessExpression(node) &&
      ts.isBinaryExpression(node.parent) && node.parent.left === node &&
      node.parent.operatorToken.kind === ts.SyntaxKind.EqualsToken;
    if (!lowered.has(node) && !writeTarget && (
      ts.isNewExpression(node) || ts.isObjectLiteralExpression(node) ||
      ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node) ||
      ts.isBinaryExpression(node) || ts.isPostfixUnaryExpression(node) ||
      ts.isPrefixUnaryExpression(node) || (ts.isVariableDeclaration(node) && node.initializer) ||
      (ts.isReturnStatement(node) && node.expression)
    )) missing(span(node));
    if (ts.isCallExpression(node)) {
      const range = span(node);
      const site = sites.get(key(range));
      const slot = site == null ? null : identify('slot', node);
      if (slot == null) missing(range);
      else {
        requireInput(!usedSites.has(slot) && !slots.has(slot), 'reused return slot');
        slots.add(slot);
        bind(values, key(range), slot);
        emit(range, { Return: { site, slot } });
      }
    }
    ts.forEachChild(node, collect);
  }
  collect(file);
  function value(node) {
    const label = key(span(node));
    if (values.has(label)) return values.get(label);
    if (ts.isCallExpression(node)) return null;
    const symbol = ts.isIdentifier(node) ? checker.getSymbolAtLocation(node) : undefined;
    if (ts.isIdentifier(node) && !symbol) return null;
    const id = identify('value', node, symbol);
    if (id != null) bind(values, label, id);
    return id;
  }
  function proof(kind, node, operation) {
    const p = flow.prove?.({ kind, node, operation });
    if (p == null) return null;
    requireInput(natural(p.lo) && natural(p.hi) && p.lo < p.hi && p.hi <= control.raw.length,
      'invalid flow proof extent');
    return { kind, lo: p.lo, hi: p.hi };
  }
  function copy(operation, left, right) {
    const source = value(right);
    const receiver = value(left);
    if (source == null || receiver == null) return missing(span(operation.node));
    emit(span(operation.node), { Copy: { op: operation.id, source, receiver } }, operation);
  }
  function access(operation, node, write) {
    const range = span(operation.node);
    const symbol = checker.getSymbolAtLocation(node.name);
    const decl = symbol?.valueDeclaration;
    if (node.questionDotToken || !ts.isIdentifier(node.name) || !decl ||
        symbol.declarations?.length !== 1 || symbol.declarations[0] !== decl ||
        !(ts.isPropertyDeclaration(decl) || ts.isPropertyAssignment(decl)) ||
        decl.modifiers?.some(m => m.kind === ts.SyntaxKind.StaticKeyword)) return missing(range);
    const field = identify('field', node.name, symbol);
    const receiver = value(node.expression);
    if (field == null || receiver == null) return missing(range);
    bind(fields, decl, field);
    bind(fieldIds, field, decl);
    const effect = { op: operation.id, value: receiver, field };
    if (write) {
      const p = proof('unconditional', operation.node, operation);
      emit(range, { Write: { ...effect, unconditional: !!p } }, operation, p);
    } else emit(range, { Read: effect }, operation);
  }
  const arithmetic = new Set([ts.SyntaxKind.PlusToken, ts.SyntaxKind.MinusToken,
    ts.SyntaxKind.AsteriskToken, ts.SyntaxKind.SlashToken, ts.SyntaxKind.PercentToken]);
  for (const operation of control.operations) {
    const { node, id: op, role } = operation;
    const range = span(node);
    if (operation.suspends || operation.transfer === 'async') { missing(range); continue; }
    if (ts.isNewExpression(node) || ts.isObjectLiteralExpression(node)) {
      const origin = value(node);
      const object = identify('object', node);
      if (object == null || origin == null || object === origin ||
          (ts.isNewExpression(node) && !checker.getResolvedSignature(node))) {
        missing(range); continue;
      }
      requireInput(!allocations.has(object), 'reused allocation instance');
      allocations.add(object);
      const p = proof('singleton', node, operation);
      emit(range, { Allocate: { origin, object, singleton: !!p } }, operation, p);
    } else if (ts.isVariableDeclaration(node) && node.initializer) {
      if (ts.isIdentifier(node.name)) copy(operation, node.name, node.initializer);
      else missing(range);
    } else if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
      if (ts.isIdentifier(node.left)) copy(operation, node.left, node.right);
      else if (ts.isPropertyAccessExpression(node.left)) access(operation, node.left, true);
      else missing(range);
    } else if (ts.isPropertyAccessExpression(node)) {
      const parent = node.parent;
      if (ts.isBinaryExpression(parent) && parent.left === node &&
          parent.operatorToken.kind === ts.SyntaxKind.EqualsToken) continue;
      if (ts.isPrefixUnaryExpression(parent) || ts.isPostfixUnaryExpression(parent) ||
          ts.isDeleteExpression(parent)) missing(range);
      else access(operation, node, false);
    } else if (ts.isReturnStatement(node) && node.expression) {
      let owner = node.parent;
      while (owner && !ts.isFunctionLike(owner)) owner = owner.parent;
      const method = owner && methods.get(key(span(owner)));
      const output = value(node.expression);
      if (method == null || output == null) missing(range);
      else emit(range, { Output: { method, value: output } }, operation);
    } else if (ts.isBinaryExpression(node) && arithmetic.has(node.operatorToken.kind) &&
        [node.left, node.right].every(n => checker.getTypeAtLocation(n)?.flags & ts.TypeFlags.NumberLike)) {
      const inputs = [value(node.left), value(node.right)];
      const p = proof('pure', node, operation);
      if (!p || value(node) !== op || inputs.includes(null)) missing(range);
      else emit(range, { Expression: { op, role, inputs, pure: true } }, operation, p);
    } else if (ts.isElementAccessExpression(node) || ts.isBinaryExpression(node) ||
        ts.isPostfixUnaryExpression(node) || ts.isPrefixUnaryExpression(node)) missing(range);
  }
  if (!control.complete || !flow.complete || !events.length) missing(whole);
  return { events, receipt: { target: control.target, file: control.fileId,
    complete: !events.some(r => r.event === 'Unknown'), anchors } };
}

module.exports = { project };
