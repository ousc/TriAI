'use strict';

// Adapter for a lowered graph supplied by the registered compiler host.
// Program / TypeChecker alone do not expose the exception table. Never
// fabricate that table or infer a continuation from the next source line.
function project({ ts, program, file, span, whole, control, natural, requireInput }) {
  const { target, fileId, exit, operations, raw, complete } = control;
  requireInput(control.program === program && control.file === file &&
    natural(target) && natural(fileId) && target !== fileId &&
    Buffer.isBuffer(raw) && raw.length > 0 && raw.length <= 16 * 1024 * 1024 &&
    typeof complete === 'boolean' && Array.isArray(operations) &&
    operations.length > 0 && operations.length < 65536, 'invalid lowered graph scope');
  const nodes = new Set();
  function walk(node) {
    nodes.add(node);
    ts.forEachChild(node, walk);
  }
  walk(file);
  const ids = new Map();
  const sites = new Map();
  const roles = new Map();
  const labels = new Map();
  const evidence = [];
  const events = [];
  const gaps = [];
  function record(op, node) {
    requireInput(natural(op?.id) && natural(op.role) && !ids.has(op.id) &&
      op.id !== fileId && op.id !== target && natural(op.lo) && natural(op.hi) &&
      op.lo < op.hi && op.hi <= raw.length, 'unlocated lowered instruction');
    ids.set(op.id, op);
    evidence.push({ id: op.id, lo: op.lo, hi: op.hi, syntax: node?.kind ?? null });
  }
  record(exit, null);
  function owner(node) {
    for (let p = node.parent; p && p !== file; p = p.parent) {
      if (ts.isFunctionLike(p)) return p;
    }
    return file;
  }
  for (const op of operations) {
    const node = op.node;
    requireInput(nodes.has(node) && node !== file && node.getSourceFile() === file &&
      node.pos >= 0 && node.end > node.getStart(file) &&
      Array.isArray(op.successors) && Array.isArray(op.exceptions) &&
      typeof op.suspends === 'boolean', 'invalid compiler node');
    record(op, node);
    sites.set(op.id, owner(node));
  }
  function edge(op, id) {
    requireInput(natural(id) && ids.has(id) && (id === exit.id || sites.get(id) === sites.get(op.id)),
      'foreign or cross-function successor');
    return id;
  }
  function suspends(root) {
    function find(node) {
      if (node !== root && ts.isFunctionLike(node)) return false;
      if (ts.isAwaitExpression(node) || ts.isYieldExpression(node) ||
          (ts.isForOfStatement(node) && node.awaitModifier)) return true;
      // A nested statement has its own lowered operation.
      if (node !== root && ts.isStatement(node)) return false;
      return ts.forEachChild(node, find) || false;
    }
    return find(root);
  }
  function emit(op, range, transfer, handlers) {
    const falling = transfer.Next !== undefined;
    requireInput(!roles.has(op.role) || roles.get(op.role) === falling, 'inconsistent control role');
    roles.set(op.role, falling);
    events.push({ span: range, event: { op: op.id, role: op.role, transfer, handlers } });
  }
  let left = 262144;
  for (const op of operations) {
    const { node, successors, exceptions } = op;
    const range = span(node);
    left -= successors.length + exceptions.length;
    requireInput(left >= 0, 'oversize control graph');
    if (op.suspends || suspends(node) || op.transfer === 'async') {
      gaps.push({ id: op.id, reason: 'async' });
      emit(op, range, 'Async', []);
      continue;
    }
    const handlers = exceptions.map(({ error, destination }) => {
      requireInput(natural(error), 'unresolved exception identity');
      return [error, edge(op, destination)];
    });
    const targets = successors.map(id => edge(op, id));
    const transfer = op.transfer;
    if (ts.isReturnStatement(node)) requireInput(transfer === 'return' || transfer === 'finally',
      'return cannot fall through');
    if (ts.isThrowStatement(node)) requireInput(transfer === 'throw', 'throw cannot fall through');
    if (ts.isContinueStatement(node) || ts.isBreakStatement(node)) {
      requireInput(transfer === 'jump' || transfer === 'finally', 'jump cannot fall through');
    }
    if (ts.isIfStatement(node) || ts.isSwitchStatement(node) || ts.isWhileStatement(node) ||
        ts.isDoStatement(node) || ts.isForStatement(node) || ts.isForOfStatement(node) ||
        ts.isForInStatement(node)) {
      requireInput(transfer === 'branch' || transfer === 'jump', 'missing branch transfer');
    }
    let output;
    switch (transfer) {
      case 'next':
        requireInput(targets.length === 1, 'ambiguous next edge');
        output = { Next: targets[0] };
        break;
      case 'branch':
      case 'finally':
        requireInput(targets.length > 0, 'missing branch');
        output = { Arms: [...new Set(targets)] };
        break;
      case 'jump':
        requireInput(targets.length === 1 && natural(op.label) &&
          (!labels.has(op.label) || labels.get(op.label) === targets[0]), 'ambiguous label');
        labels.set(op.label, targets[0]);
        output = { Jump: { label: op.label, destination: targets[0] } };
        break;
      case 'return':
        requireInput(targets.length === 1 && targets[0] === exit.id, 'return does not reach shared exit');
        output = 'Return';
        break;
      case 'throw':
        requireInput(targets.length === 0 && handlers.length > 0, 'missing exceptional continuation');
        output = 'Stop';
        break;
      case 'stop':
        requireInput(targets.length === 0, 'terminal operation has a successor');
        output = 'Stop';
        break;
      default:
        throw new Error('unsupported lowered transfer');
    }
    emit(op, range, output, handlers);
  }
  emit(exit, { start: whole.end, end: whole.end }, { Exit: { synthetic: true } }, []);
  return { events, receipt: {
    target, file: fileId, complete: complete && gaps.length === 0,
    raw: raw.toString('hex'), evidence, gaps,
  } };
}

module.exports = { project };
