// Arguments and exceptions by Web IDL's rules, for the recorder and its matrix.

class DOMExceptionLike extends Error {
  constructor(message, name) { super(message); this.name = name; }
}
export function throwDom(name, message) {
  if (name === "TypeError") throw new TypeError(message);
  if (name === "RangeError") throw new RangeError(message);
  const Native = globalThis.DOMException;
  throw Native ? new Native(message, name) : new DOMExceptionLike(message, name);
}

// Convert arguments in order before drawing. Unary + rejects BigInt.

/** Whether up to eight numbers are all finite: only a finite one times 0 is 0. */
export const finite = (a, b = 0, c = 0, d = 0, e = 0, f = 0, g = 0, h = 0) =>
  a * 0 + b * 0 + c * 0 + d * 0 + e * 0 + f * 0 + g * 0 + h * 0 === 0;
export const toNumber = (v) => +v;
export const isObject = (v) => v !== null && (typeof v === "object" || typeof v === "function");
export function need(count, given) {
  if (given < count) throw new TypeError(`${count} argument${count === 1 ? "" : "s"} required, but only ${given} present.`);
}
export function mustBe(Class, name, v) { if (!(v instanceof Class)) throw new TypeError(`The argument is not of type '${name}'.`); }
// Web IDL stops at a failed conversion without calling the iterator's return().
export function sequence(v, convert, method) {
  if (!isObject(v)) throw new TypeError("The provided value cannot be converted to a sequence.");
  const iterator = Reflect.apply(method ?? v[Symbol.iterator], v, []);
  if (!isObject(iterator)) throw new TypeError("Expected an iterator object.");
  const next = iterator.next, list = [];
  for (;;) {
    const step = Reflect.apply(next, iterator, []);
    if (!isObject(step)) throw new TypeError("Expected an iterator result object.");
    if (step.done) return list;
    list.push(convert(step.value));
  }
}
export function double(v) {
  v = +v;
  if (!Number.isFinite(v)) throw new TypeError("The provided double value is non-finite.");
  return v;
}
/** A `long` that must be in range. */
export function long(v) {
  v = Math.trunc(double(v));
  if (v < -2147483648 || v > 2147483647) throw new TypeError("Value is outside the 'long' value range.");
  return v;
}
