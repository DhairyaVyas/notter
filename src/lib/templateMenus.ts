// Menus for templates: "New Note from Template" (new-note button, Ctrl+/) and
// "Template for New Notes…" (folder right-click).

import { api } from './api'
import { store, type MenuItem } from './store.svelte'
import { templateList, templatesFolder } from './templates'

/** What "Make a Template…" starts with: shows the placeholders at work. */
const STARTER_TEMPLATE = '# Meeting {date}\n\n**Attendees:** {cursor}\n\n## Notes\n\n- \n\n## Action items\n\n- [ ] \n'

/** "New Note from Template": a menu of the templates at (x, y); the note goes in the open folder. */
export function templateMenu(x: number, y: number, above = false): void {
  const list = templateList(store.notes.values(), store.settings)
  const items: MenuItem[] = list.map((m) => ({
    label: m.title || 'New Note',
    icon: 'notes',
    action: () => void store.newNoteFromTemplate(m.id),
  }))
  if (!list.length) items.push({ label: 'No templates yet', disabled: true, action: () => {} })
  items.push(
    list.length
      ? { label: 'Edit Templates…', icon: 'folder', action: () => void openTemplatesFolder(false) }
      : { label: 'Make a Template…', icon: 'plus', action: () => void openTemplatesFolder(true) },
  )
  store.menu = { x, y, above, items }
}

/** The same menu, for Ctrl+/ (no button to put it next to). */
export function templateMenuCentered(): void {
  templateMenu(Math.max(16, window.innerWidth / 2 - 120), Math.round(window.innerHeight * 0.22))
}

/** Opens the templates folder (made if needed); `starter`: with a new example template in it. */
export async function openTemplatesFolder(starter: boolean): Promise<void> {
  const path = await store.ensureFolder(templatesFolder(store.settings))
  if (path === null) return
  await store.selectView({ kind: 'folder', path })
  if (!starter) return
  try {
    const meta = await api.createNote(path, STARTER_TEMPLATE)
    store.upsert(meta)
    await store.selectNote(meta.id)
    store.notify('Notes in this folder are templates. {date}, {time}, {title} and {cursor} are filled in when one is used.')
  } catch (e) {
    store.showError(e)
  }
}

/** Folder right-click → "Template for New Notes…": which template New Note in `path` starts from. */
export function folderTemplateMenu(path: string, x: number, y: number): void {
  const current = store.settings?.folderTemplates?.[path] ?? ''
  const set = (id: string | null) => void store.updateSettings({ folderTemplates: { [path]: id } })
  const list = templateList(store.notes.values(), store.settings)
  const items: MenuItem[] = [
    { label: 'Empty Note', icon: current && list.some((m) => m.id === current) ? 'blank' : 'check', action: () => set(null) },
    ...list.map((m) => ({ label: m.title || 'New Note', icon: m.id === current ? 'check' : 'blank', action: () => set(m.id) })),
  ]
  if (!list.length) items.push({ label: 'Make a Template…', icon: 'plus', action: () => void openTemplatesFolder(true) })
  store.menu = { x, y, items }
}
