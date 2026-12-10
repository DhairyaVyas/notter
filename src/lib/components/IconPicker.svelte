<script lang="ts">
  // ••• → Icon…: pick an emoji for the note (noteIcon.ts puts it at the
  // start of the title). Recently used ones first; type to search by name.
  import { onMount, tick } from 'svelte'
  import { loadEmojis, recentEmojis, rememberEmoji, searchEmojis, type Emoji } from '../editor/emoji'

  let { current, onpick, onclose }: { current: string | null; onpick: (icon: string | null) => void; onclose: () => void } = $props()

  let all = $state.raw<Emoji[]>([])
  let query = $state('')
  let input: HTMLInputElement | undefined = $state()
  const phone = typeof matchMedia === 'function' && matchMedia('(pointer: coarse)').matches

  onMount(() => {
    void loadEmojis().then((list) => (all = list))
    if (!phone) void tick().then(() => input?.focus())
  })

  const shown = $derived(all.length ? searchEmojis(all, query.trim(), recentEmojis(), 64) : [])

  function pick(char: string) {
    rememberEmoji(char)
    onpick(char)
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      onclose()
    } else if (e.key === 'Enter' && shown[0]) {
      e.preventDefault()
      pick(shown[0].char)
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={onclose}></div>
<div class="icon-picker" role="dialog" aria-modal="true" aria-label="Note icon">
  <div class="head">
    <input bind:this={input} bind:value={query} onkeydown={key} placeholder="Search emoji (e.g. rocket, book, star)" aria-label="Search emoji" spellcheck="false" autocomplete="off" />
    {#if current}<button class="link-btn" onclick={() => onpick(null)}>Remove Icon</button>{/if}
  </div>
  <div class="grid" role="listbox" aria-label="Emoji">
    {#each shown as e (e.char)}
      <button class="emoji" class:current={e.char === current} role="option" aria-selected={e.char === current} title={e.name} onclick={() => pick(e.char)}>{e.char}</button>
    {/each}
    {#if all.length && !shown.length}<p class="none">No emoji called “{query}”.</p>{/if}
    {#if !all.length}<p class="none">Loading…</p>{/if}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgba(0, 0, 0, 0.18);
  }
  .icon-picker {
    position: fixed;
    top: 12vh;
    left: 50%;
    z-index: 61;
    display: flex;
    flex-direction: column;
    width: min(380px, calc(100vw - 24px));
    max-height: 60vh;
    transform: translateX(-50%);
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    box-shadow: 0 16px 40px rgba(0, 0, 0, 0.2);
    overflow: hidden;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px;
    border-bottom: 1px solid var(--border);
  }
  .head input {
    flex: 1;
    min-width: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(8, 1fr);
    gap: 2px;
    padding: 8px;
    overflow-y: auto;
  }
  .emoji {
    aspect-ratio: 1;
    padding: 0;
    border: 0;
    border-radius: 8px;
    background: none;
    font-size: 22px;
    line-height: 1;
    cursor: pointer;
  }
  .emoji.current {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
  }
  @media (hover: hover) {
    .emoji:hover {
      background: var(--hover, rgba(127, 127, 127, 0.12));
    }
  }
  .none {
    grid-column: 1 / -1;
    margin: 12px;
    color: var(--text-muted);
    font-size: 13px;
  }
</style>
