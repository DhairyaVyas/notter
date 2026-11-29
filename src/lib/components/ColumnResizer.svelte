<script lang="ts">
  // The draggable edge between two columns (Folders | Notes | note). Drag it,
  // or focus it and use ← / →; a double-click (or Enter) puts the default back.
  // `onchange` follows the pointer; `oncommit` gets the final width once.
  let {
    value,
    min,
    max,
    reset,
    left,
    label,
    onchange,
    oncommit,
  }: {
    value: number
    min: number
    max: number
    /** The default width (double-click, Enter). */
    reset: number
    /** CSS `left` of the edge inside the positioned parent. */
    left: string
    label: string
    onchange: (width: number) => void
    oncommit: (width: number) => void
  } = $props()

  let dragging = $state(false)
  const clamp = (w: number) => Math.round(Math.min(max, Math.max(min, w)))

  function down(e: PointerEvent) {
    if (e.button !== 0) return
    e.preventDefault()
    const el = e.currentTarget as HTMLElement
    el.setPointerCapture(e.pointerId)
    const startX = e.clientX
    const start = value
    let width = value
    dragging = true
    document.documentElement.classList.add('resizing-columns')
    const move = (ev: PointerEvent) => {
      width = clamp(start + ev.clientX - startX)
      onchange(width)
    }
    const up = () => {
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      el.removeEventListener('pointercancel', up)
      dragging = false
      document.documentElement.classList.remove('resizing-columns')
      if (width !== start) oncommit(width)
    }
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
    el.addEventListener('pointercancel', up)
  }

  function key(e: KeyboardEvent) {
    const step = e.shiftKey ? 48 : 16
    let width: number | null = null
    if (e.key === 'ArrowLeft') width = clamp(value - step)
    else if (e.key === 'ArrowRight') width = clamp(value + step)
    else if (e.key === 'Home') width = min
    else if (e.key === 'End') width = max
    else if (e.key === 'Enter') width = clamp(reset)
    if (width === null) return
    e.preventDefault()
    oncommit(width)
  }
</script>

<!-- A focusable separator is the ARIA "window splitter" pattern (interactive). -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class="resizer"
  class:dragging
  style:left
  role="separator"
  aria-orientation="vertical"
  aria-label={label}
  aria-valuenow={value}
  aria-valuemin={min}
  aria-valuemax={max}
  tabindex="0"
  title="Drag to resize · double-click to reset"
  onpointerdown={down}
  ondblclick={() => oncommit(clamp(reset))}
  onkeydown={key}
></div>

<style>
  .resizer {
    position: absolute;
    top: 0;
    bottom: 0;
    z-index: 5;
    width: 9px;
    margin-left: -5px;
    cursor: col-resize;
    touch-action: none;
  }

  /* A thin line over the column border while hovering or dragging. */
  .resizer::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    left: 3px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
    opacity: 0;
    transition: opacity 120ms ease 80ms;
  }

  .resizer:hover::after,
  .resizer.dragging::after,
  .resizer:focus-visible::after {
    opacity: 0.7;
  }

  .resizer:focus-visible {
    outline: none;
  }

  :global(html.resizing-columns),
  :global(html.resizing-columns *) {
    cursor: col-resize !important;
    user-select: none !important;
  }
</style>
