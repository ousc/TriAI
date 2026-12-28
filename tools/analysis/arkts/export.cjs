'use strict';

// Run inside the registered OpenHarmony ArkTS checker, before any transform.
// Never load a project tsconfig, executable, plugin or a second TypeScript copy.
const { createHash } = require('node:crypto');
const { isDeepStrictEqual: equal } = require('node:util');
const hash = bytes => createHash('sha256').update(bytes).digest();
const json = value => Buffer.from(JSON.stringify(value));
const pin = bytes => 'sha256:' + hash(bytes).toString('hex');
const requireInput = (ok, message) => { if (!ok) throw new Error(message); };
const natural = n => Number.isSafeInteger(n) && n >= 0;

// TS offsets count UTF-16 code units. Reject endpoints inside surrogate pairs.
function positions(text, prefix = 0) {
  requireInput(Buffer.byteLength(text) + prefix < 0xffffffff, 'oversize source');
  const offsets = new Uint32Array(text.length + 1);
  let bytes = prefix;
  let index = 0;
  for (const character of text) {
    offsets[index] = bytes;
    bytes += Buffer.byteLength(character);
    index += character.length;
  }
  offsets[index] = bytes;
  return (start, end) => {
    requireInput(natural(start) && natural(end) && start <= end && end <= text.length &&
      (start === 0 || offsets[start]) && (end === 0 || offsets[end]), 'invalid SDK range');
    return { start: offsets[start], end: offsets[end] };
  };
}

function sourceLocation(input, file) {
  const { path, slot, commit, tree, bytes } = input;
  requireInput(Buffer.isBuffer(bytes) && Buffer.isBuffer(path) && path.length > 0 &&
    (slot === null || (typeof slot === 'string' && slot.length > 0)) &&
    typeof commit === 'string' && commit && typeof tree === 'string' && tree,
    'missing source manager identity');
  const parts = path.toString('latin1').split('/');
  requireInput(!path.includes(0) && !parts.some(p => !p || p === '.' || p === '..') &&
    parts[parts.length - 1].endsWith('.ets'), 'invalid ETS source path');
  const source = Buffer.from(file.text);
  const prefix = bytes.length - source.length;
  requireInput((prefix === 0 || (prefix === 3 && bytes.subarray(0, 3).equals(Buffer.from([239, 187, 191])))) &&
    bytes.subarray(prefix).equals(source), 'SDK input is transformed or the captured bytes changed');
  return {
    key: ['arkts', slot ?? '', commit, tree, JSON.stringify([...path])],
    digest: hash(bytes), at: positions(file.text, prefix),
  };
}

function collect({ ts, program, file, invocation, observed, identify, annotationIds, typeIds,
                   callIds, methodIds, generated, control, flow, importIds, entries }) {
  for (const lookup of [callIds, methodIds, annotationIds, typeIds, importIds]) {
    requireInput(lookup === undefined || typeof lookup === 'function', 'invalid ID provider');
  }
  requireInput(Buffer.isBuffer(invocation), 'expected exact Rust Invocation bytes');
  const call = JSON.parse(invocation.toString('utf8'));
  requireInput(Number.isInteger(ts.ScriptKind?.ETS) && file.scriptKind === ts.ScriptKind.ETS &&
    file.fileName.endsWith('.ets') && program.getSourceFile(file.fileName) === file,
    'expected the active SDK ETS SourceFile');
  requireInput(observed.sdk && observed.sdk === call.sdk && observed.version === ts.version &&
    observed.target === call.target && observed.workspace === call.workspace_fingerprint &&
    equal(observed.moduleRoots, call.module_roots) && equal(observed.arguments, call.options),
    'SDK or build context differs from the pinned request');
  const input = identify(file);
  const original = sourceLocation(input, file);
  requireInput(equal(JSON.parse(call.source_key), original.key) &&
    equal([...original.digest], call.source_digest), 'stale SDK input');
  const { at } = original;
  const span = node => at(node.getStart(file), node.getEnd());
  const whole = { start: 0, end: input.bytes.length };
  const report = {
    invocation: [...hash(invocation)], success: true, modules: [], symbols: [], expansions: [], issues: [],
  };
  const native = {
    format: 'triai-arkts-program/1', invocation: report.invocation, sdk: observed.sdk,
    compiler: ts.version, input: pin(input.bytes), modules: [], identifiers: [], diagnostics: [], calls: [],
  };
  const gap = (range, reason) => report.issues.push([range, reason]);
  const checker = program.getTypeChecker();
  const events = [];
  const modules = new Set();
  const declarations = new Map();
  const sourcePins = new Map();
  const locations = new Map([[file, original]]);
  const callNodes = [];
  const methods = [];
  const callEvents = [];

  for (const diagnostic of [
    ...program.getOptionsDiagnostics(), ...program.getGlobalDiagnostics(),
    ...program.getSyntacticDiagnostics(), ...program.getSemanticDiagnostics(),
  ]) {
    const { category, code, start, length } = diagnostic;
    const local = diagnostic.file === file;
    const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n');
    native.diagnostics.push({ category, code, start, length, local, message });
    if (category === ts.DiagnosticCategory.Error) report.success = false;
    const range = local && natural(start) && natural(length) ? at(start, start + length) : whole;
    gap(range, (local ? 'ETS ' : 'SDK/build ') + code + ' ' + message);
  }

  function moduleAt(specifier) {
    const range = span(specifier);
    if (!ts.isStringLiteral(specifier) || !specifier.text.trim() || specifier.text.includes('\0')) {
      gap(range, 'non-literal module');
      return;
    }
    const name = specifier.text;
    const symbol = checker.getSymbolAtLocation(specifier);
    const files = new Set();
    for (const declaration of symbol?.declarations ?? []) {
      files.add(ts.isSourceFile(declaration) ? declaration : declaration.getSourceFile());
    }
    const versions = [];
    for (const source of files) {
      requireInput(program.getSourceFile(source.fileName) === source, 'stale module source');
      if (!sourcePins.has(source)) sourcePins.set(source, pin(Buffer.from(source.text)));
      versions.push(sourcePins.get(source));
    }
    native.modules.push({ name, span: range, versions });
    if (!modules.has(name)) {
      modules.add(name);
      report.modules.push(name);
    }
    const [target] = files;
    if (files.size !== 1 || !Object.prototype.hasOwnProperty.call(call.declarations, name) ||
        versions[0] !== call.declarations[name] ||
        (declarations.has(name) && declarations.get(name) !== target)) {
      gap(range, 'missing, ambiguous or changed module declaration');
    } else {
      declarations.set(name, target);
    }
  }

  function typeText(type, node) {
    if (!type || (type.flags & (ts.TypeFlags.Any | ts.TypeFlags.Unknown))) return null;
    const text = checker.typeToString(type, node, ts.TypeFormatFlags.NoTruncation);
    return text?.trim() ? text : null;
  }

  // Preserve the spelling and the full expression separately. The checker's
  // selected signature is a declaration observation, never a dispatch proof.
  function recordCall(node, complete) {
    const callee = node.expression;
    const direct = ts.isIdentifier(callee);
    const record = {
      span: span(node), callee: span(callee), reference: direct ? span(callee) : null,
      arguments: node.arguments.map(arg => span(arg)), declaration: null, gap: null,
    };
    native.calls.push(record);
    if (!direct || node.questionDotToken) {
      record.gap = 'not a direct identifier call';
      return;
    }
    if (!complete) {
      record.gap = 'incomplete compiler report';
      return;
    }
    let symbol = checker.getSymbolAtLocation(callee);
    if (symbol && (symbol.flags & ts.SymbolFlags.Alias)) symbol = checker.getAliasedSymbol(symbol);
    const type = checker.getTypeAtLocation(callee);
    const signature = checker.getResolvedSignature(node);
    const decl = signature?.getDeclaration();
    if (!decl || !ts.isFunctionDeclaration(decl) || !decl.name || !ts.isIdentifier(decl.name) ||
        decl.pos < 0 || decl.name.pos < 0 || !decl.body || symbol?.declarations?.length !== 1 ||
        symbol.declarations[0] !== decl || type?.getCallSignatures().length !== 1) {
      record.gap = 'missing or ambiguous function declaration';
      return;
    }
    if (!typeText(type, callee) || !typeText(checker.getTypeAtLocation(node), node) ||
        node.arguments.some(arg => !typeText(checker.getTypeAtLocation(arg), arg)) ||
        signature.getParameters().some(param =>
          !typeText(checker.getTypeOfSymbolAtLocation(param, callee), callee))) {
      record.gap = 'unresolved call type';
      return;
    }
    const source = decl.getSourceFile();
    if (!source || source.isDeclarationFile || source.scriptKind !== ts.ScriptKind.ETS ||
        program.getSourceFile(source.fileName) !== source) {
      record.gap = 'declaration outside active ETS sources';
      return;
    }
    if (!locations.has(source)) {
      const captured = identify(source);
      locations.set(source, captured == null ? null : sourceLocation(captured, source));
    }
    const location = locations.get(source);
    if (!location) {
      record.gap = 'declaration outside captured inputs';
      return;
    }
    const name = location.at(decl.name.getStart(source), decl.name.getEnd());
    const range = location.at(decl.getStart(source), decl.getEnd());
    requireInput(range.start <= name.start && name.start < name.end && name.end <= range.end,
      'invalid function declaration range');
    record.declaration = {
      source_key: JSON.stringify(location.key), source_digest: [...location.digest],
      span: range, name,
    };
    return { record, signature, decl };
  }

  // Only positional, fixed-arity, non-generic top-level functions can be
  // projected without a separate argument-expansion report from the SDK.
  function fixed(decl) {
    return ts.isFunctionDeclaration(decl) && decl.parent === decl.getSourceFile() &&
      decl.body && decl.name && ts.isIdentifier(decl.name) && !decl.typeParameters?.length &&
      decl.parameters.every(p => !p.dotDotDotToken && !p.questionToken && !p.initializer &&
        ts.isIdentifier(p.name) && p.name.text !== 'this' && p.name.pos >= 0);
  }

  // Allow a nested call to serve as an argument, but never assign one ID
  // to two different original ranges. The host authorizes the dictionary
  // separately, together with this sidecar, before Pinned::project.
  const ranges = new Map();
  const owners = new Map();
  function bindOwner(decl, id) {
    requireInput(!owners.has(decl) || owners.get(decl) === id, 'inconsistent function identity');
    owners.set(decl, id);
    return located(id, span(decl.name));
  }
  function located(id, range) {
    requireInput(natural(id) && range.start < range.end &&
      (!ranges.has(id) || equal(ranges.get(id), range)), 'inconsistent call location');
    ranges.set(id, range);
    return { id, span: range };
  }

  function values(list, count) {
    return Array.isArray(list) && list.length === count &&
      Array.from(list).every(item => natural(item?.value) && natural(item?.ty)) &&
      new Set(list.map(item => item.value)).size === count;
  }

  function projectMethod(decl) {
    const range = span(decl);
    const symbol = decl.name && checker.getSymbolAtLocation(decl.name);
    if (!fixed(decl) || symbol?.declarations?.length !== 1 || symbol.declarations[0] !== decl ||
        checker.getTypeAtLocation(decl.name)?.getCallSignatures().length !== 1) {
      gap(range, 'unsupported or ambiguous function signature');
      return;
    }
    const parameterTypes = decl.parameters.map(p => checker.getTypeAtLocation(p.name));
    if (parameterTypes.some((t, i) => !typeText(t, decl.parameters[i].name))) {
      gap(range, 'unresolved parameter type');
      return;
    }
    const ids = methodIds({ declaration: decl, parameterTypes });
    if (!ids || !natural(ids.declaration) || typeof ids.static_dispatch !== 'boolean' ||
        !values(ids.parameters, decl.parameters.length)) {
      gap(range, 'missing registered method IDs or dispatch policy');
      return;
    }
    const declaration = bindOwner(decl, ids.declaration);
    const parameters = ids.parameters.map(({ value, ty }, i) =>
      [located(value, span(decl.parameters[i].name)), ty]);
    callEvents.push({ span: range, event: { Method: {
      declaration, slot: null, static_dispatch: ids.static_dispatch, concrete: true, parameters,
    } } });
  }

  function projectCall(node, { record, signature, decl }) {
    let owner = node.parent;
    while (owner && !ts.isFunctionLike(owner)) owner = owner.parent;
    if (!owner || !fixed(owner) || node.pos < owner.body.pos || node.end > owner.body.end ||
        !fixed(decl) || node.typeArguments?.length || node.arguments.some(arg => ts.isSpreadElement(arg)) ||
        node.arguments.length !== decl.parameters.length ||
        signature.getParameters().length !== node.arguments.length) {
      gap(record.span, 'unsupported owner or argument expansion');
      return;
    }
    const argumentTypes = node.arguments.map(arg => checker.getTypeAtLocation(arg));
    const parameterTypes = signature.getParameters().map(p => checker.getTypeOfSymbolAtLocation(p, node.expression));
    const ids = callIds({ call: node, owner, declaration: decl, signature, argumentTypes, parameterTypes });
    if (!ids || ![ids.owner, ids.site, ids.reference].every(natural) ||
        !values(ids.arguments, node.arguments.length)) {
      gap(record.span, 'missing registered call IDs');
      return;
    }
    // Source order equals formal order only in this restricted fragment.
    bindOwner(owner, ids.owner);
    const site = located(ids.site, record.span);
    const reference = located(ids.reference, record.reference);
    const expanded = ids.arguments.map(({ value, ty }, i) =>
      ({ value: located(value, record.arguments[i]), ty, written_position: i }));
    callEvents.push({ span: record.span, event: { Call: {
      owner: ids.owner, site, reference, receiver: null, written_count: node.arguments.length, expanded,
    } } });
  }

  function visit(node) {
    if (node.pos < 0 || node.end < 0) {
      gap(whole, 'synthetic node without original location');
      return;
    }
    if (ts.isCallExpression(node)) {
      if ([node.expression, ...node.arguments].some(child => child.pos < 0 || child.end < 0)) {
        gap(span(node), 'call operand without original location');
      } else {
        callNodes.push(node);
      }
    }
    if (methodIds && ts.isFunctionDeclaration(node) && node.parent === file) methods.push(node);
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      if (node.moduleSpecifier) moduleAt(node.moduleSpecifier);
    } else if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      gap(span(node), 'dynamic import');
    } else if (ts.isImportEqualsDeclaration(node) || ts.isImportTypeNode(node)) {
      gap(span(node), 'unsupported module reference');
    }
    if (ts.isIdentifier(node)) {
      const range = span(node);
      const name = input.bytes.toString('utf8', range.start, range.end);
      const symbol = checker.getSymbolAtLocation(node);
      const type = symbol && checker.getTypeAtLocation(node);
      const resolved = typeText(type, node);
      native.identifiers.push({ name, span: range, symbolFlags: symbol?.flags,
        typeFlags: type?.flags, rendered: resolved });
      if (!name.trim()) gap(range, 'missing identifier');
      else report.symbols.push({ name, span: range, resolved_type: resolved });
    }
    if (!typeIds && annotationIds && node.type && node.name && ts.isIdentifier(node.name) &&
        (ts.isParameter(node) || ts.isPropertyDeclaration(node) || ts.isVariableDeclaration(node))) {
      const type = checker.getTypeFromTypeNode(node.type);
      const range = span(node.type);
      const ids = typeText(type, node.type) && annotationIds({
        declaration: node, annotation: node.type, type, nameSpan: span(node.name), span: range,
      });
      if (ids && [ids.decl, ids.node, ids.ty].every(natural) &&
          new Set([ids.decl, ids.node, ids.ty]).size === 3) {
        const { decl, node: annotation, ty } = ids;
        events.push({ span: range, event: { Annotation: { decl, node: annotation, ty } } });
      } else {
        events.push({ span: range, event: 'Unresolved' });
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(file);

  // Only the registered transformer can supply exact original endpoints.
  // A missing range is never inferred by matching similar source text.
  const outputs = new Map();
  if (!Array.isArray(generated)) gap(whole, 'missing transformation inventory');
  for (const { name, text, mappings } of generated ?? []) {
    requireInput(typeof name === 'string' && name.trim() && !name.includes('\0') && !outputs.has(name) &&
      typeof text === 'string' && Buffer.from(text).toString('utf8') === text &&
      Array.isArray(mappings), 'invalid generated output');
    const position = positions(text);
    outputs.set(name, text);
    let cursor = 0;
    const add = (start, end, source) => {
      requireInput(start < end && (!source || source.start < source.end), 'empty mapping');
      report.expansions.push({ generated: name, generated_span: position(start, end), source });
    };
    for (const { start, end, original } of mappings) {
      requireInput(start >= cursor, 'overlapping generated ranges');
      if (cursor < start) add(cursor, start, null);
      add(start, end, original == null ? null : at(original.start, original.end));
      cursor = end;
    }
    if (cursor < text.length) add(cursor, text.length, null);
    requireInput(cursor > 0 || text.length > 0, 'empty generated output');
  }
  // Imports may occur after a call. Check the entire module inventory first.
  const complete = report.success && report.issues.length === 0 &&
    report.expansions.every(item => item.source !== null);
  if (typeIds && complete) {
    native.types = require('./types.cjs').project({
      ts, file, checker, span, typeText, typeIds, annotationIds, events, natural, requireInput,
    });
  }
  if (methodIds && complete) for (const decl of methods) projectMethod(decl);
  for (const node of callNodes) {
    const resolved = recordCall(node, complete);
    if (!callIds) continue;
    if (resolved) projectCall(node, resolved);
    else {
      const record = native.calls[native.calls.length - 1];
      gap(record.span, record.gap);
    }
  }
  const cfg = control && complete
    ? require('./control.cjs').project({ ts, program, file, span, whole, control, natural, requireInput })
    : null;
  // Respect suspension inferred by the SDK adapter as well as explicit
  // lowering markers. Never mutate the compiler host's operation objects.
  const suspended = new Set(cfg?.receipt.gaps.map(gap => gap.id));
  const flowResult = cfg && flow
    ? require('./flow.cjs').project({
      ts, program, file, checker, span, whole, flow, calls: callEvents, natural, requireInput,
      control: {
        ...control, complete: cfg.receipt.complete,
        operations: control.operations.map(op => suspended.has(op.id) ? { ...op, suspends: true } : op),
      },
    }) : null;
  if (flow && !cfg) native.flowGap = 'missing authorized control graph';
  // Resolve forwarding modules before hashing the shared normalized report.
  // Even an incomplete collection may have attributable import gaps.
  const routes = importIds && report.success
    ? require('./imports.cjs').project({
      ts, program, file, checker, identify, sourceLocation, report, native, call, importIds, entries,
      span, whole, pin, natural, requireInput, complete,
    }) : null;
  const bytes = json(report);
  const digest = [...hash(bytes)];
  const sidecar = events => json({ invocation: report.invocation, report: digest, events });
  const controlBytes = cfg ? sidecar(cfg.events) : null;
  const flowBytes = flowResult ? sidecar(flowResult.events) : null;
  const importBytes = routes ? sidecar(routes.events) : null;
  if (cfg) native.control = { ...cfg.receipt, sidecar: [...hash(controlBytes)] };
  if (flowResult) native.flow = { ...flowResult.receipt, sidecar: [...hash(flowBytes)] };
  if (routes) native.importSidecar = [...hash(importBytes)];
  return {
    file: { slot: input.slot, path: [...input.path] }, source: Buffer.from(input.bytes),
    native: json(native), export: bytes, generated: outputs,
    control: controlBytes,
    flow: flowBytes,
    imports: importBytes,
    importGaps: routes?.importGaps ?? [],
    types: (typeIds || annotationIds) && complete ? sidecar(events) : null,
    calls: complete && callEvents.length ? sidecar(callEvents) : null,
  };
}

module.exports = { collect };
