// Canvas transforms and the Geometry Interfaces Level 1 objects returned
// by getTransform() and transformPoint() in a native executor.

import { isObject, mustBe, sequence, throwDom, toNumber } from "./webidl.js";

/** 2D matrices, `[a, b, c, d, e, f]` (canvas/src/geom.rs). */
export const M = {
  identity: () => [1, 0, 0, 1, 0, 0],
  then: (s, m) => [s[0] * m[0] + s[2] * m[1], s[1] * m[0] + s[3] * m[1], s[0] * m[2] + s[2] * m[3], s[1] * m[2] + s[3] * m[3],
    s[0] * m[4] + s[2] * m[5] + s[4], s[1] * m[4] + s[3] * m[5] + s[5]],
  apply: (m, x, y) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]],
  det: (m) => m[0] * m[3] - m[1] * m[2],
  invertible: (m) => m.every(Number.isFinite) && M.det(m) !== 0 && Number.isFinite(M.det(m)),
  invert(m) {
    if (!M.invertible(m)) return null;
    const k = 1 / M.det(m);
    return [m[3] * k, -m[1] * k, -m[2] * k, m[0] * k, (m[2] * m[5] - m[3] * m[4]) * k, (m[1] * m[4] - m[0] * m[5]) * k];
  },
};

const ENTRIES = [["a", "m11", 1], ["b", "m12", 0], ["c", "m21", 0], ["d", "m22", 1], ["e", "m41", 0], ["f", "m42", 0]];

function numberMember(object, key, initial) {
  const value = object?.[key];
  return value === undefined ? initial : +value;
}

// Read inherited dictionary members first. Alias checks wait until the
// remaining members of DOMMatrixInit have also been converted.
function read2D(m) {
  if (m != null && !isObject(m)) throw new TypeError("The provided value is not of type 'DOMMatrix2DInit'.");
  const values = ENTRIES.map(([name]) => numberMember(m, name));
  const aliases = ENTRIES.map(([, alias]) => numberMember(m, alias));
  return { values, aliases };
}

function resolve2D({ values, aliases }) {
  return ENTRIES.map(([name, alias, initial], i) => {
    const x = values[i], y = aliases[i];
    if (x !== undefined && y !== undefined && x !== y && !Object.is(x, y)) {
      throw new TypeError(`The '${name}' property should equal the '${alias}' property.`);
    }
    return y ?? x ?? initial;
  });
}

export function matrixInit(m) {
  return m == null ? M.identity() : resolve2D(read2D(m));
}

// A realm constructor can retain its input. The fallback can copy straight
// into its sixteen entries without going through a Web IDL sequence.
const NativeMatrix = globalThis.DOMMatrix;
export const matrixFromTransform = NativeMatrix ? m => new NativeMatrix(m.slice()) : installMatrix();
const DOMPointClass = globalThis.DOMPoint ?? installPoint();

function installMatrix() {
  // Matrices are column-major. A 2D matrix keeps the identity's entries
  // outside the six slots named a through f. The is2D flag can stay false
  // after a 3D operation restores those entries.
  const CELLS = [1, 2, 3, 4].flatMap((column) => [1, 2, 3, 4].map((row) => `m${column}${row}`));
  const FLAT = ENTRIES.map(([, alias]) => CELLS.indexOf(alias));
  const EXTRA = CELLS.map((_, i) => i).filter((i) => !FLAT.includes(i));
  const IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  const narrow = (m) => FLAT.map((i) => m[i]);
  const flat = ([a, b, c, d, e, f]) => ({ m: [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1], flat: true });

  function product(s, o) {
    if (s.flat && o.flat) return flat(M.then(narrow(s.m), narrow(o.m)));
    const m = o.m.map((_, i) => {
      const row = i % 4, column = i - row;
      return s.m[row] * o.m[column] + s.m[4 + row] * o.m[column + 1] + s.m[8 + row] * o.m[column + 2] + s.m[12 + row] * o.m[column + 3];
    });
    return { m, flat: false };
  }

  const singular = () => ({ m: IDENTITY.map(() => NaN), flat: false });
  function inverse(value) {
    const { m } = value;
    if (value.flat) {
      const six = M.invert(narrow(m));
      return six ? flat(six) : singular();
    }
    const cofactor = (row, column) => {
      // The other three rows and columns in cyclic order, which keeps the sign.
      const at = (i, j) => m[((column + j) % 4) * 4 + (row + i) % 4];
      const minor = at(1, 1) * (at(2, 2) * at(3, 3) - at(2, 3) * at(3, 2))
        - at(1, 2) * (at(2, 1) * at(3, 3) - at(2, 3) * at(3, 1))
        + at(1, 3) * (at(2, 1) * at(3, 2) - at(2, 2) * at(3, 1));
      return (row + column) % 2 ? -minor : minor;
    };
    const det = m[0] * cofactor(0, 0) + m[4] * cofactor(0, 1) + m[8] * cofactor(0, 2) + m[12] * cofactor(0, 3);
    if (det === 0 || !Number.isFinite(det)) return singular();
    return { m: m.map((_, i) => cofactor(Math.floor(i / 4), i % 4) / det), flat: false };
  }

  /** A turn of `degrees` about the unit axis, exact at each quarter. */
  function turn(x, y, z, degrees) {
    degrees %= 360; // Reduce before converting to radians to retain precision.
    const radians = degrees * Math.PI / 180;
    const [s, c] = degrees % 90 === 0 ? [[0, 1], [1, 0], [0, -1], [-1, 0]][(degrees / 90 + 4) % 4] : [Math.sin(radians), Math.cos(radians)];
    if (x === 0 && y === 0) return flat([c, z * s, -z * s, c, 0, 0]);
    const t = 1 - c;
    return {
      m: [
        c + x * x * t, x * y * t + z * s, x * z * t - y * s, 0,
        x * y * t - z * s, c + y * y * t, y * z * t + x * s, 0,
        x * z * t + y * s, y * z * t - x * s, c + z * z * t, 0,
        0, 0, 0, 1,
      ],
      flat: false,
    };
  }

  /** A `DOMMatrixInit`'s value. */
  function valueInit(init) {
    const entries = read2D(init), is2D = init?.is2D;
    const m = IDENTITY.slice();
    for (const i of EXTRA) m[i] = numberMember(init, CELLS[i], IDENTITY[i]);
    resolve2D(entries).forEach((v, i) => { m[FLAT[i]] = v; });
    const planar = EXTRA.every(i => m[i] === IDENTITY[i]);
    if (is2D && !planar) throw new TypeError("The is2D member is set to true but the input matrix is a 3d matrix.");
    return { m, flat: is2D === undefined ? planar : !!is2D };
  }

  function noCss() {
    throw new TypeError("Only a page can read a CSS transform string. Pass 6 or 16 numbers, or an object to DOMMatrix.fromMatrix().");
  }

  function fromNumbers(m, type) {
    if (type) mustBe(type, type.name, m);
    if (m.length !== 6 && m.length !== 16) {
      throw new TypeError("The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.");
    }
    // The typed array factories read entries directly, ignoring a custom iterator.
    if (type) m = Array.prototype.slice.call(m);
    return m.length === 6 ? flat(m) : { m, flat: false };
  }

  class DOMMatrix {
    constructor(init) {
      let value;
      if (init instanceof DOMMatrix) {
        init.toString(); // A page copies through the string, which a non-finite entry refuses.
        value = valueInit(init);
      } else if (init === undefined) {
        value = { m: IDENTITY.slice(), flat: true };
      } else {
        const iterator = isObject(init) && init[Symbol.iterator];
        if (typeof iterator !== "function") noCss();
        value = fromNumbers(sequence(init, toNumber, iterator));
      }
      Object.defineProperty(this, "_", { value });
    }
    static fromMatrix(init) { return result(valueInit(init)); }
    static fromFloat32Array(m) { return result(fromNumbers(m, Float32Array)); }
    static fromFloat64Array(m) { return result(fromNumbers(m, Float64Array)); }

    get is2D() { return this._.flat; }
    get isIdentity() { return this._.m.every((v, i) => v === IDENTITY[i]); }

    preMultiplySelf(other) { return change(this, product(valueInit(other), this._)); }
    invertSelf() { return change(this, inverse(this._)); }
    setMatrixValue() { noCss(); }

    inverse() { return result(inverse(this._)); }
    scaleNonUniform(x = 1, y = 1) { return this.scale(x, y); }
    flipX() { return this.scale(-1, 1); }
    flipY() { return this.scale(1, -1); }
    transformPoint(point) {
      const { x, y, z, w } = pointInit(point), { m } = this._;
      if (this.is2D && z === 0 && w === 1) return new DOMPointClass(...M.apply(narrow(m), x, y));
      const [px, py, pz, pw] = [0, 1, 2, 3].map((row) => m[row] * x + m[4 + row] * y + m[8 + row] * z + m[12 + row] * w);
      return new DOMPointClass(px, py, pz, pw);
    }
    toFloat32Array() { return new Float32Array(this._.m); }
    toFloat64Array() { return new Float64Array(this._.m); }
    toJSON() {
      const names = [...ENTRIES.map(([name]) => name), ...CELLS, "is2D", "isIdentity"];
      return Object.fromEntries(names.map((name) => [name, this[name]]));
    }
    toString() {
      const entries = this._.flat ? narrow(this._.m) : this._.m;
      if (!entries.every(Number.isFinite)) throwDom("InvalidStateError", "DOMMatrix cannot be serialized with NaN or Infinity values.");
      return `${this._.flat ? "matrix" : "matrix3d"}(${entries.join(", ")})`;
    }
    get [Symbol.toStringTag]() { return "DOMMatrix"; }
  }
  const change = (matrix, value) => { Object.assign(matrix._, value); return matrix; };
  function result(value) {
    return Object.defineProperty(Object.create(DOMMatrix.prototype), "_", { value });
  }

  // Build each operand before reading the receiver. An argument's getter or
  // valueOf can change the matrix that the operation will use.
  const transforms = {
    multiply: valueInit,
    translate(x = 0, y = 0, z = 0) {
      const by = flat([1, 0, 0, 1, +x, +y]);
      z = +z;
      if (z !== 0) { by.m[14] = z; by.flat = false; }
      return by;
    },
    scale(x = 1, y, z = 1, originX = 0, originY = 0, originZ = 0) {
      x = +x; y = y === undefined ? x : +y; z = +z;
      originX = +originX; originY = +originY; originZ = +originZ;
      const by = flat([x, 0, 0, y, 0, 0]);
      by.m[10] = z;
      by.flat = z === 1 && originZ === 0;
      // T(origin) × S × T(-origin) translates by origin × (1 - scale).
      if (originX !== 0) by.m[12] = originX * (1 - x);
      if (originY !== 0) by.m[13] = originY * (1 - y);
      if (originZ !== 0) by.m[14] = originZ * (1 - z);
      return by;
    },
    scale3d(scale = 1, originX, originY, originZ) {
      scale = +scale;
      return transforms.scale(scale, scale, scale, originX, originY, originZ);
    },
    rotate(x = 0, y, z) {
      x = +x;
      if (y === undefined && z === undefined) return turn(0, 0, 1, x);
      y = +(y ?? 0); z = +(z ?? 0);
      let by = turn(0, 0, 1, z);
      if (y !== 0) by = product(by, turn(0, 1, 0, y));
      if (x !== 0) by = product(by, turn(1, 0, 0, x));
      return by;
    },
    rotateFromVector(x = 0, y = 0) {
      x = +x;
      return turn(0, 0, 1, Math.atan2(+y, x) * 180 / Math.PI);
    },
    rotateAxisAngle(x = 0, y = 0, z = 0, angle = 0) {
      x = +x; y = +y; z = +z; angle = +angle;
      const length = Math.hypot(x, y, z);
      return length === 0 ? flat(M.identity()) : turn(x / length, y / length, z / length, angle);
    },
    skewX(degrees = 0) { return flat([1, 0, Math.tan(degrees * Math.PI / 180), 1, 0, 0]); },
    skewY(degrees = 0) { return flat([1, Math.tan(degrees * Math.PI / 180), 0, 1, 0, 0]); },
  };

  for (const [name, transform] of Object.entries(transforms)) {
    for (const self of [false, true]) {
      Object.defineProperty(DOMMatrix.prototype, self ? name + "Self" : name, {
        value(...args) {
          const by = transform(...args);
          const value = product(this._, by);
          return self ? change(this, value) : result(value);
        },
        writable: true,
        configurable: true,
      });
    }
  }
  CELLS.forEach((cell, i) => {
    const accessor = {
      get() { return this._.m[i]; },
      set(v) {
        v = +v;
        this._.m[i] = v;
        if (EXTRA.includes(i) && v !== IDENTITY[i]) this._.flat = false;
      },
      enumerable: true,
      configurable: true,
    };
    Object.defineProperty(DOMMatrix.prototype, cell, accessor);
    if (FLAT.includes(i)) Object.defineProperty(DOMMatrix.prototype, ENTRIES[FLAT.indexOf(i)][0], accessor);
  });

  globalThis.DOMMatrix = DOMMatrix;
  return m => result(flat(m));
}

function pointInit(point) {
  if (point != null && !isObject(point)) throw new TypeError("The provided value is not of type 'DOMPointInit'.");
  return {
    w: numberMember(point, "w", 1), x: numberMember(point, "x", 0),
    y: numberMember(point, "y", 0), z: numberMember(point, "z", 0),
  };
}

function installPoint() {
  const Matrix = globalThis.DOMMatrix;
  class DOMPoint {
    constructor(x = 0, y = 0, z = 0, w = 1) { Object.defineProperty(this, "_", { value: { x: +x, y: +y, z: +z, w: +w } }); }
    static fromPoint(point) { const { x, y, z, w } = pointInit(point); return new DOMPoint(x, y, z, w); }
    matrixTransform(matrix) { return Matrix.fromMatrix(matrix).transformPoint(this); }
    toJSON() { return { ...this._ }; }
    get [Symbol.toStringTag]() { return "DOMPoint"; }
  }
  for (const name of ["x", "y", "z", "w"]) {
    Object.defineProperty(DOMPoint.prototype, name, {
      get() { return this._[name]; },
      set(v) { this._[name] = +v; },
      enumerable: true,
      configurable: true,
    });
  }
  globalThis.DOMPoint = DOMPoint;
  return DOMPoint;
}
