type Cell = {
  address: string, source: string, value: string, issue: boolean, numeric: boolean,
  sourceBytes: number, valueBytes: number,
}
type Row = { index: number, cells: Cell[] }
type Sheet = { columns: string[], rows: Row[], formulas: number, error: string, tsv: string }

const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
const decimal = /^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)$/

const aggregates = ["SUM", "AVERAGE", "MIN", "MAX", "COUNT"]

function formula(
  source: string,
  rows: number,
  columns: number,
  read: (row: number, col: number) => number | string,
): number {
  const text = source.toUpperCase()
  let pos = 1
  function take(token: string): boolean {
    while (text.charAt(pos) === " ") pos++
    if (text.slice(pos, pos + token.length) !== token) return false
    pos += token.length
    return true
  }
  function address(): number[] {
    while (text.charAt(pos) === " ") pos++
    const start = pos
    while (pos < text.length && text.charAt(pos) >= "A" && text.charAt(pos) <= "Z") pos++
    const col = letters.indexOf(text.slice(start, pos))
    if (pos === start || pos - start !== 1 || col < 0) throw "#REF!"
    const digit = pos
    while (pos < text.length && text.charAt(pos) >= "0" && text.charAt(pos) <= "9") pos++
    if (digit === pos || text.charAt(digit) === "0") throw "#REF!"
    const row = Number(text.slice(digit, pos)) - 1
    if (row >= rows || col >= columns) throw "#REF!"
    return [row, col]
  }
  function atom(depth: number): number {
    if (depth > 24) throw "#DEPTH!"
    if (take("-")) return -atom(depth + 1)
    if (take("+")) return atom(depth + 1)
    if (take("(")) {
      const result = expression(depth + 1)
      if (!take(")")) throw "#ERROR!"
      return result
    }
    const aggregate = aggregates.find(name => take(name + "("))
    if (aggregate) {
      const a = address()
      if (!take(":")) throw "#ERROR!"
      const b = address()
      if (!take(")") || b[0] < a[0] || b[1] < a[1]) throw "#REF!"
      let count = 0
      let result = 0
      for (let r = a[0]; r <= b[0]; r++) {
        for (let c = a[1]; c <= b[1]; c++) {
          const value = read(r, c)
          if (typeof value !== "number") continue
          if (aggregate === "MIN") result = count ? Math.min(result, value) : value
          else if (aggregate === "MAX") result = count ? Math.max(result, value) : value
          else if (aggregate !== "COUNT") result += value
          count++
        }
      }
      if (aggregate === "COUNT") return count
      if (aggregate === "AVERAGE") {
        if (count === 0) throw "#DIV/0!"
        return result / count
      }
      return result
    }
    if (pos < text.length && text.charAt(pos) >= "A" && text.charAt(pos) <= "Z") {
      const ref = address()
      const value = read(ref[0], ref[1])
      if (typeof value === "number") return value
      if (value === "") return 0
      throw "#VALUE!"
    }
    const first = pos
    while (pos < text.length && "0123456789.".includes(text.charAt(pos))) pos++
    const token = text.slice(first, pos)
    if (!decimal.test(token)) throw "#ERROR!"
    return Number(token)
  }
  function product(depth: number): number {
    let n = atom(depth)
    while (true) {
      if (take("*")) n *= atom(depth)
      else if (take("/")) {
        const d = atom(depth)
        if (d === 0) throw "#DIV/0!"
        n /= d
      } else return n
    }
  }
  function expression(depth: number): number {
    let n = product(depth)
    while (true) {
      if (take("+")) n += product(depth)
      else if (take("-")) n -= product(depth)
      else return n
    }
  }
  const n = expression(0)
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

type Edit = { row: number, column: number, text: string }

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

export function calculate(input: string, edits: readonly Edit[], csv: boolean): Sheet {
  const empty = (error: string): Sheet => ({ columns: [], rows: [], formulas: 0, error, tsv: "" })
  if (input.length > 65536) return empty("Open a smaller table (64 KiB maximum).")
  if (input.includes("\u0000")) return empty("Remove null characters before opening this table.")
  const lines = input.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n").split("\n")
  if (lines.at(-1) === "") lines.pop()
  if (lines.length === 0) return empty("This table is empty.")
  if (lines.length > 512) return empty("Open a table with at most 512 rows.")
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
  if (data.length * width > 3072) {
    return empty(`This table has ${data.length} rows and ${width} columns. Open up to 3,072 cells including blanks.`)
  }
  for (const edit of edits) {
    const block = edit.text.split("\n").map(line => line.split("\t"))
    const columns = block[0].length
    if (edit.row < 0 || edit.column < 0 ||
        edit.column + columns > width || edit.text.length > 256 || /[\r\0]/.test(edit.text) ||
        block.some(row => row.length !== columns)) {
      return empty("Choose a rectangle that fits in the table.")
    }
    let index = edit.row
    for (const cells of block) {
      const row = data.at(index++)
      if (!row) return empty("The pasted cells extend past the table.")
      while (row.length < edit.column) row.push("")
      row.splice(edit.column, columns, ...cells)
    }
  }
  const columns = letters.slice(0, width).split("")
  const rows: Row[] = []
  const results = new Map<number, number | string>()
  let formulas = 0
  let reads = 0
  function read(row: number, col: number, depth: number): number | string {
    if (depth > 32 || ++reads > 65536) throw "#LIMIT!"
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
        ? formula(source, data.length, width, (r, c) => read(r, c, depth + 1))
        : Number(source)
      if (!Number.isFinite(n)) throw "#NUM!"
      results.set(index, n)
      return n
    } catch (e) {
      results.set(index, typeof e === "string" ? e : "#ERROR!")
      throw e
    }
  }
  for (let r = 0; r < data.length; r++) {
    const cells: Cell[] = []
    let sources = 0
    let values = 0
    for (let c = 0; c < width; c++) {
      const address = letters.charAt(c) + String(r + 1)
      const source = data.at(r)?.at(c) || ""
      let value = source
      let issue = false
      const text = source.trim()
      const computed = text.startsWith("=")
      if (computed) {
        formulas++
        try {
          const n = read(r, c, 0)
          value = typeof n === "number" ? String(Number(n.toPrecision(12))) : n
        } catch (e) {
          issue = true
          value = typeof e === "string" ? e : "#ERROR!"
        }
      }
      // Prefix sums include one separator per cell. A rectangle needs four
      // lookups and drops the final separator before checking the copy limit.
      const size = byteLength(source)
      sources += size + 1
      values += (value === source ? size : byteLength(value)) + 1
      const above = rows.at(r - 1)?.cells.at(c)
      cells.push({
        address, source, value, issue,
        numeric: computed ? !issue : decimal.test(text) && Number.isFinite(Number(text)),
        sourceBytes: sources + (above?.sourceBytes || 0),
        valueBytes: values + (above?.valueBytes || 0),
      })
    }
    rows.push({ index: r, cells })
  }
  // The reader consumes one leading byte order mark and one final newline.
  const prefix = data[0][0].startsWith("\uFEFF") ? "\uFEFF" : ""
  const suffix = width === 1 && data.at(-1)?.[0] === "" ? "\n" : ""
  const bytes = rows[rows.length - 1].cells[width - 1].sourceBytes - 1 + byteLength(prefix) + suffix.length
  const tsv = bytes > 65536 ? "" : prefix + rows.map(row => row.cells.map(cell => cell.source).join("\t")).join("\n") + suffix
  return { columns, rows, formulas, error: "", tsv }
}
