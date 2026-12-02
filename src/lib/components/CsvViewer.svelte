<script lang="ts">
  // The CSV viewer: a spreadsheet-like panel for a CSV/TSV file linked from a
  // note. Only the rows and columns on screen are drawn, so files with hundreds
  // of thousands of rows scroll smoothly; big files are counted, sorted and
  // filtered off the UI thread (csvSource.ts).
  import { tick, untrack } from 'svelte'
  import { api, call } from '../api'
  import { MAX_BYTES, NOTE_TABLE, SYNC_BYTES, fileNameOf, fitsInNote, numericColumns, tooBigMessage, usedColumns, type SortBy } from '../csv'
  import { CsvSource } from '../csvSource'
  import { store, type CsvRequest } from '../store.svelte'
  import Icon from './Icon.svelte'

  const ROW_H = 28
  const HEAD_H = 34
  const OVERSCAN = 10
  /** Browsers can't make an element much taller than this; past it, scrolling is scaled. */
  const MAX_H = 15_000_000

  const req = $derived(store.csv)
  const name = $derived(req ? (req.name ?? fileNameOf(req.href)) : '')
  let src = $state.raw<CsvSource | null>(null)
  let error = $state<string | null>(null)
  let loading = $state(false)
  /** Bumped when a big file's full row count arrives (CsvSource itself isn't reactive). */
  let indexed = $state(0)
  let sort = $state.raw<SortBy | null>(null)
  let filter = $state('')
  /** Data rows shown, in order; null = all, in file order. */
  let view = $state.raw<Uint32Array | null>(null)
  /** The filter `view` was made with (the box may be ahead of it while typing). */
  let shownFilter = $state('')
  let busy = $state(false)
  let grid: HTMLDivElement | undefined = $state()
  let filterInput: HTMLInputElement | undefined = $state()
  let scrollTop = $state(0)
  let scrollLeft = $state(0)
  let viewH = $state(400)
  let viewW = $state(800)

  // ---- opening ---------------------------------------------------------------

  let openSeq = 0
  $effect(() => {
    const r = req
    untrack(() => void open(r))
  })

  async function open(r: CsvRequest | null) {
    const seq = ++openSeq
    src?.close()
    src = null
    error = null
    sort = null
    filter = shownFilter = ''
    view = null
    scrollTop = scrollLeft = 0
    if (!r) return
    loading = true
    try {
      const bytes = r.bytes ?? (await api.readAttachment(r.noteId, r.href))
      if (seq !== openSeq) return
      if (bytes.length > MAX_BYTES) throw new Error(tooBigMessage(bytes.length))
      // Decoding a big file takes a moment: let "Opening…" show first.
      if (bytes.length > SYNC_BYTES) await new Promise((done) => requestAnimationFrame(() => setTimeout(done)))
      if (seq !== openSeq) return
      const s: CsvSource = new CsvSource(bytes, r.name ?? fileNameOf(r.href), () => {
        if (src === s) indexed++
      })
      src = s
      // Keys go to the viewer, not the note behind it; phones get no keyboard popping up.
      void tick().then(() => (store.narrow ? grid : filterInput)?.focus({ preventScroll: true }))
    } catch (e) {
      if (seq === openSeq) error = e instanceof Error ? e.message : String(e)
    } finally {
      if (seq === openSeq) loading = false
    }
  }

  function close() {
    store.csv = null
  }

  // ---- sorting & filtering ------------------------------------------------------

  let viewSeq = 0
  let filterTimer: ReturnType<typeof setTimeout> | undefined

  async function refresh() {
    const s = src
    if (!s) return
    const seq = ++viewSeq
    const f = filter
    busy = true
    try {
      const rows = await s.view(sort, f)
      if (seq !== viewSeq || s !== src) return
      view = rows
      shownFilter = f
      scrollTop = 0
      if (grid) grid.scrollTop = 0
    } catch (e) {
      if (seq === viewSeq) error = e instanceof Error ? e.message : String(e)
    } finally {
      if (seq === viewSeq) busy = false
    }
  }

  /** Click on a column header: ascending, descending, then back to the file's order. */
  function sortBy(col: number) {
    sort = sort?.col !== col ? { col, desc: false } : !sort.desc ? { col, desc: true } : null
    void refresh()
  }

  function onFilter() {
    clearTimeout(filterTimer)
    filterTimer = setTimeout(() => void refresh(), src && !src.complete ? 250 : 120)
  }

  function clearFilter() {
    filter = ''
    onFilter()
    filterInput?.focus()
  }

  // ---- layout ---------------------------------------------------------------------

  const fmt = (n: number) => n.toLocaleString()
  const plural = (n: number, word: string) => `${fmt(n)} ${word}${n === 1 ? '' : 's'}`

  /** Headers, column widths (from the first rows) and which columns hold numbers. */
  const cols = $derived.by(() => {
    void indexed
    if (!src) return null
    const n = src.cols
    const sample: string[][] = []
    for (let r = 1; r < Math.min(src.rows, 201); r++) sample.push(src.row(r))
    const head = src.row(0)
    const headers = Array.from({ length: n }, (_, c) => head[c]?.trim() || `Column ${c + 1}`)
    const numeric = numericColumns(sample, n, src.delimiter === ';')
    const lefts = new Float64Array(n + 1)
    const measure = textMeasurer()
    headers.forEach((h, c) => {
      // The longest text in the first rows (cut at 60 characters; the cell is at most 320px anyway).
      let longest = ''
      for (const row of sample) {
        const v = row[c] ?? ''
        if (v.length > longest.length) longest = firstLine(v).slice(0, 60)
      }
      // Header text is bold and has room for the sort arrow.
      const width = Math.max(measure(longest, false) + 20, measure(h.slice(0, 40), true) + 38)
      lefts[c + 1] = lefts[c] + Math.round(Math.min(320, Math.max(56, width)))
    })
    return { n, headers, numeric, lefts }
  })

  const firstLine = (s: string) => {
    const nl = s.search(/[\r\n]/)
    return nl < 0 ? s : s.slice(0, nl)
  }

  /** Text width in the grid's font (0.85rem of the 15px root). */
  function textMeasurer(): (s: string, bold: boolean) => number {
    const ctx = document.createElement('canvas').getContext('2d')
    const family = getComputedStyle(document.documentElement).fontFamily
    return (s, bold) => {
      if (!ctx) return s.length * (bold ? 8 : 7.5)
      ctx.font = `${bold ? '600 ' : ''}12.75px ${family}`
      return ctx.measureText(s).width
    }
  }

  const total = $derived.by(() => {
    void indexed
    return src ? Math.max(0, src.rows - 1) : 0
  })
  const count = $derived(view ? view.length : total)
  const numW = $derived(Math.max(44, String(total).length * 8 + 20))

  const rowsLayout = $derived.by(() => {
    const full = count * ROW_H
    const bodyH = Math.min(full, MAX_H)
    const bodyView = Math.max(0, viewH - HEAD_H)
    const maxScroll = Math.max(0, HEAD_H + bodyH - viewH)
    const y = Math.min(Math.max(0, scrollTop), maxScroll)
    // Unscaled, the first row on screen is y / ROW_H; scaled, the same fraction of all rows.
    const top = full <= MAX_H ? y / ROW_H : maxScroll ? (y / maxScroll) * Math.max(0, count - bodyView / ROW_H) : 0
    const first = Math.max(0, Math.floor(top) - OVERSCAN)
    const last = Math.min(count, Math.ceil(top + bodyView / ROW_H) + OVERSCAN)
    return { bodyH, first, last, offset: y - (top - first) * ROW_H }
  })

  const colRange = $derived.by(() => {
    if (!cols) return { from: 0, to: 0 }
    const { lefts, n } = cols
    const x0 = Math.max(0, scrollLeft)
    const x1 = x0 + Math.max(0, viewW - numW)
    let from = 0
    while (from < n && lefts[from + 1] <= x0) from++
    let to = from
    while (to < n && lefts[to] < x1) to++
    return { from: Math.max(0, from - 1), to: Math.min(n, to + 1) }
  })

  const shownCols = $derived(Array.from({ length: colRange.to - colRange.from }, (_, k) => colRange.from + k))

  const shownRows = $derived.by(() => {
    void indexed
    const s = src
    if (!s) return []
    const out: { id: number; cells: string[] }[] = []
    for (let i = rowsLayout.first; i < rowsLayout.last; i++) {
      const id = view ? view[i] : i + 1
      out.push({ id, cells: s.row(id) })
    }
    return out
  })

  function onScroll() {
    if (!grid) return
    scrollTop = grid.scrollTop
    scrollLeft = grid.scrollLeft
  }

  // ---- header & footer --------------------------------------------------------

  const summary = $derived.by(() => {
    void indexed
    if (!src || !cols) return loading ? 'Opening…' : ''
    const columns = plural(cols.n, 'column')
    if (!src.complete) return `Counting rows… · ${columns}`
    const rows = view && shownFilter.trim() ? `${fmt(count)} of ${plural(total, 'row')}` : plural(total, 'row')
    return `${rows} · ${columns}${busy ? ' · Working…' : ''}`
  })

  const editorReady = $derived(
    !!req && !!store.activeEditor && store.selectedId === req.noteId && store.selected?.deleted == null,
  )
  /** The rows Insert as Table puts in the note (the ones shown), header first. */
  function rowsToInsert(s: CsvSource): string[][] {
    const rows = [s.row(0)]
    for (let i = 0; i < count; i++) rows.push(s.row(view ? view[i] : i + 1))
    return rows
  }

  /**
   * Whether the rows shown fit in a note as a table; a file that's too wide
   * leaves out its columns with nothing in them (`keep`: the columns kept).
   */
  const fit = $derived.by((): { ok: true; keep: number[] | null } | { ok: false; why: 'rows' | 'cols' | 'cells' } | null => {
    void indexed
    const s = src
    if (!s || !s.complete || !cols || busy) return null
    if (count > NOTE_TABLE.rows) return { ok: false, why: 'rows' }
    if (fitsInNote(count, cols.n)) return { ok: true, keep: null }
    const keep = usedColumns(rowsToInsert(s))
    const n = keep?.length ?? cols.n
    if (fitsInNote(count, n)) return { ok: true, keep }
    return { ok: false, why: n > NOTE_TABLE.cols ? 'cols' : 'cells' }
  })
  const canInsert = $derived(!!fit?.ok && editorReady)
  const hint = $derived.by(() => {
    if (!fit || !cols) return ''
    const later = 'Filter it to fewer rows, or keep it attached and open it here any time.'
    if (!fit.ok) {
      if (fit.why === 'cols')
        return `Too wide to put in a note as a table (up to ${NOTE_TABLE.cols} columns with something in them). It stays attached; open it here any time.`
      if (fit.why === 'rows') return `Too big to put in a note as a table (up to ${fmt(NOTE_TABLE.rows)} rows). ${later}`
      return `Too big to put in a note as a table (up to ${fmt(NOTE_TABLE.cells)} cells). ${later}`
    }
    const parts: string[] = []
    if (view && count < total) parts.push(`Inserts the ${plural(count, 'row')} shown.`)
    if (fit.keep) parts.push(`Leaves out ${plural(cols.n - fit.keep.length, 'empty column')}.`)
    return parts.join(' ')
  })

  function insert() {
    const s = src
    const ed = store.activeEditor
    const f = fit
    if (!s || !ed || !canInsert || !f?.ok) return
    let rows = rowsToInsert(s)
    const keep = f.keep
    if (keep) rows = rows.map((r) => keep.map((c) => r[c] ?? ''))
    const href = req?.href
    close()
    ed.insertTableData(rows, true, href)
  }

  function openElsewhere() {
    const r = req
    if (r) void call('open_attachment', { id: r.noteId, href: r.href, name: r.name ?? null }).catch((e) => store.showError(e))
  }

  function onKey(e: KeyboardEvent) {
    if (!req || store.dialog || store.passwordDialog) return
    if (e.key === 'Escape') {
      e.preventDefault()
      if (filter && document.activeElement === filterInput) clearFilter()
      else close()
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault()
      filterInput?.focus()
      filterInput?.select()
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if req}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={close}></div>
  <div class="panel" role="dialog" aria-modal="true" aria-labelledby="csv-title">
    <header>
      <div class="title">
        <h2 id="csv-title" title={name}>{name}</h2>
        <span class="meta" aria-live="polite">{summary}</span>
      </div>
      <button class="icon-btn" onclick={close} aria-label="Close"><Icon name="x" /></button>
    </header>

    {#if src}
      <div class="tools">
        <label class="filter">
          <Icon name="search" size={15} />
          <input
            bind:this={filterInput}
            bind:value={filter}
            oninput={onFilter}
            placeholder="Filter rows"
            aria-label="Filter rows"
            spellcheck="false"
            autocomplete="off"
          />
          {#if filter}
            <button class="icon-btn small" onclick={clearFilter} aria-label="Clear filter"><Icon name="x" size={14} /></button>
          {/if}
        </label>
      </div>
    {/if}

    <div class="body">
      {#if error}
        <p class="err" role="alert">{error}</p>
      {:else if !src || !cols}
        <p class="muted pad">{loading ? 'Opening…' : ''}</p>
      {:else}
        <div
          class="grid"
          bind:this={grid}
          bind:clientHeight={viewH}
          bind:clientWidth={viewW}
          onscroll={onScroll}
          role="grid"
          aria-readonly="true"
          aria-rowcount={count + 1}
          aria-colcount={cols.n}
          aria-labelledby="csv-title"
          tabindex="0"
        >
          <div class="sizer" style:height="{HEAD_H + rowsLayout.bodyH}px" style:width="{numW + cols.lefts[cols.n]}px">
            <div class="head" role="row" style:height="{HEAD_H}px">
              <div class="num corner" style:width="{numW}px" aria-hidden="true"></div>
              <div class="gap" style:width="{cols.lefts[colRange.from]}px"></div>
              {#each shownCols as c (c)}
                <div
                  class="hcell"
                  role="columnheader"
                  aria-sort={sort?.col === c ? (sort.desc ? 'descending' : 'ascending') : 'none'}
                  style:width="{cols.lefts[c + 1] - cols.lefts[c]}px"
                >
                  <button class:right={cols.numeric[c]} class:on={sort?.col === c} onclick={() => sortBy(c)} title="Sort by {cols.headers[c]}">
                    <span class="label">{cols.headers[c]}</span>
                    {#if sort?.col === c}<Icon name={sort.desc ? 'arrow-down' : 'arrow-up'} size={13} stroke={2} />{/if}
                  </button>
                </div>
              {/each}
            </div>
            <div class="rows" style:transform="translateY({HEAD_H + rowsLayout.offset}px)">
              {#each shownRows as r}
                <div class="row" role="row" style:height="{ROW_H}px">
                  <div class="num" style:width="{numW}px" role="rowheader">{r.id}</div>
                  <div class="gap" style:width="{cols.lefts[colRange.from]}px"></div>
                  {#each shownCols as c}
                    <div class="cell" class:right={cols.numeric[c]} role="gridcell" style:width="{cols.lefts[c + 1] - cols.lefts[c]}px" title={r.cells[c] || null}>{r.cells[c] ?? ''}</div>
                  {/each}
                </div>
              {/each}
            </div>
          </div>
          {#if !count && src.complete && !busy}
            <p class="none">{shownFilter.trim() ? 'No rows match.' : 'No rows below the header.'}</p>
          {/if}
        </div>
      {/if}
    </div>

    <footer>
      {#if hint}<span class="muted small">{hint}</span>{:else}<span></span>{/if}
      <div class="actions">
        {#if store.info?.canChooseFolder}
          <button class="secondary" onclick={openElsewhere}>Open in Other App</button>
        {/if}
        <button class="primary" disabled={!canInsert} onclick={insert}>Insert as Table</button>
      </div>
    </footer>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 45;
    background: rgba(0, 0, 0, 0.28);
  }

  .panel {
    position: fixed;
    z-index: 46;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(1180px, calc(100vw - 24px));
    height: min(800px, calc(100vh - 32px));
    display: flex;
    flex-direction: column;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 12px 10px 20px;
    border-bottom: 1px solid var(--border);
  }

  .title {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: 1.05rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .meta {
    flex-shrink: 0;
    color: var(--text-muted);
    font-size: 0.82rem;
    white-space: nowrap;
  }

  .tools {
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
  }

  .filter {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 360px;
    padding: 3px 6px 3px 10px;
    border-radius: 9px;
    background: var(--field);
    color: var(--text-muted);
  }

  .filter input {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
    outline: none;
    box-shadow: none;
  }

  .body {
    flex: 1;
    min-height: 0;
    position: relative;
    background: var(--editor-bg);
  }

  .grid {
    position: absolute;
    inset: 0;
    overflow: auto;
    overscroll-behavior: contain;
    outline: none;
    font-size: 0.85rem;
  }

  .sizer {
    position: relative;
    min-width: 100%;
  }

  .head {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }

  .rows {
    position: absolute;
    top: 0;
    left: 0;
    will-change: transform;
  }

  .row {
    display: flex;
    border-bottom: 1px solid color-mix(in srgb, var(--border) 60%, transparent);
  }

  .row:hover {
    background: var(--hover);
  }

  .gap {
    flex: none;
  }

  .num {
    position: sticky;
    left: 0;
    z-index: 1;
    flex: none;
    padding: 0 8px;
    line-height: 27px;
    text-align: right;
    color: var(--text-muted);
    font-size: 0.75rem;
    font-variant-numeric: tabular-nums;
    background: var(--surface);
    border-right: 1px solid var(--border);
  }

  .head .num {
    z-index: 3;
  }

  .hcell {
    flex: none;
    border-right: 1px solid var(--border);
  }

  .hcell button {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 100%;
    padding: 0 8px;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }

  .hcell button:hover {
    background: var(--hover);
  }

  .hcell button.on {
    color: var(--accent);
  }

  .hcell button.right {
    flex-direction: row-reverse;
  }

  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hcell button.right .label {
    text-align: right;
  }

  .cell {
    flex: none;
    padding: 0 8px;
    line-height: 27px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    border-right: 1px solid color-mix(in srgb, var(--border) 60%, transparent);
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  .right {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }

  .none {
    position: absolute;
    top: 72px;
    left: 0;
    right: 0;
    margin: 0;
    text-align: center;
    color: var(--text-muted);
  }

  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 14px 12px 20px;
    border-top: 1px solid var(--border);
  }

  .actions {
    display: flex;
    gap: 8px;
    flex-shrink: 0;
  }

  .actions button {
    white-space: nowrap;
  }

  .muted {
    margin: 0;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .small {
    font-size: 0.78rem;
  }

  .pad {
    padding: 16px 20px;
  }

  .err {
    margin: 0;
    padding: 16px 20px;
    color: var(--danger);
  }

  @media (max-width: 640px) {
    .panel {
      top: 0;
      left: 0;
      transform: none;
      width: 100%;
      height: 100%;
      border: 0;
      border-radius: 0;
      padding-top: max(env(safe-area-inset-top), var(--notter-inset-top, 0px));
    }

    .meta {
      display: block;
    }

    .title {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
    }

    .filter {
      max-width: none;
    }

    footer {
      flex-direction: column;
      align-items: stretch;
      gap: 8px;
      padding: 10px 14px calc(12px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    }

    footer > span:empty {
      display: none;
    }

    .actions button {
      flex: 1;
    }
  }
</style>
