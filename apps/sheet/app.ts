type Cell = {
  address: string, source: string, result: string, issue: boolean, numeric: boolean,
  sourceBytes: number, valueBytes: number,
}
type Row = { index: number, cells: Cell[] }
type FillLimit = { row: number, column: number, lastRow: number, lastColumn: number }
type ForwardSpan = { first: number, last: number }
type Sheet = {
  start: number, firstFormula: number, forward: ForwardSpan[], columns: string[], rows: Row[],
  limits: FillLimit[], formulas: number, errors: number[], error: string, tsv: string,
}

const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
const decimal = /^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)$/

const aggregates = ["SUM", "AVERAGE", "MIN", "MAX", "COUNT"]
const comparisons = ["<>", "<=", ">=", "=", "<", ">"]
const maxDepth = 32
const maxRows = 4096
// One private-use UTF-16 unit per row keeps a full sort in one history entry.
const orderBase = 0xe000

type Summary = {
  first: number, last: number,
  count: number, sum: number, min: number, max: number,
}

type Rectangle = { row: number, col: number, height: number, width: number }
type Filter = { keys: Rectangle, op: string | undefined, target: number | string }
type Group = { filters: Filter[], amounts: Rectangle, count: number, total: number }
type Summaries = {
  ranges: Map<number, Summary>,
  counts?: Group,
  amounts?: Group,
  lookup?: { keys: Rectangle, scanned: number, first: Map<number | string, number> },
}

// Shift the decimal point in the shortest spelling. Multiplying by a
// power of ten first can turn 1.005 into a value just below 100.5.
function round(value: number, precision: number): number {
  if (!Number.isFinite(value) || !Number.isFinite(precision)) throw "#NUM!"
  const places = Math.trunc(precision)
  const parts = String(Math.abs(value)).split("e")
  const mantissa = parts[0].split(".")
  const digits = mantissa[0] + (mantissa[1] || "")
  const keep = mantissa[0].length + Number(parts[1] || 0) + places
  if (keep >= digits.length) return value
  if (keep < 0) return 0
  let prefix = digits.slice(0, keep)
  if (digits.charAt(keep) >= "5") {
    let end = keep
    while (end > 0 && digits.charAt(end - 1) === "9") end--
    const next = end ? Number(digits.charAt(end - 1)) + 1 : 1
    prefix = digits.slice(0, Math.max(0, end - 1)) + String(next) + "0".repeat(keep - end)
  }
  const result = Number((prefix || "0") + "e" + String(-places))
  if (!Number.isFinite(result)) throw "#NUM!"
  return value < 0 ? -result : result
}

function compare(left: number, op: string | undefined, right: number): boolean {
  if (op === "=") return left === right
  if (op === "<") return left < right
  if (op === ">") return left > right
  if (op === "<=") return left <= right
  if (op === ">=") return left >= right
  return left !== right
}

function numeric(value: number | string): number {
  if (typeof value === "number") return value
  if (value === "") return 0
  throw "#VALUE!"
}

function formula(
  source: string,
  rows: number,
  columns: number,
  read: (row: number, col: number) => number | string,
  summaries: Summaries | undefined,
): number {
  const text = source.toUpperCase()
  const conditional = text.includes("IF(") || text.includes("IFS(") || text.includes("XLOOKUP(")
  let pos = 1
  function take(token: string): boolean {
    while (text.charAt(pos) === " ") pos++
    if (text.slice(pos, pos + token.length) !== token) return false
    pos += token.length
    return true
  }
  function address(evaluate: boolean): number[] {
    while (text.charAt(pos) === " ") pos++
    if (text.charAt(pos) === "$") pos++
    const start = pos
    while (pos < text.length && text.charAt(pos) >= "A" && text.charAt(pos) <= "Z") pos++
    if (pos === start) throw "#REF!"
    const col = pos - start === 1 ? letters.indexOf(text.charAt(start)) : -1
    if (text.charAt(pos) === "$") pos++
    const digit = pos
    while (pos < text.length && text.charAt(pos) >= "0" && text.charAt(pos) <= "9") pos++
    if (digit === pos || text.charAt(digit) === "0") throw "#REF!"
    const row = Number(text.slice(digit, pos)) - 1
    if (evaluate && (row >= rows || col < 0 || col >= columns)) throw "#REF!"
    return [row, col]
  }
  function range(evaluate: boolean): Rectangle {
    const first = address(evaluate)
    if (!take(":")) throw "#ERROR!"
    const last = address(evaluate)
    return { row: first[0], col: first[1], height: last[0] - first[0] + 1, width: last[1] - first[1] + 1 }
  }
  function criterion(evaluate: boolean): string | number {
    if (take('"')) {
      const start = pos
      while (true) {
        pos = text.indexOf('"', pos)
        if (pos < 0) throw "#ERROR!"
        pos++
        if (text.charAt(pos) !== '"') return text.slice(start, pos - 1).replace(/""/g, '"')
        pos++
      }
    }
    const literal = /^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)/.exec(text.slice(pos))
    if (literal) {
      pos += literal[0].length
      return Number(literal[0])
    }
    const cell = address(evaluate)
    return evaluate ? read(cell[0], cell[1]) : 0
  }
  function lookup(depth: number, evaluate: boolean): number {
    const key = criterion(evaluate)
    if (!take(",")) throw "#ERROR!"
    const keys = range(evaluate)
    if (!take(",")) throw "#ERROR!"
    const values = range(evaluate)
    let found: number | undefined
    if (evaluate) {
      if (keys.height < 1 || keys.width < 1 || (keys.height > 1 && keys.width > 1) ||
          keys.height !== values.height || keys.width !== values.width) throw "#REF!"
      const target = typeof key === "string" ? key.trim().toUpperCase() : key
      let index = summaries?.lookup
      if (!index || index.keys.row !== keys.row || index.keys.col !== keys.col ||
          index.keys.width !== keys.width || index.keys.height !== keys.height) {
        index = { keys, scanned: 0, first: new Map<number | string, number>() }
        if (summaries) summaries.lookup = index
      }
      // Stop at the first match. A later key can contain a failing formula.
      const vertical = keys.width === 1
      let offset = index.first.get(target)
      while (offset === undefined && index.scanned < keys.height * keys.width) {
        const i = index.scanned
        const value = read(keys.row + (vertical ? i : 0), keys.col + (vertical ? 0 : i))
        const label = typeof value === "string" ? value.toUpperCase() : value
        if (!index.first.has(label)) index.first.set(label, i)
        index.scanned++
        if (label === target) offset = i
      }
      if (offset !== undefined) {
        found = numeric(read(values.row + (vertical ? offset : 0), values.col + (vertical ? 0 : offset)))
      }
    }
    const fallback = take(",") ? expression(depth, evaluate && found === undefined) : undefined
    if (!take(")")) throw "#ERROR!"
    if (!evaluate) return 0
    if (found !== undefined) return found
    if (fallback !== undefined) return fallback
    throw "#N/A"
  }
  function filter(evaluate: boolean): Filter {
    const keys = range(evaluate)
    if (!take(",")) throw "#ERROR!"
    let target = criterion(evaluate)
    if (!evaluate) return { keys, target, op: undefined }
    let op: string | undefined
    if (typeof target === "string") {
      const label = target.trim().toUpperCase()
      op = comparisons.find(token => label.startsWith(token))
      const operand = op ? label.slice(op.length).trim() : label
      if (decimal.test(operand)) target = Number(operand)
      else if (op || /[?*~]/.test(label)) throw "#VALUE!"
      else target = label
    }
    if (typeof target === "number" && !Number.isFinite(target)) throw "#NUM!"
    return { keys, target, op }
  }
  function grouped(kind: "count" | "sum" | "average", evaluate: boolean, multiple = false): number {
    const leading = multiple && kind !== "count" ? range(evaluate) : undefined
    if (leading && !take(",")) throw "#ERROR!"
    const first = filter(evaluate)
    const filters = [first]
    while (multiple && take(",")) filters.push(filter(evaluate))
    const amounts = leading ?? (!multiple && kind !== "count" && take(",") ? range(evaluate) : first.keys)
    if (!take(")")) throw "#ERROR!"
    if (!evaluate) return 0
    if (amounts.height < 1 || amounts.width < 1 ||
        filters.some(({ keys }) => keys.height !== amounts.height || keys.width !== amounts.width)) throw "#REF!"
    // COUNTIF counts matching labels too. SUMIF and AVERAGEIF share
    // the sum and count of numeric amounts, in the original row order.
    const saved = kind === "count" ? summaries?.counts : summaries?.amounts
    const prefix = saved && saved.amounts.row === amounts.row && saved.amounts.col === amounts.col &&
      saved.amounts.width === amounts.width && saved.amounts.height <= amounts.height &&
      saved.filters.length === filters.length && filters.every(({ keys, op, target }, i) => {
        const prior = saved.filters.at(i)!
        return prior.op === op && prior.target === target && prior.keys.row === keys.row && prior.keys.col === keys.col
      }) ? saved : undefined
    let total = prefix?.total ?? 0
    let count = prefix?.count ?? 0
    for (let r = prefix?.amounts.height ?? 0; r < amounts.height; r++) {
      for (let c = 0; c < amounts.width; c++) {
        let match = true
        let key: number | string = ""
        for (const { keys, op, target } of filters) {
          key = read(keys.row + r, keys.col + c)
          match = typeof target === "number"
            ? typeof key === "number" && compare(key, op || "=", target)
            : typeof key === "string" && key.toUpperCase() === target
          if (!match) break
        }
        if (!match) continue
        if (kind === "count") {
          count++
          continue
        }
        const amount = amounts === first.keys ? key : read(amounts.row + r, amounts.col + c)
        if (typeof amount === "number") {
          total += amount
          count++
        }
      }
    }
    if (summaries && prefix?.amounts.height !== amounts.height) {
      const group = { filters, amounts, total, count }
      if (kind === "count") summaries.counts = group
      else summaries.amounts = group
    }
    if (kind === "count") return count
    if (kind === "sum") return total
    if (!count) throw "#DIV/0!"
    return total / count
  }
  function condition(depth: number, evaluate: boolean): boolean {
    // Only a quoted operand selects a label test. A blank still counts
    // as zero in arithmetic and as an empty string beside a label.
    if (/^ *(?:"|[A-Z$0-9.+-]+ *(?:=|<>) *")/.test(text.slice(pos))) {
      const left = criterion(evaluate)
      const unequal = take("<>")
      if (!unequal && !take("=")) throw "#ERROR!"
      const right = criterion(evaluate)
      const same = typeof left === "string" && typeof right === "string" &&
        left.trim().toUpperCase() === right.trim().toUpperCase()
      return same !== unequal
    }
    const left = expression(depth, evaluate)
    const op = comparisons.find(token => take(token))
    const right = op ? expression(depth, evaluate) : 0
    if (!evaluate) return false
    if (!Number.isFinite(left) || !Number.isFinite(right)) throw "#NUM!"
    return compare(left, op, right)
  }
  function atom(depth: number, evaluate: boolean): number {
    if (depth > 24) throw "#DEPTH!"
    if (take("-")) return -atom(depth + 1, evaluate)
    if (take("+")) return atom(depth + 1, evaluate)
    if (take("(")) {
      const result = expression(depth + 1, evaluate)
      if (!take(")")) throw "#ERROR!"
      return result
    }
    if (conditional && take("XLOOKUP(")) return lookup(depth + 1, evaluate)
    if (conditional && take("IF(")) {
      const matches = condition(depth + 1, evaluate)
      if (!take(",")) throw "#ERROR!"
      const first = expression(depth + 1, evaluate && matches)
      if (!take(",")) throw "#ERROR!"
      const second = expression(depth + 1, evaluate && !matches)
      if (!take(")")) throw "#ERROR!"
      return matches ? first : second
    }
    if (text.charAt(pos) === "R" && take("ROUND(")) {
      const value = expression(depth + 1, evaluate)
      if (!take(",")) throw "#ERROR!"
      const places = expression(depth + 1, evaluate)
      if (!take(")")) throw "#ERROR!"
      return evaluate ? round(value, places) : 0
    }
    if (conditional && take("COUNTIFS(")) return grouped("count", evaluate, true)
    if (conditional && take("SUMIFS(")) return grouped("sum", evaluate, true)
    if (conditional && take("AVERAGEIFS(")) return grouped("average", evaluate, true)
    if (conditional && take("COUNTIF(")) return grouped("count", evaluate)
    if (conditional && take("SUMIF(")) return grouped("sum", evaluate)
    if (conditional && take("AVERAGEIF(")) return grouped("average", evaluate)
    const aggregate = aggregates.find(name => take(name + "("))
    if (aggregate) {
      const a = address(evaluate)
      if (!take(":")) throw "#ERROR!"
      const b = address(evaluate)
      if (!take(")")) throw "#REF!"
      if (!evaluate) return 0
      if (b[0] < a[0] || b[1] < a[1]) throw "#REF!"
      // Keep one completed prefix per column span. Extend in row order so
      // a running total rounds exactly as it would on a fresh scan.
      const span = a[1] * columns + b[1]
      const saved = summaries?.ranges.get(span)
      const prefix = saved && saved.first === a[0] && saved.last <= b[0] ? saved : undefined
      let count = prefix?.count ?? 0
      let sum = prefix?.sum ?? 0
      let min = prefix?.min ?? 0
      let max = prefix?.max ?? 0
      for (let r = prefix ? prefix.last + 1 : a[0]; r <= b[0]; r++) {
        for (let c = a[1]; c <= b[1]; c++) {
          const value = read(r, c)
          if (typeof value !== "number") continue
          min = count ? Math.min(min, value) : value
          max = count ? Math.max(max, value) : value
          sum += value
          count++
        }
      }
      if (prefix?.last !== b[0]) {
        summaries?.ranges.set(span, { first: a[0], last: b[0], count, sum, min, max })
      }
      if (aggregate === "MIN") return min
      if (aggregate === "MAX") return max
      if (aggregate === "COUNT") return count
      if (aggregate === "AVERAGE") {
        if (count === 0) throw "#DIV/0!"
        return sum / count
      }
      return sum
    }
    if (text.charAt(pos) === "$" || (text.charAt(pos) >= "A" && text.charAt(pos) <= "Z")) {
      const ref = address(evaluate)
      return evaluate ? numeric(read(ref[0], ref[1])) : 0
    }
    const first = pos
    while (pos < text.length && "0123456789.".includes(text.charAt(pos))) pos++
    const token = text.slice(first, pos)
    if (!decimal.test(token)) throw "#ERROR!"
    return Number(token)
  }
  function factor(depth: number, evaluate: boolean): number {
    let value = atom(depth, evaluate)
    while (take("%")) value /= 100
    return value
  }
  function product(depth: number, evaluate: boolean): number {
    let n = factor(depth, evaluate)
    while (true) {
      if (take("*")) n *= factor(depth, evaluate)
      else if (take("/")) {
        const d = factor(depth, evaluate)
        if (evaluate && d === 0) throw "#DIV/0!"
        if (evaluate) n /= d
      } else return n
    }
  }
  function expression(depth: number, evaluate: boolean): number {
    let n = product(depth, evaluate)
    while (true) {
      if (take("+")) n += product(depth, evaluate)
      else if (take("-")) n -= product(depth, evaluate)
      else return n
    }
  }
  // Validate both branches before a conditional can spend the sheet's read budget.
  if (conditional) {
    expression(0, false)
    if (pos !== text.length) throw "#ERROR!"
    pos = 1
  }
  const n = expression(0, true)
  if (pos !== text.length) throw "#ERROR!"
  if (!Number.isFinite(n)) throw "#NUM!"
  return n
}

function byteLength(text: string): number {
  let bytes = 0
  for (let i = 0; i < text.length; i++) {
    const unit = text.charCodeAt(i)
    if (unit < 128) bytes++
    else if (unit < 2048) bytes += 2
    else if (unit >= 0xd800 && unit <= 0xdfff) bytes += 2
    else bytes += 3
  }
  return bytes
}

type Edit = { row: number, column: number, text: string, fill: string, height: number, width: number }

// Numeric keys may have more significant digits than a double can hold.
// Compare normalized digits, and keep the original text with its row.
function sortKey(value: string, index: number) {
  const text = value.trim()
  if (!decimal.test(text)) {
    return { index, kind: text ? 2 : 3, digits: 0, key: text.toLowerCase() }
  }
  const parts = text.replace(/^[+-]/, "").split(".")
  const units = parts[0].replace(/^0+/, "")
  const fraction = (parts[1] || "").replace(/0+$/, "")
  const kind = !units && !fraction ? 0 : text.startsWith("-") ? -1 : 1
  return { index, kind, digits: units.length, key: units + "." + fraction }
}

export function sortRows(values: readonly string[]): { ascending: string, descending: string } {
  const keys = values.map(sortKey)
  function order(direction: number): string {
    keys.sort((a, b) => {
      if (a.kind !== b.kind) {
        return (a.kind - b.kind) * (a.kind < 2 && b.kind < 2 ? direction : 1)
      }
      const comparison = a.digits - b.digits || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)
      return comparison * direction * (a.kind < 0 ? -1 : 1) || a.index - b.index
    })
    return keys.every((key, i) => key.index === i) ? "" : keys.map(key => String.fromCharCode(orderBase + key.index)).join("")
  }
  return { ascending: order(1), descending: order(-1) }
}

function expands(fill: string): boolean {
  return fill === "expand" || fill === "expandDown" || fill === "expandRight"
}

// A later fill can copy earlier results outside the replaced rectangle.
// A paste or expansion supplies its own text.
function replacedFill(fill: Edit, edits: readonly Edit[], index: number): boolean {
  for (let i = index + 1; i < edits.length; i++) {
    const next = edits.at(i)!
    if (!next.fill || expands(next.fill)) continue
    // A covering fill in the same direction reads a leading edge that
    // the earlier fill left untouched.
    return (next.fill === "clear" || next.fill === "set" || next.fill === fill.fill) &&
      next.row <= fill.row && next.column <= fill.column &&
      next.row + next.height >= fill.row + fill.height &&
      next.column + next.width >= fill.column + fill.width
  }
  return false
}

function shifted(source: string, down: number, right: number): string {
  if ((!down && !right) || !source.trim().startsWith("=")) return source
  // Adjacent quoted segments also protect doubled quotes inside a label.
  return source.replace(/"[^"]*(?:"|$)|(^|[=<>+\-*\/:,( ])(\$?)([a-zA-Z])(\$?)([1-9][0-9]{0,3})\b/g,
    (match, before, fixedColumn, column, fixedRow, row) => {
      if (match.startsWith('"')) return match
      if (right && !fixedColumn) {
        const index = letters.indexOf(column.toUpperCase()) + right
        // Keep the source beyond Z so an out-of-table reference remains visible.
        const name = index < letters.length ? letters.charAt(index) : "A" + letters.charAt(index - letters.length)
        column = column === column.toLowerCase() ? name.toLowerCase() : name
      }
      return before + fixedColumn + column + fixedRow + (fixedRow ? row : Number(row) + down)
    })
}

function fillDistance(source: string, remaining: number, axis: "row" | "column"): number {
  const fits = (n: number) => (axis === "row" ? shifted(source, n, 0) : shifted(source, 0, n)).length <= 256
  if (fits(remaining)) return remaining
  let low = 0
  let high = remaining
  while (high - low > 1) {
    const mid = Math.floor((low + high) / 2)
    if (fits(mid)) low = mid
    else high = mid
  }
  return low
}

function csvRow(line: string, row: number): string[] {
  const fields: string[] = []
  let start = 0
  while (true) {
    if (fields.length === letters.length) throw `Row ${row} exceeds 26 columns (A–Z).`
    const address = letters.charAt(fields.length) + row
    let end = start
    let text: string
    if (line.charAt(start) === '"') {
      end++
      while (true) {
        end = line.indexOf('"', end)
        if (end < 0) throw `${address} needs a closing quote on the same line.`
        if (line.charAt(end + 1) !== '"') break
        end += 2
      }
      text = line.slice(start + 1, end).replace(/""/g, '"')
      end++
      if (end < line.length && line.charAt(end) !== ",") throw `Expected a comma after ${address}.`
    } else {
      end = line.indexOf(",", start)
      if (end < 0) end = line.length
      text = line.slice(start, end)
      if (text.includes('"')) throw `Unexpected quote in ${address}.`
    }
    if (text.includes("\t")) throw `Remove the tab in ${address} before importing.`
    fields.push(text)
    if (end === line.length) return fields
    start = end + 1
  }
}

export function calculate(input: string, edits: readonly Edit[], csv: boolean, boundary: readonly Row[], replay: number): Sheet {
  const empty = (error: string): Sheet => ({
    start: 0, firstFormula: 0, forward: [], columns: [], rows: [], limits: [], formulas: 0, errors: [], error, tsv: "",
  })
  if (input.length > 65536) return empty("Open a smaller table (64 KiB maximum).")
  if (input.includes("\u0000")) return empty("Remove null characters before opening this table.")
  const lines = input.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").split("\n")
  if (lines.at(-1) === "") lines.pop()
  if (lines.length === 0) return empty("This table is empty.")
  if (lines.length > maxRows) return empty("Open a table with at most 4,096 rows.")
  const data: string[][] = []
  let width = 1
  for (const line of lines) {
    let row: string[]
    try {
      row = csv ? csvRow(line, data.length + 1) : line.split("\t")
    } catch (error) {
      return empty(typeof error === "string" ? error : "Could not read this CSV file.")
    }
    if (row.length > letters.length) return empty("Open a table with up to 26 columns (A–Z).")
    width = Math.max(width, row.length)
    for (let i = 0; i < row.length; i++) {
      if (row[i].length > 256) return empty(`Keep ${letters.charAt(i)}${data.length + 1} within 256 characters.`)
    }
    data.push(row)
  }
  if (data.length * width > 6144) {
    return empty(`This table has ${data.length} rows and ${width} columns. Open up to 6,144 cells including blanks.`)
  }
  // A later fill can start inside an earlier one. Carry its original
  // source and total offset until the last edit touching each cell.
  const fills = new Map<number, { source: string, down: number, right: number }>()
  // Later pastes can widen a table without moving an earlier fill.
  const stride = letters.length
  function applyFills(): boolean {
    for (const [i, fill] of fills) {
      const row = data.at(Math.floor(i / stride))!
      const c = i % stride
      const source = shifted(fill.source, fill.down, fill.right)
      if (source.length > 256) return false
      while (row.length < c) row.push("")
      row.splice(c, 1, source)
    }
    fills.clear()
    return true
  }
  let historyUnits = 0
  for (let index = 0; index < edits.length; index++) {
    const edit = edits.at(index)!
    historyUnits += edit.text.length
    if (index >= 128 || edit.text.length > 4096 || historyUnits > 32768 + 256 * (index + 1)) {
      return empty("Undo the last edit to stay within the history limit.")
    }
    if (edit.fill === "sort") {
      // A fill can refer to a row about to move. Materialize it first.
      if (!applyFills() || data.some(row => row.some(source => source.trim().startsWith("=")))) {
        return empty("Undo the sort. Sorting requires a table without formulas.")
      }
      const order = edit.text.split("").map(unit => unit.charCodeAt(0) - orderBase)
      const height = edit.height
      if (edit.row < 0 || height < 2 || edit.row + height > data.length ||
          edit.column < 0 || edit.column >= width || order.length !== height ||
          order.some(i => i < 0 || i >= height) ||
          new Set(order).size !== height) {
        return empty("Undo the invalid row order.")
      }
      const rows = data.slice(edit.row, edit.row + height)
      data.splice(edit.row, height, ...order.map(i => rows.at(i)!))
      continue
    }
    if (edit.fill && !expands(edit.fill)) {
      const across = edit.fill === "right"
      const constant = edit.fill === "clear" || edit.fill === "set"
      if ((!across && edit.fill !== "down" && !constant) ||
          edit.row < 0 || edit.height < 1 || edit.row + edit.height > data.length ||
          edit.column < 0 || edit.width < 1 || edit.column + edit.width > width) {
        return empty("Choose a range inside the table.")
      }
      if (constant) {
        const value = edit.fill === "clear" ? "" : edit.text
        if (edit.fill === "set" && (!value.trim() || value.trim().startsWith("=") ||
            value.length > 256 || /[\t\n\r\0]/.test(value))) {
          return empty("Choose one value without a formula.")
        }
        const end = edit.column + edit.width
        for (let r = edit.row; r < edit.row + edit.height; r++) {
          const row = data.at(r)!
          while (value && row.length < end) row.push("")
          row.fill(value, edit.column, end)
          for (let c = edit.column; c < end; c++) fills.delete(r * stride + c)
        }
        continue
      }
      if (replacedFill(edit, edits, index)) continue
      const count = across ? edit.height : edit.width
      const length = across ? edit.width : edit.height
      for (let i = 0; i < count; i++) {
        const r = across ? edit.row + i : edit.row
        const c = across ? edit.column : edit.column + i
        const start = r * stride + c
        const prior = fills.get(start)
        const source = prior?.source ?? data.at(r)?.at(c) ?? ""
        for (let delta = 1; delta < length; delta++) {
          const down = (prior?.down ?? 0) + (across ? 0 : delta)
          const right = (prior?.right ?? 0) + (across ? delta : 0)
          fills.set(start + (across ? delta : delta * stride), { source, down, right })
        }
      }
      continue
    }
    const block = edit.text.split("\n").map(line => line.split("\t"))
    const columns = block[0].length
    if (expands(edit.fill)) {
      const rows = Math.max(data.length, edit.row + block.length)
      width = Math.max(width, edit.column + columns)
      if (rows > maxRows || width > letters.length || rows * width > 6144) {
        return empty("Undo the paste to keep the table within the size limit.")
      }
      while (data.length < rows) data.push([])
    }
    if (edit.row < 0 || edit.column < 0 ||
        edit.column + columns > width || /[\r\0]/.test(edit.text) ||
        block.some(row => row.length !== columns || row.some(value => value.length > 256))) {
      return empty("Choose a rectangle that fits in the table.")
    }
    let r = edit.row
    for (const cells of block) {
      const row = data.at(r)
      if (!row) return empty("The pasted cells extend past the table.")
      while (row.length < edit.column) row.push("")
      row.splice(edit.column, columns, ...cells)
      for (let c = 0; c < columns; c++) fills.delete(r * stride + edit.column + c)
      r++
    }
  }
  if (!applyFills()) return empty("Undo the fill to keep each cell within 256 characters.")
  const columns = letters.slice(0, width).split("")
  const rows: Row[] = []
  const limits: FillLimit[] = []
  const results = new Map<number, number | string>()
  const summaries: Summaries = { ranges: new Map<number, Summary>() }
  const errors: number[] = []
  let formulas = 0
  let reads = 0
  const forward: ForwardSpan[] = []
  let lastRead = 0
  function read(row: number, col: number, depth: number): number | string {
    if (depth > maxDepth || ++reads > 65536) throw "#LIMIT!"
    // A cache hit or a failing reference can still depend on a later edit.
    if (row > lastRead) lastRead = row
    const index = row * width + col
    const cached = results.get(index)
    if (typeof cached === "string") throw cached
    if (typeof cached === "number") return cached
    const source = (data.at(row)?.at(col) || "").trim()
    // A label or empty cell is skipped in a range. A direct reference
    // distinguishes the two. Only numbers and failures enter the cache.
    if (!source.startsWith("=") && !decimal.test(source)) return source
    results.set(index, "#CYCLE!")
    try {
      const n = source.startsWith("=")
        ? formula(source, data.length, width, (r, c) => read(r, c, depth + 1), depth < maxDepth ? summaries : undefined)
        : Number(source)
      if (!Number.isFinite(n)) throw "#NUM!"
      results.set(index, n)
      return n
    } catch (e) {
      // A shorter path to the same cell can still fit the reference depth.
      if (e === "#LIMIT!") results.delete(index)
      else results.set(index, typeof e === "string" ? e : "#ERROR!")
      throw e
    }
  }
  // Replay formulas in order, including the retained rows. Later cells
  // need their exact results, range summaries and remaining read budget.
  const prior = boundary.at(0)
  const start = prior && prior.index >= 0 && prior.index + 1 < data.length && prior.cells.length === width
    ? prior.index + 1 : 0
  let firstFormula = data.length
  for (let r = Math.min(start, replay); r < data.length; r++) {
    const previous = start > 0 && r === start ? prior : rows.at(-1)
    const cells: Cell[] = []
    let sources = 0
    let values = 0
    for (let c = 0; c < width; c++) {
      const source = data.at(r)?.at(c) || ""
      let result = ""
      let issue = false
      const text = source.trim()
      const computed = text.startsWith("=")
      if (computed) {
        if (!formulas) firstFormula = r
        formulas++
        try {
          const n = read(r, c, 0)
          if (r >= start) result = typeof n === "number" ? String(Number(n.toPrecision(12))) : n
        } catch (e) {
          errors.push(r * width + c)
          issue = true
          result = typeof e === "string" ? e : "#ERROR!"
        }
      }
      // A shift adds at most two characters per reference. Only send
      // bounds for formulas that could grow beyond the cell limit.
      if (computed && source.length > 128) {
        const lastRow = r + fillDistance(source, data.length - r - 1, "row")
        const lastColumn = c + fillDistance(source, width - c - 1, "column")
        if (lastRow < data.length - 1 || lastColumn < width - 1) {
          limits.push({ row: r, column: c, lastRow, lastColumn })
        }
      }
      if (r < start) continue
      const address = letters.charAt(c) + String(r + 1)
      // Count one separator per cell. Copy and export decide whether
      // the last row needs its terminator.
      const size = byteLength(source)
      sources += size + 1
      values += (computed ? byteLength(result) : size) + 1
      const above = previous?.cells.at(c)
      // Literal cells already carry their displayed text in source.
      cells.push({
        address, source, result, issue,
        numeric: computed ? !issue : decimal.test(text) && Number.isFinite(Number(text)),
        sourceBytes: sources + (above?.sourceBytes || 0),
        valueBytes: values + (above?.valueBytes || 0),
      })
    }
    // A cut between rows is safe only when no earlier read crosses it.
    if (lastRead > r) {
      const span = forward.at(-1)
      if (span && span.last >= r) span.last = lastRead
      else forward.push({ first: r, last: lastRead })
    }
    if (r >= start) rows.push({ index: r, cells })
  }
  // The reader consumes one leading byte order mark and one final newline.
  const prefix = data[0][0].startsWith("\uFEFF") ? "\uFEFF" : ""
  const suffix = width === 1 && data.at(-1)?.[0] === "" ? "\n" : ""
  const bytes = rows[rows.length - 1].cells[width - 1].sourceBytes - 1 + byteLength(prefix) + suffix.length
  const tsv = bytes > 65536 ? ""
    : prefix + data.map(row => row.join("\t") + "\t".repeat(width - row.length)).join("\n") + suffix
  return { start, firstFormula, forward, columns, rows, limits, formulas, errors, error: "", tsv }
}
