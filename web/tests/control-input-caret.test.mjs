import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const root = resolve(import.meta.dir, '../..');
const textJs = readFileSync(resolve(root, 'web/src/control/text.js'), 'utf8');
const textareaJs = readFileSync(resolve(root, 'web/src/control/textarea.js'), 'utf8');
const ordinaryRs = readFileSync(resolve(root, 'web/src/control/ordinary.rs'), 'utf8');
const controlRs = readFileSync(resolve(root, 'web/src/control.rs'), 'utf8');
const textRs = readFileSync(resolve(root, 'web/src/control/text.rs'), 'utf8');

/** Minimal mock of an HTMLInputElement / HTMLTextAreaElement implementing HTML selection APIs. */
function makeControl({ tag = 'input', type = 'text', value = 'abcdef', active = true } = {}) {
  const selectionTypes = new Set(['text', 'search', 'url', 'tel', 'password']);
  const supportsSelection = tag === 'textarea' || selectionTypes.has(type);
  let _value = value;
  let _start = supportsSelection ? 0 : null;
  let _end = supportsSelection ? 0 : null;
  let _dir = supportsSelection ? 'none' : null;
  let rawValueSets = 0;

  const doc = { activeElement: null };
  const el = {
    localName: tag,
    type,
    ownerDocument: doc,
    composing: false,
    model: value,
    _heard: undefined,
    get rawValueSets() {
      return rawValueSets;
    },
    get value() {
      return _value;
    },
    set value(v) {
      rawValueSets++;
      _value = String(v);
      // Matches browser DOM behavior: assigning `.value` jumps caret to end!
      if (supportsSelection) {
        _start = _value.length;
        _end = _value.length;
        _dir = 'none';
      }
    },
    get selectionStart() {
      if (!supportsSelection) {
        throw new DOMException(
          `Failed to read the 'selectionStart' property from 'HTMLInputElement': The input element's type ('${type}') does not support selection.`,
          'InvalidStateError'
        );
      }
      return _start;
    },
    get selectionEnd() {
      if (!supportsSelection) {
        throw new DOMException(
          `Failed to read the 'selectionEnd' property from 'HTMLInputElement': The input element's type ('${type}') does not support selection.`,
          'InvalidStateError'
        );
      }
      return _end;
    },
    get selectionDirection() {
      if (!supportsSelection) {
        throw new DOMException(
          `Failed to read the 'selectionDirection' property from 'HTMLInputElement': The input element's type ('${type}') does not support selection.`,
          'InvalidStateError'
        );
      }
      return _dir;
    },
    setRangeText(replacement, start, end, selectMode = 'preserve') {
      if (!supportsSelection) {
        throw new DOMException(
          `Failed to execute 'setRangeText' on 'HTMLInputElement': The input element's type ('${type}') does not support selection.`,
          'InvalidStateError'
        );
      }
      const rep = String(replacement);
      _value = _value.slice(0, start) + rep + _value.slice(end);
      if (selectMode === 'preserve') {
        const delta = rep.length - (end - start);
        if (_start > end) _start += delta;
        else if (_start > start) _start = start + rep.length;
        if (_end > end) _end += delta;
        else if (_end > start) _end = start + rep.length;
      }
    },
    setSelectionRange(start, end, direction = 'none') {
      if (!supportsSelection) {
        throw new DOMException(
          `Failed to execute 'setSelectionRange' on 'HTMLInputElement': The input element's type ('${type}') does not support selection.`,
          'InvalidStateError'
        );
      }
      _start = Math.max(0, Math.min(start, _value.length));
      _end = Math.max(0, Math.min(end, _value.length));
      _dir = direction;
    },
  };
  if (active) doc.activeElement = el;
  return el;
}

function buildTextRepair() {
  // Compile the single-line controlRepair from web/src/control/text.js + textarea.js (if wired).
  const usesHelper = textJs.includes('writeTextarea(') || textJs.includes('/*control.write*/');
  const writeExpr = textJs.includes('/*control.write*/')
    ? 'writeTextarea(n,n.model);'
    : '';
  const body = textJs
    .replace('/*control.replay*/', '')
    .replace('/*control.guard*/', '')
    .replace('/*control.hold*/', '')
    .replace('/*control.repaint*/', '')
    .replace('/*control.write*/', writeExpr)
    .replace('/*control.work*/', '')
    .replace('/*control.gone*/', '')
    .replace('/*control.plain*/', '')
    .replace('/*control.blocked*/', '')
    .replace('/*control.resume*/', '')
    .replace('/*control.heard*/', '')
    .replace('/*control.live*/', '')
    .replace('/*control.ime*/', '')
    .replace('/*control.observed*/', '')
    .replace('/*control.start*/', '')
    .replace('/*control.initial*/', 'undefined')
    .replace('/*control.retired*/', '')
    .replace('/*control.end*/', '')
    .replace('/*control.release*/', '');
  const helper = usesHelper ? textareaJs : '';
  return new Function(`${helper}\n${body}\nreturn { controlRepair, controlPublish };`)();
}

test('single-line text.js controlPublish preserves caret on focused <input type="text">', () => {
  const { controlPublish } = buildTextRepair();
  const input = makeControl({ tag: 'input', type: 'text', value: 'abcdef', active: true });
  input.setSelectionRange(2, 2, 'forward');

  controlPublish(input, 'abcXYZdef');

  expect(input.value).toBe('abcXYZdef');
  expect([input.selectionStart, input.selectionEnd, input.selectionDirection]).toEqual([2, 2, 'forward']);
});

test('single-line text.js controlPublish preserves caret after inserted prefix', () => {
  const { controlPublish } = buildTextRepair();
  const input = makeControl({ tag: 'input', type: 'text', value: 'world', active: true });
  input.setSelectionRange(3, 5, 'forward');

  controlPublish(input, 'hello world');

  expect(input.value).toBe('hello world');
  expect([input.selectionStart, input.selectionEnd, input.selectionDirection]).toEqual([9, 11, 'forward']);
});

test('single-line text.js controlPublish does not throw InvalidStateError on type="email" or "number" or "date"', () => {
  const { controlPublish } = buildTextRepair();
  for (const type of ['email', 'number', 'date', 'range', 'color']) {
    const input = makeControl({ tag: 'input', type, value: '123', active: true });
    expect(() => controlPublish(input, '456')).not.toThrow();
    expect(input.value).toBe('456');
  }
});

test('writeTextarea safely handles non-selectable input types (email/number/date) and preserves caret on text/search/url/tel/password', () => {
  const writeTextarea = new Function(`${textareaJs}\nreturn writeTextarea;`)();
  for (const type of ['text', 'search', 'url', 'tel', 'password']) {
    const input = makeControl({ tag: 'input', type, value: 'abcdef', active: true });
    input.setSelectionRange(2, 2, 'forward');
    writeTextarea(input, 'abcXYZdef');
    expect(input.value).toBe('abcXYZdef');
    expect([input.selectionStart, input.selectionEnd, input.selectionDirection]).toEqual([2, 2, 'forward']);
  }
  for (const type of ['email', 'number', 'date']) {
    const input = makeControl({ tag: 'input', type, value: 'a@b.c', active: true });
    expect(() => writeTextarea(input, 'x@y.z')).not.toThrow();
    expect(input.value).toBe('x@y.z');
  }
});

test('ordinary.rs and control.rs do not restrict caret preservation to textarea only', () => {
  expect(ordinaryRs).not.toContain("if(n.localName==='textarea')writeTextarea(n,n.model);else n.value=n.model;");
  expect(controlRs).not.toContain("if(n.localName==='textarea')writeTextarea(n,n.model);else n.value=n.model;");
  // text.rs links the caret-preserving writer for single-line text controls as well.
  expect(textRs).toContain('textarea.js');
});

// The styled Markdown field over a plain element. It has no reader here, so its one run is its source.
function makeStyledEditor(maxLength, value) {
  const handlers = new Map();
  const attributes = new Map([['maxlength', String(maxLength)], ['data-exact-editor', '']]);
  const element = () => ({
    style: {},
    textContent: '',
    isConnected: true,
    setAttribute: (name, text) => attributes.set(name, text),
    getAttribute: (name) => attributes.get(name) ?? null,
    hasAttribute: (name) => attributes.has(name),
    append(node) { this.firstChild = node; },
    addEventListener: (type, run) => handlers.set(type, [...(handlers.get(type) ?? []), run]),
    dispatchEvent(event) { for (const run of handlers.get(event.type) ?? []) run(event); },
    replaceChildren(...nodes) { this.textContent = nodes.map((n) => n.firstChild?.data ?? '').join(''); },
  });
  const document = {
    activeElement: null,
    createElement: () => Object.assign(element(), { contentEditable: 'plaintext-only' }),
    createTextNode: (data) => ({ data }),
    createRange: () => ({ setStart() {}, setEnd() {} }),
    getSelection: () => null,
    addEventListener() {},
  };
  const sources = ['editor.js', 'styled_editor.js'].map((f) => readFileSync(resolve(root, 'web/src', f), 'utf8'));
  const { styledEditor, replaceEditor } = new Function('document', 'r', 'InputEvent', 'liveReader',
    `${sources.join('\n')}\nreturn {styledEditor, replaceEditor};`)(document, { addEventListener() {} }, Event, undefined);
  const field = styledEditor();
  field.focus = () => { document.activeElement = field; };
  field.value = value;
  return {
    field,
    document,
    // The browser edits the visible text before it reports the input.
    edit(text) {
      field.textContent = text;
      for (const run of handlers.get('input')) run({ isTrusted: true, inputType: 'deleteContentBackward' });
      return field.value;
    },
    command(text) {
      replaceEditor(field, text, [0, 0], 0, field.value.length);
      return field.value;
    },
  };
}

test('a styled Markdown field over its maxlength can be shortened and cannot grow', () => {
  const { field, document, edit, command } = makeStyledEditor(5, 'hello world');
  expect(edit('hello worldx')).toBe('hello world');
  expect(field.textContent).toBe('hello world');
  expect(edit('hello worl')).toBe('hello worl');
  expect(edit('hello wor!')).toBe('hello worl');
  expect(command('hello wor!!')).toBe('hello worl');
  expect(document.activeElement).toBeNull();
  expect(command('hello wo')).toBe('hello wo');
  expect(document.activeElement).toBe(field);
  expect(edit('hello')).toBe('hello');
  expect(edit('hello!')).toBe('hello');
});

// Chrome cuts the text that `insertText` adds at the field's limit, after it has removed the selection.
test('a toolbar command leaves a native field over its maxlength as it was', () => {
  const field = {
    maxLength: 12,
    value: 'x **hello** world',
    focus() { document.activeElement = field; },
    setSelectionRange(start, end) { [field.selectionStart, field.selectionEnd] = [start, end]; },
    dispatchEvent() {},
  };
  let heard = () => {};
  const document = {
    activeElement: null,
    execCommand(_, __, text) {
      const before = field.value.slice(0, field.selectionStart), after = field.value.slice(field.selectionEnd);
      field.value = before + text.slice(0, Math.max(0, field.maxLength - before.length - after.length)) + after;
      heard({ target: field });
    },
  };
  const window = { addEventListener: (_, run) => { heard = run; }, removeEventListener() {} };
  const source = readFileSync(resolve(root, 'web/src/editor.js'), 'utf8');
  const replaceEditor = new Function('document', 'window', 'r', `${source}\nreturn replaceEditor;`)(document, window, { addEventListener() {} });
  replaceEditor(field, 'x hello world', [2, 7], 2, 11);
  expect(field.value).toBe('x **hello** world');
  field.maxLength = 13;
  replaceEditor(field, 'x hello world', [2, 7], 2, 11);
  expect(field.value).toBe('x hello world');
});
