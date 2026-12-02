import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { mount, stubLayout, unmountAll } from './test-utils'

beforeEach(stubLayout)
afterEach(unmountAll)

// Pictures and files of locked notes: links carry the file's key after "#k="
// (see lib/locked.ts). The editor must keep those links exactly, and show the
// pictures once they're decrypted (resolveImage answers with a promise).
const KEY = 'AbC-_' + 'x'.repeat(38)
const PIC = `../_attachments/01jpic.locked#k=${KEY}`
const PDF = `../_attachments/01jpdf.locked#k=${KEY}`

const tick = () => new Promise((r) => setTimeout(r, 0))

describe('locked pictures and files', () => {
  it('keep their links exactly through opening and saving', () => {
    const md = `# Passport\n\n![scan|300](${PIC})\n\n[Tax return.pdf](${PDF})\n`
    const { editor } = mount(md)
    expect(editor.getMarkdown()).toBe(md)
  })

  it('show once decrypted, and resizing keeps the link', async () => {
    let resolve: (url: string) => void = () => {}
    const pending = new Promise<string>((r) => (resolve = r))
    const asked: string[] = []
    const { element, editor, tiptap, view } = mount(`![scan](${PIC})\n`, {
      resolveImage: (src) => {
        asked.push(src)
        return pending
      },
    })
    const img = element.querySelector('img.note-image') as HTMLImageElement
    expect(asked).toEqual([PIC])
    expect(img.hasAttribute('src')).toBe(false)
    resolve('blob:decrypted-picture')
    await tick()
    expect(img.getAttribute('src')).toBe('blob:decrypted-picture')
    // A width change keeps the picture (no new decrypting needed) and its link.
    let pos = -1
    view.state.doc.descendants((n, p) => {
      if (pos === -1 && n.type.name === 'image') pos = p
    })
    tiptap.chain().setImageWidth(200, pos).run()
    await tick()
    expect(img.getAttribute('src')).toBe('blob:decrypted-picture')
    expect(editor.getMarkdown()).toBe(`![scan|200](${PIC})\n`)
  })

  it('can be pointed at other files in one step', () => {
    const md = `# T\n\n![scan](${PIC})\n\n[Tax return.pdf](${PDF})\n`
    const { editor } = mount(md)
    const n = editor.relinkFiles(
      new Map([
        [PIC, '../_attachments/01new.png'],
        [PDF, '../_attachments/01new.pdf'],
      ]),
    )
    expect(n).toBe(2)
    expect(editor.getMarkdown()).toBe(
      '# T\n\n![scan](../_attachments/01new.png)\n\n[Tax return.pdf](../_attachments/01new.pdf)\n',
    )
    expect(editor.relinkFiles(new Map([[PIC, 'x']]))).toBe(0)
  })
})
