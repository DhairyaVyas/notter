<script lang="ts">
  // Settings → AI: the optional AI add-on (downloaded on demand) that lets
  // Claude (desktop app or Claude Code) search and read your notes.
  import { onMount } from 'svelte'
  import { api, call, isTauri } from '../api'
  import { copyText } from '../share'
  import { store } from '../store.svelte'
  import Icon from './Icon.svelte'

  interface AiStatus {
    supported: boolean
    installed: boolean
    version: string | null
    appVersion: string
    path: string
    claudeDesktopFound: boolean
    claudeDesktopConnected: boolean
    claudeCodeCommand: string
    wslCommand: string | null
  }

  let st = $state<AiStatus | null>(null)
  let busy = $state<string | null>(null)
  let msg = $state<{ ok: boolean; text: string } | null>(null)
  const desktopApp = $derived(store.info?.canChooseFolder ?? false)

  onMount(() => void refresh())

  async function refresh() {
    if (!isTauri) {
      st = {
        supported: true,
        installed: false,
        version: null,
        appVersion: '0.0.0',
        path: '/mock/addons/notter-mcp',
        claudeDesktopFound: true,
        claudeDesktopConnected: false,
        claudeCodeCommand: 'claude mcp add --scope user notter -- /mock/addons/notter-mcp',
        wslCommand: null,
      }
      return
    }
    try {
      st = await call<AiStatus>('ai_status')
    } catch (e) {
      msg = { ok: false, text: String(e) }
    }
  }

  async function run(label: string, cmd: string, args: Record<string, unknown> = {}, done?: string) {
    busy = label
    msg = null
    try {
      st = await call<AiStatus>(cmd, args)
      if (done) msg = { ok: true, text: done }
    } catch (e) {
      msg = { ok: false, text: String(e) }
    } finally {
      busy = null
    }
  }

  // ---- smart search ----
  let smartBusy = $state(false)
  let smartMsg = $state<{ ok: boolean; text: string } | null>(null)
  const sm = $derived(store.smart)
  const mb = (n: number) => `${(n / 1_000_000).toFixed(n < 10_000_000 ? 1 : 0)} MB`

  async function smartRun(f: () => Promise<unknown>, done: string) {
    smartBusy = true
    smartMsg = null
    try {
      await f()
      store.smart = await api.smartStatus()
      smartMsg = { ok: true, text: done }
    } catch (e) {
      smartMsg = { ok: false, text: String(e) }
    } finally {
      smartBusy = false
    }
  }

  async function copy(text: string) {
    await copyText(text)
    store.notify('Copied')
  }
</script>

<section>
  <h3>Smart search</h3>
  <p class="muted">
    Find notes by related words, not just the same ones: “teeth” finds your “Dentist” note, “fitness” your “Workout”. It
    works offline on this device with a small language model (a one-time {sm ? mb(sm.downloadSize) : '31 MB'} download, MIT
    licence). Results show up under <b>Similar Meaning</b> when you search. It knows words, not ideas: “trip” won't find
    a note that only talks about flights and a hotel. Works best with English.
  </p>
  <div class="card">
    <span class="badge-icon"><Icon name="search" size={20} /></span>
    <div class="card-text">
      <b>Smart search</b>
      <span class="muted small">
        {#if sm?.busy === 'downloading'}Downloading… {mb(sm.done)} of {mb(sm.total)}
        {:else if sm?.busy === 'indexing'}Getting your notes ready… {sm.done.toLocaleString()} of {sm.total.toLocaleString()}
        {:else if sm?.ready}On · {sm.indexed.toLocaleString()} notes ready
        {:else if sm?.installed}Downloaded, starting…
        {:else}Off{/if}
      </span>
      {#if sm?.busy}
        <div class="bar-track"><div class="bar-fill" style:width="{Math.round((100 * sm.done) / Math.max(1, sm.total))}%"></div></div>
      {/if}
    </div>
    {#if sm?.installed}
      <button class="secondary small" disabled={smartBusy || !!sm?.busy} onclick={() => smartRun(() => api.smartRemove(), 'Smart search removed.')}>Remove</button>
    {:else}
      <button class="primary small" disabled={smartBusy || !!sm?.busy} onclick={() => smartRun(() => api.smartInstall(), 'Smart search is on.')}>{smartBusy ? 'Downloading…' : 'Turn On'}</button>
    {/if}
  </div>
  {#if sm?.error}<p class="err">{sm.error}</p>{/if}
  {#if smartMsg}<p class={smartMsg.ok ? 'ok' : 'err'} role="status">{smartMsg.text}</p>{/if}
</section>

<section>
  <h3>AI connection</h3>
  <p class="muted">
    Let the Claude desktop app or Claude Code search and read your notes, so you can ask things like “what did I
    write about the trip?” or “summarise my meeting notes from this week”. It's an optional add-on (a small download),
    so the app itself stays small. Nothing is sent anywhere unless you use it from an AI app.
  </p>

  {#if !desktopApp}
    <p class="muted">The AI connection is available in the desktop app (Windows, Mac, Linux).</p>
  {:else if !st}
    <p class="muted">Checking…</p>
  {:else if !st.supported}
    <p class="muted">The add-on isn't available for this computer yet.</p>
  {:else}
    <div class="card">
      <span class="badge-icon"><Icon name="puzzle" size={20} /></span>
      <div class="card-text">
        <b>AI add-on</b>
        <span class="muted small">
          {#if st.installed}Installed{st.version ? ` (version ${st.version})` : ''}{:else}Not installed{/if}
        </span>
      </div>
      {#if st.installed}
        {#if st.version && st.version !== st.appVersion}
          <button class="secondary small" disabled={!!busy} onclick={() => run('install', 'ai_install', {}, 'Updated.')}>{busy === 'install' ? 'Updating…' : 'Update'}</button>
        {/if}
        <button class="secondary small" disabled={!!busy} onclick={() => run('remove', 'ai_remove', {}, 'Removed.')}>{busy === 'remove' ? 'Removing…' : 'Remove'}</button>
      {:else}
        <button class="primary small" disabled={!!busy} onclick={() => run('install', 'ai_install', {}, 'Installed. Now connect an AI app below.')}>{busy === 'install' ? 'Downloading…' : 'Install'}</button>
      {/if}
    </div>

    {#if st.installed}
      <h4>Claude desktop app</h4>
      {#if st.claudeDesktopConnected}
        <p class="muted">Connected. In Claude, quit the app completely (also from the system tray) and open it again once; then ask about your notes.</p>
        <div class="row">
          <button class="secondary small" disabled={!!busy} onclick={() => run('cd', 'ai_connect_claude_desktop', { connect: false }, 'Disconnected. Restart Claude.')}>Disconnect</button>
        </div>
      {:else if st.claudeDesktopFound}
        <div class="row">
          <button class="primary small" disabled={!!busy} onclick={() => run('cd', 'ai_connect_claude_desktop', { connect: true }, 'Connected. Quit Claude completely and open it again.')}>Connect to Claude</button>
        </div>
      {:else}
        <p class="muted">The Claude desktop app wasn't found. Install it from claude.ai/download, then come back here.</p>
      {/if}

      <h4>Claude Code</h4>
      <p class="muted">Run this once in a terminal:</p>
      <div class="cmd">
        <code>{st.claudeCodeCommand}</code>
        <button class="icon-btn small" onclick={() => copy(st!.claudeCodeCommand)} aria-label="Copy command" title="Copy"><Icon name="copy" size={15} /></button>
      </div>
      {#if st.wslCommand}
        <p class="muted">If you use Claude Code inside WSL (Ubuntu on Windows), use this one there instead:</p>
        <div class="cmd">
          <code>{st.wslCommand}</code>
          <button class="icon-btn small" onclick={() => copy(st!.wslCommand!)} aria-label="Copy WSL command" title="Copy"><Icon name="copy" size={15} /></button>
        </div>
      {/if}

      <h4>Permissions</h4>
      <label class="toggle">
        <input type="checkbox" checked={store.settings?.aiAllowEdits} onchange={(e) => store.updateSettings({ aiAllowEdits: e.currentTarget.checked })} />
        <span>Allow AI apps to create and edit notes (not just read them)</span>
      </label>
      <p class="muted">
        Off by default. Even when it's on, AI apps can't delete notes, and locked notes stay unreadable to them. After
        changing this, restart the AI app.
      </p>
    {/if}
  {/if}
  {#if msg}<p class={msg.ok ? 'ok' : 'err'} role="status">{msg.text}</p>{/if}
</section>

<style>
  section {
    padding: 14px 0;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 0.95rem;
  }

  h4 {
    margin: 18px 0 6px;
    font-size: 0.88rem;
  }

  .muted {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .small {
    margin: 0;
    font-size: 0.8rem;
  }

  .card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px;
    border-radius: 12px;
    background: var(--field);
  }

  .badge-icon {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent);
    flex-shrink: 0;
  }

  .card-text {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 0.9rem;
  }

  .bar-track {
    height: 4px;
    margin-top: 6px;
    border-radius: 2px;
    background: var(--surface);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
    transition: width 300ms ease;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .cmd {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 10px;
    padding: 6px 6px 6px 10px;
    border-radius: 8px;
    background: var(--field);
  }

  .cmd code {
    flex: 1;
    min-width: 0;
    font: 0.78rem/1.5 ui-monospace, 'Cascadia Mono', Consolas, monospace;
    word-break: break-all;
    user-select: text;
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 8px 0;
    font-size: 0.9rem;
  }

  .toggle input {
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
  }

  .ok,
  .err {
    margin: 12px 0 0;
    font-size: 0.85rem;
  }

  .ok {
    color: var(--text-muted);
  }

  .err {
    color: var(--danger);
    user-select: text;
  }
</style>
