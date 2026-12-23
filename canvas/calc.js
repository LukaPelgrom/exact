// `calc()`, `min()`, `max()` and `clamp()` in a canvas colour or font
// (color/src/calc.rs). Literal and computed values share their unit readers.

// Exponents of percentages, angles and lengths. Products can cancel units
// across parentheses, as in (2px * 3px) / 1px.
export const NUMBER = 0, PERCENT = 1, ANGLE = 2, LENGTH = 3;
const powers = [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]];
const same = (a, b) => a === b || a.every((power, i) => power === b[i]);
// A percentage can cancel either an angle or a length in a ratio.
function resolved([pct, angle, length]) {
  if ((length === 0 && angle + pct === 0) || (angle === 0 && length + pct === 0)) return NUMBER;
  if (angle === 0 && length !== 0 && length + pct === 1) return LENGTH;
  if (angle === 1 && !length && !pct) return ANGLE;
  if (pct === 1 && !length && !angle) return PERCENT;
  return null;
}
const MAX_DEPTH = 32;
const CONSTANTS = new Map([["e", Math.E], ["pi", Math.PI], ["infinity", Infinity], ["-infinity", -Infinity], ["nan", NaN]]);

export const BASE_SIZE = 10, F32_MAX = 3.4028234663852886e38;
export const CSS_NUMBER = /^[+-]?(\d+|\d*\.\d+)(e[+-]?\d+)?$/i;
export function angle(t, readNumber) {
  for (const [unit, scale] of [["deg", 1], ["grad", 0.9], ["rad", 180 / Math.PI], ["turn", 360]]) {
    if (t.endsWith(unit)) {
      const value = readNumber(t.slice(0, -unit.length));
      return value === null ? null : { value, degrees: value * scale };
    }
  }
  return null;
}
export function fnum(t) {
  if (!CSS_NUMBER.test(t)) return null;
  return Math.max(-F32_MAX, Math.min(F32_MAX, Number(t)));
}
export function lengthPx(t, pct) {
  t = t.toLowerCase();
  if (pct && t.endsWith("%")) { const v = fnum(t.slice(0, -1)); return v === null ? null : v * BASE_SIZE / 100; }
  if (!/(?:em|ex|ch)$/.test(t)) return absoluteLength(t);
  const v = fnum(t.slice(0, t.endsWith("rem") ? -3 : -2));
  return v === null ? null : v * (t.endsWith("em") ? BASE_SIZE : BASE_SIZE / 2);
}
function absoluteLength(t) {
  for (const [u, per] of [["px", 1], ["pt", 4 / 3], ["pc", 16], ["in", 96], ["cm", 96 / 2.54], ["mm", 96 / 25.4], ["q", 96 / 101.6]]) {
    if (t.endsWith(u)) { const v = fnum(t.slice(0, -u.length)); return v === null ? null : v * per; }
  }
  return null;
}

function literal(t, font, basis) {
  if (t.endsWith("%")) {
    const v = fnum(t.slice(0, -1));
    if (v === null) return null;
    return basis === undefined ? [v, PERCENT] : [v * basis / 100, LENGTH];
  }
  const n = fnum(t);
  if (n !== null) return [n, NUMBER];
  const a = angle(t, fnum);
  if (a) return [a.degrees, ANGLE];
  const px = font ? lengthPx(t, false) : absoluteLength(t);
  return px === null ? null : [px, LENGTH];
}
const colorLiteral = t => literal(t, false);
const fontLiteral = t => literal(t, true);
const sizeLiteral = t => literal(t, true, BASE_SIZE);

export function fontMath(text) {
  const result = math(text, fontLiteral);
  if (result?.kind === PERCENT) return { value: result.value * BASE_SIZE / 100, kind: LENGTH, end: result.end };
  if (result || !text.includes("%")) return result;
  // A mixed sum or comparison needs a common unit.
  return math(text, sizeLiteral);
}

/**
 * The math function `text` starts with, as `{ value, kind, end }`, or null.
 * `literal` reads one lowercase number, percentage or dimension as `[value, kind]`.
 */
function math(text, literal) {
  let at, depth, percent;
  const eat = (char) => { const found = text[at] === char; if (found) at++; return found; };
  // A comment alone does not separate `+` or `-` from its operands.
  function space() {
    for (let found = false; ;) {
      if (/[ \t\n\r\f]/.test(text.charAt(at))) { found = true; at++; }
      else if (text.startsWith("/*", at)) { const end = text.indexOf("*/", at + 2); at = end < 0 ? text.length : end + 2; }
      else return found;
    }
  }
  function word() {
    const start = at;
    while (/[\w.%+-]/.test(text.charAt(at))) at++;
    return text.slice(start, at).toLowerCase();
  }
  function sum() {
    let a = product();
    while (a) {
      const start = at, spaced = space(), op = text[at];
      if (!spaced || (op !== "+" && op !== "-")) { at = start; break; }
      at++;
      const b = space() ? product() : null;
      a = b && same(b[1], a[1]) ? [op === "+" ? a[0] + b[0] : a[0] - b[0], a[1]] : null;
    }
    return a;
  }
  function product() {
    let a = value();
    while (a) {
      const start = at;
      space();
      const op = text[at];
      if (op !== "*" && op !== "/") { at = start; break; }
      at++;
      const b = value();
      if (!b) return null;
      const units = a[1].map((power, i) => op === "*" ? power + b[1][i] : power - b[1][i]);
      a = [op === "*" ? a[0] * b[0] : a[0] / b[0], units];
    }
    return a;
  }
  function value() {
    space();
    const name = word();
    if (eat("(")) return call(name);
    const v = CONSTANTS.has(name) ? [CONSTANTS.get(name), NUMBER] : literal(name);
    return v && [v[0], powers[v[1] === PERCENT ? percent : v[1]]];
  }
  // What follows `name(`, up to its `)`. Bare parentheses have no name.
  function call(name) {
    if (++depth > MAX_DEPTH) return null;
    const v = name === "" || name === "calc" ? sum() : name === "min" || name === "max" ? fold(Math[name]) : name === "clamp" ? clamp() : null;
    space();
    depth--;
    return v && eat(")") ? v : null;
  }
  const comma = () => { space(); return eat(","); };
  function fold(pick) {
    let a = sum();
    while (a && comma()) {
      const b = sum();
      a = b && same(b[1], a[1]) ? [pick(a[0], b[0]), a[1]] : null;
    }
    return a;
  }
  // `none` leaves a side of clamp() open.
  function clamp() {
    const low = bound(-Infinity), v = comma() ? sum() : null, high = comma() ? bound(Infinity) : null;
    if (!low || !v || !high || [low, high].some(([, kind]) => kind !== null && !same(kind, v[1]))) return null;
    return [Math.max(low[0], Math.min(v[0], high[0])), v[1]];
  }
  function bound(open) {
    space();
    const start = at;
    if (word() === "none") return [open, null];
    at = start;
    return sum();
  }

  function read(hint) {
    at = depth = 0;
    percent = hint;
    const name = word();
    return name && eat("(") ? call(name) : null;
  }
  let result = read(PERCENT);
  if (!result && text.includes("%")) {
    // Percentages in a mixed comparison can take the other unit
    // when the ratio cancels it.
    for (const hint of [LENGTH, ANGLE]) {
      const v = read(hint);
      if (v && same(v[1], powers[NUMBER])) { result = v; break; }
    }
  }
  if (!result) return null;
  // A NaN that leaves the outermost function is zero.
  const number = Number.isNaN(result[0]) ? 0 : Math.max(-F32_MAX, Math.min(F32_MAX, result[0]));
  const kind = resolved(result[1]);
  return kind === null ? null : { value: number, kind, end: at };
}

/**
 * A colour function's arguments with the value of each math function in its
 * place, or null when one does not read (color/src/lib.rs `computed`).
 */
export function computed(args) {
  let out = "";
  for (let open; (open = args.indexOf("(")) >= 0;) {
    let start = open;
    while (/[\w-]/.test(args.charAt(start - 1))) start--;
    const v = math(args.slice(start), colorLiteral);
    if (!v || v.kind === LENGTH) return null;
    // A function ends the word before it and starts a new one after it.
    out += `${args.slice(0, start)} ${v.value}${["", "%", "deg"][v.kind]} `;
    args = args.slice(start + v.end);
  }
  return out + args;
}
