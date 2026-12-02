<script lang="ts">
  // The drawing editor for sketches: pen, marker, eraser, six colours, three
  // sizes, undo / redo / clear. Full window on phones, a large dialog
  // elsewhere. Mouse, pen and finger all draw (pointer events); a pen's
  // pressure changes the line's width. The strokes are drawn on a canvas
  // while editing, and saved as SVG (sketch.ts).
  import { onDestroy, onMount, untrack } from 'svelte'
  import {
    MARKER_OPACITY,
    SKETCH_COLORS,
    SKETCH_SIZES,
    sketchToSvg,
    strokeHit,
    strokePath,
    strokeWidth,
    type Sketch,
    type Stroke,
  } from '../sketch'
  import Icon from './Icon.svelte'

  let {
    initial = null,
    fullscreen = false,
    onsave,
    oncancel,
  }: {
    /** A sketch to change (null: a new one). */
    initial?: Sketch | null
    /** Phones: the whole window. */
    fullscreen?: boolean
    /** Saves the SVG; throws to keep the editor open with the error shown. */
    onsave: (svg: string) => Promise<void>
    oncancel: () => void
  } = $props()

  type Tool = 'pen' | 'marker' | 'eraser'
  const TOOLS: { id: Tool; label: string }[] = [
    { id: 'pen', label: 'Pen' },
    { id: 'marker', label: 'Marker' },
    { id: 'eraser', label: 'Eraser (removes whole lines)' },
  ]
  const COLOR_NAMES = ['Black', 'Blue', 'Red', 'Green', 'Orange', 'Purple']
  const SIZE_NAMES = ['Fine', 'Medium', 'Bold']

  // The last tool, colour and size are remembered (this device only).
  const PREFS = 'notter.sketch'
  const saved = (() => {
    try {
      return JSON.parse(localStorage.getItem(PREFS) ?? '{}') as { tool?: Tool; color?: string; size?: number }
    } catch {
      return {}
    }
  })()
  let tool = $state<Tool>(saved.tool === 'marker' || saved.tool === 'eraser' ? saved.tool : 'pen')
  let color = $state<string>((SKETCH_COLORS as readonly string[]).includes(saved.color ?? '') ? saved.color! : SKETCH_COLORS[0])
  let sizeIndex = $state(saved.size === 0 || saved.size === 2 ? saved.size : 1)
  $effect(() => {
    const prefs = JSON.stringify({ tool, color, size: sizeIndex })
    try {
      localStorage.setItem(PREFS, prefs)
    } catch {
      // not remembered this time
    }
  })

  // The sketch as it was opened (the editor is made anew for each sketch).
  const start = untrack(() => initial)
  // Strokes are kept as unchanged arrays: undo and redo hold earlier ones.
  const original: Stroke[] = start?.strokes ?? []
  let strokes = $state.raw<Stroke[]>(original)
  let undoStack = $state.raw<Stroke[][]>([])
  let redoStack = $state.raw<Stroke[][]>([])
  const changed = $derived(strokes !== original)

  let saving = $state(false)
  let error = $state<string | null>(null)
  let confirmDiscard = $state(false)

  let area: HTMLDivElement | undefined = $state()
  let canvas: HTMLCanvasElement | undefined = $state()
  let ctx: CanvasRenderingContext2D | null = null
  /** The paper, in page pixels (fixed once the sketch exists), and how it's scaled to fit. */
  let page = { width: start?.width ?? 0, height: start?.height ?? 0 }
  let scale = 1

  // ---- drawing on the canvas ----

  const paths = new WeakMap<Stroke, { path: Path2D; fill: boolean }>()

  function paint(c: CanvasRenderingContext2D, s: Stroke, live = false) {
    let p = live ? undefined : paths.get(s)
    if (!p) {
      const { d, fill } = strokePath(s)
      p = { path: new Path2D(d), fill }
      if (!live) paths.set(s, p)
    }
    c.globalAlpha = s.tool === 'marker' ? MARKER_OPACITY : 1
    if (p.fill) {
      c.fillStyle = s.color
      c.fill(p.path)
    } else {
      c.strokeStyle = s.color
      c.lineWidth = strokeWidth(s)
      c.lineCap = 'round'
      c.lineJoin = 'round'
      c.stroke(p.path)
    }
    c.globalAlpha = 1
  }

  let current: Stroke | null = null
  let eraserAt: { x: number; y: number } | null = null
  let frame = 0

  function redraw() {
    frame = 0
    if (!ctx || !canvas) return
    ctx.save()
    ctx.setTransform(1, 0, 0, 1, 0, 0)
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    ctx.restore()
    ctx.fillStyle = '#ffffff'
    ctx.fillRect(0, 0, page.width, page.height)
    for (const s of strokes) paint(ctx, s)
    if (current) paint(ctx, current, true)
    if (eraserAt && tool === 'eraser') {
      ctx.beginPath()
      ctx.arc(eraserAt.x, eraserAt.y, eraserRadius(), 0, Math.PI * 2)
      ctx.lineWidth = 1 / scale
      ctx.strokeStyle = 'rgba(0, 0, 0, 0.45)'
      ctx.stroke()
    }
  }

  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(redraw)
  }

  $effect(() => {
    void strokes
    void tool
    schedule()
  })

  /** Sizes the canvas to fit the area (keeping the paper's shape) and draws. */
  function layout() {
    if (!area || !canvas) return
    const style = getComputedStyle(area)
    const w = area.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
    const h = area.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom)
    if (w <= 0 || h <= 0) return
    if (!page.width || !page.height) page = { width: Math.floor(w), height: Math.floor(h) }
    scale = Math.min(w / page.width, h / page.height)
    const cssW = page.width * scale
    const cssH = page.height * scale
    canvas.style.width = `${cssW}px`
    canvas.style.height = `${cssH}px`
    const dpr = window.devicePixelRatio || 1
    canvas.width = Math.max(1, Math.round(cssW * dpr))
    canvas.height = Math.max(1, Math.round(cssH * dpr))
    ctx = canvas.getContext('2d')
    ctx?.setTransform(scale * dpr, 0, 0, scale * dpr, 0, 0)
    redraw()
  }

  // ---- pointer input ----

  let active: number | null = null
  let mode: 'draw' | 'erase' | null = null
  let penSeen = false
  let erasing = false
  let last: { x: number; y: number; p: number } | null = null
  let lastRaw: { x: number; y: number } | null = null

  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))
  const eraserRadius = () => SKETCH_SIZES[sizeIndex] * 2 + 6

  function toPage(e: PointerEvent): { x: number; y: number } {
    const r = canvas!.getBoundingClientRect()
    return { x: clamp((e.clientX - r.left) / scale, 0, page.width), y: clamp((e.clientY - r.top) / scale, 0, page.height) }
  }

  /** 0–1. A mouse has none (0.5); a pen and some touch screens report it. */
  function pressureOf(e: PointerEvent): number {
    if (e.pointerType === 'pen') return e.pressure > 0 ? e.pressure : 0.5
    if (e.pointerType === 'touch' && e.pressure > 0 && e.pressure < 1 && e.pressure !== 0.5) return e.pressure
    return 0.5
  }

  function commit(next: Stroke[]) {
    undoStack = [...undoStack, strokes]
    redoStack = []
    strokes = next
  }

  function eraseAt(pt: { x: number; y: number }) {
    eraserAt = pt
    const r = eraserRadius()
    const keep = strokes.filter((s) => !strokeHit(s, pt.x, pt.y, r))
    if (keep.length === strokes.length) return
    // One undo step for the whole eraser drag.
    if (!erasing) {
      erasing = true
      commit(keep)
    } else strokes = keep
  }

  function down(e: PointerEvent) {
    if (active !== null || saving || confirmDiscard || !canvas) return
    if (e.pointerType === 'pen') penSeen = true
    // Once a pen has been used, a resting hand doesn't draw.
    else if (e.pointerType === 'touch' && penSeen) return
    if (e.pointerType === 'mouse' && e.button !== 0) return
    e.preventDefault()
    canvas.setPointerCapture?.(e.pointerId)
    active = e.pointerId
    const pt = toPage(e)
    // A pen's eraser end (or its eraser button) erases too.
    if (tool === 'eraser' || (e.pointerType === 'pen' && (e.buttons & 32) !== 0)) {
      mode = 'erase'
      erasing = false
      eraseAt(pt)
    } else {
      mode = 'draw'
      const p = pressureOf(e)
      current = { tool: tool === 'marker' ? 'marker' : 'pen', color, size: SKETCH_SIZES[sizeIndex], points: [pt.x, pt.y, p] }
      last = { ...pt, p }
      lastRaw = pt
    }
    schedule()
  }

  function addPoint(e: PointerEvent) {
    const pt = toPage(e)
    if (mode === 'erase') return eraseAt(pt)
    if (!current || !last) return
    lastRaw = pt
    // A little smoothing: follow the pointer most of the way; skip tiny moves.
    const x = last.x + (pt.x - last.x) * 0.65
    const y = last.y + (pt.y - last.y) * 0.65
    if (Math.hypot(x - last.x, y - last.y) < 0.75 / scale) return
    const p = last.p + (pressureOf(e) - last.p) * 0.5
    current.points.push(x, y, p)
    last = { x, y, p }
  }

  function move(e: PointerEvent) {
    if (e.pointerId !== active) {
      // Show where the eraser is.
      if (tool === 'eraser' && active === null && e.pointerType !== 'touch') {
        eraserAt = toPage(e)
        schedule()
      }
      return
    }
    e.preventDefault()
    const events = e.getCoalescedEvents?.() ?? []
    for (const ev of events.length ? events : [e]) addPoint(ev)
    schedule()
  }

  function up(e: PointerEvent) {
    if (e.pointerId !== active) return
    active = null
    if (mode === 'draw' && current) {
      // End exactly where the pointer was lifted.
      if (lastRaw && last && Math.hypot(lastRaw.x - last.x, lastRaw.y - last.y) > 0.5) current.points.push(lastRaw.x, lastRaw.y, last.p)
      commit([...strokes, current])
    }
    current = null
    mode = null
    erasing = false
    last = null
    lastRaw = null
    if (e.pointerType === 'touch') eraserAt = null
    schedule()
  }

  function leave() {
    if (active === null) {
      eraserAt = null
      schedule()
    }
  }

  // ---- commands ----

  function undo() {
    const prev = undoStack[undoStack.length - 1]
    if (!prev || active !== null) return
    redoStack = [...redoStack, strokes]
    undoStack = undoStack.slice(0, -1)
    strokes = prev
  }

  function redo() {
    const next = redoStack[redoStack.length - 1]
    if (!next || active !== null) return
    undoStack = [...undoStack, strokes]
    redoStack = redoStack.slice(0, -1)
    strokes = next
  }

  function clearAll() {
    if (strokes.length && active === null) commit([])
  }

  function pickColor(c: string) {
    color = c
    if (tool === 'eraser') tool = 'pen'
  }

  async function done() {
    if (saving || !strokes.length) return
    if (!changed && initial) return oncancel()
    saving = true
    error = null
    try {
      await onsave(sketchToSvg({ width: page.width, height: page.height, strokes }))
    } catch (e) {
      error = `Couldn't save the sketch: ${e instanceof Error ? e.message : e}`
      saving = false
    }
  }

  function cancel() {
    if (saving) return
    if (changed && strokes.length) confirmDiscard = true
    else oncancel()
  }

  function key(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey
    const k = e.key.toLowerCase()
    let handled = true
    if (e.key === 'Escape') {
      if (confirmDiscard) confirmDiscard = false
      else cancel()
    } else if (mod && k === 'z' && !e.shiftKey) undo()
    else if (mod && ((k === 'z' && e.shiftKey) || k === 'y')) redo()
    else if (mod && e.key === 'Enter') void done()
    else handled = false
    if (handled) {
      e.preventDefault()
      e.stopPropagation()
    }
  }

  let resize: ResizeObserver | null = null
  onMount(() => {
    layout()
    if (typeof ResizeObserver !== 'undefined' && area) {
      resize = new ResizeObserver(() => layout())
      resize.observe(area)
    }
  })
  onDestroy(() => {
    resize?.disconnect()
    if (frame) cancelAnimationFrame(frame)
  })
</script>

<svelte:window onkeydowncapture={key} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="sk-scrim" onclick={cancel}></div>
<div class="sk-dialog" class:full={fullscreen} role="dialog" aria-modal="true" aria-label={initial ? 'Edit sketch' : 'New sketch'}>
  <header>
    <button class="secondary small" onclick={cancel} disabled={saving}>Cancel</button>
    <h2>{initial ? 'Edit Sketch' : 'Sketch'}</h2>
    <button class="primary small" onclick={() => void done()} disabled={saving || !strokes.length} title="Put the sketch in the note">
      {saving ? 'Saving…' : 'Done'}
    </button>
  </header>

  <div class="tools" role="toolbar" aria-label="Drawing tools">
    <div class="group" role="radiogroup" aria-label="Tool">
      {#each TOOLS as t (t.id)}
        <button
          class="icon-btn tool"
          class:active={tool === t.id}
          role="radio"
          aria-checked={tool === t.id}
          aria-label={t.label}
          title={t.label}
          onclick={() => (tool = t.id)}
        >
          {#if t.id === 'pen'}
            <Icon name="sketch" size={19} />
          {:else if t.id === 'marker'}
            <svg viewBox="0 0 24 24" width="19" height="19" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14.5 4.5l5 5-7 7H8v-4.5zM8 12l4.5 4.5M4 20h7" /></svg>
          {:else}
            <svg viewBox="0 0 24 24" width="19" height="19" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8.5 19.5h11M4.8 14.3l9.4-9.4a2 2 0 0 1 2.8 0l2.1 2.1a2 2 0 0 1 0 2.8L10 19.5H7.6a2 2 0 0 1-1.4-.6l-1.4-1.4a2 2 0 0 1 0-3.2zM9 10.1l4.9 4.9" /></svg>
          {/if}
        </button>
      {/each}
    </div>

    <div class="group" role="radiogroup" aria-label="Colour">
      {#each SKETCH_COLORS as c, i (c)}
        <button
          class="swatch"
          class:on={color === c && tool !== 'eraser'}
          role="radio"
          aria-checked={color === c}
          aria-label={COLOR_NAMES[i]}
          title={COLOR_NAMES[i]}
          style:--swatch={c}
          onclick={() => pickColor(c)}
        ></button>
      {/each}
    </div>

    <div class="group" role="radiogroup" aria-label="Size">
      {#each SKETCH_SIZES as s, i (s)}
        <button
          class="icon-btn size"
          class:active={sizeIndex === i}
          role="radio"
          aria-checked={sizeIndex === i}
          aria-label={SIZE_NAMES[i]}
          title={SIZE_NAMES[i]}
          onclick={() => (sizeIndex = i)}
        >
          <span class="dot" style:width="{4 + s * 1.5}px" style:height="{4 + s * 1.5}px"></span>
        </button>
      {/each}
    </div>

    <div class="group">
      <button class="icon-btn" onclick={undo} disabled={!undoStack.length} aria-label="Undo" title="Undo"><Icon name="undo" size={18} /></button>
      <button class="icon-btn" onclick={redo} disabled={!redoStack.length} aria-label="Redo" title="Redo"><Icon name="redo" size={18} /></button>
      <button class="icon-btn" onclick={clearAll} disabled={!strokes.length} aria-label="Clear the page" title="Clear the page"><Icon name="trash" size={18} /></button>
    </div>
  </div>

  {#if error}<p class="err" role="alert">{error}</p>{/if}

  <div class="area" bind:this={area}>
    <canvas
      bind:this={canvas}
      class:eraser={tool === 'eraser'}
      aria-label="Drawing area"
      onpointerdown={down}
      onpointermove={move}
      onpointerup={up}
      onpointercancel={up}
      onpointerleave={leave}
      oncontextmenu={(e) => e.preventDefault()}
    ></canvas>
  </div>

  {#if confirmDiscard}
    <div class="confirm" role="alertdialog" aria-label="Discard this sketch?">
      <span>Discard {initial ? 'your changes' : 'this sketch'}?</span>
      <button class="secondary small" onclick={() => (confirmDiscard = false)}>Keep Drawing</button>
      <button class="danger small" onclick={oncancel}>Discard</button>
    </div>
  {/if}
</div>

<style>
  .sk-scrim {
    position: fixed;
    inset: 0;
    z-index: 45;
    background: rgba(0, 0, 0, 0.32);
  }

  .sk-dialog {
    position: fixed;
    z-index: 46;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(1100px, calc(100vw - 24px));
    height: min(780px, calc(100vh - 32px));
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--surface);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
  }

  .sk-dialog.full {
    inset: 0;
    transform: none;
    width: auto;
    height: auto;
    border: 0;
    border-radius: 0;
    padding: max(env(safe-area-inset-top), var(--notter-inset-top, 0px)) max(env(safe-area-inset-right), var(--notter-inset-right, 0px)) max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)) max(env(safe-area-inset-left), var(--notter-inset-left, 0px));
  }

  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px 6px;
  }

  h2 {
    flex: 1;
    margin: 0;
    font-size: 1rem;
    text-align: center;
  }

  .tools {
    display: flex;
    align-items: center;
    gap: 6px 14px;
    padding: 4px 12px 10px;
    overflow-x: auto;
    flex-wrap: wrap;
    justify-content: center;
  }

  .full .tools {
    flex-wrap: nowrap;
    justify-content: flex-start;
  }

  .group {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .tool {
    width: 36px;
    height: 36px;
  }

  .swatch {
    width: 28px;
    height: 28px;
    margin: 0 1px;
    padding: 0;
    border: 2px solid transparent;
    border-radius: 50%;
    background: var(--swatch);
    box-shadow: inset 0 0 0 2px var(--surface);
    cursor: pointer;
  }

  .swatch.on {
    border-color: var(--swatch);
  }

  .size {
    width: 32px;
    height: 32px;
  }

  .dot {
    display: block;
    border-radius: 50%;
    background: currentColor;
  }

  .area {
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    padding: 12px;
    background: var(--field);
    overflow: hidden;
  }

  canvas {
    display: block;
    border-radius: 4px;
    background: #ffffff;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.15);
    touch-action: none;
    cursor: crosshair;
    -webkit-user-select: none;
    user-select: none;
    -webkit-touch-callout: none;
  }

  canvas.eraser {
    cursor: cell;
  }

  .err {
    margin: 0 12px 8px;
    color: var(--danger);
    font-size: 0.85rem;
    text-align: center;
  }

  .confirm {
    position: absolute;
    left: 50%;
    bottom: calc(16px + max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px)));
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 8px 8px 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
    box-shadow: var(--shadow-lg);
    font-size: 0.9rem;
    white-space: nowrap;
  }
</style>
