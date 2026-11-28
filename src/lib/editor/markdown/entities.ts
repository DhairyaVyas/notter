// HTML character references (&amp; &#169; &#x1F600; …) inside Markdown text.
//
// marked leaves entity references undecoded in its tokens (its HTML renderer
// passes them through), so the parser decodes them here. Common names come from
// a small table; any other name falls back to the browser's own HTML decoder
// when a DOM is available, and stays literal text otherwise.

const NAMED: Record<string, string> = {
  amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ',
  copy: '©', reg: '®', trade: '™', hellip: '…', mdash: '—', ndash: '–',
  lsquo: '‘', rsquo: '’', sbquo: '‚', ldquo: '“', rdquo: '”', bdquo: '„',
  laquo: '«', raquo: '»', lsaquo: '‹', rsaquo: '›', bull: '•', middot: '·',
  deg: '°', plusmn: '±', times: '×', divide: '÷', minus: '−', ne: '≠',
  le: '≤', ge: '≥', asymp: '≈', infin: '∞', sum: '∑', prod: '∏', radic: '√',
  frac12: '½', frac14: '¼', frac34: '¾', sup1: '¹', sup2: '²', sup3: '³',
  micro: 'µ', para: '¶', sect: '§', dagger: '†', Dagger: '‡', permil: '‰',
  euro: '€', pound: '£', yen: '¥', cent: '¢', curren: '¤', iexcl: '¡',
  iquest: '¿', shy: '­', zwj: '‍', zwnj: '‌', ensp: ' ',
  emsp: ' ', thinsp: ' ', larr: '←', rarr: '→', uarr: '↑',
  darr: '↓', harr: '↔', lArr: '⇐', rArr: '⇒', hArr: '⇔', check: '✓',
  hearts: '♥', star: '☆', starf: '★', alpha: 'α', beta: 'β', gamma: 'γ',
  delta: 'δ', pi: 'π', sigma: 'σ', mu: 'μ', lambda: 'λ', omega: 'ω',
  Delta: 'Δ', Omega: 'Ω', Sigma: 'Σ', auml: 'ä', ouml: 'ö', uuml: 'ü',
  Auml: 'Ä', Ouml: 'Ö', Uuml: 'Ü', szlig: 'ß', eacute: 'é', egrave: 'è',
  ecirc: 'ê', aacute: 'á', agrave: 'à', acirc: 'â', iacute: 'í', oacute: 'ó',
  uacute: 'ú', ntilde: 'ñ', ccedil: 'ç', Eacute: 'É', Ntilde: 'Ñ', Ccedil: 'Ç',
  aring: 'å', Aring: 'Å', aelig: 'æ', AElig: 'Æ', oslash: 'ø', Oslash: 'Ø',
}

const ENTITY = /&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});/g

let decoder: HTMLTextAreaElement | null | undefined

function decodeWithDom(entity: string): string | null {
  if (decoder === undefined) {
    decoder = typeof document !== 'undefined' ? document.createElement('textarea') : null
  }
  if (!decoder) return null
  decoder.innerHTML = entity
  const value = decoder.value
  return value === entity ? null : value
}

function fromCodePoint(code: number): string {
  // Invalid or NUL code points become U+FFFD, as in CommonMark.
  if (code === 0 || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff)) return '�'
  return String.fromCodePoint(code)
}

/** Decodes HTML entity references; unknown names are kept as written. */
export function decodeEntities(text: string): string {
  if (!text.includes('&')) return text
  return text.replace(ENTITY, (whole, body: string) => {
    if (body[0] === '#') {
      const hex = body[1] === 'x' || body[1] === 'X'
      return fromCodePoint(parseInt(body.slice(hex ? 2 : 1), hex ? 16 : 10))
    }
    return NAMED[body] ?? decodeWithDom(whole) ?? whole
  })
}

/** True when `text` starts with something the parser would decode as an entity. */
export function startsWithEntity(text: string): boolean {
  const m = /^&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});/.exec(text)
  if (!m) return false
  return m[1][0] === '#' || decodeEntities(m[0]) !== m[0]
}
