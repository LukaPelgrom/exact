import { expect, test } from 'bun:test';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { resolve } from 'node:path';
import { availableParallelism, tmpdir } from 'node:os';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { differences, findings } from './control-differential/compare.mjs';
import { audit, findingKey, identical, shortest, signature, once, selectedSeed, awaitedPrefixes, groupedFindings } from './support/differential.mjs';
import { driver, mutations, site } from './control-differential/drive.mjs';
import { contract, editorCases, fixtures, sequences } from './control-differential/generate.mjs';
import awaited from './control-differential/awaited.json';
import editorMain from './control-differential/editor-main.json';
import { controlPublications, measuredPublication } from './control-differential/publications.mjs';

test('the control differential reports each observation at its shortest prefix', () => {
  const trace = {
    fixture: 'range', mode: 'release', seed: 'fixture',
    steps: ['focus', 'Home'],
    actual: [{ value:2, reads:0 }, { value:2, reads:0 }, { value:0, reads:2 }],
  };
  const expected = [{ value:2, reads:0 }, { value:2, reads:0 }, { value:1, reads:1 }];
  const later = { ...trace, seed:'later', steps:['focus', ...trace.steps], actual:[trace.actual[0], ...trace.actual] };
  expect(findings([later, trace], [[expected[0], ...expected], expected]).map(({cause, step, seed}) =>
    [cause, step, seed])).toEqual([['reads',2,'fixture'], ['value',2,'fixture']]);
  expect(findings([{...trace, actual:expected}], [expected])).toEqual([]);
});

test('the probe refuses missing and duplicate anchors before a browser run', () => {
  expect(() => once('', 'turn', 'count')).toThrow('found 0');
  expect(() => once('turn turn', 'turn', 'count')).toThrow('found 2');
  expect(once('turn', 'turn', 'count')).toBe('count');
});

test('the awaited prefixes reject both new findings and stale entries', () => {
  const known = ['turns','select','release','pair:Escape:change',2];
  const other = ['reads','select','release','pair:Escape:change',2];
  expect(audit([known],[known], 'control')).toEqual([]);
  expect(audit([other],[known], 'control')).toEqual([
    `Unexpected control prefix ${JSON.stringify(other)}`,
    `Stale awaited control prefix ${JSON.stringify(known)}`,
  ]);
});

const modes = ['release', 'development'];
const defaultSeeds = 6;
const cargo = async root => {
  const child = Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','control_differential',
    '--','--ignored','--nocapture'], {
    env:{...process.env, CARGO_INCREMENTAL:'0', EXACT_CONTROL_DIFFERENTIAL_DIR:root},
    stdout:'inherit', stderr:'inherit',
  });
  if (await child.exited) throw Error('The Rust fixture publication or runner replay failed');
};
const publish = async root => {
  const receipt = resolve(root, 'publication-refusals.json');
  await Bun.write(receipt, '[]');
  await cargo(root);
  return Bun.file(receipt).json();
};
const refused = (rows, id, mode) => rows.some(row => row.startsWith(`${id}/${mode}:`));

function forbidCoveredPaneRuntime(html) {
  const identifiers = html.match(/\b(?:cacheUndo|cacheTrack|cacheMembership|retainedRegion|leafRestore|leafRemove)\b/g);
  if (identifiers) throw Error(`Covered pane runtime on a control page without an outlet: ${[...new Set(identifiers)].join(', ')}`);
}

const publicationFixtures = ['editor-input', 'editor-select', 'editor-checkbox-input', 'editor-cold-route'];
const headMarker = 'for(const node of old.values())node.remove();';
const editorSchedules = [
  {id:'editor-change', name:'late activation leaves the pending change available',
    steps:['letter','activate','Tab'],
    expected:() => [{value:'Begta'}, {value:'Begta', caret:[3,3]}, {accepted:'Begta', change:true}]},
  {id:'editor-change-rewrite', name:'change rewrites the offered draft to the existing model',
    steps:['letter','Tab'],
    expected:() => [{value:'Begta'}, {value:'Beta', accepted:'Beta', offered:'Begta', change:true}]},
  {id:'editor-change-refuse', name:'change refusal rolls back the offered draft',
    steps:['letter','Tab'],
    expected:() => [{value:'Begta'}, {accepted:'Beta', count:'0', offered:'Begta', change:true}]},
  {id:'editor-unread', name:'composition begun before activation owns the live draft',
    steps:['letter','compose','activate','continue composition','keyup','confirm'],
    expected:frames => [{value:'Begta'}, {value:'Beg候ta', composingInput:true},
      {value:'Beg候ta', caret:[4,4]}, {value:'Beg候補ta', composingInput:true},
      {value:'Beg候補ta', caret:frames[3].caret, count:'1'}, {compositionEnded:true}]},
  {id:'editor-change-resource', name:'a resource answer updates the attribute while the change editor composes',
    steps:['letter','compose','answer','confirm'],
    expected:frames => [{value:'Begta'}, {value:'Beg候ta', composingInput:true},
      {value:'Beg候ta', attribute:'Delivered', caret:frames[1].caret, answer:'Delivered'}, {compositionEnded:true}]},
  {id:'editor-head', name:'an authored head marker publishes and updates with the resource',
    steps:['answer','write'],
    expected:() => [{title:'Editor resource', headMarker, answer:'Delivered'}, {actionMarker:headMarker}]},
  {id:'editor-range', name:'a change-only range keeps its thumb while the pointer is held',
    steps:['down','bump','up'],
    expected:frames => [{pointer:true, value:'0.27'}, {value:frames[0].value, count:'1'}, {accepted:frames[0].value}]},
  {id:'editor-cold-route', name:'a cold route with only navigation ships no editor runtime',
    steps:['letter'], expected:() => [{value:'g'}]},
  {id:'editor-checkbox', name:'an unread checkbox settles each gesture before an unrelated turn',
    steps:['click target','click target','bump'],
    expected:() => [{checked:false, sets:1}, {checked:false, sets:2}, {checked:false, count:'1', sets:2}]},
  {id:'editor-select', name:'an input-reader-only select changes selection',
    steps:['g'], expected:() => [{value:'c', accepted:'c', input:true}]},
  {id:'editor-checkbox-input', name:'an input-reader-only checkbox changes selection',
    steps:['click target'], expected:() => [{checked:true, accepted:'true', input:true}]},
  {id:'editor-input', name:'an input-reader-only text field delivers the edit',
    steps:['letter'], expected:() => [{value:'Begta', accepted:'Begta', input:true}]},
  {id:'editor-unread', name:'an unread draft survives the activation frame',
    steps:['letter','activate','bump'],
    expected:() => [{value:'Begta'}, {value:'Begta', caret:[3,3]}, {value:'Begta', accepted:'Beta', count:'1'}]},
  {id:'editor-unread', name:'an accepted turn that owes no write keeps an unread text edit',
    steps:['letter','refuse','bump'],
    expected:() => [{value:'Begta', accepted:'Beta', count:'0'}, {value:'Begta', accepted:'Beta', count:'0'},
      {value:'Begta', accepted:'Beta', count:'1'}]},
  {id:'editor-unread', name:'cancelled composition after an accepted turn restores the unread draft',
    steps:['letter','compose','bump','cancel composition'],
    expected:frames => [{value:'Begta'}, {value:'Beg候ta', composingInput:true},
      {value:'Beg候ta', count:'1', caret:frames[1].caret}, {value:'Begta', compositionEnded:true}]},
];

function editorDifferences(scenario, mode, frames) {
  const {name, steps, expected} = scenario;
  return expected(frames).flatMap((frame, index) => Object.entries(frame)
    .filter(([property, value]) => !identical(value, frames[index][property]))
    .map(([property, value]) => [name, mode, steps[index], property, value, frames[index][property] ?? null]));
}

test('native editor findings at activation, delivery and publication', async () => {
  const output = process.env.EXACT_CONTROL_EDITOR_PUBLICATIONS;
  const root = output ? resolve(output) : await mkdtemp(resolve(tmpdir(), 'exact-editor-differential-'));
  const problems = [];
  const differences = [];
  let browser, host;
  try {
    await mkdir(root, {recursive:true});
    host = site(root);
    const original = await Bun.file(new URL('../../apps/web-fixture/app.contract', import.meta.url)).text();
    const coldSource = once(original, '          h1 "Room for a small idea"', match =>
      '          input value=email readonly=false aria-label="Draft" testId="target"\n' + match);
    const generated = editorCases(host.answer, coldSource);
    await Bun.write(resolve(root,'fixtures.json'), JSON.stringify(generated.map(f => ({...f, source:f.source ?? contract(f)}))));
    const refusals = await publish(root);
    expect(generated.length * modes.length - refusals.length).toBeGreaterThanOrEqual(20);
    browser = await cdpBrowser({args:['--host-resolver-rules=MAP *.localhost 127.0.0.1']});
    for (const scenario of editorSchedules) for (const mode of modes) {
      const {name, id, steps} = scenario;
      const f = generated.find(f => f.id === id);
      const key = `${name} / ${mode}`;
      const refusal = refusals.find(row => row.startsWith(`${id}/${mode}:`));
      if (refusal) {
        problems.push(`${key}: ${refusal}`);
        continue;
      }
      const held = steps.includes('activate') ? Promise.withResolvers() : null;
      const answer = f.answer ? Promise.withResolvers() : null;
      const tab = await driver(browser);
      try {
        const options = {ready:held?.promise, answer, requests:0, count:id === 'editor-checkbox'};
        const url = host.url(f, mode, null, false, false, '/', options);
        const frames = await tab.editor(f, url, steps, {activate:held?.resolve, answer, count:options.count});
        if (answer) expect(options.requests).toBe(1);
        expect(frames).toHaveLength(steps.length);
        expect(frames.flatMap(frame => frame.errors)).toEqual([]);
        if (process.env.EXACT_EDITOR_TRACE) console.info(name, mode, JSON.stringify(frames));
        differences.push(...editorDifferences(scenario, mode, frames));
        const seed = {
          'editor-change-rewrite': ['skip change and blur', 'Tab', 'value', 'Beta', 'Begta'],
          'editor-checkbox': ['extra checked write', 'bump', 'sets', 2, 3],
        }[id];
        if (seed) {
          const [mutation, step, property, expected, actual] = seed;
          const seeded = await tab.editor(f, url, steps, {count:options.count, seed:mutation});
          expect(seeded.flatMap(frame => frame.errors)).toEqual([]);
          expect(editorDifferences(scenario, mode, seeded)).toEqual([[name, mode, step, property, expected, actual]]);
        }
        if (id === 'editor-cold-route' && mode === 'release') {
          const html = await Bun.file(resolve(root,'sites',id,mode,'index.html')).text();
          if (/<script\b/.test(html)) problems.push(`${key}: the delivered HTML contains a script`);
        }
        if (publicationFixtures.includes(id)) {
          const actual = await measuredPublication(root, id, mode);
          expect(actual).toEqual(editorMain.publications[mode][id]);
        }
      } catch (error) {
        problems.push(`${key} failed to reach its assertion: ${error.message}`);
      } finally {
        held?.resolve();
        answer?.resolve();
        await tab.close();
      }
    }
    problems.push(...audit(differences, editorMain.awaited, 'native editor'));
    console.info(`${editorSchedules.length * modes.length} named editor sequences, ${differences.length} differences`);
    expect(problems.join('\n\n')).toBe('');
  } finally {
    await browser?.close();
    host?.close();
    if (!output) await rm(root, {recursive:true, force:true});
  }
}, 600_000);

test('accepted app publications keep the main bytes in both modes', async () => {
  const failed = [];
  for (const mode of modes) {
    const reference = new URL(`./control-differential/published-${mode}.json`, import.meta.url);
    const child = Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','events',
      'root_all_published_artifacts_keep_main_bytes','--','--ignored','--nocapture'], {
      env:{...process.env, CARGO_INCREMENTAL:'0', EXACT_ROOT_DEVELOPMENT:mode === 'development' ? '1' : '0',
        EXACT_ROOT_RECORD:'0', EXACT_ROOT_PUBLICATIONS:reference.pathname},
      stdout:'inherit', stderr:'inherit',
    });
    if (await child.exited) failed.push(mode);
  }
  expect(failed).toEqual([]);
}, 600_000);

const regressions = [
  ['final clamp', 'range-plain-open-input-tiny', ['Home'], 'accepted', 1e-10, 0],
  ['cancel mark', 'select-plain-open-both', ['input', 'Escape', 'a'], 'seen text', 'a', 'b'],
  ['unread repair', 'checkbox-plain-open-none-8', ['input', 'bump'], 'checked', false, true],
  ...[8,64].map(n => ['extra reads', `select-plain-open-both-${n}`, ['g'], 'reads', 1, 2]),
  ['hexadecimal step', 'range-plain-open-input-hex', ['ArrowRight'], 'accepted', 1, 0],
  ['closed select Escape', 'select-list-open-change', ['Escape', 'change'], 'accepted', 'c', 'b'],
  ['copied list count', 'checkbox-list-static-open-both', ['bump'], 'count text', '1', '0'],
  ['readonly window reader', 'text-virtual-open-input', ['input'], 'input offer', 'sent', 'readonly'],
  ['window starts below its port', 'checkbox-virtual-open-none', [], 'initial window band', true, false],
];

function table(rows) {
  const cell = value => (JSON.stringify(value) ?? 'missing').replaceAll('|', '\\|');
  return [
    '| Observation | Fixture | Publication | Seed | Step and prefix | Expected | Browser |',
    '| --- | --- | --- | --- | --- | --- | --- |',
    ...rows.map(row => `| ${row.cause} | ${row.fixture} | ${row.mode} | ${row.seed} | ${row.step} ${cell(row.prefix)} | ${cell(row.expected)} | ${cell(row.actual)} |`),
  ].join('\n');
}

const traceKey = t => `${t.fixture}/${t.mode}/${t.seed}`;
const unprobed = new Set(['pair:input:bump', 'pair:down:bump', 'pair:down:toggle', 'pair:g:write',
  'interrupt:input:cancel:change', 'interrupt:down:cancel:change', 'repeat:write:g:write']);

async function driveJobs(browser, jobs) {
  const tracesByJob = Array(jobs.length);
  const order = jobs.map((job, index) => [index, job.schedules.length])
    .sort((a, b) => b[1] - a[1]);
  const workers = Math.min(16, Math.max(1, Math.floor(availableParallelism() / 2)), jobs.length);
  let pending = 0;
  await Promise.all(Array.from({length:workers}, async () => {
    const tab = await driver(browser);
    try {
      while (pending < order.length) {
        const [index] = order[pending++];
        const {f, mode, mutation, cold, observed, schedules, url, key} = jobs[index];
        const traces = [];
        for (const [seed, steps] of schedules) {
          const trace = await tab.trace(f, mode, url, seed, steps, observed, cold);
          traces.push({...trace, mutation, observed, cold, key});
          if (trace.errors.some(error => error.includes('Expected ') && error.includes(' attachments'))) break;
        }
        tracesByJob[index] = traces;
      }
    } finally {
      await tab.close();
    }
  }));
  return tracesByJob.flat();
}

function traceProblems(traces) {
  const problems = [];
  for (const t of traces) {
    for (const error of new Set(t.errors)) problems.push(`${traceKey(t)} ${t.mutation ?? ''}: ${error}`);
    if (t.actual.length !== t.steps.length + 1 || t.events.length !== t.steps.length) {
      problems.push(`${traceKey(t)}: incomplete trace (${t.actual.length} observations, ${t.events.length} steps)`);
    }
  }
  return problems;
}

async function projectRanges(browser, fixtures, traces, answers) {
  const ranges = new Map(fixtures.filter(f => f.kind === 'range').map(f => [f.id, f.edge.slice(1, 4)]));
  const references = new Map();
  for (const [index, trace] of traces.entries()) {
    const attrs = ranges.get(trace.fixture);
    if (!attrs) continue;
    for (const frame of answers[index]) {
      if (typeof frame.value !== 'string') continue;
      const key = JSON.stringify([...attrs, frame.value]);
      if (!references.has(key)) references.set(key, []);
      references.get(key).push(frame);
    }
  }
  const tab = await driver(browser);
  try {
    const values = await tab.projectRanges([...references.keys()].map(key => JSON.parse(key)));
    expect(values.length).toBe(references.size);
    for (const [index, frames] of [...references.values()].entries()) {
      expect(Number.isFinite(values[index])).toBe(true);
      for (const frame of frames) frame.value = values[index];
    }
  } finally {
    await tab.close();
  }
}

async function rebuild(root, host, browser, fixtures, main, answers) {
  const byId = new Map(fixtures.map(f => [f.id, f]));
  const variants = new Map();
  for (const [trace, index] of main) {
    for (let step = 1; step < trace.actual.length; step++) {
      const {rebuild:state, route} = answers[index][step];
      if (!state) continue;
      const previous = answers[index][step - 1];
      if (route === previous.route && identical(state, previous.rebuild)) continue;
      const key = JSON.stringify([trace.fixture, route, state]);
      let variant = variants.get(key);
      if (!variant) {
        const base = byId.get(trace.fixture);
        const f = {...base, id:`rebuild-${variants.size}`, source:contract(base,state)};
        variants.set(key, variant = {f, route, references:[]});
      }
      variant.references.push({trace, step});
    }
  }
  await Bun.write(resolve(root, 'rebuild.json'), JSON.stringify([...variants.values()].map(v => v.f)));
  const refusals = await publish(root);
  const jobs = [];
  for (const [key, {f, route}] of variants) for (const mode of modes) for (const cold of [true,false]) {
    if (refused(refusals, f.id, mode)) continue;
    jobs.push({f, mode, cold, observed:false, key, schedules:[['rebuild',[]]],
      url:host.url(f, mode, null, false, cold, route)});
  }
  const traces = await driveJobs(browser, jobs);
  const rows = [];
  for (const rebuilt of traces) {
    if (!rebuilt.actual.length) continue;
    for (const {trace, step} of variants.get(rebuilt.key).references) {
      if (trace.mode !== rebuilt.mode) continue;
      for (const [cause, expected] of Object.entries(rebuilt.actual[0])) {
        if (cause === 'initial window band') continue;
        const actual = trace.actual[step][cause];
        if (identical(actual, expected)) continue;
        rows.push({cause:`rebuild ${rebuilt.cold ? 'before' : 'after'} activation / ${cause}`,
          fixture:trace.fixture, mode:trace.mode, seed:trace.seed, step,
          prefix:trace.steps.slice(0,step), expected, actual});
      }
    }
  }
  return {rows, problems:traceProblems(traces), count:variants.size, refusals};
}

function checkRegressions(traces, answers, problems) {
  const results = [];
  for (const [name, fixture, steps, cause, expected, seeded] of regressions) for (const mode of modes) {
    for (const mutation of [null, name]) {
      const seed = `fixed:${name}${mutation ? ':seeded' : ''}`;
      const index = traces.findIndex(t => t.fixture === fixture && t.mode === mode && t.seed === seed && t.mutation === mutation);
      const trace = traces[index];
      const actual = trace?.actual[steps.length]?.[cause];
      const runner = answers[index]?.[steps.length]?.[cause];
      const row = {cause, fixture, mode, seed, step:steps.length, prefix:steps, expected, actual};
      results.push({name, mutation, ...row});
      const refused = trace && [...differences([trace], [answers[index]])]
        .some(r => r.step === steps.length && r.cause === cause);
      if (!identical(runner, expected) || !identical(actual, mutation ? seeded : expected) || refused !== Boolean(mutation)) {
        problems.push(`${mode} ${name} ${mutation ? 'seed' : 'baseline'}: ${cause} runner ${runner}, browser ${actual}, expected ${mutation ? seeded : expected}`);
      }
    }
  }
  return results;
}

function workEvidence(observed) {
  const evidence = [];
  for (const n of [8,64]) for (const [fixture, seed, steps] of [
    [`select-plain-open-both-${n}`, 'single:g', [[2,1]]],
    [`checkbox-plain-open-none-${n}`, 'pair:input:bump', [[0,0],[1,0]]],
    [`range-plain-open-input-tiny-${n}`, 'single:Home', [[1,1]]],
  ]) {
    const trace = observed.get(traceKey({fixture, mode:'development', seed}));
    const counts = trace?.actual.slice(1).map(frame => [frame.turns, frame.reads]);
    evidence.push({fixture, seed, expected:steps, counts, ms:trace?.elapsed});
  }
  return evidence;
}

test('generated native controls agree with the runner except the awaited prefixes', async () => {
  const start = performance.now();
  const requested = Number(process.env.EXACT_CONTROL_DIFFERENTIAL_SEEDS ?? defaultSeeds);
  expect(Number.isSafeInteger(requested) && requested >= 0, 'seed count must be a nonnegative integer').toBe(true);
  const extra = Math.max(defaultSeeds, requested);
  const expectedPrefixes = awaitedPrefixes(awaited).filter(([, , , seed]) => selectedSeed(seed, extra));
  const root = await mkdtemp(resolve(tmpdir(), 'exact-control-differential-'));
  const results = resolve(process.env.EXACT_CONTROL_DIFFERENTIAL_REPORT ?? 'target/control-differential.md');
  const generated = fixtures();
  await mkdir(resolve(results, '..'), {recursive:true});
  let host, browser;
  const problems = [];
  const digests = [];
  try {
    await Bun.write(resolve(root,'fixtures.json'), JSON.stringify(generated.map(f => ({...f, source:contract(f)}))));
    const refusals = await publish(root);
    const changeResults = new Set(generated.filter(f => f.reader === 'change').map(f => f.changeResult ?? 'accept'));
    expect([...changeResults].sort()).toEqual(['accept','refuse','rewrite']);
    for (const mode of modes) {
      const actual = await controlPublications(root, generated.filter(f => !refused(refusals, f.id, mode)), mode);
      const expected = editorMain.controls[mode];
      const ids = new Set([...Object.keys(actual), ...Object.keys(expected)]);
      for (const id of ids) if (!refused(refusals, id, mode) && !identical(actual[id], expected[id])) {
        digests.push(`Unchanged control publication ${id} in ${mode} has different bytes or files`);
      }
      const id = 'checkbox-conditional-disabled-both';
      if (!refused(refusals, id, mode)) {
        const html = await Bun.file(resolve(root, 'sites', id, mode, 'index.html')).text();
        forbidCoveredPaneRuntime(html);
        if (mode === 'development') {
          const journal = await Bun.file(new URL('../src/binding-journal.js', import.meta.url)).text();
          const seeded = once(html, '</script>', () => journal + '</script>');
          expect(() => forbidCoveredPaneRuntime(seeded)).toThrow('cacheUndo, cacheTrack');
        }
      }
    }
    const published = performance.now();
    host = site(root);
    browser = await cdpBrowser({args:['--disable-background-timer-throttling', '--disable-renderer-backgrounding',
      '--host-resolver-rules=MAP *.localhost 127.0.0.1']});
    const jobs = [];
    for (const f of generated) for (const mode of modes) {
      if (refused(refusals, f.id, mode)) continue;
      const schedule = [...sequences(f, extra)];
      const add = (mutation, observed, cold, schedules) => {
        jobs.push({f, mode, mutation, cold, observed, schedules, url:host.url(f, mode, mutation, observed, cold)});
      };
      add(null, true, false, schedule);
      // The publisher's normal output also runs without the counter hooks.
      add(null, false, false, schedule.filter(([seed]) => seed.startsWith('single:') || unprobed.has(seed)));
      add(null, false, true, [['cold', []]]);
      for (const [name, fixture, steps, cause] of regressions) if (fixture === f.id) {
        add(null, cause === 'reads', false, [[`fixed:${name}`, steps]]);
        add(name, cause === 'reads', false, [[`fixed:${name}:seeded`, steps]]);
      }
    }
    const traces = await driveJobs(browser, jobs);
    const driven = performance.now();
    const planned = jobs.reduce((sum, job) => sum + job.schedules.length, 0);
    if (traces.length !== planned) problems.push(`Ran ${traces.length}/${planned} scheduled traces`);
    problems.push(...traceProblems(traces));
    // Keep bad browser sessions in the artifact, and replay every intact trace.
    const complete = traces.filter(t => t.actual.length === t.events.length + 1);
    await Bun.write(resolve(root,'traces.json'), JSON.stringify(complete));
    await cargo(root);
    const answers = await Bun.file(resolve(root,'answers.json')).json();
    const replayed = performance.now();
    expect(answers.length).toBe(complete.length);
    await projectRanges(browser, generated, complete, answers);
    const main = complete.map((t, i) => [t,i]).filter(([t]) => t.observed && !t.seed.startsWith('fixed:'));
    const normal = main.map(([t]) => t);
    const expected = main.map(([,i]) => answers[i]);
    const seen = [...differences(normal, expected)];
    const rows = shortest(seen);
    const pinned = shortest(seen.filter(row => selectedSeed(row.seed, defaultSeeds)));
    const observed = new Map(normal.map(t => [traceKey(t), t]));
    const surfaceRows = [];
    for (const t of complete) {
      if (t.observed || t.seed.startsWith('fixed:')) continue;
      const baseline = observed.get(traceKey(t));
      if (t.cold) {
        const live = observed.get(traceKey({...t, seed:'single:focus'}));
        for (const [cause, actual] of Object.entries(t.actual[0])) {
          if (!identical(actual, live?.actual[0]?.[cause])) {
            surfaceRows.push({cause:`cold ${cause}`, fixture:t.fixture, mode:t.mode, seed:t.seed,
              step:0, prefix:[], expected:live?.actual[0]?.[cause] ?? null, actual});
          }
        }
      } else {
        for (const [step, frame] of t.actual.entries()) {
          for (const [cause, actual] of Object.entries(frame)) {
            const expected = baseline?.actual[step]?.[cause];
            if (!identical(actual, expected)) {
              surfaceRows.push({cause:`unprobed ${cause}`, fixture:t.fixture, mode:t.mode,
                seed:t.seed, step, prefix:t.steps.slice(0,step), expected, actual});
            }
          }
        }
      }
    }
    const rebuilt = await rebuild(root, host, browser, generated, main, answers);
    surfaceRows.push(...rebuilt.rows);
    problems.push(...rebuilt.problems, ...host.failures);
    const trusted = normal.flatMap(t => t.signals);
    const signals = Object.fromEntries(['pointerdown','pointermove','pointerup','pointercancel',
      'keydown','focus','blur','input','change'].map(kind => [kind, trusted.filter(e => e === kind).length]));
    for (const [kind,count] of Object.entries(signals)) {
      if (!count) problems.push(`No trusted ${kind} reached a generated control`);
    }
    const fixed = checkRegressions(complete, answers, problems);
    const work = workEvidence(observed);
    for (const row of work) if (!identical(row.counts, row.expected)) {
      problems.push(`Count law for ${row.fixture}/${row.seed} expected ${JSON.stringify(row.expected)}, got ${JSON.stringify(row.counts)}`);
    }
    const surfaces = shortest(surfaceRows);
    const fixedRows = [...pinned, ...shortest(surfaceRows.filter(row => selectedSeed(row.seed, defaultSeeds)))];
    const rowKeys = new Set(fixedRows.map(findingKey));
    const newRows = [...rows, ...surfaces].filter(row => !rowKeys.has(findingKey(row)));
    const signatures = [...fixedRows, ...newRows].map(signature);
    const scheduled = normal.reduce((sum, t) => sum + t.steps.length, 0);
    const summary = `${generated.length} generated fixtures, ${normal.length} sequences, ${scheduled} steps, ${extra} additional seeds per fixture and mode`;
    const seconds = (end, begin) => ((end - begin) / 1000).toFixed(2);
    const timings = `Wall ${seconds(performance.now(), start)} s. Publish ${seconds(published, start)} s, browser ${seconds(driven, published)} s, replay ${seconds(replayed, driven)} s, and rebuild and report ${seconds(performance.now(), replayed)} s.`;
    const prefixes = audit(signatures, expectedPrefixes.filter(([, id, mode]) => !refused(refusals, id, mode)), 'control');
    const unexpected = prefixes.filter(problem => problem.startsWith('Unexpected control prefix ')).length;
    const publicationRefusals = [...refusals, ...rebuilt.refusals];
    const failures = [
      `${digests.length} publication digest mismatches`,
      `${publicationRefusals.length} publication refusals`,
      `${unexpected} unexpected trace prefixes`,
      `${prefixes.length - unexpected} other prefix ledger failures`,
      `${problems.length} other check failures`,
    ].join(', ');
    const kinds = Object.fromEntries([...new Set(generated.map(f => f.kind))].map(kind =>
      [kind, generated.filter(f => f.kind === kind).length]));
    const lengths = Array.from({length:6}, (_, i) => normal.filter(t => t.steps.length === i + 1).length);
    const report = [summary, timings, failures, `${seen.length} differences before shortest-prefix reduction.`,
      `Fixture kinds ${JSON.stringify(kinds)}. Sequences of lengths 1–6 ${JSON.stringify(lengths)}.`,
      `${rebuilt.count} post-step states rebuilt independently. Trusted browser events ${JSON.stringify(signals)}.`,
      '', '## Main', '', table([...rows, ...surfaces].sort((a,b) => findingKey(a).localeCompare(findingKey(b)))),
      '', '## Fixed regressions and seeds', '', ...Object.keys(mutations).flatMap(name =>
        [name, '', table(fixed.filter(row => row.name === name)), '']),
      '## Development work counts', '', ...work.map(r => `${r.fixture} ${r.seed} ${JSON.stringify(r.counts)} over ${JSON.stringify(r.ms)} ms`),
      '', '## Publication digest mismatches', '', ...digests,
      '', '## Publication refusals', '', ...publicationRefusals,
      '', '## Prefix ledger failures', '', ...prefixes,
      '', '## Other check failures', '', ...[...new Set(problems)].sort()].join('\n') + '\n';
    await Bun.write(results, report);
    await Bun.write(results + '.json', JSON.stringify({pinned:signatures, rows, fixed,
      surfaceRows:surfaces, inventory:groupedFindings([...rows,...surfaces],awaited), summary, timings, rebuilt:rebuilt.count, signals, work, kinds, lengths}, null, 2) + '\n');
    console.info(`${summary}. ${timings} ${rows.length} main rows, ${surfaces.length} publication rows. ${failures}. Report ${results}`);
    expect(digests.length + publicationRefusals.length + prefixes.length + problems.length, failures).toBe(0);
  } finally {
    await browser?.close();
    host?.close();
    await rm(root, {recursive:true, force:true});
  }
}, 3_300_000);
