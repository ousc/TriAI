'use strict';

// Called in the original ETS Program. Never resolve a path through node,
// reread a working tree, or follow a module using its spelling alone.
function project({ ts, program, file, checker, span, identify, importIds, entries, call,
  report, native, sourceLocation, pin, natural, requireInput, complete }) {
  const events = [], importGaps = [], routes = [];
  const selection = new Map(), locations = new Map(), scopes = new Map(), exported = new Map();
  const references = new Set(), locals = new Map(), signatures = new Map();
  const modules = new Set(report.modules);
  const bad = reason => { throw new Gap(reason); };
  class Gap extends Error {}
  requireInput(typeof importIds === 'function' && typeof entries === 'string', 'missing import authority');
  const rows = JSON.parse(entries);
  requireInput(Array.isArray(rows) && rows.length <= 4096, 'invalid ArkTS module entries');
  for (const row of rows) {
    requireInput(Array.isArray(row) && row.length === 3 &&
      row.every(x => typeof x === 'string' && x.trim() && !x.includes('\0')), 'invalid module entry');
    const [slot, module, path] = row;
    const id = JSON.stringify([slot, module]);
    requireInput(!selection.has(id) && path.endsWith('.ets') && !/[:\\]/.test(path) &&
      path.split('/').every(p => p && p !== '.' && p !== '..' && p.toLowerCase() !== '.git'),
      'ambiguous ArkTS module entry');
    selection.set(id, Buffer.from(path));
  }

  function locate(owner) {
    if (locations.has(owner)) return locations.get(owner);
    if (owner.scriptKind !== ts.ScriptKind.ETS || owner.isDeclarationFile ||
        program.getSourceFile(owner.fileName) !== owner) bad('not a captured ETS module');
    const input = identify(owner);
    if (!input) bad('module outside workspace');
    const loc = sourceLocation(input, owner);
    const data = { input, loc, digest:pin(Buffer.from(owner.text)),
      range: node => loc.at(node.getStart(owner), node.getEnd()) };
    locations.set(owner, data);
    return data;
  }
  const text = node => {
    if (!node || !ts.isIdentifier(node) || node.getText() !== node.text) bad('unsupported identifier');
    return node.text;
  };
  function link(node) {
    const stmt = node.parent.parent;
    if (ts.isImportSpecifier(node)) {
      if (node.isTypeOnly || stmt.isTypeOnly || stmt.name ||
          !ts.isImportDeclaration(stmt.parent)) bad('unsupported import clause');
      return stmt.parent.moduleSpecifier;
    }
    if (!ts.isExportSpecifier(node) || node.isTypeOnly || stmt.isTypeOnly ||
        !ts.isExportDeclaration(stmt)) bad('unsupported export clause');
    return stmt.moduleSpecifier;
  }
  function destination(literal, name) {
    if (!literal || !ts.isStringLiteral(literal) || literal.getText().slice(1, -1) !== literal.text)
      bad('non-literal module');
    const module = literal.text;
    const owners = checker.getSymbolAtLocation(literal)?.declarations;
    if (owners?.length !== 1 || !ts.isSourceFile(owners[0])) bad('ambiguous or missing module');
    const owner = owners[0];
    const { input, loc, digest } = locate(owner);
    const slot = input.slot;
    if (!slot || !selection.get(JSON.stringify([slot,module]))?.equals(input.path))
      bad('module outside locked entry');
    if (!Object.hasOwn(call.declarations, module) ||
        digest !== call.declarations[module]) bad('module snapshot changed');
    return { owner, key: { slot,module,name }, revision: input.commit, tree: input.tree,
      path: [...input.path], digest: [...loc.digest] };
  }

  function exportedName(owner, name) {
    const matches = [];
    for (const stmt of owner.statements) {
      if (--scans < 0) bad('module scan limit');
      if (ts.isFunctionDeclaration(stmt) && stmt.name?.text === name &&
          stmt.modifiers?.some(m => m.kind === ts.SyntaxKind.ExportKeyword)) matches.push(stmt);
      if (!ts.isExportDeclaration(stmt)) continue;
      if (!stmt.exportClause || !ts.isNamedExports(stmt.exportClause)) bad('unresolved star export');
      for (const spec of stmt.exportClause.elements) {
        if (--scans < 0) bad('module scan limit');
        if (spec.name.text === name) matches.push(spec);
      }
    }
    if (matches.length !== 1) bad('ambiguous or missing export');
    const exposed = matches[0];
    if (ts.isFunctionDeclaration(exposed)) return { exposed, terminal: exposed };
    const literal = link(exposed);
    const original = text(exposed.propertyName ?? exposed.name);
    if (literal) return { exposed, literal, original };
    const local = [];
    for (const stmt of owner.statements) {
      if (--scans < 0) bad('module scan limit');
      if (ts.isFunctionDeclaration(stmt) && stmt.name?.text === original) local.push(stmt);
      const list = ts.isImportDeclaration(stmt) && stmt.importClause?.namedBindings;
      if (list && ts.isNamedImports(list)) {
        for (const spec of list.elements) {
          if (--scans < 0) bad('module scan limit');
          if (spec.name.text === original) local.push(spec);
        }
      }
    }
    if (local.length !== 1) bad('ambiguous or missing local export');
    if (ts.isFunctionDeclaration(local[0])) return { exposed, terminal: local[0] };
    return { exposed, literal: link(local[0]), original: text(local[0].propertyName ?? local[0].name) };
  }

  let budget = 65536, scans = 2000000;
  function trace(spec, use, symbol) {
    if (!complete || !report.success || report.issues.length) bad('incomplete compiler report');
    const visited = new Set([file]), path = [];
    let literal = link(spec), name = text(spec.propertyName ?? spec.name);
    for (;;) {
      if (path.length >= 64 || --budget < 0) bad('import depth or work limit');
      const step = destination(literal,name);
      const { owner, key } = step;
      if (visited.has(owner)) bad('re-export cycle');
      visited.add(owner);
      const { exposed, terminal, literal: next, original } = exportedName(owner,name);
      const { range } = locate(owner);
      const id = JSON.stringify(key);
      if (!scopes.has(id)) {
        const ids = importIds({ kind:'export', key:{...key}, file:owner, node:exposed.name,
          span:range(exposed.name) });
        if (!natural(ids?.scope)) bad('missing export scope');
        scopes.set(id, ids.scope);
      }
      const scope = scopes.get(id);
      path.push({ ...step, scope });
      if (!terminal) { literal = next; name = original; continue; }
      const decls = checker.getAliasedSymbol(symbol)?.declarations;
      if (!terminal.body || !terminal.name || decls?.length !== 1 || decls[0] !== terminal ||
          terminal.modifiers?.some(m => m.kind === ts.SyntaxKind.DefaultKeyword))
        bad('compiler target mismatch');
      if (ts.isCallExpression(use.parent) && use.parent.expression === use) {
        const record = signatures.get(span(use).start);
        if (use.parent.questionDotToken || checker.getResolvedSignature(use.parent)?.getDeclaration() !== terminal ||
            !record?.declaration || record.declaration.source_key !== JSON.stringify(locate(owner).loc.key) ||
            record.declaration.name.start !== range(terminal.name).start ||
            record.declaration.name.end !== range(terminal.name).end)
          bad('unresolved call declaration');
      }
      const ids = importIds({ kind:'declaration', file:owner, node:terminal.name, span:range(terminal.name) });
      if (!natural(ids?.declaration)) bad('missing declaration identity');
      return { path, declaration:ids.declaration, terminal:range(terminal.name) };
    }
  }

  for (const record of native.calls) {
    if (!record.reference) continue;
    signatures.set(record.reference.start, record);
  }
  const skipped = (node,reason) => importGaps.push({ span:span(node),reason });
  for (const stmt of file.statements) {
    if (!ts.isImportDeclaration(stmt)) continue;
    const bindings = stmt.importClause?.namedBindings;
    if (!bindings || !ts.isNamedImports(bindings) || stmt.importClause.name ||
        stmt.importClause.isTypeOnly) { skipped(stmt,'unsupported import clause'); continue; }
    for (const spec of bindings.elements) {
      const name = spec.name.text;
      locals.set(name, locals.has(name) ? null : spec);
    }
  }
  const use = node => {
    if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      skipped(node,'dynamic import');
      return;
    }
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) return;
    if (ts.isIdentifier(node) && locals.has(node.text)) {
      const spec = locals.get(node.text);
      const symbol = checker.getSymbolAtLocation(node);
      if (!spec) { skipped(node,'ambiguous local import'); return; }
      if (!symbol || symbol.declarations?.length !== 1) { skipped(node,'unresolved import symbol'); return; }
      // A parameter or local declaration shadowing an import is not a use.
      if (symbol.declarations[0] !== spec) return;
      try {
        if (!(symbol.flags & ts.SymbolFlags.Alias)) bad('unresolved imported alias');
        const localName = text(node);
        const { path, declaration, terminal } = trace(spec,node,symbol);
        const at = span(node);
        const ids = importIds({ kind:'reference',node,file,span:{...at},localName });
        if (!natural(ids?.reference) || !natural(ids.localScope) || references.has(ids.reference))
          bad('missing or repeated import occurrence');
        const chain = new Set([ids.localScope]);
        for (const step of path) {
          if (chain.has(step.scope)) bad('cyclic export scope');
          chain.add(step.scope);
        }
        const staged = [];
        for (let i=0; i<path.length; ++i) {
          const {key,revision,scope} = path[i];
          const target = i+1===path.length ? { Declaration:declaration } : { Forward:path[i+1].key };
          const value = { key,revision,scope,visible:true,public:true,target };
          const id = JSON.stringify(key);
          requireInput(!exported.has(id) || exported.get(id) === JSON.stringify(value),
            'one locked export has conflicting targets');
          if (!exported.has(id)) staged.push([id,value]);
        }
        for (const [id,value] of staged) {
          exported.set(id,JSON.stringify(value));
          events.push({span:at,event:{Export:value}});
          if (!modules.has(value.key.module)) {
            modules.add(value.key.module);
            report.modules.push(value.key.module);
          }
        }
        references.add(ids.reference);
        events.push({span:at,event:{Import:{
          reference:ids.reference,local_scope:ids.localScope,local_name:localName,dynamic:false,
          search:[path[0].key],compiler_target:declaration,
        }}});
        routes.push({ span:at,reference:ids.reference,declaration,terminal,
          path:path.map(({owner,...record})=>record) });
      } catch (error) {
        if (!(error instanceof Gap)) throw error;
        skipped(node,error.message);
      }
      return;
    }
    ts.forEachChild(node,use);
  };
  use(file);
  native.imports = {format:'triai-arkts-imports/1',routes,gaps:importGaps};
  return { events,importGaps };
}

module.exports = { project };
