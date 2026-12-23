// Location and pattern matching shared by the JS router and web servers.
const HEX = "0123456789ABCDEF", utf8 = new TextEncoder();
export const enc = (s, esc) => { let o = ""; for (const b of utf8.encode(s)) o += esc(b) ? "%" + HEX[b >> 4] + HEX[b & 15] : String.fromCharCode(b); return o; };
const clean = s => s.replace(/^[\0- ]+|[\0- ]+$/g, "").replace(/[\t\n\r]/g, "");
export const escapePath = path => enc(path, b => b < 0x21 || b > 0x7e || '"#<>?^`{}|'.includes(String.fromCharCode(b)));
/** `canonical` (route/src/location.rs): path and query, dot segments resolved, escaped. */
export function canonical(location) {
  let input = clean(location[0] === "/" ? location : "/" + location).split("#")[0];
  let [path, ...q] = input.split("?"); const query = q.join("?");
  path = path.replace(/\\/g, "/").replace(/^\//, "");
  const segs = [], parts = path.split("/");
  parts.forEach((seg, i) => {
    const d = seg.toLowerCase(), last = i === parts.length - 1;
    if (d === "." || d === "%2e") { if (last) segs.push(""); }
    else if (["..", ".%2e", "%2e.", "%2e%2e"].includes(d)) { segs.pop(); if (last) segs.push(""); }
    else segs.push(escapePath(seg));
  });
  return "/" + segs.join("/") + (query ? "?" + enc(query, b => b < 0x21 || b > 0x7e || "\"#<>'".includes(String.fromCharCode(b))) : "");
}
const segments = p => p === "/" ? [] : p.replace(/^\//, "").split("/");
/** Route separators are structural. Decode each segment once, before
 * matching, so neither a bad escape nor a decoded separator can bind. */
export function decodedPath(path) {
  try {
    const parts = segments(path).map(decodeURIComponent);
    return parts.some(s => s === '.' || s === '..' || /[/\\\0]/.test(s)) ? null : parts;
  } catch {
    return null;
  }
}

export function patternShape(pattern) {
  return segments(canonical(pattern)).map(s => s.startsWith(':') ? null : decodeURIComponent(s));
}

export function matchesShape(shape, parts) {
  return shape.length === parts.length
    && shape.every((s, i) => s === null ? parts[i] !== '' : s === parts[i]);
}

export function matchPattern(table, url, bind = () => {}) {
  const parts = decodedPath(url.split(/[?#]/, 1)[0]);
  if (!parts) return -1;
  for (let i = 0; i < table.length; i++) {
    const r = table[i];
    if (r.notfound || !matchesShape(patternShape(r.pattern), parts)) continue;
    segments(r.pattern).forEach((s, k) => { if (s.startsWith(':')) bind(s.slice(1), parts[k]); });
    return i;
  }
  return -1;
}
