import { describe, expect, it } from 'vitest'
import {
  CsvTable,
  decode,
  detectDelimiter,
  fieldAt,
  fileNameOf,
  indexRows,
  isCsvName,
  looksBinary,
  numericColumns,
  parseRow,
  tableForNote,
  toNumber,
} from './csv'

/** Every row as cells. */
function parseAll(text: string, delimiter = ','): string[][] {
  const index = indexRows(text, delimiter)
  return Array.from({ length: index.rows }, (_, r) => parseRow(text, index.starts[r], delimiter))
}

const table = (text: string, delimiter = ',') => new CsvTable(text, delimiter, indexRows(text, delimiter))
/** The view as data-row cells in the given column. */
const column = (t: CsvTable, rows: Uint32Array | null, col = 0) =>
  [...(rows ?? Array.from({ length: t.index.rows - 1 }, (_, i) => i + 1))].map((r) => fieldAt(t.text, t.index.starts[r], t.delimiter, col))

describe('parsing (RFC 4180)', () => {
  it('splits plain rows', () => {
    expect(parseAll('a,b,c\n1,2,3\n')).toEqual([
      ['a', 'b', 'c'],
      ['1', '2', '3'],
    ])
  })

  it('handles quotes, escaped quotes, delimiters and line breaks inside quotes', () => {
    const text = 'name,note\n"Smith, Ann","said ""hi""\nthen left"\n"",x\n'
    expect(parseAll(text)).toEqual([
      ['name', 'note'],
      ['Smith, Ann', 'said "hi"\nthen left'],
      ['', 'x'],
    ])
  })

  it('accepts CRLF, LF and CR line endings, with or without a final one', () => {
    for (const nl of ['\r\n', '\n', '\r']) {
      expect(parseAll(`a,b${nl}1,2${nl}3,4`)).toEqual([
        ['a', 'b'],
        ['1', '2'],
        ['3', '4'],
      ])
      expect(parseAll(`a,b${nl}1,2${nl}`).length).toBe(2)
    }
    expect(parseAll('a,"x\r\ny"\r\n1,2\r\n')).toEqual([
      ['a', 'x\r\ny'],
      ['1', '2'],
    ])
  })

  it('keeps empty fields, skips empty lines, and is lenient with stray quotes', () => {
    expect(parseAll('a,,c\n\n\n,\n')).toEqual([
      ['a', '', 'c'],
      ['', ''],
    ])
    expect(parseAll('5" pipe,"ok"x,"open\n')).toEqual([['5" pipe', 'okx', 'open\n']])
  })

  it('counts rows and columns, and stops at a limit', () => {
    const index = indexRows('a,b\n1,2,3\n4\n', ',')
    expect([index.rows, index.cols, index.complete]).toEqual([3, 3, true])
    const some = indexRows('a\nb\nc\nd\n', ',', 2)
    expect([some.rows, some.complete]).toEqual([2, false])
    expect(parseRow('a\nb\nc\nd\n', some.starts[1], ',')).toEqual(['b'])
  })

  it('finds one field without splitting the row', () => {
    const text = 'x,"a,b",y\n'
    expect(fieldAt(text, 0, ',', 1)).toBe('a,b')
    expect(fieldAt(text, 0, ',', 2)).toBe('y')
    expect(fieldAt(text, 0, ',', 5)).toBe('')
  })
})

describe('decoding and delimiters', () => {
  const bytes = (...b: number[]) => new Uint8Array(b)

  it('reads UTF-8 (BOM removed), UTF-16 with a BOM, and falls back to Windows-1252', () => {
    expect(decode(new TextEncoder().encode('﻿café,1\n'))).toEqual({ text: 'café,1\n', encoding: 'utf-8' })
    expect(decode(bytes(0xff, 0xfe, 0x61, 0, 0x2c, 0, 0x62, 0)).text).toBe('a,b')
    // "café €5" in Windows-1252 is not valid UTF-8.
    expect(decode(bytes(0x63, 0x61, 0x66, 0xe9, 0x20, 0x80, 0x35))).toEqual({ text: 'café €5', encoding: 'windows-1252' })
  })

  it('detects comma, semicolon, tab and pipe', () => {
    expect(detectDelimiter('a,b,c\n1,2,3\n')).toBe(',')
    expect(detectDelimiter('name;price\nTea;1,50\nCake;3,20\n')).toBe(';')
    expect(detectDelimiter('a\tb, c\tx\n1\t2, 3\ty\n')).toBe('\t')
    expect(detectDelimiter('a|b|c\n1|2|3\n')).toBe('|')
    expect(detectDelimiter('"x,y";z\n"1,2";3\n')).toBe(';')
    expect(detectDelimiter('a,b\n1,2\n', 'data.tsv')).toBe('\t')
    expect(detectDelimiter('just one column\nof text\n')).toBe(',')
  })

  it('knows CSV names and spots binary files', () => {
    expect(isCsvName('../_attachments/01abc.CSV')).toBe(true)
    expect(isCsvName('x.tsv?raw')).toBe(true)
    expect(isCsvName('x.csv.pdf')).toBe(false)
    expect(fileNameOf('../_attachments/My%20data.csv')).toBe('My data.csv')
    expect(looksBinary('PK\u0003\u0004\u0000')).toBe(true)
    expect(looksBinary('a,b\n')).toBe(false)
  })
})

describe('numbers', () => {
  it('reads common number formats', () => {
    expect(toNumber('1234.5')).toBe(1234.5)
    expect(toNumber(' -3 ')).toBe(-3)
    expect(toNumber('1e3')).toBe(1000)
    expect(toNumber('1,234,567.25')).toBe(1234567.25)
    expect(toNumber('$12.50')).toBe(12.5)
    expect(toNumber('-$5')).toBe(-5)
    expect(toNumber('12 €')).toBe(12)
    expect(toNumber('45%')).toBe(45)
    expect(toNumber('(12)')).toBe(-12)
    expect(toNumber('1.234,5', true)).toBe(1234.5)
    expect(toNumber('1 234,5', true)).toBe(1234.5)
    expect(toNumber('0,25', true)).toBe(0.25)
    expect(toNumber('1.5', true)).toBe(1.5)
    for (const s of ['', 'abc', '1,5', '2024-01-02', '12 apples', '1.2.3']) expect(toNumber(s)).toBeNaN()
  })

  it('marks columns of numbers', () => {
    expect(numericColumns([['1', 'a', ''], ['2.5', '3', ''], ['', 'b', '']], 3, false)).toEqual([true, false, false])
  })
})

describe('sorting and filtering', () => {
  const csv = 'name,qty,city\nb,10,Zürich\nA,9,paris\n,,\nc,100,Paris\na,9,Écully\n'

  it('sorts numbers as numbers, empty cells last, ties in file order', () => {
    const t = table(csv)
    expect(column(t, t.view({ col: 1, desc: false }, ''), 1)).toEqual(['9', '9', '10', '100', ''])
    expect(column(t, t.view({ col: 1, desc: false }, ''), 0)).toEqual(['A', 'a', 'b', 'c', ''])
    expect(column(t, t.view({ col: 1, desc: true }, ''), 1)).toEqual(['100', '10', '9', '9', ''])
    expect(t.numeric(1)).toBe(true)
  })

  it('sorts text case- and accent-insensitively with numbers in order', () => {
    const t = table(csv)
    expect(column(t, t.view({ col: 2, desc: false }, ''), 2)).toEqual(['Écully', 'paris', 'Paris', 'Zürich', ''])
    const items = table('x\nitem 10\nitem 9\nItem 1\n')
    expect(column(items, items.view({ col: 0, desc: false }, ''))).toEqual(['Item 1', 'item 9', 'item 10'])
    expect(column(items, items.view({ col: 0, desc: true }, ''))).toEqual(['item 10', 'item 9', 'Item 1'])
    expect(items.view(null, '')).toBeNull()
  })

  it('sorts many different values the fast way in the same order', () => {
    const values = Array.from({ length: 60_000 }, (_, i) => `Ré ${(i * 7919) % 60_000} ${i % 3 ? 'b' : 'A'}`)
    const t = table(`v\n${values.join('\n')}\n`)
    const got = column(t, t.view({ col: 0, desc: false }, ''))
    const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
    expect(got).toEqual([...values].sort(collator.compare))
  })

  it('filters rows containing every word, ignoring case and accents, never the header', () => {
    const t = table(csv)
    expect(column(t, t.view(null, 'PARIS'))).toEqual(['A', 'c'])
    expect(column(t, t.view(null, 'ecu'))).toEqual(['a'])
    expect(column(t, t.view(null, 'paris 100'))).toEqual(['c'])
    expect(column(t, t.view(null, 'name'))).toEqual([])
    expect(column(t, t.view({ col: 0, desc: true }, 'paris'))).toEqual(['c', 'A'])
  })
})

describe('tables for notes', () => {
  it('pads rows and refuses what is too big', () => {
    // A table that fits keeps every column, even an empty one.
    expect(tableForNote('a,b\n1\n', ',')).toEqual({
      rows: [
        ['a', 'b'],
        ['1', ''],
      ],
      dropped: 0,
    })
    expect(tableForNote(`h\n${'x\n'.repeat(500)}`, ',')?.rows.length).toBe(501)
    expect(tableForNote(`h\n${'x\n'.repeat(501)}`, ',')).toBeNull()
    const row = (n: number) => Array.from({ length: n }, (_, i) => i).join(',')
    expect(tableForNote(`${row(50)}\n`, ',')?.rows[0].length).toBe(50)
    expect(tableForNote(`${row(51)}\n`, ',')).toBeNull()
    // 10,000 cells at most, header included: 200 rows × 50 columns fits, 201 rows don't.
    expect(tableForNote(`${row(50)}\n${`${row(50)}\n`.repeat(199)}`, ',')?.rows.length).toBe(200)
    expect(tableForNote(`${row(50)}\n${`${row(50)}\n`.repeat(200)}`, ',')).toBeNull()
  })

  it('leaves out empty columns of a file that is too wide', () => {
    // 226 columns (like a CRM export), data in only 3 of them.
    const header = Array.from({ length: 226 }, (_, i) => `Col ${i}`).join(',')
    const data = (r: number) => Array.from({ length: 226 }, (_, i) => (i === 0 || i === 7 || i === 200 ? `v${r}-${i}` : '')).join(',')
    const t = tableForNote([header, ...Array.from({ length: 107 }, (_, r) => data(r))].join('\n'), ',')
    expect(t?.dropped).toBe(223)
    expect(t?.rows[0]).toEqual(['Col 0', 'Col 7', 'Col 200'])
    expect(t?.rows[107]).toEqual(['v106-0', 'v106-7', 'v106-200'])
    expect(t?.rows).toHaveLength(108)
    // Still too wide once the empty columns are gone: no table.
    const wide = (r: number) => Array.from({ length: 226 }, (_, i) => (i < 60 ? `v${r}` : '')).join(',')
    expect(tableForNote([header, wide(1), wide(2)].join('\n'), ',')).toBeNull()
  })
})

// A 50 MB / 500,000-row file: CSV_BENCH=1 npx vitest run src/lib/csv.test.ts
describe.skipIf(!import.meta.env.CSV_BENCH)('benchmark (50 MB)', () => {
  it('decodes, indexes, sorts and filters', () => {
    const cities = ['Paris', 'Zürich', 'São Paulo', 'New York', 'Tokyo', 'Lisboa', 'Berlin', 'Montréal']
    const lines = ['id,date,customer,city,amount,quantity,status,note']
    let i = 0
    let size = lines[0].length
    while (size < 50 * 1024 * 1024) {
      const line = `${i},2024-${String((i % 12) + 1).padStart(2, '0')}-${String((i % 28) + 1).padStart(2, '0')},Customer ${(i * 7919) % 100_003},${cities[i % 8]},${((i * 37) % 100_000) / 100},${i % 50},${i % 7 ? 'paid' : 'open'},"Order ${i}, ""rush"" maybe"`
      lines.push(line)
      size += line.length + 1
      i++
    }
    const bytes = new TextEncoder().encode(lines.join('\n') + '\n')
    const time = (label: string, fn: () => unknown) => {
      const t = performance.now()
      const out = fn()
      console.log(`${label}: ${(performance.now() - t).toFixed(0)} ms`)
      return out
    }
    console.log(`${(bytes.length / 1048576).toFixed(1)} MB, ${i.toLocaleString('en')} rows`)
    const { text } = time('decode', () => decode(bytes)) as { text: string }
    const d = time('detect delimiter', () => detectDelimiter(text)) as string
    time('first 2,000 rows indexed', () => indexRows(text, d, 2000))
    const index = time('index all rows', () => indexRows(text, d)) as ReturnType<typeof indexRows>
    expect(index.rows).toBe(i + 1)
    time('parse 60 rows', () => {
      for (let r = 250_000; r < 250_060; r++) parseRow(text, index.starts[r], d)
    })
    const t = new CsvTable(text, d, index)
    time('sort by amount (numbers)', () => t.view({ col: 4, desc: false }, ''))
    time('sort by amount again, descending', () => t.view({ col: 4, desc: true }, ''))
    time('sort by customer (500k text values, ~100k different)', () => t.view({ col: 2, desc: false }, ''))
    time('sort by city (8 different)', () => t.view({ col: 3, desc: false }, ''))
    time('sort by note (500k different)', () => t.view({ col: 7, desc: false }, ''))
    time('first filter (folds the text once)', () => t.view(null, 'zurich'))
    const hits = time('filter "customer 4242"', () => t.view(null, 'customer 4242')) as Uint32Array
    expect(hits.length).toBeGreaterThan(0)
    time('filter + sort', () => t.view({ col: 4, desc: false }, 'paris paid'))
  }, 120_000)
})
