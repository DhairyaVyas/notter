<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte'
  import { api, call, isTauri, openExternal, type Backlink, type NoteDoc } from '../api'
  import { longDate } from '../dates'
  import { MAX_BYTES, SYNC_BYTES, decode, detectDelimiter, isCsvName, looksBinary, tableForNote, tooBigMessage } from '../csv'
  import { createEditor, noteLinkKey, type ActiveState, type NotterEditor, type SlashOptions } from '../editor'
  import { loadFolds, saveFolds } from '../folds'
  import { isBoard, setBoard } from '../boards'
  import { copyAsMarkdown, selectedMarkdown, shareMenu } from '../share'
  import { fold } from '../text'
  import { imageUrl, rootPartsOf } from '../safehtml'
  import { imageType, isLockedFileHref, lockedFileHrefs } from '../locked'
  import { store, type MenuItem } from '../store.svelte'
  import BoardView from './BoardView.svelte'
  import IconPicker from './IconPicker.svelte'
  import { canHaveIcon, leadingEmoji, withIcon } from '../noteIcon'
  import Icon from './Icon.svelte'
  import Outline from './Outline.svelte'
  import Toolbar from './Toolbar.svelte'
  import { tableMenuItems } from '../tableMenu'
  import { openNoteWindow } from '../windows'
  import { checklistMenuItems } from '../checklistMenu'
  import { createVisualHost, onRenderersChanged, retryAddons } from '../addons'
  import type { Sketch } from '../sketch'

  let host: HTMLDivElement | undefined = $state()
  let scroller: HTMLDivElement | undefined = $state()
  let editor = $state.raw<NotterEditor | null>(null)
  let doc = $state<NoteDoc | null>(null)
  let active = $state<ActiveState | null>(null)
  let loadingId: string | null = null
  let lastSaved = ''
  let dirty = false
  /** The open note was loaded locked: its text is only ever saved encrypted, whatever
   *  happens to the note meanwhile (sync can unlock it underneath the editor). */
  let loadedLocked = false
  let saveTimer: ReturnType<typeof setTimeout> | undefined
  let saving: Promise<void> = Promise.resolve()
  let unsubSelection: (() => void) | null = null

  // Find in note
  let findQuery = $state('')
  let findCount = $state(0)
  let findInput: HTMLInputElement | undefined = $state()
  // Replace (the find bar's second row)
  let replaceText = $state('')
  let replaceInput: HTMLInputElement | undefined = $state()
  /** "Replaced 4", shown for a moment where the count is. */
  let replaceNote = $state<string | null>(null)
  let replaceNoteTimer: ReturnType<typeof setTimeout> | undefined

  let convertFileSrc: ((p: string) => string) | null = null
  if (isTauri) void import('@tauri-apps/api/core').then((m) => (convertFileSrc = m.convertFileSrc))

  const meta = $derived(store.selected)
  const showOutline = $derived(!!store.settings?.outlineVisible && !store.narrow && !!meta && !store.focus)
  const outlineLeft = $derived(store.settings?.outlineSide === 'left')
  const readOnly = $derived(meta?.deleted != null)
  const mathOn = $derived(!!store.settings?.mathEnabled && meta?.math !== false)

  // ---- loading & saving -----------------------------------------------------

  // Load whenever the selected note changes (and only then).
  $effect(() => {
    const id = store.selectedId
    untrack(() => void load(id))
  })

  // Locked notes: the unlock screen, shown instead of the text.
  let lockedId = $state<string | null>(null)
  let unlockPw = $state('')
  let unlockErr = $state<string | null>(null)
  let unlockBusy = $state(false)
  let showHint = $state(false)
  let unlockInput: HTMLInputElement | undefined = $state()

  async function load(id: string | null, password?: string) {
    if (doc?.id === id && editor) return
    loadingId = id
    await saving
    if (renameFrom) void applyRename()
    destroyEditor()
    doc = null
    lockedId = null
    if (!id) return
    let d: NoteDoc
    const isLocked = !!store.notes.get(id)?.locked
    try {
      if (isLocked) {
        if (!password && !store.lockStatus?.unlocked) {
          showLockScreen(id, null)
          return
        }
        d = await api.readLockedNote(id, password)
        store.lockStatus = await api.lockStatus().catch(() => store.lockStatus)
      } else {
        d = await api.readNote(id)
      }
    } catch (e) {
      if (isLocked) {
        const msg = e instanceof Error ? e.message : String(e)
        showLockScreen(id, password || /password/i.test(msg) ? msg : null)
        return
      }
      store.showError(e)
      return
    }
    if (loadingId !== id || !host) return
    doc = d
    loadedLocked = isLocked
    lastSaved = d.body
    dirty = false
    await tick()
    if (!host || loadingId !== id) return
    // (Not for locked notes: the keys hold heading text, which stays encrypted.)
    if (isLocked) saveFolds(id, [])
    const folds = isLocked ? [] : loadFolds(id)
    editor = createEditor({
      element: host,
      markdown: d.body,
      resolveImage,
      onChange,
      onImageFile,
      fileAsTable: (f) => (isCsvName(f.name) ? csvAsTable(f) : Promise.resolve(null)),
      openLink: (href, name) => void openLink(href, name),
      evaluateMath: (lines) => call<{ line: number; result: string }[]>('math_eval', { lines }),
      mathEnabled: mathOn,
      placeholder: 'Start writing… (type / for commands)',
      slash: untrack(() => slashOptions),
      selectAll: untrack(() => selectAllMode),
      onLinkRequest: () => void addLink(),
      onImageRequest: () => void pickImage(),
      onCsvRequest: () => importCsv(),
      openNoteLink: (title) => void store.openNoteLink(title),
      linkExists: (title) => store.linkKeys.has(noteLinkKey(title)),
      suggestNotes: suggestNotes,
      openTag: (tag) => void store.selectView({ kind: 'tag', tag }),
      suggestTags: (q) => {
        const f = fold(q)
        return store.tags.map((t) => t.tag).filter((t) => fold(t).startsWith(f)).slice(0, 8)
      },
      // Folded headings are remembered per note on this device, not saved in the file.
      onFoldsChange: isLocked ? undefined : (keys) => saveFolds(id, keys),
      visuals,
      onSketchRequest: () => void openSketch(null),
      onSketchEdit: (src) => void editSketch(src),
      onReminderSet: () => store.reminderSet(),
      linkTitle: (url) => api.linkTitle(url),
      linkTitles: untrack(() => linkTitlesOn),
    })
    if (folds.length) editor.setFolds(folds)
    editor.setEditable(d.deleted == null)
    store.activeEditor = editor
    // After the current update: an editor blur while Svelte removes elements
    // (e.g. switching folders) must not change state in the middle of it.
    let pending = false
    unsubSelection = editor.onSelectionUpdate(() => {
      if (pending) return
      pending = true
      queueMicrotask(() => {
        pending = false
        active = editor?.active() ?? null
      })
    })
    active = editor.active()
    applyHighlight()
    scroller?.scrollTo({ top: 0 })
    // A brand-new note: put the cursor in it (where its template says, if it has one).
    const caret = store.takeCaret(id)
    if (caret && d.deleted == null) editor.placeCaret(caret)
    else if (!d.body.trim() && d.deleted == null) editor.focus(true)
  }

  // Android: fingerprint unlock (Settings → Locked notes) asks for the
  // fingerprint as soon as a locked note shows its lock screen.
  let fingerprint = $state(false)

  async function unlockWithFingerprint(id: string) {
    if (unlockBusy || lockedId !== id) return
    unlockErr = null
    let pw: string | null = null
    try {
      pw = await api.biometricUnlock()
    } catch (e) {
      unlockErr = String(e instanceof Error ? e.message : e)
      // Turned off (the fingerprints changed): the password then.
      fingerprint = (await api.biometricStatus().catch(() => null))?.enabled ?? false
    }
    if (!pw) {
      if (lockedId === id) void tick().then(() => unlockInput?.focus())
      return
    }
    unlockBusy = true
    try {
      await load(id, pw)
    } finally {
      unlockBusy = false
    }
  }

  function showLockScreen(id: string, error: string | null) {
    if (loadingId !== id) return
    lockedId = id
    unlockPw = ''
    unlockErr = error
    showHint = false
    if (store.info?.platform !== 'android') return void tick().then(() => unlockInput?.focus())
    // Looked at each time: it may have been turned on (or off) meanwhile.
    void api
      .biometricStatus()
      .then((b) => b.enabled)
      .catch(() => false)
      .then((on) => {
        fingerprint = on
        if (lockedId !== id) return
        if (on && !error) void unlockWithFingerprint(id)
        else void tick().then(() => unlockInput?.focus())
      })
  }

  async function unlock(e: SubmitEvent) {
    e.preventDefault()
    const id = lockedId
    if (!id || !unlockPw || unlockBusy) return
    unlockBusy = true
    const pw = unlockPw
    unlockPw = ''
    try {
      await load(id, pw)
    } finally {
      unlockBusy = false
    }
  }

  // The password session ended ("Lock Now", or 15 idle minutes): hide open locked text.
  $effect(() => {
    const unlocked = store.lockStatus?.unlocked
    untrack(() => {
      if (unlocked === false && doc && (loadedLocked || store.notes.get(doc.id)?.locked)) {
        const id = doc.id
        clearTimeout(saveTimer)
        dirty = false
        destroyEditor()
        doc = null
        loadingId = id
        showLockScreen(id, null)
      }
    })
  })

  function destroyEditor() {
    forgetPictures()
    clearTimeout(saveTimer)
    unsubSelection?.()
    unsubSelection = null
    if (store.activeEditor === editor) store.activeEditor = null
    editor?.destroy()
    editor = null
    active = null
    if (host) host.innerHTML = ''
  }

  // ••• → Icon…: an emoji at the start of the title (noteIcon.ts).
  let iconFor = $state<string | null>(null)
  function setIcon(icon: string | null) {
    iconFor = null
    if (!editor) return
    editor.replaceMarkdown(withIcon(editor.getMarkdown(), icon))
  }

  // ••• → Show as Board (remembered per note on this device): the board
  // shows the editor's text and changes it with replaceMarkdown.
  let boardOn = $state(false)
  let boardMd = $state('')
  function refreshBoard() {
    if (boardOn && editor) boardMd = editor.getMarkdown()
  }
  function toggleBoard(id: string) {
    boardOn = !boardOn
    setBoard(id, boardOn)
    refreshBoard()
    if (!boardOn) editor?.focus()
  }
  $effect(() => {
    const id = doc?.id
    const ed = editor
    untrack(() => {
      boardOn = !!id && !!ed && isBoard(id)
      refreshBoard()
    })
  })

  function onChange() {
    dirty = true
    refreshBoard()
    active = editor?.active() ?? null
    clearTimeout(saveTimer)
    saveTimer = setTimeout(() => void flush(), 600)
  }

  /** Saves pending edits now (autosave, note switch, app close). */
  async function flush(): Promise<void> {
    clearTimeout(saveTimer)
    if (!dirty || !editor || !doc) return saving
    dirty = false
    const id = doc.id
    const body = editor.getMarkdown()
    if (body === lastSaved) return saving
    lastSaved = body
    const wasLocked = loadedLocked
    saving = saving.then(async () => {
      try {
        const text = wasLocked ? body : await unlockedCopies(id, body)
        const before = store.notes.get(id)?.title ?? ''
        const m = wasLocked ? await api.saveLockedNote(id, text) : await api.saveNote(id, text)
        store.upsert(m)
        if (m.id !== id) {
          // The lock changed on another device while this was being edited: the
          // text went into a new locked note instead (never saved as plain text).
          store.notify(
            `This note was ${wasLocked ? 'unlocked' : 'locked'} on another device, so your changes were saved in a new locked note: “${m.title}”.`,
          )
          if (doc?.id === id) void store.selectNote(m.id)
          return
        }
        if (before !== m.title) titleSaved(id, before, m.title)
        // (A save binds a locked note's text to it: no notice about another note any more.)
        if (doc?.id === id) doc = { ...doc, ...m, body: text, warning: undefined }
      } catch (e) {
        dirty = true
        store.showError(`Couldn't save: ${e}`)
      }
    })
    return saving
  }

  /** A picture or file copied from a locked note into a plain one gets a plain copy
   *  of its own, so its key never ends up in plain text. */
  async function unlockedCopies(id: string, body: string): Promise<string> {
    const hrefs = lockedFileHrefs(body)
    if (!hrefs.length) return body
    const map = new Map<string, string>()
    for (const href of hrefs) {
      // Without the session the key is dropped: a missing picture, never a readable key.
      map.set(href, await api.unlockedFileCopy(id, href).catch(() => href.replace(/#k=.*$/, '')))
    }
    if (doc?.id !== id || !editor) return body
    editor.relinkFiles(map)
    const next = editor.getMarkdown()
    lastSaved = next
    return next
  }

  store.flushEditor = flush

  onDestroy(() => {
    void flush()
    destroyEditor()
    if (store.flushEditor === flush) store.flushEditor = null
  })

  // Another program (or sync) changed the open note: reload it if we have no unsaved edits.
  $effect(() => {
    const ext = store.externalChanges
    untrack(() => reloadIfChanged(ext.ids))
  })

  function reloadIfChanged(ids: Set<string>) {
    if (!doc || !editor || !ids.has(doc.id) || dirty) return
    const id = doc.id
    const locked = !!store.notes.get(id)?.locked
    // Locked or unlocked meanwhile: open it afresh (the unlock screen if needed).
    if (locked !== loadedLocked) return void reopen(id)
    void (locked ? api.readLockedNote(id) : api.readNote(id))
      .then((d) => {
        if (doc?.id !== id || !editor || dirty || locked !== loadedLocked) return
        if (d.body !== lastSaved) {
          editor.setMarkdown(d.body)
          lastSaved = d.body
          refreshBoard()
        }
        doc = d
      })
      .catch(() => {})
  }

  /** Opens the note again from scratch (after it was locked or unlocked). */
  async function reopen(id: string) {
    if (doc?.id !== id) return
    await flush()
    if (doc?.id !== id) return
    destroyEditor()
    doc = null
    await load(id)
  }
  store.reopenNote = (id) => void reopen(id)

  // Math on/off.
  $effect(() => {
    editor?.setMathEnabled(mathOn)
  })

  // [[Links]]: suggestions while typing, dimmed links to missing notes, and
  // "Linked from" under the note. Renaming a note updates links to it.
  function suggestNotes(query: string): { title: string; folder: string }[] {
    const f = fold(query.trim())
    const out: { title: string; folder: string; updated: number; starts: boolean }[] = []
    for (const m of store.notes.values()) {
      if (m.deleted != null || !m.title || m.id === doc?.id) continue
      const t = fold(m.title)
      if (f && !t.includes(f)) continue
      out.push({ title: m.title, folder: m.folder, updated: m.updated, starts: t.startsWith(f) })
    }
    out.sort((a, b) => Number(b.starts) - Number(a.starts) || b.updated - a.updated)
    return out.slice(0, 8).map(({ title, folder }) => ({ title, folder }))
  }

  $effect(() => {
    void store.linkKeys
    untrack(() => editor?.refreshLinks())
  })

  let backlinks = $state.raw<Backlink[]>([])
  async function loadBacklinks(id: string | null) {
    if (!id) {
      backlinks = []
      return
    }
    const list = await api.backlinks(id).catch(() => [] as Backlink[])
    if (doc?.id === id) backlinks = list
  }
  $effect(() => {
    const id = doc?.id ?? null
    void store.externalChanges
    void store.notes
    untrack(() => void loadBacklinks(id))
  })

  // Title changes: once the title has stayed the same for a moment, update [[links]] in other notes.
  let renameFrom: { id: string; title: string } | null = null
  let renameTimer: ReturnType<typeof setTimeout> | undefined
  function titleSaved(id: string, before: string, after: string) {
    if (!renameFrom || renameFrom.id !== id) renameFrom = { id, title: before }
    clearTimeout(renameTimer)
    renameTimer = setTimeout(() => void applyRename(), 2500)
    void after
  }
  async function applyRename() {
    clearTimeout(renameTimer)
    const r = renameFrom
    renameFrom = null
    if (!r) return
    const now = store.notes.get(r.id)?.title ?? ''
    if (!r.title || !now || r.title === now) return
    try {
      const changed = await api.renameLinks(r.title, now)
      changed.forEach((m) => store.upsert(m))
      if (changed.length) {
        store.externalChanges = { ids: new Set(changed.map((m) => m.id)), seq: store.externalChanges.seq + 1 }
        store.notify(`Updated links in ${changed.length} note${changed.length === 1 ? '' : 's'}`)
      }
    } catch (e) {
      store.showError(e)
    }
  }

  // Slash commands (date formats, snippets) and Ctrl+A behaviour follow the settings.
  const slashOptions = $derived<SlashOptions>({
    dateFormat: store.settings?.dateFormat ?? 'D MMM YYYY',
    timeFormat: store.settings?.timeFormat ?? 'HH:mm',
    weekStartsOn: store.settings?.weekStartsOn ?? 1,
    snippets: $state.snapshot(store.settings?.snippets ?? []),
    smartDates: store.settings?.smartDates ?? true,
  })
  const selectAllMode = $derived(store.settings?.selectAll ?? 'progressive')
  const linkTitlesOn = $derived(store.settings?.linkTitles ?? true)
  $effect(() => {
    editor?.setSlashOptions(slashOptions)
  })
  $effect(() => {
    editor?.setSelectAllMode(selectAllMode)
  })
  $effect(() => {
    editor?.setLinkTitles(linkTitlesOn)
  })

  // Trash notes are read-only.
  $effect(() => {
    editor?.setEditable(!readOnly)
  })

  // ---- images & links -----------------------------------------------------------

  /** Pictures of locked notes, decrypted in memory: src -> blob: address. */
  let lockedPictures = new Map<string, Promise<string>>()

  function forgetPictures() {
    const old = lockedPictures
    lockedPictures = new Map()
    for (const p of old.values()) void p.then((url) => url && URL.revokeObjectURL(url), () => {})
  }

  function resolveImage(src: string): string | Promise<string> {
    if (!doc) return ''
    if (isLockedFileHref(src)) {
      const id = doc.id
      let url = lockedPictures.get(src)
      if (!url) {
        url = api.readAttachment(id, src).then((bytes) => {
          const type = imageType(bytes)
          return URL.createObjectURL(new Blob([bytes as BlobPart], type ? { type } : {}))
        })
        // A failed one is tried again next time (e.g. once sync brought the file).
        url.catch(() => lockedPictures.get(src) === url && lockedPictures.delete(src))
        lockedPictures.set(src, url)
      }
      return url
    }
    return imageUrl(src, doc.dir, rootPartsOf(doc.dir, doc.path), isTauri ? convertFileSrc : null)
  }

  async function onImageFile(file: File): Promise<string | null> {
    if (!doc) return null
    const ext = (file.name.split('.').pop() || file.type.split('/')[1] || 'png').toLowerCase()
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      return await api.saveAttachment(doc.id, bytes, ext)
    } catch (e) {
      store.showError(`Couldn't add the image: ${e}`)
      return null
    }
  }

  /** Web links open in the browser; CSV files in the CSV viewer; other files in the notes folder (attachments) in their app. */
  async function openLink(href: string, name?: string) {
    try {
      if (/^[a-z][a-z0-9+.-]*:/i.test(href)) await openExternal(href)
      else if (doc && (isCsvName(href) || (isLockedFileHref(href) && !!name && isCsvName(name))))
        store.csv = { noteId: doc.id, href, name }
      else if (doc) await call('open_attachment', { id: doc.id, href, name: name ?? null })
    } catch (e) {
      store.showError(e)
    }
  }

  /** A CSV/TSV file small enough for a table in the note: its rows; otherwise null (it gets attached). */
  async function csvAsTable(f: File): Promise<string[][] | null> {
    if (f.size > SYNC_BYTES) return null
    const { text } = decode(new Uint8Array(await f.arrayBuffer()))
    if (!text.trim() || looksBinary(text)) return null
    const table = tableForNote(text, detectDelimiter(text, f.name))
    if (table?.dropped) store.notify(`Left out ${table.dropped} empty columns.`)
    return table?.rows ?? null
  }

  /** "Import CSV…": a file that fits becomes a table in the note; a bigger one is attached and opened in the viewer. */
  function importCsv() {
    const input = document.createElement('input')
    input.type = 'file'
    // Android's picker would grey out CSV files that apps label with another type.
    if (store.info?.platform !== 'android') input.accept = '.csv,.tsv,.txt,text/csv,text/tab-separated-values'
    input.onchange = async () => {
      const f = input.files?.[0]
      const noteId = doc?.id
      if (!f || !noteId || !editor) return
      try {
        if (f.size > MAX_BYTES) throw new Error(tooBigMessage(f.size))
        const bytes = new Uint8Array(await f.arrayBuffer())
        if (bytes.length <= SYNC_BYTES) {
          const { text } = decode(bytes)
          if (!text.trim()) throw new Error('This file is empty.')
          if (looksBinary(text)) throw new Error("This doesn't look like a CSV file.")
          const table = tableForNote(text, detectDelimiter(text, f.name))
          if (table) {
            if (doc?.id === noteId) editor?.insertTableData(table.rows)
            if (table.dropped) store.notify(`Left out ${table.dropped} empty columns.`)
            return
          }
        }
        const ext = /\.tsv$/i.test(f.name) ? 'tsv' : 'csv'
        const src = await api.saveAttachment(noteId, bytes, ext)
        if (doc?.id !== noteId) return
        editor?.insertFileLink(f.name, src)
        store.csv = { noteId, href: src, name: f.name, bytes }
      } catch (e) {
        store.showError(`Couldn't import the file: ${e instanceof Error ? e.message : e}`)
      }
    }
    input.click()
  }
  store.importCsv = importCsv

  /** Right-click in a table: add or delete rows and columns. Elsewhere the usual menu (spelling, copy, paste). */
  function editorMenu(e: MouseEvent) {
    // Phones: a long press selects text; the table menu is on the toolbar's table button.
    if (!editor || readOnly || store.info?.platform === 'android') return
    if (!editor.selectCellAt(e.clientX, e.clientY)) return
    e.preventDefault()
    store.menu = { x: e.clientX, y: e.clientY, items: tableMenuItems(editor) }
  }

  /** Attach any file (PDF, document, …) to the open note. */
  async function pickFile() {
    const input = document.createElement('input')
    input.type = 'file'
    input.onchange = async () => {
      const f = input.files?.[0]
      if (!f) return
      // A small CSV file goes in as a table, like "Import CSV…".
      const rows = isCsvName(f.name) ? await csvAsTable(f).catch(() => null) : null
      if (rows) {
        editor?.insertTableData(rows)
        return
      }
      const src = await onImageFile(f)
      if (!src) return
      if (f.type.startsWith('image/')) editor?.insertImage(src)
      else editor?.insertFileLink(f.name, src)
    }
    input.click()
  }
  store.attachFile = pickFile

  async function pickImage() {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*'
    input.onchange = async () => {
      const f = input.files?.[0]
      if (!f) return
      const src = await onImageFile(f)
      if (src) editor?.insertImage(src)
    }
    input.click()
  }

  async function addLink() {
    if (!editor) return
    const url = await store.ask({
      title: active?.link ? 'Edit Link' : 'Add Link',
      input: '',
      placeholder: 'https://example.com',
      confirm: active?.link ? 'Save' : 'Add',
    })
    if (url === null) return
    const trimmed = url.trim()
    editor.setLink(trimmed ? (/^[a-z]+:/i.test(trimmed) ? trimmed : `https://${trimmed}`) : null)
    editor.focus()
  }

  // ---- formulas, diagrams & sketches -------------------------------------------

  // Formulas and diagrams are drawn by the optional add-ons (Settings → Add-ons).
  const visuals = createVisualHost({
    status: () => store.addons,
    openAddons: () => store.openSettings('addons'),
  })
  const stopVisuals = onRenderersChanged(() => editor?.refreshVisuals())
  onDestroy(stopVisuals)
  // Draw again when an add-on is installed or removed, or the theme changes.
  const addonsKey = $derived((store.addons ?? []).map((a) => `${a.id}:${a.installed}`).join(','))
  $effect(() => {
    void addonsKey
    void store.settings?.theme
    untrack(() => {
      retryAddons()
      // The theme is applied to the page right after the setting changes.
      requestAnimationFrame(() => editor?.refreshVisuals())
    })
  })

  /** The drawing editor: a new sketch (src null) or one being changed. Loaded the first time it's used. */
  let sketch = $state<{ initial: Sketch | null; src: string | null; noteId: string } | null>(null)
  let SketchEditor = $state.raw<typeof import('./SketchEditor.svelte').default | null>(null)

  async function openSketch(initial: Sketch | null, src: string | null = null) {
    if (!doc || readOnly) return
    const noteId = doc.id
    try {
      SketchEditor ??= (await import('./SketchEditor.svelte')).default
    } catch (e) {
      store.showError(`Couldn't open the drawing editor: ${e}`)
      return
    }
    if (doc?.id === noteId) sketch = { initial, src, noteId }
  }

  async function editSketch(src: string) {
    if (!doc) return
    try {
      const { dataUrlText, svgToSketch } = await import('../sketch')
      const text = dataUrlText(src) ?? new TextDecoder().decode(await api.readAttachment(doc.id, src))
      const initial = svgToSketch(text)
      if (!initial) {
        store.showError('This picture wasn’t drawn in Notter, so it can’t be edited here.')
        return
      }
      await openSketch(initial, src)
    } catch (e) {
      store.showError(`Couldn't open the sketch: ${e instanceof Error ? e.message : e}`)
    }
  }

  /** Saves the drawing as a new SVG file (attachments never change once saved) and puts it in the note. */
  async function saveSketch(svg: string) {
    const s = sketch
    if (!s) return
    const src = await api.saveAttachment(s.noteId, new TextEncoder().encode(svg), 'svg')
    sketch = null
    if (doc?.id !== s.noteId || !editor) return
    if (!s.src || !editor.replaceImage(s.src, src)) editor.insertImage(src, 'Sketch')
  }

  // ---- find in note & search highlighting ----------------------------------------------

  function applyHighlight() {
    if (!editor) return
    if (store.findOpen && findQuery) findCount = editor.setHighlight(findQuery).count
    else if (!store.findOpen && store.searchText.trim()) editor.setHighlight(store.searchText)
    else editor.clearHighlight()
  }

  $effect(() => {
    void store.searchText
    void store.findOpen
    void findQuery
    applyHighlight()
    if (store.findOpen) void tick().then(() => findInput?.focus())
  })

  // Replace: only in notes that can be edited. Closing the find bar hides it.
  const canReplace = $derived(!!editor && !readOnly)
  const showReplace = $derived(store.replaceOpen && canReplace)
  $effect(() => {
    if (!store.findOpen) store.replaceOpen = false
  })
  // Opened for something already in the find field (Ctrl+H): type the replacement.
  $effect(() => {
    if (store.findOpen && store.replaceOpen && untrack(() => findQuery)) void tick().then(() => replaceInput?.focus())
  })
  // A new search shows its count again instead of "Replaced …".
  $effect(() => {
    void findQuery
    untrack(() => showReplaceNote(null))
  })

  function findKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && e.altKey && canSelectAll) {
      // Alt+Enter: every match gets a cursor (type to change them all).
      e.preventDefault()
      selectAllFound()
    } else if (e.key === 'Enter') {
      e.preventDefault()
      if (e.shiftKey) editor?.findPrev()
      else editor?.findNext()
    } else if (e.key === 'Escape') {
      closeFind()
    }
  }

  function closeFind() {
    store.findOpen = false
    findQuery = ''
    findCount = 0
    editor?.focus()
  }

  function replaceKey(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault()
      replaceOne()
    } else if (e.key === 'Escape') {
      closeFind()
    }
  }

  /** The current match, then on to the next one. */
  function replaceOne() {
    if (!editor || !canReplace || !findQuery) return
    const r = editor.replace(replaceText)
    findCount = r.count
    showReplaceNote(r.replaced ? null : 'Replaced 0')
  }

  function replaceAll() {
    if (!editor || !canReplace || !findQuery) return
    const r = editor.replaceAll(replaceText)
    findCount = r.count
    showReplaceNote(`Replaced ${r.replaced}`)
  }

  // Select All: a cursor at every match (computers only: it needs a keyboard).
  const canSelectAll = $derived(canReplace && !!store.info && store.info.platform !== 'android' && store.info.platform !== 'ios')
  function selectAllFound() {
    if (!editor || !canSelectAll || !findQuery) return
    const n = editor.selectAllFound()
    if (!n) return
    // Close the bar but keep the selection; the note has the focus to type.
    store.findOpen = false
    findQuery = ''
    findCount = 0
    void tick().then(() => editor?.focus())
  }

  function showReplaceNote(text: string | null) {
    clearTimeout(replaceNoteTimer)
    replaceNote = text
    if (text) replaceNoteTimer = setTimeout(() => (replaceNote = null), 2500)
  }
  onDestroy(() => clearTimeout(replaceNoteTimer))

  // ---- note actions -------------------------------------------------------------------

  function moreMenu(e: MouseEvent) {
    if (!meta) return
    const id = meta.id
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const x = r.right - 220
    const y = r.bottom + 4
    const items: MenuItem[] = readOnly
      ? [
          { label: 'Restore', icon: 'restore', action: () => void store.restoreNote(id) },
          { label: 'Version History…', icon: 'history', action: () => { store.history = { kind: 'note', id } } },
          { label: 'Delete Permanently', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
        ]
      : [
          { label: meta.pinned ? 'Unpin Note' : 'Pin Note', icon: meta.pinned ? 'unpin' : 'pin', action: () => void store.togglePin(id) },
          { label: 'Move to…', icon: 'move', action: () => (store.moveTarget = id) },
          { label: 'Duplicate', icon: 'copy', action: () => void store.duplicateNote(id) },
          ...(canOpenWindows
            ? [
                ...(store.solo ? [] : [{ label: 'Open in New Window', icon: 'window', action: () => void openInWindow(id, false) }]),
                { label: 'Open Side by Side', icon: 'side-by-side', action: () => void openInWindow(id, true) },
              ]
            : []),
          {
            label: selectedMarkdown(id) ? 'Copy Selection as Markdown' : 'Copy as Markdown',
            icon: 'clipboard',
            disabled: meta.locked && !editor,
            action: () => void copyAsMarkdown(id),
          },
          { label: 'Share…', icon: 'share', disabled: meta.locked && !editor, action: () => shareMenu(id, x, y) },
          meta.locked
            ? { label: 'Remove Lock', icon: 'unlock', action: () => void store.removeLock(id) }
            : { label: 'Lock Note', icon: 'lock', action: () => void store.lockNote(id) },
          store.isArchived(meta)
            ? { label: 'Move Out of Archive', icon: 'restore', action: () => void store.unarchiveNote(id) }
            : { label: 'Archive', icon: 'download', action: () => void store.archiveNote(id) },
          {
            label: leadingEmoji(meta.title) ? 'Change Icon…' : 'Icon…',
            icon: 'star',
            disabled: !editor || readOnly,
            action: () =>
              editor && canHaveIcon(editor.getMarkdown())
                ? (iconFor = id)
                : store.notify('A note that starts with a code block or a table can’t have an icon.'),
          },
          { label: 'Find in Note', icon: 'find', action: () => (store.findOpen = true) },
          { label: 'Focus Mode', icon: 'eye', action: () => (store.focus = true) },
          { label: 'Word Count', icon: 'text', disabled: !editor, action: () => store.showWordCount() },
          ...(meta.deleted == null && !readOnly
            ? [{ label: boardOn ? 'Show as Note' : 'Show as Board', icon: boardOn ? 'list' : 'table', disabled: !editor, action: () => toggleBoard(id) }]
            : []),
          // Only with the caret in a checklist (also how phones get them).
          ...(editor ? checklistMenuItems(editor) : []),
          { label: 'Version History…', icon: 'history', action: () => { store.history = { kind: 'note', id } } },
          { label: 'Attach File…', icon: 'attach', disabled: !editor, action: () => void pickFile() },
          { label: 'Add Sketch…', icon: 'sketch', disabled: !editor, action: () => void openSketch(null) },
          ...(store.narrow && editor
            ? [{ label: 'Outline', icon: 'outline', action: () => outlineMenu(x, y) }]
            : []),
          {
            label: meta.math === false ? 'Turn Math On for This Note' : 'Turn Math Off for This Note',
            icon: 'calc',
            disabled: !store.settings?.mathEnabled,
            action: () => void store.setNoteMath(id, meta.math === false ? null : false),
          },
          // Phones: the command list (Ctrl+/ on a computer).
          ...(canOpenWindows ? [] : [{ label: 'All Commands…', icon: 'command', action: () => (store.paletteOpen = true) }]),
          ...(store.info?.canChooseFolder
            ? [
                {
                  label: 'Show in File Manager',
                  icon: 'folder-open',
                  action: () => void flush().then(() => api.showNotesFolder(id).catch((err) => store.showError(err))),
                },
              ]
            : []),
          { label: 'Delete Note', icon: 'trash', danger: true, action: () => void store.deleteNote(id) },
        ]
    store.menu = { x, y, items }
    // Android: selected text keeps the system's Copy / Share bar on screen, over
    // this menu. Letting go of the page's selection hides it; the note still knows
    // what was selected ("Copy Selection as Markdown", Word Count).
    if (store.info?.platform === 'android' && editor && !window.getSelection()?.isCollapsed) window.getSelection()?.removeAllRanges()
  }

  /** Notes open in their own window on computers (phones show one screen at a time). */
  const canOpenWindows = $derived(!!store.info && store.info.platform !== 'android' && store.info.platform !== 'ios')

  async function openInWindow(id: string, side: boolean) {
    await flush()
    try {
      await openNoteWindow(id, store.notes.get(id)?.title ?? '', side)
    } catch (e) {
      store.showError(e)
    }
  }

  /** Phones: the outline as a menu of headings (with the dividers between them as lines). */
  function outlineMenu(x: number, y: number) {
    const ed = editor
    if (!ed) return
    const items = ed.outline()
    store.menu = {
      x,
      y,
      items: items.length
        ? items.map((h) =>
            h.level === 0
              ? { label: '', separator: true, action: () => {} }
              : { label: `${'\u2003'.repeat(h.level - 1)}${h.text}`, action: () => ed.goToHeading(h.pos) },
          )
        : [{ label: 'No headings in this note', disabled: true, action: () => {} }],
    }
  }

  // Folder path above the note ("Notes › Work › Meetings"); each part opens that folder.
  const crumbs = $derived.by(() => {
    if (!meta) return []
    if (meta.deleted != null) return [{ label: 'Recently Deleted', go: () => store.selectView({ kind: 'trash' }) }]
    const out = [{ label: 'Notes', go: () => store.selectView({ kind: 'all' }) }]
    const parts = meta.folder ? meta.folder.split('/') : []
    parts.forEach((name, i) => {
      const path = parts.slice(0, i + 1).join('/')
      out.push({ label: name, go: () => store.selectView({ kind: 'folder', path }) })
    })
    return out
  })
</script>

<section class="editor-pane" aria-label="Note">
  {#if store.focus}
    <button class="leave-focus" onclick={() => (store.focus = false)} title="Leave focus mode{store.narrow ? '' : ' (F11)'}">
      <Icon name="eye-off" size={15} /> Leave Focus
    </button>
  {/if}
  <header class="bar" class:hidden={store.focus}>
    {#if store.solo}
      <!-- A note in its own window: there's no note list here. -->
    {:else if store.narrow}
      <button
        class="icon-btn back"
        onclick={() => void store.backToList()}
        aria-label="Back to notes"
      >
        <Icon name="chevron-left" size={22} /><span>Notes</span>
      </button>
    {:else}
      <button
        class="icon-btn"
        class:active={!store.settings?.listCollapsed}
        onclick={() => store.updateSettings({ listCollapsed: !store.settings?.listCollapsed })}
        aria-label={store.settings?.listCollapsed ? 'Show note list' : 'Hide note list'}
        title={store.settings?.listCollapsed ? 'Show note list' : 'Hide note list'}
      >
        <Icon name="list" />
      </button>
    {/if}

    {#if !store.narrow && meta}
      <button
        class="icon-btn"
        class:active={store.settings?.outlineVisible}
        onclick={() => store.updateSettings({ outlineVisible: !store.settings?.outlineVisible })}
        aria-label={store.settings?.outlineVisible ? 'Hide outline' : 'Show outline'}
        aria-pressed={!!store.settings?.outlineVisible}
        title="Outline ({store.info?.platform === 'macos' ? '⌘⇧O' : 'Ctrl+Shift+O'})"
      >
        <Icon name="outline" />
      </button>
    {/if}

    {#if meta && !readOnly && !store.narrow && lockedId !== meta.id}
      <Toolbar {editor} {active} onlink={addLink} onimage={pickImage} onfile={() => void pickFile()} onsketch={() => void openSketch(null)} compact={false} />
    {:else}
      <div class="spacer"></div>
    {/if}

    {#if store.settings?.listCollapsed && !store.narrow && !store.solo}
      <button class="icon-btn" onclick={() => store.newNote()} aria-label="New note" title="New note"><Icon name="compose" /></button>
    {/if}
    {#if meta?.locked && editor}
      <button class="icon-btn" onclick={() => store.lockNow()} aria-label="Lock now" title="Lock now (closes all locked notes)"><Icon name="unlock" /></button>
    {/if}
    {#if meta}
      <button class="icon-btn" onclick={moreMenu} aria-label="More actions" title="More"><Icon name="more" size={20} stroke={2.4} /></button>
    {/if}
  </header>

  {#if store.findOpen && meta}
    <div class="find" class:replaceable={canReplace} role="search">
      <div class="find-row">
        {#if canReplace}
          <!-- Shows or hides the Replace row. -->
          <button
            class="icon-btn small"
            onclick={() => (store.replaceOpen = !store.replaceOpen)}
            aria-label={showReplace ? 'Hide replace' : 'Show replace'}
            aria-expanded={showReplace}
            title="Replace ({store.info?.platform === 'macos' ? '⌘⌥F' : 'Ctrl+H'})"
          >
            <Icon name={showReplace ? 'chevron-down' : 'chevron-right'} size={15} />
          </button>
        {:else}
          <Icon name="search" size={15} />
        {/if}
        <input
          bind:this={findInput}
          bind:value={findQuery}
          onkeydown={findKey}
          placeholder="Find in note"
          aria-label="Find in note"
          spellcheck="false"
        />
        <span class="find-count" role="status">{replaceNote ?? (findQuery ? `${findCount} found` : '')}</span>
        <button class="icon-btn small" onclick={() => editor?.findPrev()} aria-label="Previous match" disabled={!findCount}><Icon name="arrow-up" size={15} /></button>
        <button class="icon-btn small" onclick={() => editor?.findNext()} aria-label="Next match" disabled={!findCount}><Icon name="arrow-down" size={15} /></button>
        <button class="link-btn" onclick={closeFind}>Done</button>
      </div>
      {#if showReplace}
        <div class="find-row replace-row">
          <input
            bind:this={replaceInput}
            bind:value={replaceText}
            onkeydown={replaceKey}
            placeholder="Replace with"
            aria-label="Replace with"
            spellcheck="false"
          />
          <span class="replace-actions">
            <button class="link-btn" onclick={replaceOne} disabled={!findCount}>Replace</button>
            <button class="link-btn" onclick={replaceAll} disabled={!findCount}>Replace All</button>
            {#if canSelectAll}
              <button
                class="link-btn"
                onclick={selectAllFound}
                disabled={!findCount}
                title="Put a cursor at every match, then type to change them all (Alt+Enter)">Select All</button
              >
            {/if}
          </span>
        </div>
      {/if}
    </div>
  {/if}

  {#if readOnly && meta}
    <div class="banner">
      <span>This note is in Recently Deleted.</span>
      <button class="primary small" onclick={() => store.restoreNote(meta.id)}>Restore</button>
    </div>
  {/if}

  <div class="editor-body" class:outline-left={outlineLeft}>
  {#if showOutline && lockedId !== meta?.id}<Outline {editor} {scroller} />{/if}
  <div class="scroller" bind:this={scroller}>
    {#if meta && store.focus}
      <div class="focus-space" aria-hidden="true"></div>
    {:else if meta}
      <div class="date">
        {#if store.settings?.showNotePath ?? true}
          <nav class="crumbs" aria-label="Folder">
            <span class="crumb-icon" style:color={meta.folder && meta.deleted == null ? store.folderColor(meta.folder) : null}>
              <Icon name={meta.deleted != null ? 'trash' : 'folder'} size={13} stroke={1.9} />
            </span>
            {#each crumbs as c, i (i)}
              {#if i > 0}<span class="sep" aria-hidden="true">›</span>{/if}
              {#if store.solo}<span class="crumb">{c.label}</span>{:else}<button class="crumb" onclick={c.go}>{c.label}</button>{/if}
            {/each}
          </nav>
          <span class="dot" aria-hidden="true">·</span>
        {/if}
        <span>{longDate(meta.updated)}</span>
      </div>
    {:else}
      <div class="empty">
        {#if store.orderedIds.length}Select a note{:else}{''}{/if}
      </div>
    {/if}
    {#if meta && lockedId === meta.id}
      <form class="lock-screen" onsubmit={unlock}>
        <div class="lock-badge"><Icon name="lock" size={26} /></div>
        <h2>This note is locked</h2>
        <p>Enter the password for locked notes to view it.</p>
        <input bind:this={unlockInput} type="password" bind:value={unlockPw} placeholder="Password" aria-label="Password" autocomplete="current-password" />
        {#if unlockErr}<p class="lock-err" role="alert">{unlockErr}</p>{/if}
        <button type="submit" class="primary" disabled={!unlockPw || unlockBusy}>{unlockBusy ? 'Unlocking…' : 'Unlock'}</button>
        {#if fingerprint}
          <button type="button" class="secondary" disabled={unlockBusy} onclick={() => meta && void unlockWithFingerprint(meta.id)}>Use Fingerprint</button>
        {/if}
        {#if store.lockStatus?.hint}
          {#if showHint}<p class="lock-hint">Hint: {store.lockStatus.hint}</p>
          {:else}<button type="button" class="link-btn" onclick={() => (showHint = true)}>Show hint</button>{/if}
        {/if}
      </form>
    {/if}
    {#if meta && doc?.warning && doc.id === meta.id && lockedId !== meta.id}
      <p class="lock-warning" role="note"><Icon name="lock" size={14} /> {doc.warning}</p>
    {/if}
    {#if boardOn && editor && meta && lockedId !== meta.id && !readOnly}
      <BoardView markdown={boardMd} onchange={(md) => editor?.replaceMarkdown(md)} onexit={() => toggleBoard(meta.id)} />
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="host" class:hidden={!meta || lockedId === meta.id || (boardOn && !readOnly)} bind:this={host} oncontextmenu={editorMenu}></div>
    {#if meta && backlinks.length && lockedId !== meta.id && !(boardOn && !readOnly) && !store.focus}
      <section class="backlinks" aria-label="Linked from">
        <h3><Icon name="link" size={14} /> Linked from {backlinks.length} note{backlinks.length === 1 ? '' : 's'}</h3>
        {#each backlinks as b (b.id)}
          <button class="backlink" onclick={() => store.selectNote(b.id)}>
            <span class="bl-title">{b.title || 'New Note'}{#if b.folder}<span class="bl-folder"> · {b.folder.split('/').join(' › ')}</span>{/if}</span>
            {#if b.snippet}<span class="bl-snippet">{b.snippet}</span>{/if}
          </button>
        {/each}
      </section>
    {/if}
  </div>
  </div>

  {#if iconFor && meta && iconFor === meta.id}
    <IconPicker current={leadingEmoji(meta.title)} onpick={setIcon} onclose={() => (iconFor = null)} />
  {/if}

  {#if sketch && SketchEditor}
    <SketchEditor
      initial={sketch.initial}
      fullscreen={store.narrow}
      onsave={saveSketch}
      oncancel={() => {
        sketch = null
        editor?.focus()
      }}
    />
  {/if}

  {#if meta && !readOnly && store.narrow && lockedId !== meta.id && !boardOn && !store.focus}
    <!-- On phones the formatting bar sits at the bottom, just above the keyboard. -->
    <div class="bottom-bar">
      <Toolbar {editor} {active} onlink={addLink} onimage={pickImage} onfile={() => void pickFile()} onsketch={() => void openSketch(null)} compact={true} />
    </div>
  {/if}
</section>

<style>
  .editor-pane {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--editor-bg);
    min-width: 0;
  }

  .bar.hidden {
    display: none;
  }
  .focus-space {
    height: 9vh;
  }
  .leave-focus {
    position: absolute;
    top: 10px;
    right: 14px;
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text-muted);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
    opacity: 0.35;
    transition: opacity 150ms ease;
  }
  .leave-focus:hover,
  .leave-focus:focus-visible {
    opacity: 1;
    background: var(--hover, rgba(127, 127, 127, 0.1));
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 10px 10px 6px;
    min-height: 52px;
  }

  .back {
    width: auto;
    padding: 0 6px 0 0;
    gap: 0;
    color: var(--accent);
    font-size: 0.95rem;
  }

  .spacer {
    flex: 1;
  }

  .find {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0 16px 6px;
    padding: 4px 6px 4px 10px;
    border-radius: 9px;
    background: var(--field);
    color: var(--text-muted);
    animation: drop 140ms ease-out;
  }

  .find.replaceable {
    padding-left: 4px;
  }

  .find-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  /* The replace field lines up with the find field; in a narrow window the
     buttons go under it. */
  .replace-row {
    flex-wrap: wrap;
    padding-left: 30px;
  }

  .find .replace-row input {
    flex: 1 1 120px;
  }

  .replace-actions {
    display: flex;
    gap: 6px;
    margin-left: auto;
  }

  .replace-row .link-btn {
    padding: 5px 2px;
    font-size: 0.85rem;
    white-space: nowrap;
  }

  .replace-row .link-btn:disabled {
    color: var(--text-muted);
  }

  .find input {
    flex: 1;
    min-width: 0;
    border: 0;
    height: 26px;
    padding: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    outline: none;
    box-shadow: none;
  }

  .find-count {
    font-size: 0.8rem;
    white-space: nowrap;
  }

  .banner {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
    margin: 0 16px 6px;
    padding: 8px 12px;
    border-radius: 10px;
    background: var(--accent-soft);
    font-size: 0.88rem;
  }

  .editor-body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: row-reverse;
  }

  .editor-body.outline-left {
    flex-direction: row;
  }

  .editor-body :global(.outline-panel) {
    border-left: 1px solid var(--border);
  }

  .editor-body.outline-left :global(.outline-panel) {
    border-left: 0;
    border-right: 1px solid var(--border);
  }

  .scroller {
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: 40vh;
  }

  .date {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 2px 6px;
    color: var(--text-muted);
    font-size: 0.78rem;
    padding: 4px 16px 2px;
  }

  .crumbs {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
  }

  .crumb-icon {
    display: inline-flex;
    color: var(--accent);
    margin-right: 2px;
  }

  .crumb {
    padding: 1px 3px;
    border: 0;
    border-radius: 5px;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  .crumb:hover {
    background: var(--hover);
    color: var(--text);
  }

  .sep {
    opacity: 0.7;
  }

  .empty {
    height: 60%;
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }

  .host.hidden {
    display: none;
  }

  .backlinks {
    max-width: var(--note-width, 720px);
    margin: -36vh auto 0;
    padding: 0 32px 40px;
    position: relative;
  }

  .backlinks h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 0 6px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
    font-size: 0.78rem;
    font-weight: 700;
    letter-spacing: 0.03em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .backlink {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    padding: 7px 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .backlink:hover {
    background: var(--hover);
  }

  .bl-title {
    font-size: 0.9rem;
    font-weight: 600;
  }

  .bl-folder,
  .bl-snippet {
    font-size: 0.8rem;
    font-weight: 400;
    color: var(--text-muted);
  }

  .bl-snippet {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .lock-screen {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    max-width: 300px;
    margin: 12vh auto 0;
    text-align: center;
  }

  .lock-screen h2 {
    margin: 4px 0 0;
    font-size: 1.15rem;
  }

  .lock-screen p {
    margin: 0;
    color: var(--text-muted);
    font-size: 0.88rem;
  }

  .lock-screen input {
    width: 100%;
    text-align: center;
  }

  .lock-screen .primary {
    width: 100%;
  }

  .lock-badge {
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
  }

  .lock-err {
    color: var(--danger) !important;
  }

  .lock-hint {
    font-style: italic;
  }

  .lock-warning {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 0 0 12px;
    padding: 8px 12px;
    border-radius: 8px;
    background: var(--accent-soft);
    font-size: 0.85rem;
    line-height: 1.45;
  }

  .bottom-bar {
    display: flex;
    padding: 4px 6px calc(4px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    border-top: 1px solid var(--border);
    background: var(--editor-bg);
  }

  @keyframes drop {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
</style>
