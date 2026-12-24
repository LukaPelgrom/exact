// `color-mix()` and relative colours in a canvas style (CSS Color 5 §3 and §4;
// color/src/derived.rs). The text is lowercase, and `read` gives a colour
// inside it as `{ space, c, alpha, missing }`, or null.

import { computed } from "./calc.js";
import { convert, interpolate, isFunction, isPolar, isSpace } from "./spaces.js";

const METHODS = ["shorter", "longer", "increasing", "decreasing"];
const spaceName = (name) => name === "xyz" ? "xyz-d65" : name;

/** The text cut at each comma outside parentheses, or null when they do not pair. */
function items(text) {
  const out = [];
  let depth = 0, start = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "(") depth++;
    else if (c === ")") { if (--depth < 0) return null; }
    else if (c === "," && depth === 0) {
      if (out.length === 2) return null;
      out.push(text.slice(start, i));
      start = i + 1;
    }
  }
  return depth === 0 ? [...out, text.slice(start)] : null;
}
/** The first word, a function with its arguments counting as one, and what follows it. */
function word(text) {
  text = text.trimStart();
  let depth = 0, end = 0;
  for (; end < text.length; end++) {
    const c = text[end];
    if (c === "(") depth++;
    else if (c === "%" && !depth) { end++; break; }
    else if (c === ")") { if (--depth <= 0) { end++; break; } }
    else if (depth === 0 && /[ \t\n\r\f]/.test(c)) break;
  }
  return [text.slice(0, end), text.slice(end).trim()];
}

/** A mixed colour and its percentage, which may come first. */
function share(text, read, percent) {
  // A math function is bounded to 0 to 100%, and a literal outside it refused.
  const value = (t) => {
    if (t.includes("(")) { const p = percent(computed(t)?.trim() ?? ""); return p && Math.min(100, Math.max(0, p)); }
    const p = percent(t);
    return p < 0 || p > 100 ? null : p;
  };
  const [first, rest] = word(text), leading = value(first);
  const w = read(leading === null ? first : rest), p = leading ?? (rest ? value(rest) : undefined);
  return !w || p === null ? null : [w, p];
}
function method(words) {
  if (words[0] !== "in") return ["oklab", "shorter"];
  const space = spaceName(words[1]);
  if (!isSpace(space)) return null;
  if (words.length === 2) return [space, "shorter"];
  return words.length === 4 && isPolar(space) && METHODS.includes(words[2]) && words[3] === "hue" ? [space, words[2]] : null;
}
/** The colour a `color-mix()` with these arguments makes, or null. */
export function mixed(body, read, percent) {
  const parts = items(body);
  if (!parts) return null;
  const words = parts[0].trim().split(/\s+/, 5), how = method(words);
  if (words[0] === "in") parts.shift();
  if (!how || parts.length !== 2) return null;
  const a = share(parts[0], read, percent), b = share(parts[1], read, percent);
  if (!a || !b) return null;
  const pa = a[1] ?? (b[1] === undefined ? 50 : 100 - b[1]), pb = b[1] ?? 100 - pa, sum = pa + pb;
  const w = interpolate(a[0], b[0], sum === 0 ? 0.5 : pb / sum, ...how);
  w.alpha *= Math.min(1, sum / 100);
  return w;
}

const CHANNELS = new Map([["rgb", "srgb r g b"], ["rgba", "srgb r g b"], ["hsl", "hsl h s l"], ["hsla", "hsl h s l"], ["hwb", "hwb h w b"],
  ["lab", "lab l a b"], ["lch", "lch l c h"], ["oklab", "oklab l a b"], ["oklch", "oklch l c h"]]);
/**
 * A relative colour's space and its arguments, each channel of the origin
 * colour that they name read as a number in the function's own units, or null.
 */
export function relative(name, body, read) {
  const [from, afterFrom] = word(body);
  if (from !== "from") return null;
  let [origin, args] = word(afterFrom), names = CHANNELS.get(name), prefix = "";
  if (name === "color") {
    [prefix, args] = word(args);
    const space = spaceName(prefix);
    if (!isSpace(space) || isFunction(space)) return null;
    names = `${space} ${space.startsWith("xyz") ? "x y z" : "r g b"}`;
  }
  origin = names && read(origin);
  if (!origin) return null;
  const [space, ...channels] = names.split(" "), w = convert(origin, space), scale = name.startsWith("rgb") ? 255 : 1;
  const values = new Map(channels.map((channel, i) => [channel, w.missing[i] ? "none" : w.c[i] * scale]));
  values.set("alpha", w.missing[3] ? "none" : w.alpha);
  let depth = 0;
  args = args.replace(/[()]|[\w.%+-]+/g, (word) => {
    depth += word === "(" ? 1 : word === ")" ? -1 : 0;
    const v = values.get(word);
    // A missing channel is zero in a math function.
    return v === "none" && depth > 0 ? 0 : v ?? word;
  });
  if (args.includes("(")) args = computed(args);
  if (args === null) return null;
  if (!args.includes("/")) args += ` / ${values.get("alpha")}`;
  return { space, args: `${prefix} ${args}` };
}
