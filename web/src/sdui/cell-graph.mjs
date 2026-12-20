// Chunk 2: Reactive WidgetCellGraph (LLP 1210.000 D3, D5.2, LLP 1222.000/1222.002, <= 1.8 KiB Br).
import { MAX_EVENT_BYTES, fixed, plain, display } from "./host-core.mjs";

const M = Math, { floor: fl, abs, min, max } = M, { isFinite: F, isNaN: N } = Number;
const EM = "\u2014", BE = "BudgetExceeded", IT = "InvalidTag", OL = "OpLimitExceeded";
const fail = (m) => { throw Error(m); };
const chkS = (s, m = 1024) => { if (new Blob([s]).size > m) fail(BE); };
const cn = (v) => (v === 0 ? 0 : v);
const nm = (s) => (s.k ? (s.k === 1 ? +s.v : NaN) : cn(s.v));
const bl = (s) => (s.k === 1 ? s.v : s.k ? !!s.v.length : F(s.v) && !!s.v);
const eq = (a, b) => a.k === b.k && (a.k ? a.v === b.v : (N(a.v) && N(b.v)) || cn(a.v) === cn(b.v));
const V = (k, v) => { if (k === 2) chkS(v); return { k, v: k ? v : F(v) ? cn(v) : NaN }; };

export function formatNumber(v, fmt) {
  if (!fmt) return plain(v);
  if (!F(v)) return EM;
  if (fmt < 4) return fixed(v, fmt - 1);
  if (fmt < 6) {
    return fixed(v, fmt === 4 ? 2 : 0)
      .replace(/^-?/, sign => sign + "$")
      .replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  }
  if (fmt < 9) return fixed(v * 100, fmt - 6) + "%";
  for (const [l, u] of [[1e9, "B"], [1e6, "M"], [1e3, "K"]]) if (abs(v) >= l) return fixed(v / l, 1) + u;
  return fixed(v);
}

const MATH = [
  abs, min, max, (a, b, c) => (b > c ? NaN : min(max(a, b), c)),
  fl, M.ceil, (a) => fl(a + 0.5), M.pow, M.sqrt, M.log, M.exp, (a, b) => (F(b) ? a % b : NaN),
];
const bin = (op, a, b) => {
  if (op === 4 || op === 5) return V(1, (op === 4) === eq(a, b));
  if (op > 9) return V(1, op === 10 ? bl(a) && bl(b) : bl(a) || bl(b));
  const x = nm(a), y = nm(b);
  return op < 4
    ? V(0, [x + y, x - y, x * y, y && F(y) ? x / y : NaN][op])
    : V(1, [x < y, x <= y, x > y, x >= y][op - 6]);
};

export class WidgetCellGraph {
  constructor(sk) {
    this.vals = sk.cells.map((c) => c.init);
    this.sk = sk;
    this.recompute();
  }
  e(x, cs, lv) {
    if (--this.o < 0) fail(OL);
    const ev = (y) => this.e(y, cs, lv), t = x.t;
    if (t < 4) return [x.v, this.vals[x.i], cs[x.i], V(0, lv)][t];
    if (t === 4) { const a = ev(x.a); return x.op ? V(1, !bl(a)) : V(0, -nm(a)); }
    if (t === 5) {
      const a = ev(x.a);
      return (x.op === 10 && !bl(a)) || (x.op === 11 && bl(a)) ? V(1, x.op === 11) : bin(x.op, a, ev(x.b));
    }
    if (t === 6) return ev(bl(ev(x.c)) ? x.a : x.b);
    if (t === 7) { const xs = x.args.map((a) => nm(ev(a))); return V(0, xs.some(N) ? NaN : MATH[x.fn](...xs)); }
    if (t === 8) return V(2, formatNumber(nm(ev(x.a)), x.fmt));
    if (t === 9) {
      let o = "";
      for (const p of x.parts) chkS(o += p.lit ?? display(ev(p.expr)), 256);
      return V(2, o);
    }
    const tbl = this.sk.tables[x.tbl];
    if (t === 10) {
      const r = nm(ev(x.row));
      return tbl.rows.length ? tbl.rows[N(r) || r < 0 ? 0 : min(fl(r), tbl.rows.length - 1)][x.col] : V(2, EM);
    }
    const rhs = ev(x.rhs);
    let cnt = 0;
    for (const row of tbl.rows) if (--this.o < 0 ? fail(OL) : bl(bin(x.op, row[x.col], rhs))) cnt++;
    return V(0, cnt);
  }
  recompute(keep) {
    if (!keep) this.o = 4096;
    const nc = [], ns = [], ev = (x, l = 0) => this.e(x, nc, l);
    for (const c of this.sk.calcs) nc.push(ev(c.expr));
    let tot = 0;
    for (const s of this.sk.series) {
      const lo = nm(ev(s.from)), hi = nm(ev(s.to)), pts = [];
      if (F(lo) && F(hi) && hi >= lo) {
        const n = min(fl(hi - lo) + 1, s.max, 120);
        for (let k = 0; k < n; k++) {
          if (++tot > 240) fail(BE);
          pts.push([nm(ev(s.x, lo + k)), nm(ev(s.y, lo + k))]);
        }
      }
      ns.push(pts);
    }
    this.calcVals = nc;
    this.seriesVals = ns;
  }
  a(st, k) {
    const p = this.vals.slice();
    for (const [i, v] of st) this.vals[i] = v;
    try { this.recompute(k); } catch (e) { this.vals = p; throw e; }
  }
  setCell(i, v) {
    const c = this.vals[i];
    if (!v || v.k !== c?.k) fail(IT);
    const n = V(v.k, v.v);
    if (!eq(c, n)) this.a([[i, n]]);
  }
  applyAssignments(ops) {
    if (ops.length > 4) fail(BE);
    const s = new Set(), st = [];
    this.o = 4096;
    for (const o of ops) {
      const i = o.target, c = this.vals[i];
      if (!c) fail(IT);
      if (s.has(i)) fail("DuplicateAssignTarget");
      s.add(i);
      const r = this.e(o.expr, this.calcVals, 0), k = c.k;
      st.push([i, V(k, k ? (k === 1 ? bl(r) : display(r)) : nm(r))]);
    }
    this.a(st, 1);
  }
  runAction({ assignments, emit }, onEvent) {
    const before = this.vals.slice();
    try {
      if (assignments.length) this.applyAssignments(assignments);
      if (emit) {
        const json = "{" + emit.fields.map(([k, e]) => `${JSON.stringify(k)}:${JSON.stringify(this.evalRaw(e))}`).join(",") + "}";
        chkS(json, MAX_EVENT_BYTES);
        onEvent?.(emit.name, json);
      }
      return true;
    } catch {
      this.vals = before;
      this.recompute();
      return false;
    }
  }
  q(x) { this.o = 4096; return this.e(x, this.calcVals, 0); }
  evalBool(x) { return bl(this.q(x)); }
  evalDisplay(x) { return display(this.q(x)); }
  evalRaw(x) { return this.q(x).v; }
}
