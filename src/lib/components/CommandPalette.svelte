<script lang="ts">
  // Ctrl/Cmd+/ : every command and keyboard shortcut in one searchable list,
  // plus quick "go to note" by title.
  import { onMount, tick } from 'svelte'
  import { buildCommands, keyLabel, type Command } from '../commandList'
  import { store, folderName } from '../store.svelte'
  import { fold } from '../text'
  import Icon from './Icon.svelte'

  interface Row {
    key: string
    label: string
    group: string
    keys?: string
    hint?: string
    run?: () => void
  }

  let query = $state('')
  let active = $state(0)
  let input: HTMLInputElement | undefined = $state()
  let listEl: HTMLDivElement | undefined = $state()
  // Snapshot of the commands when the list opens (they depend on the open note).
  const commands: Command[] = buildCommands()
  /** Ctrl/⌘+K: notes only (recently edited first), no commands. */
  const notesOnly = store.paletteNotes

  /** Phones: no keyboard shortcuts to show (only what to type, like "/date"), and
   *  the keyboard opens only when the search box is tapped. */
  const phone = store.info?.platform === 'android' || store.info?.platform === 'ios'
  const showKeys = (keys: string) => !phone || /^[/:]/.test(keys)

  onMount(() => {
    if (!phone) void tick().then(() => input?.focus())
  })

  function matches(text: string, terms: string[]): boolean {
    const f = fold(text)
    return terms.every((t) => f.includes(t))
  }

  const rows = $derived.by((): Row[] => {
    const terms = fold(query).split(/\s+/).filter(Boolean)
    const out: Row[] = []
    if (notesOnly) {
      const found = [...store.notes.values()]
        .filter((m) => m.deleted == null && (!terms.length || matches(m.title || 'New Note', terms)))
        .sort((a, b) => b.updated - a.updated)
        .slice(0, 50)
      for (const m of found) {
        out.push({
          key: `note-${m.id}`,
          label: m.title || 'New Note',
          group: terms.length ? 'Notes' : 'Recent Notes',
          hint: m.folder ? folderName(m.folder) : 'Notes',
          run: () => void store.selectNote(m.id),
        })
      }
      return out
    }
    // Notes by title first when typing.
    if (terms.length) {
      let n = 0
      for (const m of store.notes.values()) {
        if (m.deleted != null || !m.title || !matches(m.title, terms)) continue
        out.push({
          key: `note-${m.id}`,
          label: m.title,
          group: 'Go to Note',
          hint: m.folder ? folderName(m.folder) : 'Notes',
          run: () => void store.selectNote(m.id),
        })
        if (++n >= 6) break
      }
    }
    for (const c of commands) {
      if (terms.length && !matches(`${c.label} ${c.group} ${c.keywords ?? ''}`, terms)) continue
      out.push({ key: c.id, label: c.label, group: c.group, keys: c.keys, run: c.run })
    }
    // Commands that can run go first within each group only when searching.
    return out
  })

  $effect(() => {
    void query
    active = 0
  })

  $effect(() => {
    const i = active
    void tick().then(() => listEl?.querySelector(`[data-index="${i}"]`)?.scrollIntoView({ block: 'nearest' }))
  })

  function close() {
    store.paletteOpen = false
  }

  function runRow(r: Row | undefined) {
    if (!r?.run) return
    close()
    // Let the list close (and focus return) before running.
    requestAnimationFrame(() => r.run?.())
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      active = Math.min(rows.length - 1, active + 1)
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      active = Math.max(0, active - 1)
    } else if (e.key === 'Enter') {
      e.preventDefault()
      runRow(rows[active])
    } else if (e.key === 'Escape') {
      e.preventDefault()
      close()
    }
  }

  function showGroup(i: number): boolean {
    return i === 0 || rows[i - 1].group !== rows[i].group
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={close}></div>
<div class="palette" role="dialog" aria-modal="true" aria-label={notesOnly ? 'Go to note' : 'Commands and shortcuts'}>
  <div class="search">
    <Icon name="command" size={17} />
    <input
      bind:this={input}
      bind:value={query}
      onkeydown={key}
      placeholder={notesOnly ? 'Go to note…' : phone ? 'Search commands and note titles' : 'Search commands, shortcuts and note titles'}
      aria-label="Search commands"
      role="combobox"
      aria-expanded="true"
      aria-controls="palette-list"
      aria-activedescendant={rows[active] ? `palette-${rows[active].key}` : undefined}
      spellcheck="false"
      autocomplete="off"
    />
    {#if phone}
      <button class="icon-btn small" onclick={close} aria-label="Close"><Icon name="x" size={16} /></button>
    {:else}
      <kbd>Esc</kbd>
    {/if}
  </div>
  <div class="list" id="palette-list" role="listbox" bind:this={listEl}>
    {#each rows as r, i (r.key)}
      {#if showGroup(i)}<div class="group">{r.group}</div>{/if}
      <!-- Keyboard: the search box handles ↑ ↓ Enter for the whole list. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        id="palette-{r.key}"
        class="row"
        class:active={i === active}
        class:inert={!r.run}
        role="option"
        aria-selected={i === active}
        aria-disabled={!r.run}
        data-index={i}
        tabindex="-1"
        onmousemove={() => (active = i)}
        onclick={() => runRow(r)}
      >
        <span class="label">{r.label}</span>
        {#if r.hint}<span class="hint">{r.hint}</span>{/if}
        {#if r.keys && showKeys(r.keys)}<kbd>{keyLabel(r.keys)}</kbd>{/if}
      </div>
    {:else}
      <div class="empty">Nothing matches “{query}”</div>
    {/each}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgba(0, 0, 0, 0.22);
    animation: fade 120ms ease-out;
  }

  .palette {
    position: fixed;
    z-index: 41;
    top: min(12vh, 90px);
    left: 50%;
    transform: translateX(-50%);
    width: min(600px, calc(100vw - 24px));
    max-height: min(560px, calc(100vh - 40px));
    display: flex;
    flex-direction: column;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
    animation: pop 140ms ease-out;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
  }

  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    font-size: 1rem;
    outline: none;
    box-shadow: none;
  }

  .list {
    overflow-y: auto;
    padding: 6px;
  }

  .group {
    padding: 10px 10px 4px;
    font-size: 0.72rem;
    font-weight: 700;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    font-size: 0.92rem;
    cursor: default;
  }

  .row.active {
    background: var(--accent-soft);
  }

  .row.inert {
    color: var(--text-muted);
  }

  .label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hint {
    font-size: 0.8rem;
    color: var(--text-muted);
    white-space: nowrap;
  }

  kbd {
    flex-shrink: 0;
    padding: 2px 6px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--field);
    font: 0.75rem/1.4 ui-monospace, 'Cascadia Mono', Consolas, monospace;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .empty {
    padding: 24px;
    text-align: center;
    color: var(--text-muted);
    font-size: 0.9rem;
  }

  @keyframes fade {
    from {
      opacity: 0;
    }
  }

  @keyframes pop {
    from {
      opacity: 0;
      transform: translateX(-50%) translateY(-6px) scale(0.98);
    }
  }
</style>
