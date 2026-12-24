// The TypeScript recorder against the shared cases (LLP 1056 §4): the same
// getters and throws Chrome gave, as the Rust recorder is held to them.
import { test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { runCases, untypedCases } from './cases.mjs';
import { Recorder, Path2D as RecorderPath2D, parseColor, parseFont, serializeColor } from '../recorder.js';

test('the shared cases hold for the TypeScript recorder', () => {
  const failed = runCases(() => new Recorder()).filter((r) => r.fail.length);
  expect(failed).toEqual([]);
});

test('calls only JavaScript can make convert and throw as in Chrome', () => {
  const failed = runCases(() => new Recorder(), untypedCases()).filter((r) => r.fail.length);
  expect(failed).toEqual([]);
});

test('colours serialise as Chrome serialises them', () => {
  const c = (s) => { const v = parseColor(s); return v === 'current' ? 'current' : v ? v.text ?? serializeColor(v) : 'none'; };
  expect(c('rgba(0,0,0,0.123456)')).toBe('rgba(0, 0, 0, 0.12)');
  expect(c('rgb(1 2 3 / 0.999)')).toBe('#010203');
  expect(c('hsl(120 50 50)')).toBe('#40bf40');
  expect(c('hsl(120, 50, 50)')).toBe('none');
  expect(c('#abcd')).toBe('rgba(170, 187, 204, 0.867)');
  // hwb() has no upper bound on whiteness or blackness: Chrome's rgb(170, 170, 170), 200 / 300.
  expect(c('hwb(0 200% 100%)')).toBe('#aaaaaa');
  expect(c('hwb(0 50% 150%)')).toBe('#404040');
  expect(c('hwb(200 120% 30%)')).toBe('#cccccc');
  expect(c('hsl(200 50% 150%)')).toBe('#ffffff');
  // A component written `none` reads back as `none` (Chrome 156).
  expect(c('oklch(0.7 0 none)')).toBe('oklch(0.7 0 none)');
  expect(c('lab(none 20 20)')).toBe('lab(none 20 20)');
  expect(c('oklch(0.7 0.1 120 / none)')).toBe('oklch(0.7 0.1 120 / none)');
  expect(c('color(srgb none 0.5 0.5)')).toBe('color(srgb none 0.5 0.5)');
});

test("currentColor inside a colour is the node's", () => {
  const ctx = new Recorder();
  for (const [currentColor, mixed] of [[[255, 0, 0, 1], 'color(srgb 0.5 0 0.5)'], [[0, 255, 0, 1], 'color(srgb 0 0.5 0.5)']]) {
    ctx._.env.currentColor = currentColor;
    ctx.fillStyle = 'color-mix(in srgb, currentColor, blue)';
    expect(ctx.fillStyle).toBe(mixed);
    ctx.strokeStyle = 'rgb(from color-mix(in srgb, currentColor, blue) r g b)';
    expect(ctx.strokeStyle).toBe(mixed);
  }
  // A gradient has no node, so its currentColor is black.
  ctx.createLinearGradient(0, 0, 1, 0).addColorStop(0, 'color-mix(in srgb, currentColor, blue)');
  expect(records(ctx._.take()[0]).find(([code]) => code === 32)[1].slice(2)).toEqual([0, 0, 128, 1]);
});

test('colours nest 32 deep, as in the Rust recorder', () => {
  const nested = (n) => 'rgb(from '.repeat(n) + 'red' + ' r g b)'.repeat(n);
  expect(parseColor(nested(32)).text).toBe('color(srgb 1 0 0)');
  for (const n of [33, 10_000]) expect(parseColor(nested(n))).toBe(null);
});

test('math functions nest 32 deep, as in the Rust recorder', () => {
  const nested = (n, v) => 'calc('.repeat(n) + v + ')'.repeat(n);
  expect(parseColor(`rgb(${nested(32, 9)} 0 0)`)).toEqual([9, 0, 0, 1]);
  expect(parseColor(`rgb(max(${Array(33).fill('calc(9)')}) 0 0)`)).toEqual([9, 0, 0, 1]);
  expect(parseFont(`${nested(32, '9px')} a`).size).toBe(9);
  for (const n of [33, 100_000]) {
    expect(parseColor(`rgb(${nested(n, 9)} 0 0)`)).toBe(null);
    expect(parseFont(`${nested(n, '9px')} a`)).toBe(null);
  }
});

// A list's records as [code, operands] (canvas/src/list.rs).
function records(bytes) {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), out = [];
  for (let at = 8; at + 8 <= v.byteLength;) {
    const code = v.getUint32(at, true), count = v.getUint32(at + 4, true), k = [];
    at += 8;
    for (let i = 0; i < count; i++, at += 8) k.push(v.getFloat64(at, true));
    out.push([code, k]);
  }
  return out;
}

test('converted arguments record what the numbers record', () => {
  const recorded = (draw) => {
    const ctx = new Recorder();
    ctx._.env.host = { image: () => [2, 2] };
    draw(ctx, new Path2D());
    return ctx._.take().map(records);
  };
  // Each pair paints the same pixels in Chrome 159.
  const pairs = [
    [(c) => c.fillRect(null, true, [30], '40'), (c) => c.fillRect(0, 1, 30, 40)],
    [(c) => c.strokeRect('1', '2', '30', '40'), (c) => c.strokeRect(1, 2, 30, 40)],
    [(c) => c.clearRect('1', '2', '30', '40'), (c) => c.clearRect(1, 2, 30, 40)],
    [(c) => c.moveTo('10', '10'), (c) => c.moveTo(10, 10)],
    [(c) => c.lineTo('50', [20]), (c) => c.lineTo(50, 20)],
    [(c) => c.quadraticCurveTo('30', '0', '30', '40'), (c) => c.quadraticCurveTo(30, 0, 30, 40)],
    [(c) => c.bezierCurveTo('30', '0', '30', '40', '5', '60'), (c) => c.bezierCurveTo(30, 0, 30, 40, 5, 60)],
    [(c) => c.rect('1', '2', '30', '40'), (c) => c.rect(1, 2, 30, 40)],
    [(c) => c.arc('30', '30', '20', '0', '3'), (c) => c.arc(30, 30, 20, 0, 3)],
    [(c) => c.ellipse('30', '30', '20', '10', '1', '0', '3'), (c) => c.ellipse(30, 30, 20, 10, 1, 0, 3)],
    [(c) => { c.moveTo(0, 0); c.arcTo('30', '0', '30', '40', '10'); }, (c) => { c.moveTo(0, 0); c.arcTo(30, 0, 30, 40, 10); }],
    [(c) => c.roundRect('10', '10', '40', '30', '8'), (c) => c.roundRect(10, 10, 40, 30, 8)],
    [(c) => c.roundRect(10, 10, 40, 30, new Set([8, null])), (c) => c.roundRect(10, 10, 40, 30, [8, 0])],
    [(c) => c.roundRect(10, 10, 40, 30, [8, undefined]), (c) => c.roundRect(10, 10, 40, 30, [8, 0])],
    [(c, p) => { p.rect('1', '2', '30', '40'); c.fill(p); }, (c, p) => { p.rect(1, 2, 30, 40); c.fill(p); }],
    [(c) => c.fill({ toString: () => 'evenodd' }), (c) => c.fill('evenodd')],
    [(c) => c.drawImage('tile', '5', '5'), (c) => c.drawImage('tile', 5, 5)],
    [(c) => c.fillText('a', '20', '30', '4'), (c) => c.fillText('a', 20, 30, 4)],
    // The getter omits the oblique angle, but the drawing keeps its style.
    [(c) => { c.font = 'oblique calc(1turn) 18px serif'; c.fillText('A', 0, 20); },
     (c) => { c.font = 'oblique 90deg 18px serif'; c.fillText('A', 0, 20); }],
    [(c) => { const d = c.createImageData('2', '2'); c.putImageData(d, 3.9, '1'); }, (c) => { const d = c.createImageData(2, 2); c.putImageData(d, 3, 1); }],
    // Nothing is added through a matrix that is not finite.
    [(c, p) => { p.addPath(new Path2D('M0 0 L50 50'), { a: NaN }); c.stroke(p); }, (c, p) => c.stroke(p)],
    // An argument past the last one is not read.
    [(c) => c.drawImage('tile', 0, 0, 1, 1, 5, 5, 20, 20, 1n), (c) => c.drawImage('tile', 0, 0, 1, 1, 5, 5, 20, 20)],
    [(c) => { const d = c.createImageData(2, 2); c.putImageData(d, 3, 1, 0, 0, 1, 1, 1n); }, (c) => { const d = c.createImageData(2, 2); c.putImageData(d, 3, 1, 0, 0, 1, 1); }],
    [(c) => { c.fillStyle = c.createPattern('tile', []); c.fillRect(0, 0, 9, 9); }, (c) => { c.fillStyle = c.createPattern('tile', 'repeat'); c.fillRect(0, 0, 9, 9); }],
  ];
  for (const [converted, numeric] of pairs) {
    const expected = recorded(numeric);
    expect(expected).not.toEqual([]);
    expect(recorded(converted)).toEqual(expected);
  }
});

test('a pattern checks its repetition and its matrix', () => {
  const ctx = new Recorder();
  ctx._.env.host = { image: () => [2, 2] };
  expect(() => ctx.createPattern('tile', undefined)).toThrow("('undefined')");
  const pattern = ctx.createPattern('tile', null);
  expect(() => pattern.setTransform(5)).toThrow(TypeError);
  expect(() => pattern.setTransform({ a: 1, m11: 2 })).toThrow(TypeError);
});

test('a matrix refuses the CSS strings only a page can read', () => {
  const m = new Recorder().getTransform();
  expect(() => new DOMMatrix('scale(2)')).toThrow('CSS transform string');
  expect(() => m.setMatrixValue('scale(2)')).toThrow('CSS transform string');
  expect(() => new DOMMatrix({ a: 2 })).toThrow('DOMMatrix.fromMatrix()');
  expect(m.isIdentity).toBe(true);
});

test('getTransform returns the DOMMatrix of a realm that has one', () => {
  // The class is chosen as the module loads, so this needs a realm of its own.
  const run = spawnSync(process.execPath, ['-e', `
    globalThis.DOMMatrix = class { constructor(entries) { this.entries = entries; } };
    const { Recorder } = await import(${JSON.stringify(new URL('../recorder.js', import.meta.url).href)});
    const ctx = new Recorder();
    ctx.translate(5, 6);
    const m = ctx.getTransform();
    m.entries[4] = 0;
    console.log(m instanceof DOMMatrix, ctx.getTransform().entries.join());
  `], { encoding: 'utf8' });
  expect(run.status, run.stderr).toBe(0);
  expect(run.stdout.trim()).toBe('true 1,0,0,1,5,6');
});

test('fillStyle and strokeStyle return the object they were given', () => {
  const ctx = new Recorder();
  ctx._.env.host = { image: () => [2, 2] };
  for (const g of [ctx.createLinearGradient(0, 0, 1, 1), ctx.createPattern('tile', 'repeat')]) for (const style of ['fillStyle', 'strokeStyle']) {
    ctx[style] = g;
    expect(ctx[style]).toBe(g);
    ctx.save();
    ctx[style] = 'red';
    ctx.restore();
    expect(ctx[style]).toBe(g);
    ctx.reset();
    expect(ctx[style]).toBe('#000000');
  }
});

test('a rejected arcTo leaves both paths empty', () => {
  const ctx = new Recorder(), path = new RecorderPath2D();
  for (const target of [ctx, path]) {
    expect(() => target.arcTo(1, 1, 10, 10, '-1')).toThrow();
  }
  ctx.stroke(path);
  expect(records(ctx._.take()[0])).toEqual([[86, []]]); // StrokePath alone
});

test('arcTo near-collinear turns record a line to the corner', () => {
  for (const dy of [1e-7, 1e-4, 1e-2, 0.0244, 0.0245]) {
    for (const sign of [-1, 1]) for (const x2 of [0, 200]) for (const path2d of [false, true]) {
      const ctx = new Recorder(), path = path2d ? new Path2D() : ctx;
      path.moveTo(0, 50);
      path.arcTo(100, 50, x2, 50 + sign * dy, 5);
      if (path2d) ctx.stroke(path); else ctx.stroke();
      const lists = ctx._.take();
      expect(lists.length).toBe(1);
      const r = records(lists[0]);
      expect(r.every(([, k]) => k.every(Number.isFinite))).toBe(true);
      const lines = r.filter(([c]) => c === (path2d ? 81 : 42)).map(([, k]) => k);
      const curves = r.filter(([c]) => c === (path2d ? 83 : 44)).length;
      if (dy <= 0.0244) {
        expect(lines).toEqual([[100, 50]]);
        expect(curves).toBe(0);
      } else {
        expect(lines).not.toEqual([[100, 50]]);
        expect(curves).toBeGreaterThan(0);
      }
    }
  }
});

test('a display-p3 canvas records Display P3 bytes, as the Rust recorder does', () => {
  // canvas/tests/cases.rs `a_display_p3_canvas_records_display_p3_bytes`.
  const ctx = new Recorder();
  ctx._.env.p3 = true;
  ctx.fillStyle = 'red'; ctx.fillRect(0, 0, 1, 1);
  ctx.fillStyle = 'color(display-p3 1 0 0)'; ctx.fillRect(0, 0, 1, 1);
  for (const red of [0.49999999, 0.50000001]) {
    ctx.fillStyle = `color(display-p3 ${red} 0 0)`;
    expect(ctx.fillStyle).toBe('color(display-p3 0.5 0 0)');
    ctx.fillRect(0, 0, 1, 1);
  }
  ctx.putImageData(new ImageData(new Uint8ClampedArray([255, 0, 0, 255]), 1), 0, 0);
  expect(ctx.createImageData(1, 1).colorSpace).toBe('display-p3');
  const r = records(ctx._.take()[0]);
  expect(r.filter(([c]) => c === 10).map(([, k]) => k)).toEqual([
    [234, 51, 35, 1], [255, 0, 0, 1], [127, 0, 0, 1], [128, 0, 0, 1],
  ]);
  const pixel = r.find(([c]) => c === 72)[1][4];
  expect([pixel >>> 24, (pixel >>> 16) & 255, (pixel >>> 8) & 255, pixel & 255]).toEqual([234, 51, 35, 255]);
});

test('a font-relative spacing follows a later font, as the Rust recorder does', () => {
  // canvas/tests/cases.rs `a_font_relative_spacing_follows_a_later_font`.
  const width = (ctx) => ctx.measureText('Hello World').width;
  const ctx = new Recorder(), plain = width(ctx);
  ctx.letterSpacing = '1em';
  const atTen = width(ctx) - plain;
  ctx.font = '20px serif';
  const other = new Recorder();
  other.font = '20px serif';
  expect(width(ctx) - width(other)).toBe(2 * atTen);
  expect(ctx.letterSpacing).toBe('1em');
  ctx.letterSpacing = '1rem';
  expect(width(ctx) - width(other)).toBe(2 * atTen);
  ctx.wordSpacing = '10e-1ex';
  ctx.fillText('Hello World', 0, 0);
  const font = records(ctx._.take()[0]).find(([c]) => c === 60)[1];
  expect(font.slice(7, 9)).toEqual([20, 10]);
  ctx.letterSpacing = '1e308em';
  expect(Number.isFinite(width(ctx))).toBe(true);
});

test('measurement and drawing use the capped size and decoded family names', () => {
  const ctx = new Recorder();
  let measured;
  ctx._.env.host = { measure(input) { measured = JSON.parse(input); } };
  ctx.font = "2000em 'serif', a\\.b";
  ctx.fillText('A', 0, 0);
  expect(measured.css).toBe('10000px "serif", "a.b"');
  expect(measured.font[0]).toBe(10000);
  expect(measured.families).toBe('serif,a.b');
  const font = records(ctx._.take()[0]).find(([code]) => code === 60)[1];
  expect(font[0]).toBe(measured.font[0]);
  expect(String.fromCodePoint(...font.slice(9))).toBe(measured.families);
});

test('a number after Z ends the path there, as Chrome does', () => {
  // `Z` takes no numbers (SVG 2 §9.5.4); repeating it for the number never ended.
  const drawn = (d) => { const ctx = new Recorder(); ctx.stroke(new Path2D(d)); return ctx._.take(); };
  expect(drawn('M0 0 L10 0 Z 5')).toEqual(drawn('M0 0 L10 0 Z'));
  expect(drawn('M0 0 L10 0 z5 5')).toEqual(drawn('M0 0 L10 0 z'));
});

test('svg Path2D large arc radii and overflowing relative or reflected coordinates stay finite', () => {
  const cases = [
    'M0 0 A 1e160 1e160 0 0 1 10 0',
    'M0 0 A 1e308 1e308 0 0 1 10 0',
    'M 1e308 0 l 1e308 0',
    'M 1e308 0 h 1e308',
    'M 0 1e308 v 1e308',
    'M 0 0 C 0 0 -1e308 0 1e308 0 S 0 0 10 0',
    'M 0 0 Q -1e308 0 1e308 0 T 10 0',
    'M -1e308 0 A 1 1 0 0 1 1e308 0',
  ];
  for (const d of cases) {
    const ctx = new Recorder();
    ctx.stroke(new RecorderPath2D(d));
    for (const list of ctx._.take()) {
      for (const [, operands] of records(list)) {
        expect(operands.every(Number.isFinite)).toBe(true);
      }
    }
  }
  for (const d of ['M0 0 A 1e160 1e160 0 0 1 10 0', 'M0 0 A 1e100 1e100 0 0 1 10 0']) {
    const ctx = new Recorder();
    ctx.stroke(new RecorderPath2D(d));
    const r = records(ctx._.take()[0]);
    const draws = r.filter(([code]) => code === 81 || code === 83);
    expect(draws.length).toBeGreaterThan(0);
    const last = draws[draws.length - 1][1];
    expect(last.slice(-2)).toEqual([10, 0]);
  }
});
