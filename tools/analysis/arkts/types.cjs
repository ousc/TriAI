'use strict';

// Only the already selected SDK program may supply symbols and types.
// typeIds is a host dictionary lookup, never a resolver. Return null for
// any unknown identity. 'type' => { id, sealed } (nominal head, including
// type parameters); 'node' and 'substitution' => a safe integer.
function project({ ts, file, checker, span, typeText, typeIds, annotationIds, events, natural, requireInput }) {
  const native = [];
  const names = new Map();
  const values = new Map();
  const identities = new Map();
  const annotations = new Map();
  const owners = [];
  const members = [];
  const emit = (node, event) => events.push({ span: span(node), event });
  const unresolved = (node, reason) => {
    native.push({ span: span(node), reason });
    emit(node, 'Unresolved');
  };
  const nodeId = (node, role) => {
    const id = typeIds({ kind: 'node', node, role, span: span(node) });
    if (!natural(id)) return null;
    requireInput(!names.has(node) || names.get(node) === id, 'inconsistent type occurrence');
    names.set(node, id);
    return id;
  };
  const unique = symbol => symbol?.declarations?.length === 1 ? symbol.declarations[0] : null;
  const argumentsOf = type => {
    if (!(type.flags & ts.TypeFlags.Object) || !(type.objectFlags & ts.ObjectFlags.Reference)) return [];
    return checker.getTypeArguments(type);
  };
  function head(type, node) {
    const text = typeText(type, node);
    if (!text || type.aliasSymbol || type.flags & (ts.TypeFlags.Union | ts.TypeFlags.Intersection |
        ts.TypeFlags.Conditional | ts.TypeFlags.IndexedAccess | ts.TypeFlags.Never)) return null;
    if (type.flags & ts.TypeFlags.Object) {
      const declaration = unique(type.symbol);
      if (!declaration || !(ts.isClassDeclaration(declaration) || ts.isInterfaceDeclaration(declaration))) return null;
    }
    const base = type.flags & ts.TypeFlags.Object ? checker.getDeclaredTypeOfSymbol(type.symbol) : type;
    if (!typeText(base, node)) return null;
    const mapped = typeIds({ kind: 'type', type: base, instance: type, node, span: span(node) });
    if (!natural(mapped?.id) || typeof mapped.sealed !== 'boolean') return null;
    const { id, sealed } = mapped;
    requireInput(!identities.has(id) || identities.get(id) === base, 'collapsed type identity');
    identities.set(id, base);
    const old = values.get(base);
    requireInput(!old || (old.id === id && old.sealed === sealed), 'inconsistent type identity');
    values.set(base, { id, sealed });
    emit(node, { Declaration: { id, sealed } });
    native.push({ span: span(node), id, sealed, rendered: text, flags: type.flags });
    return id;
  }

  function annotate(node) {
    const type = checker.getTypeFromTypeNode(node.type);
    const declared = checker.getSymbolAtLocation(node.name);
    if (unique(declared) !== node || !typeText(checker.getTypeAtLocation(node.name), node.name)) {
      unresolved(node.name, 'unresolved declaration');
      return;
    }
    const ty = head(type, node.type);
    const decl = nodeId(node.name, 'declaration');
    const annotation = nodeId(node.type, 'annotation');
    if (ty === null || decl === null || annotation === null ||
        new Set([decl, annotation, ty]).size !== 3) {
      unresolved(node.type, 'missing annotation identity');
      return;
    }
    if (annotationIds) {
      const old = annotationIds({ declaration: node, annotation: node.type, type,
        nameSpan: span(node.name), span: span(node.type) });
      if (!old || old.decl !== decl || old.node !== annotation || old.ty !== ty) {
        unresolved(node.type, 'annotation dictionary mismatch');
        return;
      }
    }
    emit(node.name, { Variable: decl });
    emit(node.type, { Annotation: { decl, node: annotation, ty } });
    annotations.set(node, { type, decl });
  }

  function ownerAt(node) {
    const symbol = checker.getSymbolAtLocation(node.name);
    if (unique(symbol) !== node) return unresolved(node.name, 'missing owner');
    const type = checker.getDeclaredTypeOfSymbol(symbol);
    const owner = head(type, node.name);
    if (owner === null) return unresolved(node.name, 'unknown owner');
    for (const [position, parameter] of (node.typeParameters ?? []).entries()) {
      const parameterType = checker.getTypeAtLocation(parameter.name);
      const name = parameterType && (parameterType.flags & ts.TypeFlags.TypeParameter)
        ? head(parameterType, parameter.name) : null;
      if (name === null) {
        unresolved(parameter.name, 'unresolved type parameter');
        continue;
      }
      emit(parameter.name, { Parameter: { owner, name, position } });
    }
    for (const clause of node.heritageClauses ?? []) {
      if (clause.token !== ts.SyntaxKind.ExtendsKeyword) continue;
      const bases = checker.getBaseTypes(type) ?? [];
      for (const item of clause.types) {
        if (!ts.isIdentifier(item.expression)) {
          unresolved(item, 'unsupported base expression');
          continue;
        }
        const base = checker.getTypeAtLocation(item);
        if (!typeText(base, item) || !base.symbol) {
          unresolved(item, 'unknown base');
          continue;
        }
        const args = argumentsOf(base);
        const matches = bases.filter(b => {
          const actual = argumentsOf(b);
          return b.symbol === base.symbol && actual.length === args.length &&
            actual.every((t, i) => t === args[i]);
        });
        if (matches.length !== 1 || args.some(t => !typeText(t, item) || argumentsOf(t).length)) {
          unresolved(item, 'unresolved or nested base');
          continue;
        }
        const parent = head(base, item.expression);
        const expression = nodeId(item, 'base');
        const reference = nodeId(item.expression, 'base_reference');
        const substitution = typeIds({ kind: 'substitution', node: item, type: base,
          arguments: argumentsOf(base), span: span(item) });
        if (parent === null || expression === null || reference === null || expression === reference ||
            !natural(substitution)) {
          unresolved(item, 'missing base identity');
          continue;
        }
        emit(item, { Extends: { owner, expression, reference, parent, substitution } });
      }
    }
  }

  function memberAt(node) {
    if (!ts.isIdentifier(node.expression) || !ts.isIdentifier(node.name) || node.questionDotToken) {
      return unresolved(node, 'unsupported member receiver');
    }
    const receiverType = checker.getTypeAtLocation(node.expression);
    const receiverDecl = unique(checker.getSymbolAtLocation(node.expression));
    const annotation = annotations.get(receiverDecl);
    const member = checker.getSymbolAtLocation(node.name);
    if (!annotation || annotation.type !== receiverType || !typeText(receiverType, node.expression) ||
        !typeText(checker.getTypeAtLocation(node), node) || !unique(member) ||
        unique(checker.getPropertyOfType(receiverType, node.name.text)) !== unique(member) ||
        !annotations.has(unique(member))) {
      return unresolved(node, 'member declaration or receiver type not pinned');
    }
    const args = argumentsOf(receiverType);
    const declared = unique(receiverType.symbol);
    if (!declared || declared.getSourceFile() !== file ||
        args.length !== (declared.typeParameters?.length ?? 0) ||
        args.some(t => !typeText(t, node) || argumentsOf(t).length || t.flags & ts.TypeFlags.TypeParameter)) {
      return unresolved(node, 'unsupported receiver instantiation');
    }
    const access = nodeId(node, 'member');
    const reference = nodeId(node.name, 'member_reference');
    const receiver = nodeId(node.expression, 'receiver');
    const types = args.map(t => head(t, node.expression));
    if ([access, reference, receiver, ...types].some(id => id === null) ||
        new Set([access, receiver, reference, annotation.decl]).size !== 4) {
      return unresolved(node, 'missing member identity');
    }
    emit(node.expression, { Variable: receiver });
    emit(node.expression, { Same: [receiver, annotation.decl] });
    types.forEach((ty, position) => emit(node.expression, {
      Argument: { receiver, position, ty, depth: 1 },
    }));
    emit(node, { Member: { access, receiver, reference } });
    native.push({ span: span(node), receiver: span(node.expression), member: span(node.name),
      declaration: span(unique(member).name), arguments: types });
  }

  function visit(node) {
    if (node !== file && (node.pos < 0 || node.end < node.pos)) return;
    if ((ts.isClassDeclaration(node) || ts.isInterfaceDeclaration(node)) &&
        node.name && ts.isIdentifier(node.name)) owners.push(node);
    if (node.type && node.name && ts.isIdentifier(node.name) &&
        (ts.isParameter(node) || ts.isPropertyDeclaration(node) ||
         ts.isPropertySignature(node) || ts.isVariableDeclaration(node))) annotate(node);
    if (ts.isPropertyAccessExpression(node)) members.push(node);
    if (ts.isNumericLiteral(node) || ts.isStringLiteral(node) ||
        node.kind === ts.SyntaxKind.TrueKeyword || node.kind === ts.SyntaxKind.FalseKeyword) {
      if (node.parent && (ts.isPropertyDeclaration(node.parent) || ts.isVariableDeclaration(node.parent) ||
          ts.isParameter(node.parent)) && node.parent.initializer === node) {
        const type = checker.getTypeAtLocation(node);
        const ty = head(type, node);
        const expression = nodeId(node, 'literal');
        if (ty !== null && expression !== null) {
          emit(node, { Variable: expression });
          emit(node, { Literal: { expression, ty } });
        } else unresolved(node, 'unresolved literal');
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(file);
  owners.forEach(ownerAt);
  members.forEach(memberAt);
  return native;
}

module.exports = { project };
