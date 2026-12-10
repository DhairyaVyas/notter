<script lang="ts">
  // The sidebar's To-dos: every note's unticked checklist items, grouped by
  // when their reminder goes off (todos.ts). Ticking one here writes it in
  // the note (a repeating one moves to its next time); a click on the text
  // opens the note.
  import type { Todo } from '../api'
  import { formatDate } from '../editor/dateformat'
  import { parseDue, shortTimeFormat } from '../editor/whenscan'
  import { hiddenBy } from '../hiddenFolders'
  import { store } from '../store.svelte'
  import { inFolder, templatesFolder } from '../templates'
  import { groupTodos } from '../todos'
  import Icon from './Icon.svelte'

  let now = $state(new Date())
  // Ticked here and on their way out (or to their next time).
  let ticking = $state(new Set<string>())

  // The groups move on with the clock.
  $effect(() => {
    const timer = setInterval(() => (now = new Date()), 60_000)
    return () => clearInterval(timer)
  })

  $effect(() => {
    store.refreshReminders(0)
  })

  const groups = $derived(
    groupTodos(store.todos, now, (folder) => inFolder(folder, templatesFolder(store.settings)) || hiddenBy(store.hiddenFolders, folder) !== null),
  )
  const sections = $derived(
    [
      { key: 'overdue', label: 'Overdue', list: groups.overdue },
      { key: 'today', label: 'Today', list: groups.today },
      { key: 'upcoming', label: 'Upcoming', list: groups.upcoming },
      { key: 'undated', label: 'No Date', list: groups.undated },
    ].filter((s) => s.list.length),
  )
  const timeFormat = $derived(shortTimeFormat(store.settings?.timeFormat ?? 'HH:mm'))
  const key = (t: Todo) => `${t.id}|${t.line}|${t.text}`

  function when(t: Todo): string {
    const due = t.due ? parseDue(t.due) : null
    if (!due) return ''
    const today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
    const days = Math.round((new Date(due.getFullYear(), due.getMonth(), due.getDate()).getTime() - today.getTime()) / 86_400_000)
    const day =
      days === 0 ? 'Today' : days === 1 ? 'Tomorrow' : days === -1 ? 'Yesterday' : formatDate(due, due.getFullYear() === now.getFullYear() ? 'ddd D MMM' : 'D MMM YYYY')
    return t.timed ? `${day}, ${formatDate(due, timeFormat)}` : day
  }

  async function tick(t: Todo) {
    const k = key(t)
    if (ticking.has(k)) return
    ticking = new Set([...ticking, k])
    await store.tickTodo(t)
    // The list comes back without it (or with its next time).
    setTimeout(() => {
      const next = new Set(ticking)
      next.delete(k)
      ticking = next
    }, 800)
  }
</script>

<div class="todos">
  {#if !sections.length}
    <p class="none">Nothing to do. Checklist items you haven't ticked show up here, from every note.</p>
  {/if}
  {#each sections as s (s.key)}
    <section>
      <h4 class:overdue={s.key === 'overdue'}>{s.label} <span class="count">{s.list.length}</span></h4>
      {#each s.list as t (key(t))}
        <div class="todo" class:done={ticking.has(key(t))}>
          <button
            class="box"
            role="checkbox"
            aria-checked={ticking.has(key(t))}
            aria-label="Tick “{t.text}”"
            onclick={() => tick(t)}
          >
            {#if ticking.has(key(t))}<Icon name="check" size={13} stroke={2.6} />{/if}
          </button>
          <button class="body" onclick={() => store.selectNote(t.id)} title="Open “{t.title || 'New Note'}”">
            <span class="text">{t.text || '(empty)'}</span>
            <span class="meta">
              {#if t.due}<span class="due" class:late={s.key === 'overdue'}>{when(t)}{t.repeat ? ' 🔁' : ''}</span>{/if}
              <span class="note">{t.title || 'New Note'}</span>
            </span>
          </button>
        </div>
      {/each}
    </section>
  {/each}
</div>

<style>
  .todos {
    min-height: 0;
    overflow-y: auto;
    padding: 4px 10px 24px;
  }
  section + section {
    margin-top: 10px;
  }
  h4 {
    margin: 8px 6px 4px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 650;
    letter-spacing: 0.02em;
    text-transform: uppercase;
  }
  h4.overdue {
    color: var(--danger, #d6453d);
  }
  h4 .count {
    margin-left: 4px;
    font-weight: 500;
    opacity: 0.8;
  }
  .todo {
    display: flex;
    align-items: flex-start;
    gap: 4px;
    border-radius: 8px;
    transition: opacity 300ms ease;
  }
  .todo.done {
    opacity: 0.45;
  }
  .todo.done .text {
    text-decoration: line-through;
  }
  .box,
  .body {
    margin: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .box {
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
    margin: 9px 4px 0 6px;
    padding: 0;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.6px var(--text-muted);
  }
  .todo.done .box {
    background: var(--accent);
    box-shadow: none;
    color: #fff;
  }
  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 8px 6px;
    border-radius: 8px;
    text-align: left;
  }
  .text {
    overflow-wrap: anywhere;
  }
  .meta {
    display: flex;
    gap: 8px;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12px;
  }
  .due {
    flex: none;
    color: var(--accent);
    font-variant-numeric: tabular-nums;
  }
  .due.late {
    color: var(--danger, #d6453d);
  }
  .note {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (hover: hover) {
    .body:hover {
      background: var(--hover, rgba(127, 127, 127, 0.1));
    }
  }
  @media (pointer: coarse) {
    .box {
      width: 24px;
      height: 24px;
      margin-top: 10px;
    }
    .body {
      padding: 10px 6px;
    }
  }
  .none {
    margin: 16px 10px;
    color: var(--text-muted);
    font-size: 13px;
  }
</style>
