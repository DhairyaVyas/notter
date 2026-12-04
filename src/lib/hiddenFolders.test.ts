import { describe, expect, it } from 'vitest'
import { hiddenBy } from './hiddenFolders'

describe('folders hidden from All Notes', () => {
  const hidden = new Set(['Archive', 'Work/Old'])

  it('hide a folder with its subfolders', () => {
    expect(hiddenBy(hidden, 'Archive')).toBe('Archive')
    expect(hiddenBy(hidden, 'Archive/2024/May')).toBe('Archive')
    expect(hiddenBy(hidden, 'Work/Old/Notes')).toBe('Work/Old')
  })

  it('leave other folders and loose notes alone', () => {
    expect(hiddenBy(hidden, 'Archived')).toBeNull()
    expect(hiddenBy(hidden, 'Work')).toBeNull()
    expect(hiddenBy(hidden, '')).toBeNull()
  })
})
