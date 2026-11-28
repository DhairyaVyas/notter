import { describe, expect, it } from 'vitest'
import type { Changes, NoteDoc } from './api'
import {
  captureKey,
  captureMarkdown,
  folderChoices,
  initialFolder,
  isCaptureWindow,
  saveCapture,
  shortcutFromEvent,
  shortcutKeys,
  shortcutLabel,
} from './capture'
import { markdownRoundTrip as rt } from './editor'
import { mockInvoke, mockListen } from './mock'

// The same cases as `typed_text_becomes_markdown` in src-tauri/src/capture.rs.
describe('captureMarkdown', () => {
  it('makes each line a paragraph, like lines typed in the editor', () => {
    expect(captureMarkdown('')).toBe('')
    expect(captureMarkdown(' \n\n  \n')).toBe('')
    expect(captureMarkdown('Just a title')).toBe('Just a title\n')
    expect(captureMarkdown('\n\n  Groceries  \nmilk\n   eggs\n\n\n')).toBe('Groceries\n\nmilk\n\neggs\n')
    // An empty line stays an empty line (several count as one).
    expect(captureMarkdown('Title\r\n\r\nOne paragraph.\r\n\r\n\r\nAnother.')).toBe(
      'Title\n\n&nbsp;\n\nOne paragraph.\n\n&nbsp;\n\nAnother.\n',
    )
  })

  it('keeps lists, quotes, tables and code together', () => {
    expect(captureMarkdown('Todo\n- [ ] milk\n- [ ] eggs\n  * nested\nthen\n> quote\n> more\nend')).toBe(
      'Todo\n\n- [ ] milk\n- [ ] eggs\n  * nested\n\nthen\n\n> quote\n> more\n\nend\n',
    )
    expect(captureMarkdown('T\n1. one\n2) two\n# Head\n#tag line\n| a | b |\n|---|---|\n| 1 | 2 |')).toBe(
      'T\n\n1. one\n2) two\n\n# Head\n\n#tag line\n\n| a | b |\n|---|---|\n| 1 | 2 |\n',
    )
    expect(captureMarkdown('Code\n```\na\n\n  b\n```\nx')).toBe('Code\n\n```\na\n\n  b\n```\n\nx\n')
    expect(captureMarkdown('T\n- a\n> q')).toBe('T\n\n- a\n\n> q\n')
  })

  it('writes what the editor would write (opening and saving changes nothing)', () => {
    for (const text of [
      'Call Ana\nabout the trip\n\nTuesday 10:00',
      'Todo\n- [ ] milk\n- [x] eggs\n\nthen',
      'Shopping\n1. one\n2. two',
      'https://example.com/a?b=c',
      'Quote\n> to be\n> or not',
    ]) {
      const md = captureMarkdown(text)
      expect(rt(md)).toBe(md)
    }
  })
})

describe('Quick Note window', () => {
  it('is the page loaded with ?capture=1', () => {
    expect(isCaptureWindow('?capture=1')).toBe(true)
    expect(isCaptureWindow('?n=5&capture')).toBe(true)
    expect(isCaptureWindow('')).toBe(false)
    expect(isCaptureWindow('?n=5')).toBe(false)
  })

  it('saves with Ctrl/Cmd+Enter and cancels with Esc', () => {
    const key = (key: string, mods: Partial<Record<'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey' | 'isComposing', boolean>> = {}) =>
      captureKey({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, isComposing: false, ...mods })
    expect(key('Enter', { ctrlKey: true })).toBe('save')
    expect(key('Enter', { metaKey: true })).toBe('save')
    expect(key('Enter', { ctrlKey: true, shiftKey: true })).toBe('save')
    expect(key('Enter')).toBe(null)
    expect(key('Enter', { shiftKey: true })).toBe(null)
    expect(key('Enter', { ctrlKey: true, altKey: true })).toBe(null)
    expect(key('Escape')).toBe('cancel')
    expect(key('Escape', { shiftKey: true })).toBe('cancel')
    expect(key('Escape', { ctrlKey: true })).toBe(null)
    // An input method (e.g. Japanese) uses Enter/Esc itself.
    expect(key('Escape', { isComposing: true })).toBe(null)
    expect(key('Enter', { ctrlKey: true, isComposing: true })).toBe(null)
    expect(key('a', { ctrlKey: true })).toBe(null)
  })

  it('starts on the Quick Note folder if it still exists', () => {
    expect(initialFolder('Work', ['Personal', 'Work'])).toBe('Work')
    expect(initialFolder('Gone', ['Personal', 'Work'])).toBe('')
    expect(initialFolder('', ['Work'])).toBe('')
    expect(folderChoices(['work/b', 'Personal', 'work', 'item 10', 'item 9'])).toEqual([
      { path: 'item 9', label: 'item 9' },
      { path: 'item 10', label: 'item 10' },
      { path: 'Personal', label: 'Personal' },
      { path: 'work', label: 'work' },
      { path: 'work/b', label: 'work › b' },
    ])
  })

  it('saves a note, hides the window and tells the main window', async () => {
    const changes: Changes[] = []
    const stop = mockListen('library-changed', (c) => changes.push(c as Changes))
    expect(await saveCapture('  \n  ', 'Work')).toBe(null)
    expect(changes).toEqual([])

    const meta = await saveCapture('Call Ana\nabout the trip\nTuesday', 'Work')
    expect(meta?.title).toBe('Call Ana')
    expect(meta?.folder).toBe('Work')
    const doc = await mockInvoke<NoteDoc>('read_note', { id: meta!.id })
    expect(doc.body).toBe('Call Ana\n\nabout the trip\n\nTuesday\n')
    expect(meta?.preview).toBe('about the trip Tuesday')
    expect(changes).toEqual([{ changed: [meta!.id], removed: [], foldersChanged: true }])
    stop()
  })
})

describe('shortcuts', () => {
  it('are shown the way each system writes them', () => {
    expect(shortcutLabel('CmdOrCtrl+Alt+N', false)).toBe('Ctrl+Alt+N')
    expect(shortcutLabel('CmdOrCtrl+Alt+N', true)).toBe('⌥⌘N')
    expect(shortcutLabel('Super+Shift+Up', false)).toBe('Win+Shift+↑')
    expect(shortcutLabel('Ctrl+Super+Alt+Shift+Space', true)).toBe('⌃⌥⇧⌘Space')
    expect(shortcutLabel('CmdOrCtrl+Ctrl+Enter', false)).toBe('Ctrl+Enter')
    expect(shortcutLabel('Alt+Num5', false)).toBe('Alt+Num 5')
    expect(shortcutLabel('CmdOrCtrl+Semicolon', true)).toBe('⌘;')
    expect(shortcutKeys('CmdOrCtrl+Alt+N', true)).toBe('Mod+Alt+N')
    expect(shortcutKeys('Super+Shift+Slash', false)).toBe('Win+Shift+/')
  })

  it('are recorded from key presses', () => {
    const press = (
      key: string,
      code: string,
      mods: Partial<Record<'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey', boolean>> = {},
      mac = false,
    ) => shortcutFromEvent({ key, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods }, mac)
    expect(press('n', 'KeyN', { ctrlKey: true, altKey: true })).toBe('CmdOrCtrl+Alt+N')
    // Polish keyboard: Ctrl+Alt+N types "ń"; the key's position decides.
    expect(press('ń', 'KeyN', { ctrlKey: true, altKey: true })).toBe('CmdOrCtrl+Alt+N')
    // French keyboard: the key labelled A sits where Q is on a US keyboard.
    expect(press('a', 'KeyQ', { ctrlKey: true, altKey: true })).toBe('CmdOrCtrl+Alt+A')
    // A Mac goes by position (Option changes the character).
    expect(press('˜', 'KeyN', { metaKey: true, altKey: true }, true)).toBe('CmdOrCtrl+Alt+N')
    expect(press('n', 'KeyN', { ctrlKey: true, metaKey: true }, true)).toBe('CmdOrCtrl+Ctrl+N')
    expect(press('N', 'KeyN', { metaKey: true, shiftKey: true })).toBe('Super+Shift+N')
    expect(press('ArrowUp', 'ArrowUp', { ctrlKey: true, shiftKey: true })).toBe('CmdOrCtrl+Shift+Up')
    expect(press('7', 'Numpad7', { altKey: true })).toBe('Alt+Num7')
    expect(press('!', 'Digit1', { ctrlKey: true, shiftKey: true })).toBe('CmdOrCtrl+Shift+1')
    expect(press('F8', 'F8', { ctrlKey: true })).toBe('CmdOrCtrl+F8')
    expect(press(';', 'Semicolon', { ctrlKey: true })).toBe('CmdOrCtrl+Semicolon')
    // Only modifiers so far, or keys a shortcut can't use.
    expect(press('Control', 'ControlLeft', { ctrlKey: true })).toBe(null)
    expect(press('Alt', 'AltRight', { ctrlKey: true, altKey: true })).toBe(null)
    expect(press('Meta', 'MetaLeft', { metaKey: true }, true)).toBe(null)
    expect(press('Unidentified', 'IntlBackslash', { ctrlKey: true })).toBe(null)
  })
})
