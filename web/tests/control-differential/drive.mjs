import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fixtureReady } from '../support/browser.mjs';
import { isMark, keys } from './generate.mjs';

import { attach, once } from '../support/differential.mjs';

const observe = 'if(input){n._shown=p;';
const ended = 'if(change&&n._ended!==undefined&&n._ended===n._edit)';
export const mutations = {
  'final clamp': [['return Math.min(hi,Math.max(lo,round(x)));', 'return round(x);']],
  'cancel mark': [[ended, 'if(change&&n._ended!==undefined)']],
  'unread repair': [["r.addEventListener('input',controlObserve,true);", '']],
  'extra reads': [[observe, observe + 'controlRead(n);']],
  'hexadecimal step': [[
    /const number=\(s,f\)=>\/[^\n]+\/i\.test\(s\)&&isFinite\(s\)\?\+s:f;/,
    'const number=(s,f)=>s&&isFinite(s)?+s:f;',
  ]],
  'closed select Escape': [["if(e.key==='Escape'&&n._offer)controlCancel(n)", "if(e.key==='Escape'){n._ended=n._edit??=0;controlCancel(n)}"]],
  // With count treated as a copied scalar leaf, ordinary reconciliation
  // no longer sees its writes and the attached copy stays at its initial text.
  'copied list count': [
    [/kept\('n0',k,\[((?:hostStyles,)?s0,)s1,(s2,s3)\]/, "kept('n0',k,[$1$2]"],
    [/kept\('n1',k,\[((?:hostStyles,)?s0,)s1,(s2)\]/, "kept('n1',k,[$1$2]"],
  ],
  'readonly window reader': [["'data-testid':\"target\"", "'data-testid':\"target\",'readonly':''"],
    ['data-testid="target"', 'data-testid="target" readonly']],
  'window starts below its port': [['</head>', '<style>[aria-posinset="1"]{transform:translateY(240px)}</style></head>']],
};

export function site(root) {
  const pages = new Map();
  const failures = new Set();
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === '/editor-answer') {
      const origin = request.headers.get('origin');
      const editor = origin && pages.get(new URL(origin).hostname)?.editor;
      if (!editor?.answer) return new Response('Unexpected editor answer request', {status:404});
      editor.requests++;
      await editor.answer.promise;
      return Response.json({value:'Delivered'}, {headers:{'access-control-allow-origin':'*'}});
    }
    const page = pages.get(url.hostname);
    if (!page) return new Response('Unknown fixture', {status: 404});
    const path = url.pathname === '/' || url.pathname === '/away'
      ? join(url.pathname, 'index.html') : url.pathname;
    try {
      const {fixture, mode, mutation, observed, cold, editor} = page;
      if (url.pathname === '/activation.js') {
        await editor.ready;
        return new Response(editor.script + '\nrequestAnimationFrame(() => { diff.activation = diff.readActivation(); });', {headers:{'content-type':'text/javascript'}});
      }
      let body = readFileSync(join(root, 'sites', fixture.id, mode, path), 'utf8');
      if (path.endsWith('.html')) {
        const home = url.pathname === '/';
        if (cold) {
          body = body.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g, '');
          if (home && fixture.gate === 'fieldset') {
            body = once(body, '</body>', `<script>(${installFieldset})();</script></body>`);
          }
        } else if (home && fixture.gate === 'fieldset') {
          const anchor = '<script>(()=>{';
          // Contract does not admit fieldset. Adopt the real HTML wrapper at
          // the test boundary, then preserve its tag on subsequent patches.
          body = once(body, anchor, `<script>(${installFieldset})();</script>${anchor}`);
          if (fixture.kind !== 'text' || fixture.placement !== 'plain') {
            body = once(body, /tag:'div',key:'n\d+'\+k,attrs:\{'data-testid':"gate",/, match =>
              match.replace("tag:'div'", "tag:'fieldset'").replace("attrs:{", "attrs:{disabled:'',"));
          }
        }
        if (home && mutation) {
          for (const [anchor, replacement] of mutations[mutation]) body = once(body, anchor, replacement);
        }
        if (observed) {
          const flatText = mode === 'release' && fixture.kind === 'text' && fixture.placement === 'plain';
          if (flatText) {
            body = attach(body, /n\d+\.onclick=e=>\{e\.stopPropagation\(\);/, match =>
              match + 'diff.turns++;', 3);
          } else {
            body = once(body, 'function turn(body){', 'function turn(body){diff.turns++;');
          }
          if (home && fixture.reader !== 'none') {
            if (fixture.kind === 'text') {
              body = once(body, 'e.target.value', flatText
                ? '(diff.turns++,diff.reads++,e.target.value)' : '(diff.reads++,e.target.value)');
            } else {
              body = once(body, 'function controlRead(n){', 'function controlRead(n){if(n.dataset.testid==="target")diff.reads++;');
            }
          }
        }
      }
      if (editor?.ready) {
        body = once(body, /<script>([\s\S]+?)<\/script>/, (_, script) => {
          editor.script = script;
          return '<script defer src="/activation.js"></script>';
        });
      }
      const type = path.endsWith('html') ? 'text/html' : 'application/json';
      return new Response(body, {headers:{'content-type':type, 'cache-control':'public, max-age=3600'}});
    } catch (error) {
      const message = `${url.hostname}${path}: ${error.message}`;
      failures.add(message);
      return new Response(`<body data-diff-load-error>${message.replaceAll('&','&amp;').replaceAll('<','&lt;')}</body>`,
        {status:500, headers:{'content-type':'text/html'}});
    }
  }});
  return {
    close: () => server.stop(true), failures,
    answer: `http://127.0.0.1:${server.port}/editor-answer`,
    url(fixture, mode, mutation, observed, cold = false, route = '/', editor = null) {
      const host = `${fixture.id}.${mode}.${pages.size}.localhost`;
      pages.set(host, {fixture, mode, mutation, observed, cold, editor});
      return `http://${host}:${server.port}${route}`;
    },
  };
}

function installFieldset() {
  const current = document.querySelector('[data-testid=gate]');
  const wrapper = document.createElement('fieldset');
  for (const attr of current.attributes) wrapper.setAttribute(attr.name, attr.value);
  wrapper.disabled = true;
  wrapper.append(...current.childNodes);
  current.replaceWith(wrapper);
}

function capture() {
  globalThis.diff = {events: [], errors: [], signals: [], turns: 0, reads: 0};
  addEventListener('touchstart', e => diff.touchTarget = e.target, {capture:true, passive:true});
  for (const kind of ['touchend', 'touchcancel']) {
    addEventListener(kind, () => diff.touchTarget = null, {capture:true, passive:true});
  }
  for (const kind of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel',
    'keydown', 'focus', 'blur', 'input', 'change', 'compositionstart', 'compositionupdate', 'compositionend']) {
    addEventListener(kind, e => {
      if (e.target.dataset?.testid === 'target' && (e.isTrusted || kind === 'compositionend')) diff.signals.push(kind);
      if (kind === 'input' && e.target.dataset?.testid === 'target' && e.isTrusted && e.isComposing) {
        diff.composingInput = true;
      }
    }, true);
  }
  addEventListener('error', e => diff.errors.push(e.message));
  addEventListener('unhandledrejection', e => diff.errors.push(String(e.reason)));
  for (const kind of ['input', 'change', 'keydown', 'pointerdown', 'pointercancel', 'blur', 'click']) {
    addEventListener(kind, e => {
      const n = e.target;
      if (kind === 'click') {
        const id = n.closest?.('[data-testid]')?.dataset.testid;
        if (['write', 'bump', 'refuse', 'toggle', 'away'].includes(id)) diff.events.push({kind:id});
      } else if (n.dataset?.testid === 'target') {
        if (kind === 'input' || kind === 'change') {
          diff.events.push({kind, value:n.value, checked:n.type === 'checkbox' ? n.checked : null});
        } else if (kind === 'blur') diff.events.push({kind});
        else if (kind === 'pointerdown' && n.type === 'range') diff.events.push({kind:'gesture'});
        else if ((kind === 'pointercancel' && n.type === 'range') || (n.localName === 'select' && e.key === 'Escape')) {
          diff.events.push({kind:'abort'});
        }
      }
    }, true);
  }
}

function countTargetWrites() {
  const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'checked');
  Object.defineProperty(HTMLInputElement.prototype, 'checked', {...descriptor, set(value) {
    if (this.dataset.testid === 'target') diff.sets++;
    descriptor.set.call(this, value);
  }});
}

function snapshot(kind, siblings) {
  const get = id => {
    const n = document.querySelector(`[data-testid="${id}"]`);
    return n?.getClientRects().length ? n : null;
  };
  const text = id => get(id)?.textContent ?? null;
  const n = get('target');
  const accepted = text('accepted');
  return {
    'accepted': kind === 'range' ? Number(accepted) :
      ['checkbox','switch'].includes(kind) ? accepted === 'true' : accepted,
    'accepted text': accepted,
    'bound text': text('bound'),
    'count text': text('count'),
    'seen text': text('seen'),
    'constant siblings': Array.from({length:siblings}, (_, i) => get(`constant-${i}`)?.checked)
      .filter(value => value !== undefined),
    'checked': n?.type === 'checkbox' ? n.checked : null,
    'value': n && (kind === 'range' ? Number(n.value) : n.value),
    'route': location.pathname,
    'turns': diff.turns,
    'reads': diff.reads,
  };
}

const target = "document.querySelector('[data-testid=target]')";
const virtualKeys = {Tab:9, Space:32, Enter:13, ArrowLeft:37, ArrowRight:39, ArrowUp:38, ArrowDown:40,
  Home:36, End:35, Escape:27, a:65, g:71};

export async function driver(browser) {
  const {targetId, sessionId} = await browser.page();
  const send = (method, args = {}) => browser.cdp.send(method, args, sessionId);
  const evaluate = async expression => {
    const reply = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (reply.exceptionDetails) {
      throw Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
    }
    return reply.result.value;
  };
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', {source:`(${capture})();`});
  const ready = (url, previous, testId = 'accepted') => fixtureReady({evaluate}, url, `(()=>{
    if(performance.timeOrigin===${JSON.stringify(previous)})return false;
    const error=document.querySelector('[data-diff-load-error]');if(error)throw Error(error.textContent);
    return document.readyState==='complete'&&!!document.querySelector('[data-testid='+${JSON.stringify(testId)}+']');
  })()`);
  const focus = () => evaluate(`${target}?.focus();void 0`);
  let held = false;
  async function pointer(op) {
    const point = await evaluate(`(()=>{const n=${target};if(!n?.getClientRects().length)return null;const b=n.getBoundingClientRect();
      return {x:b.x+b.width*${op === 'down' ? 0.27 : 0.74},y:b.y+b.height/2}})()`);
    if (op === 'down' && !held && point) {
      held = true;
      await send('Input.dispatchTouchEvent', {type:'touchStart',touchPoints:[point]});
    } else if (op === 'move' && held && point) {
      await send('Input.dispatchTouchEvent', {type:'touchMove',touchPoints:[point]});
    } else if ((op === 'up' || op === 'cancel') && held) {
      held = false;
      await send('Input.dispatchTouchEvent', {type:op === 'up' ? 'touchEnd' : 'touchCancel',touchPoints:[]});
      if (op === 'cancel') {
        await fixtureReady({evaluate}, 'native touch cancellation', '!diff.touchTarget?.isConnected');
      }
    } else if (op === 'cancel') {
      await evaluate(`${target}?.dispatchEvent(new PointerEvent('pointercancel',{bubbles:true}));void 0`);
    }
  }
  async function key(op) {
    const letter = op.length === 1;
    const params = {key:op === 'Space' ? ' ' : op, code:letter ? `Key${op.toUpperCase()}` : op,
      windowsVirtualKeyCode:virtualKeys[op]};
    await send('Input.dispatchKeyEvent', {type:'keyDown', ...params, ...(letter ? {text:op} : {})});
    await send('Input.dispatchKeyEvent', {type:'keyUp', ...params});
  }
  async function offer(op, f) {
    const value = f.kind === 'select' ? 'c' : f.kind === 'range' ? f.edge[5] : 'Offered';
    // A change without a reader can finish an edit. It cannot supply a second,
    // independent property assignment without an input notification.
    const edit = op === 'input' || f.reader === 'both' || f.reader === 'change';
    return evaluate(`(()=>{const n=${target};if(!n)return 'absent';if(n.readOnly)return 'readonly';if(${edit}&&!n.matches(':disabled')&&!n.closest('[inert]')){
      ${isMark(f.kind) ? 'n.checked=!n.checked' : `n.value=${JSON.stringify(value)}`};
    }n.dispatchEvent(new Event(${JSON.stringify(op)},{bubbles:true}));return 'sent'})()`);
  }
  async function perform(op, f) {
    if (keys.has(op)) return key(op);
    if (['down','move','up','cancel'].includes(op)) return pointer(op);
    if (op === 'input' || op === 'change') return offer(op, f);
    if (op === 'focus') return focus();
    if (op === 'blur') return evaluate(`${target}?.blur();void 0`);
    if (op === 'back') return evaluate("if(location.pathname==='/away')history.back();void 0");
    return evaluate(`document.querySelector('[data-testid=${op}]')?.click();void 0`);
  }
  return {
    close: () => browser.cdp.send('Target.closeTarget', {targetId}),
    async editor(f, url, steps, {activate, answer, count, seed} = {}) {
      const previous = await evaluate('performance.timeOrigin');
      const request = await send('Page.navigate', {url});
      if (request.errorText) throw Error(request.errorText);
      if (activate) {
        await fixtureReady({evaluate}, url, `performance.timeOrigin!==${previous}&&!!${target}`);
      } else await ready(url, previous, 'target');
      await focus();
      if (count) await evaluate(`(${countTargetWrites})();void 0`);
      await evaluate(`if(typeof ${target}?.selectionStart==='number')${target}.setSelectionRange(2,2);
        diff.sets=0`);
      const frames = [];
      const read = `()=>{
        const n=${target},text=id=>document.querySelector('[data-testid='+id+']')?.textContent;
        const signal=kind=>diff.signals.includes(kind),composingInput=!!diff.composingInput;
        diff.composingInput=false;
        return {value:n.value, attribute:n.getAttribute('value'), checked:n.checked,
          caret:[n.selectionStart,n.selectionEnd], accepted:text('accepted'), count:text('count'),
          title:document.title, headMarker:text('head-marker'), actionMarker:text('action-marker'),
          answer:text('answer'), sets:diff.sets, errors:diff.errors,
          input:signal('input'), change:signal('change'), pointer:signal('pointerdown'),
          composingInput, compositionEnded:signal('compositionend'),
          offered:diff.events.findLast(e=>e.kind==='change')?.value};
      }`;
      if (activate) await evaluate(`diff.readActivation=${read};void 0`);
      for (const op of steps) {
        if (op === 'Tab') {
          // A blur alone retires the offer and repairs the field, so a lost change shows
          // no difference here unless the blur is lost too.
          if (seed === 'skip change and blur') {
            await evaluate(`for (const kind of ['change', 'blur']) {
              addEventListener(kind, e => e.stopImmediatePropagation(), {capture:true, once:true});
            }`);
          }
          await key(op);
        }
        else if (op === 'keyup') await send('Input.dispatchKeyEvent', {type:'keyUp',key:'g',code:'KeyG',windowsVirtualKeyCode:71});
        else if (op === 'click target') await evaluate(`${target}.click();void 0`);
        else if (op === 'letter') await send('Input.insertText', {text:'g'});
        else if (op === 'compose') await send('Input.imeSetComposition', {text:'候', selectionStart:1, selectionEnd:1});
        else if (op === 'continue composition') {
          await send('Input.imeSetComposition', {text:'候補', selectionStart:2, selectionEnd:2});
        } else if (op === 'confirm') {
          await send('Input.insertText', {text:'候'});
        } else if (op === 'cancel composition') {
          await send('Input.imeSetComposition', {text:'', selectionStart:0, selectionEnd:0});
        } else if (op === 'answer') {
          answer.resolve();
          await fixtureReady({evaluate}, 'resource response', "document.querySelector('[data-testid=answer]')?.textContent==='Delivered'");
        } else if (op === 'activate') {
          activate();
          await fixtureReady({evaluate}, 'first activation frame', '!!diff.activation');
        } else await perform(op, f);
        if (op === 'bump' && seed === 'extra checked write') {
          await evaluate(`const n=${target};n.checked=n.checked;void 0`);
        }
        frames.push(await evaluate(op === 'activate' ? 'diff.activation' : `(${read})()`));
      }
      return frames;
    },
    projectRanges: rows => evaluate(`(${JSON.stringify(rows)}).map(([min,max,step,value])=>{
      const input=document.createElement('input');
      input.type='range';input.min=min;input.max=max;input.step=step;input.value=value;
      return input.valueAsNumber;
    })`),
    async trace(f, mode, url, seed, steps, observed, cold) {
      const trace = {fixture:f.id, mode, seed, steps, events:[], actual:[], errors:[], signals:[], elapsed:[]};
      const read = `(${snapshot})(${JSON.stringify(f.kind)},${f.siblings})`;
      let counts = {turns:0, reads:0};
      async function save(initial = false, settle = false, navigation = false, offer) {
        const probe = await evaluate(`(()=>{
          const snapshot=()=>{
          ${initial ? 'diff.turns=diff.reads=0;' : ''}
          const frame=${read};
          diff.turns=diff.reads=0;
          return {frame,events:diff.events.splice(0),errors:diff.errors.splice(0),signals:diff.signals.splice(0)};
          };
          return ${settle ? 'new Promise(done=>setTimeout(()=>done(snapshot()),0))' : 'snapshot()'};
        })()`);
        const current = probe.frame;
        if (offer !== undefined) current['input offer'] = offer;
        for (const name of ['turns', 'reads']) {
          if (!navigation || name !== 'turns') counts[name] += current[name];
          if (observed) current[name] = counts[name];
          else delete current[name];
        }
        trace.actual.push(current);
        trace.errors.push(...probe.errors);
        trace.signals.push(...probe.signals);
        return probe.events;
      }
      try {
        if (held) await pointer('cancel');
        const previous = await evaluate('performance.timeOrigin');
        const request = await send('Page.navigate', {url});
        if (request.errorText) throw Error(request.errorText);
        await ready(url, previous);
        let inBand;
        if (f.placement === 'virtual') {
          const slot = `${target}?.closest('[aria-posinset="1"]')`;
          if (!cold) await fixtureReady({evaluate}, `${f.id} first window`, `!!${slot}?.getClientRects().length`);
          inBand = await evaluate(`(()=>{const row=${slot},list=row?.closest('[role=list]');
            if(!list)return false;
            const box=row.getBoundingClientRect(),port=list.getBoundingClientRect();
            return box.height>0&&box.bottom>Math.max(0,port.top)&&box.top<Math.min(innerHeight,port.bottom);
          })()`);
          await evaluate(`${slot}?.scrollIntoView({block:'nearest',inline:'nearest'});void 0`);
        }
        await focus();
        await save(true);
        if (inBand !== undefined) trace.actual[0]['initial window band'] = inBand;
        for (const op of steps) {
          const started = performance.now();
          const before = trace.actual.at(-1).route;
          const departing = op === 'away' && before === '/' || op === 'back' && before === '/away';
          const result = await perform(op, f);
          if (departing) {
            const next = op === 'back' ? '/' : '/away';
            await fixtureReady({evaluate}, `${f.id} ${op}`,
              `location.pathname===${JSON.stringify(next)}&&document.readyState==='complete'&&!!document.querySelector('[data-testid=accepted]')`);
          }
          // Let cancellation's queued repaint and native updates settle before sampling.
          const offer = op === 'input' || op === 'change' ? result : undefined;
          trace.events.push({op, events:await save(false, !departing, op === 'away' || op === 'back', offer)});
          trace.elapsed.push(Number((performance.now() - started).toFixed(2)));
        }
      } catch (error) {
        trace.errors.push(error.message);
      }
      return trace;
    },
  };
}
