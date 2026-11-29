import { afterEach, describe, expect, it, vi } from 'vitest'
import { loadFolds, saveFolds } from './folds'

afterEach(() => {
  localStorage.clear()
  vi.restoreAllMocks()
})

describe('folded headings per note', () => {
  it('saves, loads and forgets folds per note', () => {
    expect(loadFolds('a')).toEqual([])
    saveFolds('a', ['2:0:Packing'])
    saveFolds('b', ['1:0:Trip'])
    expect(loadFolds('a')).toEqual(['2:0:Packing'])
    expect(loadFolds('b')).toEqual(['1:0:Trip'])
    saveFolds('a', [])
    expect(loadFolds('a')).toEqual([])
    expect(JSON.parse(localStorage.getItem('notter.folds')!)).toEqual({ b: ['1:0:Trip'] })
  })

  it('keeps working for the session when storage fails', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('denied')
    })
    saveFolds('c', ['3:0:Clothes'])
    expect(loadFolds('c')).toEqual(['3:0:Clothes'])
  })

  it('ignores broken stored data', () => {
    localStorage.setItem('notter.folds', '{not json')
    expect(loadFolds('x')).toEqual([])
    saveFolds('x', ['1:0:T'])
    expect(loadFolds('x')).toEqual(['1:0:T'])
  })
})
