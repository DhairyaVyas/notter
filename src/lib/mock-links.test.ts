import { describe, expect, it } from 'vitest'
import type { Backlink, NoteMeta, OutgoingLink, TagCount } from './api'
import { mockInvoke } from './mock'

// The browser mock answers link and tag questions like the Rust backend, so
// the sidebar's Tags section and the backlinks panel can be built against it.
describe('mock backend: links and tags', () => {
  const call = <T>(cmd: string, args?: Record<string, unknown>) => mockInvoke<T>(cmd, args)
  const create = (folder: string, body: string) => call<NoteMeta>('create_note', { folder, body })

  it('lists tags, nested ones counting for their parents', async () => {
    const before = await call<TagCount[]>('list_tags')
    const count = (tags: TagCount[], tag: string) => tags.find((t) => t.tag === tag)?.count ?? 0
    const a = await create('', '# Zeta one\n\n#zeta/Sub #zeta `#notatag`\n')
    const b = await create('', '# Zeta two\n\n#zeta\n')
    const tags = await call<TagCount[]>('list_tags')
    expect(count(tags, 'zeta')).toBe(2)
    expect(count(tags, 'zeta/Sub')).toBe(1)
    expect(tags.some((t) => t.tag === 'notatag')).toBe(false)
    // Tree order: a parent comes right before its children.
    const i = tags.findIndex((t) => t.tag === 'zeta')
    expect(tags[i + 1].tag).toBe('zeta/Sub')
    expect(count(before, 'todo')).toBeGreaterThan(0) // the sample notes have tags

    expect((await call<string[]>('notes_with_tag', { tag: '#ZETA' })).sort()).toEqual([a.id, b.id].sort())
    expect(await call<string[]>('notes_with_tag', { tag: 'zeta/sub' })).toEqual([a.id])
    await call('trash_note', { id: a.id })
    expect(await call<string[]>('notes_with_tag', { tag: 'zeta' })).toEqual([b.id])
  })

  it('resolves links, lists backlinks and renames links', async () => {
    const target = await create('Work', '# Kappa plan\n')
    const linker = await create('', '# Kappa index\n\n* See [[kappa  PLAN|the plan]] today\n* [[Kappa missing]]\n')
    expect(await call<string | null>('resolve_link', { title: 'Kappa Plan' })).toBe(target.id)
    expect(await call<string | null>('resolve_link', { title: 'Kappa missing' })).toBeNull()
    expect(await call<Backlink[]>('backlinks', { id: target.id })).toEqual([
      { id: linker.id, title: 'Kappa index', folder: '', snippet: 'See the plan today' },
    ])
    expect(await call<OutgoingLink[]>('outgoing_links', { id: linker.id })).toEqual([
      { target: 'kappa PLAN', id: target.id },
      { target: 'Kappa missing', id: null },
    ])

    // Rename: nothing happens until the old title is gone.
    expect(await call<NoteMeta[]>('rename_links', { oldTitle: 'Kappa plan', newTitle: 'Kappa goal' })).toEqual([])
    await call('save_note', { id: target.id, body: '# Kappa goal\n' })
    expect(await call<Backlink[]>('backlinks', { id: target.id })).toEqual([])
    const changed = await call<NoteMeta[]>('rename_links', { oldTitle: 'Kappa plan', newTitle: 'Kappa goal' })
    expect(changed.map((m) => m.id)).toEqual([linker.id])
    const doc = await call<{ body: string }>('read_note', { id: linker.id })
    expect(doc.body).toBe('# Kappa index\n\n* See [[Kappa goal|the plan]] today\n* [[Kappa missing]]\n')
    expect((await call<Backlink[]>('backlinks', { id: target.id })).map((b) => b.id)).toEqual([linker.id])
    expect(await call<NoteMeta[]>('rename_links', { oldTitle: 'Kappa goal', newTitle: 'Bad [x]' })).toEqual([])
  })
})
