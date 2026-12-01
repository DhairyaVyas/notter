import { describe, expect, it } from 'vitest'
import { soloNoteId } from './windows'

// Notes in their own windows load the app as index.html?note=<id>.
describe('note windows', () => {
  it('read the note they show from their address', () => {
    expect(soloNoteId()).toBeNull()
    history.replaceState(null, '', '/?note=01ABC%20x')
    expect(soloNoteId()).toBe('01ABC x')
    history.replaceState(null, '', '/?note=')
    expect(soloNoteId()).toBeNull()
    history.replaceState(null, '', '/')
  })
})
