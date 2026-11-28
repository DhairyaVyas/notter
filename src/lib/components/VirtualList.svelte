<script lang="ts" generics="T extends { key: string }">
  import type { Snippet } from 'svelte'

  // A fast list that only renders the rows on screen, so 10,000 notes scroll smoothly.
  let {
    items,
    heightOf,
    row,
    overscan = 6,
    label,
  }: {
    items: T[]
    heightOf: (item: T) => number
    row: Snippet<[T]>
    overscan?: number
    label?: string
  } = $props()

  let el: HTMLDivElement | undefined = $state()
  let scrollTop = $state(0)
  let viewport = $state(600)

  const layout = $derived.by(() => {
    const offsets = new Float64Array(items.length + 1)
    for (let i = 0; i < items.length; i++) offsets[i + 1] = offsets[i] + heightOf(items[i])
    return offsets
  })

  function indexAt(y: number): number {
    // Binary search for the row containing y.
    let lo = 0
    let hi = items.length
    while (lo < hi) {
      const mid = (lo + hi) >> 1
      if (layout[mid + 1] <= y) lo = mid + 1
      else hi = mid
    }
    return lo
  }

  const range = $derived.by(() => {
    const start = Math.max(0, indexAt(scrollTop) - overscan)
    const end = Math.min(items.length, indexAt(scrollTop + viewport) + overscan + 1)
    return { start, end }
  })

  const visible = $derived(items.slice(range.start, range.end).map((item, k) => ({ item, i: range.start + k })))

  /** Scrolls just enough to show the row with `key`. */
  export function reveal(key: string): void {
    const i = items.findIndex((it) => it.key === key)
    if (i < 0 || !el) return
    const top = layout[i]
    const bottom = layout[i + 1]
    // Keep a group header above the first row visible.
    const margin = i > 0 && heightOf(items[i - 1]) < 40 ? heightOf(items[i - 1]) : 0
    if (top - margin < el.scrollTop) el.scrollTop = top - margin
    else if (bottom > el.scrollTop + el.clientHeight) el.scrollTop = bottom - el.clientHeight
  }

  export function toTop(): void {
    if (el) el.scrollTop = 0
  }
</script>

<div
  class="viewport"
  bind:this={el}
  bind:clientHeight={viewport}
  onscroll={() => (scrollTop = el?.scrollTop ?? 0)}
  role="listbox"
  aria-label={label}
  tabindex="-1"
>
  <div class="spacer" style:height="{layout[items.length]}px">
    {#each visible as { item, i } (item.key)}
      <div class="slot" style:transform="translateY({layout[i]}px)" style:height="{heightOf(item)}px">
        {@render row(item)}
      </div>
    {/each}
  </div>
</div>

<style>
  .viewport {
    height: 100%;
    overflow-y: auto;
    overflow-x: hidden;
    overscroll-behavior: contain;
    outline: none;
  }

  .spacer {
    position: relative;
    contain: strict;
    width: 100%;
  }

  .slot {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    will-change: transform;
  }
</style>
