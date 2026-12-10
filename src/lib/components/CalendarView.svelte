<script lang="ts">
  // The sidebar's Calendar: a month with a dot under each day that has
  // reminders (⏰), countdowns ending (⏳) or a daily note, and below it the
  // chosen day's list. A click on an entry opens its note. Reminders and
  // countdowns come from the app (calendar_reminders, each time of a repeating
  // one); daily notes are found like Today's Note finds them (templates.ts).
  import { api, type NoteMeta, type Reminder } from '../api'
  import { formatDate } from '../editor/dateformat'
  import { parseDue, shortTimeFormat } from '../editor/whenscan'
  import { store } from '../store.svelte'
  import { dailyFolder, dailyTitle } from '../templates'
  import Icon from './Icon.svelte'

  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate())
  const dayKey = (d: Date) => `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`

  const start = startOfDay(new Date())
  let today = $state(start)
  let month = $state(new Date(start.getFullYear(), start.getMonth(), 1))
  let selected = $state(start)
  let entries = $state.raw<Reminder[]>([])

  const weekStartsOn = $derived(store.settings?.weekStartsOn ?? 1)
  const timeFormat = $derived(shortTimeFormat(store.settings?.timeFormat ?? 'HH:mm'))

  /** Six weeks from the week of the 1st. */
  const days = $derived.by(() => {
    const first = new Date(month)
    const back = (first.getDay() - weekStartsOn + 7) % 7
    return Array.from({ length: 42 }, (_, i) => new Date(month.getFullYear(), month.getMonth(), 1 - back + i))
  })
  const weekdays = $derived(days.slice(0, 7).map((d) => formatDate(d, 'ddd').slice(0, 2)))

  // Reminders and countdowns of the six weeks, again whenever notes change.
  $effect(() => {
    const from = days[0]
    const to = days[days.length - 1]
    void store.reminders // notes changed: read them again
    let stale = false
    api
      .calendarReminders(formatDate(from, 'YYYY-MM-DD 00:00'), formatDate(to, 'YYYY-MM-DD 23:59'))
      .then((list) => {
        if (!stale) entries = list
      })
      .catch(() => {})
    return () => {
      stale = true
    }
  })

  // Back after midnight (or from another app): today moves on.
  $effect(() => {
    const check = () => {
      const now = startOfDay(new Date())
      if (now.getTime() !== today.getTime()) today = now
    }
    const timer = setInterval(check, 60_000)
    document.addEventListener('visibilitychange', check)
    return () => {
      clearInterval(timer)
      document.removeEventListener('visibilitychange', check)
    }
  })

  const byDay = $derived.by(() => {
    const map = new Map<string, Reminder[]>()
    for (const e of entries) {
      const at = parseDue(e.due)
      if (!at) continue
      const key = dayKey(at)
      map.set(key, [...(map.get(key) ?? []), e])
    }
    return map
  })

  /** Daily notes by day, from their titles in the daily folder. */
  const dailyByDay = $derived.by(() => {
    const folder = dailyFolder(store.settings).toLowerCase()
    const titles = new Map<string, NoteMeta>()
    for (const m of store.notes.values()) {
      if (m.deleted == null && m.folder.toLowerCase() === folder) titles.set(m.title.trim().toLowerCase(), m)
    }
    const map = new Map<string, NoteMeta>()
    if (!titles.size) return map
    for (const d of days) {
      const m = titles.get(dailyTitle(d, store.settings).toLowerCase())
      if (m) map.set(dayKey(d), m)
    }
    return map
  })

  const chosen = $derived(byDay.get(dayKey(selected)) ?? [])
  const chosenDaily = $derived(dailyByDay.get(dayKey(selected)) ?? null)
  const isToday = (d: Date) => d.getTime() === today.getTime()

  function go(months: number) {
    month = new Date(month.getFullYear(), month.getMonth() + months, 1)
  }

  function pick(d: Date) {
    selected = d
    if (d.getMonth() !== month.getMonth() || d.getFullYear() !== month.getFullYear()) month = new Date(d.getFullYear(), d.getMonth(), 1)
  }

  function goToday() {
    month = new Date(today.getFullYear(), today.getMonth(), 1)
    selected = today
  }

  function keydown(e: KeyboardEvent) {
    const step: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }
    if (e.key in step) {
      e.preventDefault()
      pick(new Date(selected.getFullYear(), selected.getMonth(), selected.getDate() + step[e.key]))
      requestAnimationFrame(() => document.querySelector<HTMLElement>('.cal-day.selected')?.focus())
    }
  }

  /** "Thursday 10 December, 2 reminders, 1 countdown, daily note". */
  function dayLabel(d: Date, list: Reminder[], daily: boolean): string {
    const count = (n: number, one: string) => (n ? `, ${n} ${one}${n === 1 ? '' : 's'}` : '')
    const countdowns = list.filter((e) => e.countdown).length
    return `${formatDate(d, 'dddd D MMMM')}${count(list.length - countdowns, 'reminder')}${count(countdowns, 'countdown')}${daily ? ', daily note' : ''}`
  }

  const when = (e: Reminder) => {
    const at = parseDue(e.due)
    if (!at) return ''
    return e.countdown && !e.timed ? 'All day' : formatDate(at, timeFormat)
  }
</script>

<div class="calendar">
  <div class="cal-head">
    <button class="icon-btn" onclick={() => go(-1)} aria-label="Previous month" title="Previous month"><Icon name="chevron-left" /></button>
    <h3 aria-live="polite">{formatDate(month, month.getFullYear() === today.getFullYear() ? 'MMMM' : 'MMMM YYYY')}</h3>
    <button class="icon-btn" onclick={() => go(1)} aria-label="Next month" title="Next month"><Icon name="chevron-right" /></button>
    <button class="link-btn today" onclick={goToday}>Today</button>
  </div>

  <!-- svelte-ignore a11y_interactive_supports_focus -->
  <div class="cal-grid" role="grid" aria-label="Days" onkeydown={keydown}>
    {#each weekdays as w (w)}
      <div class="cal-weekday" role="columnheader">{w}</div>
    {/each}
    {#each days as d (dayKey(d))}
      {@const list = byDay.get(dayKey(d)) ?? []}
      {@const daily = dailyByDay.get(dayKey(d))}
      <button
        class="cal-day"
        class:other={d.getMonth() !== month.getMonth()}
        class:today={isToday(d)}
        class:selected={d.getTime() === selected.getTime()}
        role="gridcell"
        tabindex={d.getTime() === selected.getTime() ? 0 : -1}
        aria-label={dayLabel(d, list, !!daily)}
        onclick={() => pick(d)}
      >
        <span class="num">{d.getDate()}</span>
        <span class="dots" aria-hidden="true">
          {#if list.some((e) => !e.countdown)}<span class="dot reminder"></span>{/if}
          {#if list.some((e) => e.countdown)}<span class="dot countdown"></span>{/if}
          {#if daily}<span class="dot daily"></span>{/if}
        </span>
      </button>
    {/each}
  </div>

  <div class="cal-list">
    <h4>{isToday(selected) ? 'Today' : formatDate(selected, selected.getFullYear() === today.getFullYear() ? 'dddd D MMMM' : 'dddd D MMMM YYYY')}</h4>
    {#if chosenDaily}
      <button class="entry" onclick={() => store.selectNote(chosenDaily.id)}>
        <span class="what"><Icon name="calendar" size={15} /></span>
        <span class="text">{chosenDaily.title}</span>
        <span class="time">Daily note</span>
      </button>
    {:else if isToday(selected)}
      <button class="entry" onclick={() => store.openDailyNote()}>
        <span class="what"><Icon name="plus" size={15} /></span>
        <span class="text">Today's Note</span>
      </button>
    {/if}
    {#each chosen as e, i (`${e.id}|${e.due}|${i}`)}
      <button class="entry" onclick={() => store.selectNote(e.id)} title="Open “{e.title || 'New Note'}”">
        <span class="what" aria-hidden="true">{e.countdown ? '⏳' : '⏰'}</span>
        <span class="text">
          {e.text || e.title || 'New Note'}
          {#if e.text}<span class="note">{e.title || 'New Note'}</span>{/if}
        </span>
        <span class="time">{when(e)}{e.repeat ? ' 🔁' : ''}</span>
      </button>
    {/each}
    {#if !chosen.length && !chosenDaily && !isToday(selected)}
      <p class="none">Nothing on this day.</p>
    {/if}
  </div>
</div>

<style>
  .calendar {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
    padding: 4px 12px 16px;
  }
  .cal-head {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 0 8px;
  }
  .cal-head h3 {
    flex: 1;
    margin: 0;
    text-align: center;
    font-size: 15px;
    font-weight: 650;
  }
  .cal-head .today {
    margin-left: 6px;
    font-size: 13px;
  }
  .cal-grid {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 2px;
  }
  .cal-weekday {
    padding: 2px 0 4px;
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 600;
    text-align: center;
    text-transform: uppercase;
  }
  .cal-day,
  .entry {
    margin: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }
  .cal-day {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    min-height: 40px;
    padding: 4px 0 3px;
    border-radius: 9px;
    font-variant-numeric: tabular-nums;
  }
  .cal-day .num {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    font-size: 13.5px;
  }
  .cal-day.other {
    color: var(--text-muted);
    opacity: 0.55;
  }
  .cal-day.today .num {
    color: var(--accent);
    font-weight: 700;
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .cal-day.selected .num {
    background: var(--accent);
    color: #fff;
    font-weight: 650;
  }
  .dots {
    display: flex;
    gap: 3px;
    height: 5px;
  }
  .dot {
    width: 5px;
    height: 5px;
    border-radius: 50%;
  }
  .dot.reminder {
    background: var(--accent);
  }
  .dot.countdown {
    background: #8e4ec6;
  }
  .dot.daily {
    box-shadow: inset 0 0 0 1.2px var(--text-muted);
  }
  @media (hover: hover) {
    .cal-day:not(.selected):hover {
      background: var(--hover, rgba(127, 127, 127, 0.1));
    }
    .entry:hover {
      background: var(--hover, rgba(127, 127, 127, 0.1));
    }
  }
  .cal-list {
    margin-top: 12px;
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }
  .cal-list h4 {
    margin: 0 0 6px;
    color: var(--text-muted);
    font-size: 12px;
    font-weight: 650;
    text-transform: uppercase;
    letter-spacing: 0.02em;
  }
  .entry {
    display: flex;
    align-items: baseline;
    gap: 9px;
    width: 100%;
    padding: 8px 8px;
    border-radius: 8px;
    text-align: left;
  }
  .entry .what {
    flex: none;
    width: 18px;
    color: var(--accent);
    text-align: center;
  }
  .entry .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .entry .note {
    display: block;
    overflow: hidden;
    color: var(--text-muted);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .entry .time {
    flex: none;
    color: var(--text-muted);
    font-size: 12.5px;
    font-variant-numeric: tabular-nums;
  }
  .none {
    margin: 4px 8px;
    color: var(--text-muted);
    font-size: 13px;
  }
  @media (pointer: coarse) {
    .cal-day {
      min-height: 46px;
    }
    .entry {
      padding: 11px 8px;
    }
  }
</style>
