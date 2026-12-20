import { parseAst } from 'rolldown/parseAst';

const globals = new Set(`
  Array Boolean Date Error Infinity JSON Map Math NaN Number Object Promise Proxy RangeError
  RegExp Set String Symbol TypeError URL URLSearchParams WeakMap WeakSet undefined
  AbortController Blob CSS CustomEvent DOMException Element Event FormData Headers
  HTMLElement HTMLInputElement IntersectionObserver MutationObserver Node ResizeObserver
  TextDecoder TextEncoder Uint32Array
  addEventListener cancelAnimationFrame clearTimeout console crypto document fetch
  getComputedStyle globalThis history innerHeight innerWidth location matchMedia navigation navigator origin
  performance queueMicrotask removeEventListener requestAnimationFrame scrollTo setTimeout
  structuredClone window self scrollX scrollY eval
  decodeURIComponent encodeURIComponent isFinite parseFloat parseInt
`.trim().split(/\s+/));

// A document's classic scripts share one global scope, in document order. The
// region modules its import map authenticates are each read in a module scope of
// their own, after every classic script: their free names must be globals. This
// walks lexical scopes and does not execute code. The guard exceptions follow
// direct calls, parameter writes and indexed reads within one script or module.

function scope(parent, variable = false) {
  const result = { parent, names: new Map() };
  result.variable = variable ? result : parent.variable;
  return result;
}

function typedGuard(test, when) {
  if (test.type !== 'BinaryExpression' || test.left.operator !== 'typeof' ||
      test.left.argument.type !== 'Identifier') return;
  if ((test.operator === '===' && (when ? test.right.value === 'function' : test.right.value === 'undefined')) ||
      (test.operator === '!==' && when && test.right.value === 'undefined')) return test.left.argument.name;
}

function cacheTag(test, tag) {
  const {left, right, operator} = test;
  return test.type === 'BinaryExpression' && operator === '===' && right.value === tag &&
    left.type === 'MemberExpression' && left.computed &&
    left.object.name === 'key' && left.property.value === 0;
}

function emptyArray(node) {
  return node?.type === 'ArrayExpression' && !node.elements.length;
}

function numericIndex(node) {
  return node?.type === 'Literal' && Number.isSafeInteger(node.value) && node.value >= 0;
}

function writeIndex(node, current) {
  return numericIndex(node) ||
    node?.type === 'Identifier' && node.name === 'i' && current.variable.writeIndex;
}

function noMutationWrite(test, current) {
  return test.type === 'BinaryExpression' && test.operator === '>=' && test.right.value === 0 &&
    test.left.type === 'MemberExpression' && test.left.computed && test.left.object.name === 'writes' &&
    writeIndex(test.left.property, current);
}

// readRegion returns the text of a published classic script or region module.
export function inspect(html, readRegion) {
  const root = scope(null, true);
  const failed = new Set(), modules = new Map();
  let references, mutationWrites, editQueues, otherCacheTag;
  let scripts = 0, asset;

  function diagnostic(message, file = asset) {
    failed.add(file ? file + ': ' + message : message);
  }

  function lookupBinding(current, name) {
    for (let owner = current; owner; owner = owner.parent)
      if (owner.names.has(name)) return owner;
  }

  function declare(current, name, kind) {
    const previous = current.names.get(name);
    if (previous && (kind !== 'var' || previous !== 'var')) diagnostic('duplicate declaration ' + name);
    current.names.set(name, kind);
  }

  function guarded(node, current, name, index) {
    if (!name) return visit(node, current);
    const branch = scope(current);
    branch.guard = name;
    branch.guardIndex = index;
    visit(node, branch);
  }

  function pattern(node, binding, current, kind) {
    if (!node) return;
    switch (node.type) {
      case 'Identifier': declare(binding, node.name, kind); break;
      case 'RestElement': pattern(node.argument, binding, current, kind); break;
      case 'AssignmentPattern':
        pattern(node.left, binding, current, kind);
        visit(node.right, current);
        break;
      case 'ArrayPattern':
        for (const child of node.elements) pattern(child, binding, current, kind);
        break;
      case 'ObjectPattern':
        for (const property of node.properties) {
          if (property.computed) visit(property.key, current);
          pattern(property.value ?? property.argument, binding, current, kind);
        }
        break;
      default: throw Error(`Unknown binding pattern ${node.type}`);
    }
  }

  function functionBody(node, current) {
    const fn = scope(current, true);
    fn.regionMembers = node.type === 'FunctionDeclaration' && node.id?.name === 'region' &&
      node.params[5]?.name === 'members';
    fn.writeIndex = node.type === 'FunctionDeclaration' && node.id?.name === 'applyWrite' &&
      node.params[0]?.name === 'i';
    fn.editWriter = node.type === 'FunctionDeclaration' && node.id?.name === 'write' &&
      node.params[0]?.name === 'i' && node.params[1]?.name === 'v';
    if (node.type === 'FunctionExpression' && node.id) fn.names.set(node.id.name, 'self');
    if (node.type !== 'ArrowFunctionExpression') fn.names.set('arguments', 'implicit');
    for (const param of node.params) pattern(param, fn, fn, 'parameter');
    visit(node.body, fn);
  }

  function visit(node, current, target = false) {
    if (!node?.type) return;
    switch (node.type) {
      case 'Identifier':
        references.push([node.name, current, asset, true, target]);
        return;
      case 'UnaryExpression':
        if (node.operator !== 'typeof' || node.argument.type !== 'Identifier')
          visit(node.argument, current, node.operator === 'delete');
        return;
      case 'UpdateExpression':
        visit(node.argument, current, true);
        return;
      case 'AssignmentExpression':
      case 'AssignmentPattern':
        if (node.operator === '=' && node.left.name === 'edits' && emptyArray(node.right))
          references.push(['edits', current, asset, false]);
        else visit(node.left, current, true);
        visit(node.right, current);
        return;
      case 'IfStatement':
        visit(node.test, current);
        if (noMutationWrite(node.test, current))
          guarded(node.consequent, current, 'ended:writes', node.test.left.property);
        else guarded(node.consequent, current, typedGuard(node.test, true));
        guarded(node.alternate, current, typedGuard(node.test, false));
        return;
      case 'LogicalExpression':
        visit(node.left, current);
        guarded(node.right, current, node.operator !== '??' && typedGuard(node.left, node.operator === '&&'));
        return;
      case 'ConditionalExpression': {
        visit(node.test, current);
        guarded(node.consequent, current, node.test.name === 'members' && current.variable.regionMembers
          ? 'scopeCovered:members' : undefined);
        // scopeUse records only binding and region entries when the derive cache is absent.
        const other = node.alternate;
        if (cacheTag(node.test, 'b') && other.type === 'ConditionalExpression' && cacheTag(other.test, 'r')) {
          visit(other.test, current);
          visit(other.consequent, current);
          guarded(other.alternate, current, 'deriveCache:scopeUse');
        } else visit(other, current);
        return;
      }
      case 'CallExpression':
        if (node.callee.name === 'scopeUse' && !['b', 'r'].includes(node.arguments[0]?.value)) otherCacheTag = true;
        if (node.callee.name === 'region') {
          const members = node.arguments[5];
          const hasMembers = node.arguments.some(arg => arg.type === 'SpreadElement') ||
            !!(members && members.value !== null);
          references.push(['region', current, asset, hasMembers]);
        } else if (node.callee.name === 'applyWrite') {
          const index = node.arguments[0];
          const loop = lookupBinding(current, 'i');
          const queue = lookupBinding(lookupBinding(current, 'applyWrite'), 'edits');
          const indexed = numericIndex(index) ||
            index?.type === 'Identifier' && index.name === 'i' && loop?.editIndex && queue &&
              lookupBinding(loop, 'edits') === queue;
          references.push(['applyWrite', current, asset, !indexed]);
        } else if (node.callee.name === 'write') {
          references.push(['write', current, asset, !numericIndex(node.arguments[0])]);
        } else if (node.callee.object?.name === 'edits' && node.callee.property?.name === 'push' &&
            !node.callee.computed && current.variable.editWriter) {
          const [pair] = node.arguments;
          const canonical = node.arguments.length === 1 && pair?.type === 'ArrayExpression' &&
            pair.elements.length === 2 && pair.elements[0]?.name === 'i' && pair.elements[1]?.name === 'v' &&
            lookupBinding(current, 'i') === current.variable && lookupBinding(current, 'v') === current.variable;
          references.push(['edits', current, asset, !canonical]);
        } else {
          visit(node.callee, current, node.callee.type === 'MemberExpression');
        }
        for (const arg of node.arguments) visit(arg, current);
        return;
      case 'PrivateIdentifier': return;
      case 'FunctionDeclaration':
        // A module's default export may be an anonymous declaration.
        if (node.id) declare(current, node.id.name, 'function');
        functionBody(node, current);
        return;
      case 'FunctionExpression':
      case 'ArrowFunctionExpression':
        functionBody(node, current);
        return;
      case 'VariableDeclaration':
        for (const {id, init} of node.declarations) {
          visit(init, current);
          pattern(id, node.kind === 'var' ? current.variable : current, current, node.kind);
          if (id.name === 'edits' && node.kind !== 'var' && emptyArray(init)) editQueues.add(current);
          if (id.name === 'writes' && node.kind === 'const' && init?.type === 'ArrayExpression' &&
              init.elements.every(entry => entry?.type === 'UnaryExpression' &&
                entry.operator === '-' && entry.argument.value === 1)) mutationWrites.add(current);
        }
        return;
      case 'ClassDeclaration':
      case 'ClassExpression':
        if (node.type === 'ClassDeclaration') declare(current, node.id.name, 'class');
        current = scope(current);
        if (node.id) current.names.set(node.id.name, 'self');
        visit(node.superClass, current);
        visit(node.body, current);
        return;
      case 'CatchClause':
        current = scope(current);
        pattern(node.param, current, current, 'catch');
        visit(node.body, current);
        return;
      case 'BlockStatement':
      case 'ForStatement':
      case 'SwitchStatement':
        current = scope(current);
        break;
      case 'ForInStatement':
      case 'ForOfStatement':
        current = scope(current);
        visit(node.left, current, true);
        if (node.type === 'ForOfStatement' && node.right.name === 'edits' && node.left.kind === 'const') {
          const pattern = node.left.declarations[0]?.id;
          current.editIndex = pattern?.type === 'ArrayPattern' &&
            pattern.elements[0]?.name === 'i' && pattern.elements[1]?.name === 'v';
        }
        if (current.editIndex) references.push(['edits', current, asset, false]);
        else visit(node.right, current);
        visit(node.body, current);
        return;
      case 'MemberExpression':
        if (!target && node.computed && node.object.name === 'writes' && writeIndex(node.property, current))
          references.push(['writes', current, asset]);
        else visit(node.object, current);
        if (node.computed) visit(node.property, current);
        return;
      case 'Property':
      case 'PropertyDefinition':
      case 'MethodDefinition':
        if (node.computed) visit(node.key, current);
        visit(node.value, current, target);
        return;
      case 'ImportDeclaration':
        for (const specifier of node.specifiers) declare(current, specifier.local.name, 'import');
        return;
      case 'LabeledStatement': visit(node.body, current); return;
      case 'BreakStatement':
      case 'ContinueStatement':
      case 'MetaProperty':
        return;
    }
    for (const child of Object.values(node)) {
      if (Array.isArray(child)) for (const entry of child) visit(entry, current, target);
      else visit(child, current, target);
    }
  }

  function check(parse, start) {
    references = [];
    mutationWrites = new Set();
    editQueues = new Set();
    otherCacheTag = false;
    try {
      visit(parse(), start);
    } catch (error) {
      if (asset) diagnostic(error.message);
      else failed.add(`script ${scripts}: ${error.message}`);
    }
    function unsafeBindings(name, assignmentsOnly = false) {
      return new Set(references.flatMap(([reference, current, , unsafe, target]) =>
        reference === name && (assignmentsOnly ? target : unsafe) ? [lookupBinding(current, name)] : []));
    }
    const memberReaders = unsafeBindings('region'), writeTableChanges = unsafeBindings('writes');
    const memberChanges = unsafeBindings('members', true);
    const indexChanges = unsafeBindings('i', true), unprovedCalls = unsafeBindings('applyWrite');
    const unprovedWrites = unsafeBindings('write');
    const queueChanges = unsafeBindings('edits');
    for (const owner of indexChanges)
      if (owner?.editWriter) queueChanges.add(lookupBinding(owner, 'edits'));
    for (const [name, current, file] of references) {
      if (globals.has(name)) continue;
      let owner = current;
      while (owner && !owner.names.has(name) && owner.guard !== name) {
        if (!otherCacheTag && name === 'deriveCache' && owner.guard === 'deriveCache:scopeUse') break;
        // A region cannot read members when all its uses are calls without a reader.
        if (name === 'scopeCovered' && owner.guard === 'scopeCovered:members' &&
            lookupBinding(owner, 'members') === owner.variable &&
            !memberChanges.has(owner.variable) &&
            !memberReaders.has(lookupBinding(owner.variable.parent, 'region'))) break;
        // The all-minus-one table must have no writes, calls or escapes.
        if (name === 'ended' && owner.guard === 'ended:writes') {
          const binding = lookupBinding(owner, 'writes');
          const functionScope = owner.variable.parent;
          const queue = lookupBinding(functionScope, 'edits');
          const safeQueue = !queue || editQueues.has(queue) && !queueChanges.has(queue);
          const indexed = numericIndex(owner.guardIndex) ||
            lookupBinding(owner, 'i') === owner.variable && !indexChanges.has(owner.variable) &&
            !unprovedCalls.has(lookupBinding(functionScope, 'applyWrite')) &&
            !unprovedWrites.has(lookupBinding(functionScope, 'write')) && safeQueue;
          if (indexed && mutationWrites.has(binding) && !writeTableChanges.has(binding)) break;
        }
        owner = owner.parent;
      }
      if (!owner) diagnostic(name, file);
    }
  }

  for (const [, attributes, source] of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)) {
    if (/\btype\s*=\s*["']?(?:application\/json|application\/ld\+json)/i.test(attributes)) continue;
    // An import map is data: it names, by URL, every module the document may load.
    if (/\btype\s*=\s*["']?importmap\b/i.test(attributes)) {
      try {
        for (const url of Object.keys(JSON.parse(source).integrity ?? {})) modules.set(url, undefined);
      } catch (error) {
        failed.add('import map: ' + error.message);
      }
      continue;
    }
    const module = /\btype\s*=\s*["']?module\b/i.test(attributes);
    const src = attributes.match(/\bsrc\s*=\s*["']?([^"'\s>]+)/i)?.[1];
    if (src && (module || !readRegion || !/^\/regions\/[\w-]{43}\.js$/.test(src))) continue;
    const text = src ? readRegion(src) : source;
    if (text === undefined) {
      diagnostic('missing region file', src);
      continue;
    }
    scripts++;
    asset = src;
    check(() => parseAst(text), module ? scope(root, true) : root);
    asset = undefined;
  }
  for (const url of [...modules.keys()].sort()) {
    if (!readRegion) break;
    const source = readRegion(url);
    asset = url;
    if (source === undefined) diagnostic('missing region file');
    else check(() => {
      const program = parseAst(source);
      const exported = program.body.find(node => node.type === 'ExportDefaultDeclaration')?.declaration;
      modules.set(url, exported?.type === 'ArrowFunctionExpression' ? 'template'
        : exported?.type === 'FunctionDeclaration' ? 'continuation' : 'module');
      return program;
    }, scope(root, true));
    asset = undefined;
  }
  return {scripts, modules, errors: [...failed].sort()};
}
