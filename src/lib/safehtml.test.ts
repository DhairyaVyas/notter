import { describe, expect, it, vi } from 'vitest'
import { imageUrl, rootPartsOf, safeDecodeURI, sanitizeHtml } from './safehtml'

// share.ts talks to the app's store; only its page builder is tested here.
vi.mock('./store.svelte', () => ({ store: {} }))
const { noteHtml } = await import('./share')

const fileUrl = (p: string) => `asset://${p}`

describe('picture addresses', () => {
  const win = 'C:\\Users\\me\\Notes\\Work'
  const root = rootPartsOf(win, 'Work/Plan.md')

  it('resolves pictures inside the notes folder', () => {
    expect(root).toBe(4)
    expect(imageUrl('../_attachments/a.png', win, root, fileUrl)).toBe(
      'asset://C:\\Users\\me\\Notes\\_attachments\\a.png',
    )
    expect(imageUrl('my%20pic.png', win, root, fileUrl)).toBe('asset://C:\\Users\\me\\Notes\\Work\\my pic.png')
    expect(imageUrl('/x/../y.png', '/home/me/Notes', rootPartsOf('/home/me/Notes', 'a.md'), fileUrl)).toBe(
      'asset:///home/me/Notes/y.png',
    )
  })

  it('never leaves the notes folder or reaches another computer', () => {
    expect(imageUrl('../../secret.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('../../../../../../%5C%5Cevil.example%5Cs%5Cx.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('%5C%5Cevil.example%5Cs%5Cx.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('C:/Windows/x.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('file:///C:/x.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('http://asset.localhost/%5C%5Cevil%5Cs%5Cx.png', win, root, fileUrl)).toBe('')
    expect(imageUrl('asset://localhost/x.png', win, root, fileUrl)).toBe('')
    // A notes folder on a network share: ".." can't swap the server.
    const unc = '\\\\nas\\share\\Notes'
    expect(imageUrl('../../../evil/s/x.png', unc, rootPartsOf(unc, 'a.md'), fileUrl)).toBe('')
  })

  it('keeps web and inline pictures; a bad "%" does not throw', () => {
    expect(imageUrl('https://example.com/a.png', win, root, fileUrl)).toBe('https://example.com/a.png')
    expect(imageUrl('data:image/png;base64,AAAA', win, root, fileUrl)).toBe('data:image/png;base64,AAAA')
    expect(imageUrl('data:text/html,<b>x</b>', win, root, fileUrl)).toBe('')
    expect(() => imageUrl('%', win, root, fileUrl)).not.toThrow()
    expect(imageUrl('%E0%A4%A.png', win, root, fileUrl)).toBe('asset://C:\\Users\\me\\Notes\\Work\\%E0%A4%A.png')
    expect(safeDecodeURI('%')).toBe('%')
  })
})

describe('cleaning HTML', () => {
  const clean = (html: string, links = false) =>
    sanitizeHtml(html, { image: (s) => (s.startsWith('ok') ? s : ''), links })

  it('removes anything that runs, loads or navigates', () => {
    const out = clean(
      [
        '<script>alert(1)</script>',
        '<meta http-equiv="refresh" content="0;url=https://evil.example">',
        '<base href="https://evil.example/">',
        '<form action="https://evil.example"><input name="pw"><button>Unlock</button></form>',
        '<iframe src="https://evil.example"></iframe><object data="x"></object>',
        '<svg><a xlink:href="https://evil.example"><text>svg</text></a></svg>',
        '<p onclick="x()" id="katex" class="notter-popup" style="position:fixed">text</p>',
        '<a href="javascript:alert(1)">js</a>',
        '<img src="evil.png" alt="pic" onerror="x()">',
        '<!-- comment -->',
      ].join(''),
    )
    expect(out).toBe('<p>text</p><a>js</a>pic')
  })

  it('keeps plain formatting, colours, checkboxes and safe pictures', () => {
    expect(clean('<h2>T</h2><p><strong>b</strong> <em>i</em> <u>u</u> <del>d</del></p>')).toBe(
      '<h2>T</h2><p><strong>b</strong> <em>i</em> <u>u</u> <del>d</del></p>',
    )
    expect(clean('<mark style="background-color: #fde68a; position: fixed">h</mark>')).toBe(
      '<mark style="background-color: #fde68a">h</mark>',
    )
    expect(clean('<span style="color: url(javascript:x)">c</span>')).toBe('<span>c</span>')
    expect(clean('<ul><li><input type="checkbox" checked> a</li></ul>')).toBe(
      '<ul><li><input type="checkbox" disabled="" checked=""> a</li></ul>',
    )
    expect(clean('<img src="ok.png" alt="a" width="300" height="x">')).toBe('<img src="ok.png" alt="a" width="300">')
    expect(clean('<pre><code class="language-js notter-popup">x</code></pre>')).toBe('<pre><code>x</code></pre>')
    expect(clean('<pre><code class="language-js">x</code></pre>')).toBe('<pre><code class="language-js">x</code></pre>')
    expect(clean('<font color="red"><center>kept text</center></font>')).toBe('kept text')
  })

  it('keeps web, email and phone links only when asked', () => {
    expect(
      clean('<a href="https://example.com">w</a> <a href="mailto:a@b.c">m</a> <a href="file:///C:/x">f</a>', true),
    ).toBe(
      '<a href="https://example.com" rel="noopener noreferrer">w</a> <a href="mailto:a@b.c" rel="noopener noreferrer">m</a> <a>f</a>',
    )
    expect(clean('<a href="https://example.com">w</a>')).toBe('<a>w</a>')
  })
})

describe('Save as Web Page', () => {
  it('runs nothing from the note and blocks scripts in the page itself', () => {
    const page = noteHtml(
      'T',
      '# T\n\n<script>alert(1)</script>\n\n[x](javascript:alert(1)) [ok](https://example.com)\n\n<img src="\\\\evil\\s\\x.png"> ![a](//evil/s/x.png) ![b](_attachments/b.png)\n',
    )
    expect(page).not.toContain('<script')
    expect(page).not.toContain('javascript:')
    expect(page).not.toContain('evil')
    expect(page).toContain('<a href="https://example.com" rel="noopener noreferrer">ok</a>')
    expect(page).toContain('src="_attachments/b.png"')
    expect(page).toContain(`Content-Security-Policy" content="default-src 'none'`)
  })
})
