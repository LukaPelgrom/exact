// Conversions between CSS colour spaces and linear sRGB, and mixing in a space
// (color/src/lib.rs and color/src/mix.rs, with the same digits).

export const mul3 = (m, v) => [0, 1, 2].map((i) => m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2]);
const XYZ_TO_SRGB = [[3.2409699419045226, -1.537383177570094, -0.4986107602930034], [-0.9692436362808796, 1.8759675015077202, 0.04155505740717559], [0.05563007969699366, -0.20397695888897652, 1.0569715142428786]];
const D50_TO_D65 = [[0.955473421488075, -0.02309845494876471, 0.06325924320057072], [-0.0283697093338637, 1.0099953980813041, 0.021041441191917323], [0.012314014864481998, -0.020507649298898964, 1.330365926242124]];
const P3_TO_XYZ = [[0.4865709486482162, 0.26566769316909306, 0.1982172852343625], [0.2289745640697488, 0.6917385218365064, 0.079286914093745], [0, 0.04511338185890264, 1.043944368900976]];
const A98_TO_XYZ = [[0.5766690429101305, 0.1855582379065463, 0.1882286462349947], [0.29734497525053605, 0.6273635662554661, 0.0752914584939978], [0.02703136138641234, 0.07068885253582723, 0.9913375368376388]];
const PROPHOTO_TO_XYZ_D50 = [[0.7977666449006423, 0.13518129740053308, 0.0313477341283922], [0.2880748288194013, 0.711835234241873, 0.00008993693872564], [0, 0, 0.8251046025104602]];
const REC2020_TO_XYZ = [[0.6369580483012914, 0.14461690358620832, 0.1688809751641721], [0.2627002120112671, 0.6779980715188708, 0.05930171646986196], [0, 0.028072693049087428, 1.060985057710791]];
const signed = (c, f) => Math.sign(c) * f(Math.abs(c));
const rec2020Linear = (c) => signed(c, a => a < 0.018053968510807 * 4.5 ? a / 4.5 : ((a + 1.09929682680944 - 1) / 1.09929682680944) ** (1 / 0.45));
export const toLinear = (c) => { const a = Math.abs(c); return Math.sign(c) * (a <= 0.04045 ? a / 12.92 : ((a + 0.055) / 1.055) ** 2.4); };
export const encoded = (c) => { const a = Math.abs(c); return Math.sign(c) * (a <= 0.0031308 ? 12.92 * a : 1.055 * a ** (1 / 2.4) - 0.055); };
function labToLinear([l, a, b]) {
  const K = 24389 / 27, E = 216 / 24389, f1 = (l + 16) / 116, f0 = a / 500 + f1, f2 = f1 - b / 200;
  const x = f0 ** 3 > E ? f0 ** 3 : (116 * f0 - 16) / K, y = l > K * E ? f1 ** 3 : l / K, z = f2 ** 3 > E ? f2 ** 3 : (116 * f2 - 16) / K;
  return mul3(XYZ_TO_SRGB, mul3(D50_TO_D65, [x * 0.3457 / 0.3585, y, z * (1 - 0.3457 - 0.3585) / 0.3585]));
}
function oklabToLinear([l, a, b]) {
  const l_ = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3, m_ = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3, s_ = (l - 0.0894841775 * a - 1.2914855480 * b) ** 3;
  return [4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_, -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_, -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_];
}
export function hsl(h, s, l) {
  h %= 360;
  if (h < 0) h += 360; // Adding a turn to a positive hue would round it.
  const f = (n) => { const k = (n + h / 30) % 12, a = s * Math.min(l, 1 - l); return l - a * Math.min(Math.max(Math.min(k - 3, 9 - k), -1), 1); };
  return [f(0), f(8), f(4)];
}
export function hwb(h, w, b) {
  if (w + b >= 1) { const g = w / (w + b); return [g, g, g]; }
  return hsl(h, 1, 0.5).map((x) => x * (1 - w - b) + w);
}

function inverse([[a, b, c], [d, e, f], [g, h, i]]) {
  const det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
  return [[e * i - f * h, c * h - b * i, b * f - c * e], [f * g - d * i, a * i - c * g, c * d - a * f], [d * h - e * g, b * g - a * h, a * e - b * d]]
    .map((row) => row.map((v) => v / det));
}
const SRGB_TO_XYZ = inverse(XYZ_TO_SRGB), XYZ_TO_P3 = inverse(P3_TO_XYZ), XYZ_TO_A98 = inverse(A98_TO_XYZ), XYZ_TO_REC2020 = inverse(REC2020_TO_XYZ);
const XYZ_D50_TO_PROPHOTO = inverse(PROPHOTO_TO_XYZ_D50);
const D65_TO_D50 = [[1.0479297925449969, 0.022946870601609652, -0.05019226628920524], [0.02962780877005599, 0.9904344267538799, -0.017073799063418826], [-0.009243040646204504, 0.015055191490298152, 0.7518742814281371]];
const linearToRec2020 = (a) => a < 0.018053968510807 ? 4.5 * a : 1.09929682680944 * a ** 0.45 - (1.09929682680944 - 1);
const toXyz = (lin) => mul3(SRGB_TO_XYZ, lin), toXyzD50 = (lin) => mul3(D65_TO_D50, toXyz(lin));
const fromXyz = (v) => mul3(XYZ_TO_SRGB, v), fromXyzD50 = (v) => fromXyz(mul3(D50_TO_D65, v));
function linearToLab(lin) {
  const K = 24389 / 27, E = 216 / 24389, white = [0.3457 / 0.3585, 1, (1 - 0.3457 - 0.3585) / 0.3585];
  const [x, y, z] = toXyzD50(lin).map((v, i) => { const r = v / white[i]; return r > E ? Math.cbrt(r) : (K * r + 16) / 116; });
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
function linearToOklab([r, g, b]) {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b), m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b), s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s];
}
export const turn = (h) => ((h % 360) + 360) % 360;
const polar = ([l, a, b]) => [l, Math.sqrt(a * a + b * b), turn(Math.atan2(b, a) * 180 / Math.PI)];
const rectangular = ([l, c, h]) => [l, c * Math.cos(h * Math.PI / 180), c * Math.sin(h * Math.PI / 180)];
function hueOf([r, g, b], max, d) {
  if (d === 0) return 0;
  return 60 * (max === r ? ((g - b) / d % 6 + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4);
}
function srgbToHsl(rgb) {
  const max = Math.max(...rgb), min = Math.min(...rgb), d = max - min, h = hueOf(rgb, max, d), l = (max + min) * 0.5;
  const span = 1 - Math.abs(2 * l - 1), s = d === 0 || span === 0 ? 0 : d / span;
  // Outside 0 to 1 the lightness turns the saturation negative: the opposite hue.
  return s < 0 ? [turn(h + 180), -s * 100, l * 100] : [h, s * 100, l * 100];
}
function srgbToHwb(rgb) {
  const max = Math.max(...rgb), min = Math.min(...rgb);
  return [hueOf(rgb, max, max - min), min * 100, (1 - max) * 100];
}

// Each space's components to linear sRGB, unclipped, and back.
const each = (f) => (v) => v.map(f), same = (v) => v;
const a98ToLinear = (c) => signed(c, (a) => a ** (563 / 256)), linearToA98 = (c) => signed(c, (a) => a ** (256 / 563));
const prophotoToLinear = (c) => signed(c, (a) => a <= 16 / 512 ? a / 16 : a ** 1.8), linearToProphoto = (c) => signed(c, (a) => a < 1 / 512 ? a * 16 : a ** (1 / 1.8));
const rgb = (decode, m, back, encode) => [(v) => fromXyz(mul3(m, v.map(decode))), (lin) => mul3(back, toXyz(lin)).map(encode)];
export const SPACES = {
  srgb: [each(toLinear), each(encoded)],
  "srgb-linear": [same, same],
  "display-p3": rgb(toLinear, P3_TO_XYZ, XYZ_TO_P3, encoded),
  "display-p3-linear": rgb(same, P3_TO_XYZ, XYZ_TO_P3, same),
  "a98-rgb": rgb(a98ToLinear, A98_TO_XYZ, XYZ_TO_A98, linearToA98),
  "prophoto-rgb": [(v) => fromXyzD50(mul3(PROPHOTO_TO_XYZ_D50, v.map(prophotoToLinear))), (lin) => mul3(XYZ_D50_TO_PROPHOTO, toXyzD50(lin)).map(linearToProphoto)],
  rec2020: rgb(rec2020Linear, REC2020_TO_XYZ, XYZ_TO_REC2020, (c) => signed(c, linearToRec2020)),
  "xyz-d65": [fromXyz, toXyz],
  "xyz-d50": [fromXyzD50, toXyzD50],
  lab: [labToLinear, linearToLab],
  lch: [(v) => labToLinear(rectangular(v)), (lin) => polar(linearToLab(lin))],
  oklab: [oklabToLinear, linearToOklab],
  oklch: [(v) => oklabToLinear(rectangular(v)), (lin) => polar(linearToOklab(lin))],
  hsl: [(v) => srgbOf("hsl", v).map(toLinear)],
  hwb: [(v) => srgbOf("hwb", v).map(toLinear)],
};
/** The sRGB components of an `srgb`, `hsl` or `hwb` colour, or null. */
export function srgbOf(space, [x, y, z]) {
  return space === "srgb" ? [x, y, z] : space === "hsl" ? hsl(x, y / 100, z / 100) : space === "hwb" ? hwb(x, y / 100, z / 100) : null;
}

// A missing component stays missing where two spaces have it in common (CSS Color 4 §12.2).
const KINDS = { lab: "lightness a b", oklab: "lightness a b", lch: "lightness chroma hue", oklch: "lightness chroma hue", hsl: "hue chroma lightness", hwb: "hue whiteness blackness" };
const kinds = (space) => (KINDS[space] ?? "red green blue").split(" ");
export const isSpace = (name) => Object.prototype.hasOwnProperty.call(SPACES, name);
export const isPolar = (space) => kinds(space).includes("hue");
/** Whether a space has a function of its own and is not written in `color()`. */
export const isFunction = (space) => KINDS[space] !== undefined;
/** The colour `w` in the components of `space` (color/src/mix.rs `endpoint`). */
export function convert(w, space) {
  if (w.space === space) return w;
  const direct = srgbOf(w.space, w.c), linear = () => SPACES[w.space][0](w.c), pair = `${w.space} ${space}`;
  let c, chroma;
  if (space === "srgb" || space === "hsl" || space === "hwb") {
    const v = direct ?? linear().map(encoded);
    c = space === "srgb" ? v : space === "hsl" ? srgbToHsl(v) : srgbToHwb(v);
    chroma = Math.max(...v) - Math.min(...v);
  } else {
    c = pair === "oklab oklch" || pair === "lab lch" ? polar(w.c) : pair === "oklch oklab" || pair === "lch lab" ? rectangular(w.c) : SPACES[space][1](linear());
    chroma = c[1];
  }
  const was = kinds(w.space);
  // The hue a conversion gives a gray is powerless.
  const missing = kinds(space).map((kind) => w.missing[was.indexOf(kind)] === true || (kind === "hue" && Math.abs(chroma) < 1e-6));
  return { space, c, alpha: w.alpha, missing: [...missing, w.missing[3]] };
}

// `h2` moved by whole turns so that mixing from `h1` goes round as `method` says.
function hueArc(h1, h2, method, written) {
  let d = h2 - h1;
  if (!written && Math.abs(Math.abs(d) - 180) < 1e-6) d = Math.sign(d) * 180;
  if (method === "shorter") return d > 180 ? h2 - 360 : d < -180 ? h2 + 360 : h2;
  if (method === "longer") return d > 0 && d < 180 ? h2 - 360 : d > -180 && d <= 0 ? h2 + 360 : h2;
  if (method === "increasing") return d < 0 ? h2 + 360 : h2;
  return d > 0 ? h2 - 360 : h2;
}
/** The colour `t` of the way from `from` to `to` in `space`, premultiplied (color/src/mix.rs `interpolate`). */
export function interpolate(from, to, t, space, method) {
  const a = convert(from, space), b = convert(to, space);
  const missing = a.missing.map((m, i) => m && b.missing[i]);
  // What one colour is missing, it takes from the other.
  const at = (w, other, i) => (w.missing[i] ? other : w).c[i];
  const alphaOf = (w, other) => missing[3] ? 0 : (w.missing[3] ? other : w).alpha;
  const alphaA = alphaOf(a, b), alphaB = alphaOf(b, a), alpha = alphaA + (alphaB - alphaA) * t;
  // A missing alpha premultiplies nothing.
  const flat = missing[3] || (alphaA === 1 && alphaB === 1);
  const c = kinds(space).map((kind, i) => {
    if (missing[i]) return 0;
    let x = at(a, b, i), y = at(b, a, i);
    if (kind === "hue") return turn(x + (hueArc(x, y, method, a === from && b === to) - x) * t);
    if (!flat) { x *= alphaA; y *= alphaB; }
    const v = x + (y - x) * t;
    return flat || !(alpha > 0) ? v : v / alpha;
  });
  return { space, c, alpha, missing };
}
