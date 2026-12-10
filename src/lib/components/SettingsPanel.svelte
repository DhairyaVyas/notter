<script lang="ts">
  import { onMount } from 'svelte'
  import { NOTE_FONTS, NOTE_FONT_GROUPS } from '../fonts'
  import { api, call, type Settings, type Snippet, type SyncSettings } from '../api'
  import { MIN_NEW_PASSPHRASE, passphraseStrength } from '../passphrase'
  import { DATE_PRESETS, TIME_PRESETS, formatDate } from '../editor'
  import { store, type SettingsTab } from '../store.svelte'
  import AddonSettings from './AddonSettings.svelte'
  import AndroidFolderSettings from './AndroidFolderSettings.svelte'
  import BackgroundSyncSettings from './BackgroundSyncSettings.svelte'
  import AiSettings from './AiSettings.svelte'
  import CaptureSettings from './CaptureSettings.svelte'
  import Icon from './Icon.svelte'
  import LockSettings from './LockSettings.svelte'
  import TemplateSettings from './TemplateSettings.svelte'
  import { backUpAllNotes } from '../backup'
  import AutoBackupSettings from './AutoBackupSettings.svelte'
  import { checkForUpdates } from '../updates.svelte'
  import ReminderSettings from './ReminderSettings.svelte'

  const tabs: { id: SettingsTab; label: string; icon: string }[] = [
    { id: 'general', label: 'General', icon: 'gear' },
    { id: 'editor', label: 'Editor', icon: 'text' },
    { id: 'snippets', label: 'Snippets', icon: 'command' },
    { id: 'sync', label: 'Sync', icon: 'cloud' },
    { id: 'lock', label: 'Locked Notes', icon: 'lock' },
    { id: 'ai', label: 'AI', icon: 'sparkle' },
    { id: 'addons', label: 'Add-ons', icon: 'puzzle' },
    { id: 'backup', label: 'Backup', icon: 'download' },
    { id: 'about', label: 'About', icon: 'notes' },
  ]
  const sample = new Date(2026, 10, 28, 14, 5, 9)

  // ---- snippets (edited locally, saved when a field loses focus) ----
  let snippets = $state<Snippet[]>(structuredClone($state.snapshot((store.settings as Settings).snippets ?? [])))
  function saveSnippets() {
    const clean = snippets
      .map((x) => ({ trigger: x.trigger.trim().replace(/^\/+/, '').replace(/\s+/g, '-'), text: x.text }))
      .filter((x) => x.trigger)
    void store.updateSettings({ snippets: clean })
  }
  function addSnippet() {
    snippets = [...snippets, { trigger: '', text: '' }]
  }
  function removeSnippet(i: number) {
    snippets = snippets.filter((_, k) => k !== i)
    saveSnippets()
  }

  const s = $derived(store.settings as Settings)
  const isMac = $derived(store.info?.platform === 'macos')
  /** Phones have no keyboard shortcuts: their hints say where to tap instead. */
  const isPhone = $derived(store.info?.platform === 'android' || store.info?.platform === 'ios')

  const swatches = ['#d9772b', '#c2553a', '#c79a2a', '#5b8c5a', '#3f7cac', '#8a63b8', '#cf5a80', '#6f6a63']

  // ---- sync form (local copy until saved) ----
  let sync = $state<SyncSettings>({ ...(store.settings as Settings).sync })
  let secret = $state('')
  let passphrase = $state('')
  let deviceName = $state((store.settings as Settings).deviceName)
  let saved = $state<{ secret: boolean; passphrase: boolean }>({ secret: false, passphrase: false })
  let syncMsg = $state<{ ok: boolean; text: string } | null>(null)
  const strength = $derived(passphraseStrength(passphrase))
  let busy = $state(false)
  let showHelp = $state(false)
  let showAdvanced = $state(false)
  let updateMsg = $state<string | null>(null)
  // The saved password or key is only used for the server it was saved for (sync.rs `same_server`).
  const sameServer = $derived.by(() => {
    const a = sync
    const b = store.settings?.sync
    const t = (v: string | undefined) => (v ?? '').trim().replace(/\/+$/, '')
    if (!b || a.provider !== b.provider) return false
    if (a.provider === 's3')
      return t(a.s3Endpoint) === t(b.s3Endpoint) && t(a.s3Bucket) === t(b.s3Bucket) && t(a.s3AccessKey) === t(b.s3AccessKey)
    return t(a.webdavUrl) === t(b.webdavUrl) && t(a.webdavUsername) === t(b.webdavUsername)
  })
  const secretHint = $derived(
    !saved.secret ? '' : sameServer ? 'Saved securely — leave empty to keep' : 'Enter it again for this server',
  )

  onMount(() => {
    call<{ secret: boolean; passphrase: boolean }>('sync_secrets_saved')
      .then((r) => (saved = r))
      .catch(() => {})
  })

  function close() {
    store.settingsOpen = false
  }

  function pickTab(id: SettingsTab) {
    store.settingsTab = id
  }

  async function changeFolder() {
    try {
      // The system's folder picker, shown by the app (not this page).
      const p = await api.pickNotesFolder()
      if (!p) return
      await store.flushEditor?.()
      const later = await store.chooseFolder()
      store.selectedId = null
      store.notify(later ? 'Notes folder changed. Its pictures show again after you restart Notter.' : 'Notes folder changed')
    } catch (e) {
      store.showError(e)
    }
  }

  function payload() {
    return {
      config: { ...sync },
      secret: secret || null,
      passphrase: sync.encryption ? passphrase || null : null,
      deviceName,
    }
  }

  async function testConnection() {
    busy = true
    syncMsg = null
    try {
      const msg = await call<string>('sync_test', payload())
      syncMsg = { ok: true, text: msg }
    } catch (e) {
      syncMsg = { ok: false, text: String(e) }
    } finally {
      busy = false
    }
  }

  async function saveSync() {
    busy = true
    syncMsg = null
    try {
      const next = await call<Settings>('sync_configure', payload())
      store.settings = next
      secret = ''
      passphrase = ''
      saved = await call('sync_secrets_saved')
      syncMsg = { ok: true, text: sync.provider === 'none' ? 'Sync turned off.' : 'Saved. Syncing now…' }
    } catch (e) {
      syncMsg = { ok: false, text: String(e) }
    } finally {
      busy = false
    }
  }

  async function importFolder() {
    try {
      let n: number
      if (store.info?.platform === 'android') {
        n = await call<number>('import_folder_android')
      } else {
        // The app asks for the folder itself.
        const imported = await api.importFolder()
        if (imported === null) return
        n = imported
      }
      store.applySnapshot(await api.listNotes())
      store.notify(`Imported ${n} note${n === 1 ? '' : 's'}`)
    } catch (e) {
      store.showError(e)
    }
  }

  async function checkUpdates() {
    updateMsg = 'Checking…'
    try {
      updateMsg = await checkForUpdates()
    } catch (e) {
      updateMsg = String(e)
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && !store.dialog && close()} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={close}></div>
<div class="panel" role="dialog" aria-modal="true" aria-labelledby="settings-title">
  <header>
    <h2 id="settings-title">Settings</h2>
    <button class="icon-btn" onclick={close} aria-label="Close settings"><Icon name="x" /></button>
  </header>

  <div class="body">
    <div class="tabs" role="tablist" aria-label="Settings sections">
      {#each tabs as t (t.id)}
        <button role="tab" aria-selected={store.settingsTab === t.id} class:on={store.settingsTab === t.id} onclick={() => pickTab(t.id)}>
          <Icon name={t.icon} size={16} /><span>{t.label}</span>
        </button>
      {/each}
    </div>

    <div class="content" role="tabpanel">
      {#if store.settingsTab === 'general'}
        {#if store.info?.canChooseFolder}
          <section>
            <h3>Notes folder</h3>
            <p class="muted">Every note is a Markdown file in this folder. Folders in the app are real folders here.</p>
            <div class="path" title={s.notesFolder ?? ''}>{s.notesFolder}</div>
            <div class="row">
              <button class="secondary small" onclick={changeFolder}>Change…</button>
              <button class="secondary small" onclick={() => api.showNotesFolder().catch((e) => store.showError(e))}>Show Notes Folder</button>
            </div>
          </section>
        {:else if store.info?.platform === 'android'}
          <AndroidFolderSettings />
        {/if}

        <CaptureSettings />

        <TemplateSettings />

        <section>
          <h3>Backup</h3>
          <p class="muted">
            One .zip file with every note, folder and attachment, to keep somewhere safe{store.info?.platform === 'android' ? ' (it opens the share sheet)' : ''}.
            A single folder: {store.info?.platform === 'android' ? 'press and hold it' : 'right-click it'} → Export Folder as Zip.
          </p>
          <div class="row">
            <button class="secondary small" onclick={() => backUpAllNotes()}><Icon name="download" size={15} /> Back Up All Notes…</button>
          </div>
          <AutoBackupSettings />
        </section>
        <ReminderSettings />

        <section>
          <h3>Appearance</h3>
          <div class="field">
            <span>Theme</span>
            <div class="segmented" role="radiogroup" aria-label="Theme">
              {#each [['system', 'System'], ['light', 'Light'], ['dark', 'Dark']] as [value, label] (value)}
                <button role="radio" aria-checked={s.theme === value} class:on={s.theme === value} onclick={() => store.updateSettings({ theme: value })}>{label}</button>
              {/each}
            </div>
          </div>
          <div class="field">
            <span>Accent colour</span>
            <div class="swatches" role="radiogroup" aria-label="Accent colour">
              {#each swatches as c (c)}
                <button
                  class="swatch"
                  class:on={s.accent.toLowerCase() === c}
                  style:background={c}
                  role="radio"
                  aria-checked={s.accent.toLowerCase() === c}
                  aria-label="Colour {c}"
                  onclick={() => store.updateSettings({ accent: c })}
                ></button>
              {/each}
              <label class="swatch custom" title="Custom colour">
                <input type="color" value={s.accent} onchange={(e) => store.updateSettings({ accent: e.currentTarget.value })} aria-label="Custom accent colour" />
              </label>
            </div>
          </div>
        </section>

        <section>
          <h3>Note list</h3>
          <div class="field">
            <span>Sort by</span>
            <select value={s.sortBy} onchange={(e) => store.updateSettings({ sortBy: e.currentTarget.value })} aria-label="Sort notes by">
              <option value="updated">Date edited</option>
              <option value="created">Date created</option>
              <option value="title">Title</option>
            </select>
          </div>
          <div class="field">
            <span>Order</span>
            <select value={s.sortReverse ? 'rev' : 'fwd'} onchange={(e) => store.updateSettings({ sortReverse: e.currentTarget.value === 'rev' })} aria-label="Order">
              <option value="fwd">{s.sortBy === 'title' ? 'A to Z' : 'Newest first'}</option>
              <option value="rev">{s.sortBy === 'title' ? 'Z to A' : 'Oldest first'}</option>
            </select>
          </div>
          <label class="toggle">
            <input type="checkbox" checked={s.groupByDate} disabled={s.sortBy === 'title'} onchange={(e) => store.updateSettings({ groupByDate: e.currentTarget.checked })} />
            <span>Group notes by date (Today, Previous 7 Days, …)</span>
          </label>
          <div class="field">
            <span>Show each note's folder</span>
            <select value={s.listFolderLabels} onchange={(e) => store.updateSettings({ listFolderLabels: e.currentTarget.value })} aria-label="Show each note's folder">
              <option value="auto">In search results and All Notes</option>
              <option value="always">Always</option>
              <option value="never">Never</option>
            </select>
          </div>
          <label class="toggle">
            <input type="checkbox" checked={s.showNotePath} onchange={(e) => store.updateSettings({ showNotePath: e.currentTarget.checked })} />
            <span>Show the folder path above the open note</span>
          </label>
        </section>
      {:else if store.settingsTab === 'editor'}
        <section>
          <h3>Text</h3>
          <div class="field">
            <span>Size</span>
            <div class="size-row">
              <button class="icon-btn small" onclick={() => store.updateSettings({ noteFontSize: Math.max(12, (s.noteFontSize || 16) - 1) })} aria-label="Smaller text">A−</button>
              <span class="size-value">{s.noteFontSize || 16}px</span>
              <button class="icon-btn small" onclick={() => store.updateSettings({ noteFontSize: Math.min(28, (s.noteFontSize || 16) + 1) })} aria-label="Larger text">A+</button>
            </div>
          </div>
          <div class="field">
            <span>Font</span>
            <select value={NOTE_FONTS.some((f) => f.id === s.noteFont) ? s.noteFont : 'system'} onchange={(e) => store.updateSettings({ noteFont: e.currentTarget.value })} aria-label="Font">
              {#each NOTE_FONT_GROUPS as g (g)}
                <optgroup label={g}>
                  {#each NOTE_FONTS.filter((f) => f.group === g) as f (f.id)}<option value={f.id}>{f.label}</option>{/each}
                </optgroup>
              {/each}
            </select>
          </div>
          <p class="font-preview" aria-hidden="true">
            <b>Shopping list</b> for the <i>weekend</i>: apples, coffee, 2 × bread, café au lait. 1234567890
          </p>
          <div class="field">
            <span>Line width</span>
            <select value={s.noteWidth} onchange={(e) => store.updateSettings({ noteWidth: e.currentTarget.value })} aria-label="Line width">
              <option value="narrow">Narrow</option>
              <option value="normal">Normal</option>
              <option value="wide">Wide</option>
              <option value="full">Full width</option>
            </select>
          </div>
          {#if isPhone}
            <p class="muted">To make everything bigger or smaller, use your phone's Settings → Display → Display size and text.</p>
          {:else}
            <p class="muted">The whole app can be made bigger or smaller with {isMac ? '⌘ +' : 'Ctrl + +'} and {isMac ? '⌘ −' : 'Ctrl + −'} ({isMac ? '⌘0' : 'Ctrl+0'} resets). Now {Math.round((s.zoom || 1) * 100)}%.</p>
          {/if}
        </section>

        <section>
          <h3>Editing</h3>
          <div class="field">
            <span>Formatting bar</span>
            <div class="segmented" role="radiogroup" aria-label="Formatting bar">
              {#each [['simple', 'Simple'], ['full', 'Every button']] as [value, label] (value)}
                <button role="radio" aria-checked={(s.toolbar ?? 'simple') === value} class:on={(s.toolbar ?? 'simple') === value} onclick={() => store.updateSettings({ toolbar: value as 'simple' | 'full' })}>{label}</button>
              {/each}
            </div>
          </div>
          <p class="muted">
            Simple: the four list types are behind the checklist button, and tables, links, pictures, files and sketches behind <b>+</b>.
            {isPhone ? 'Tap either to see them.' : 'Point at either to see them; a click on the list button makes a checklist.'}
          </p>
{#if !isPhone}
          <div class="field">
            <span>{isMac ? '⌘A' : 'Ctrl+A'} selects</span>
            <select value={s.selectAll} onchange={(e) => store.updateSettings({ selectAll: e.currentTarget.value })} aria-label="Select all">
              <option value="progressive">Paragraph, then note, then everything</option>
              <option value="all">Everything at once</option>
            </select>
          </div>
          <p class="muted">Step by step: the first press selects the paragraph, the second the whole note without its title, the third everything.</p>
          {/if}
          <label class="toggle">
            <input type="checkbox" checked={s.linkTitles ?? true} onchange={(e) => store.updateSettings({ linkTitles: e.currentTarget.checked })} />
            <span>Show page titles for pasted links</span>
          </label>
          <p class="muted">Paste a web address and the link shows the page's name (Google Maps links show the place, like “📍 Oludeniz Beach”). Undo{isPhone ? '' : ` (${isMac ? '⌘Z' : 'Ctrl+Z'})`} brings the address back.</p>
          <label class="toggle">
            <input type="checkbox" checked={s.smartDates ?? true} onchange={(e) => store.updateSettings({ smartDates: e.currentTarget.checked })} />
            <span>Smart dates</span>
          </label>
          <p class="muted">Dates you write, like “25 Dec 5pm”, “next Friday” or “25/12/2026”, get a dotted underline. {isPhone ? 'Tap' : 'Click'} one to turn it into a reminder, a countdown or a “days since” counter.</p>
        </section>

        <section>
          <h3>Outline</h3>
          <label class="toggle">
            <input type="checkbox" checked={s.outlineVisible} onchange={(e) => store.updateSettings({ outlineVisible: e.currentTarget.checked })} />
            <span>{#if isPhone}Show an outline of the note's headings beside it when the phone is sideways{:else}Show an outline of the note's headings ({isMac ? '⌘⇧O' : 'Ctrl+Shift+O'}){/if}</span>
          </label>
          {#if isPhone}<p class="muted">With the phone upright, the outline is in a note's ••• menu.</p>{/if}
          <div class="field">
            <span>Position</span>
            <div class="segmented" role="radiogroup" aria-label="Outline position">
              {#each [['left', 'Left'], ['right', 'Right']] as [value, label] (value)}
                <button role="radio" aria-checked={s.outlineSide === value} class:on={s.outlineSide === value} onclick={() => store.updateSettings({ outlineSide: value })}>{label}</button>
              {/each}
            </div>
          </div>
        </section>

        <section>
          <h3>Dates and times</h3>
          <p class="muted">Used by /today, /date, /time and /datetime in a note.</p>
          <div class="field">
            <span>Date</span>
            <select value={DATE_PRESETS.some((p) => p === s.dateFormat) ? s.dateFormat : 'custom'} onchange={(e) => e.currentTarget.value !== 'custom' && store.updateSettings({ dateFormat: e.currentTarget.value })} aria-label="Date format">
              {#each DATE_PRESETS as p (p)}<option value={p}>{formatDate(sample, p)}</option>{/each}
              <option value="custom">Custom…</option>
            </select>
          </div>
          <div class="field">
            <span>Time</span>
            <select value={TIME_PRESETS.some((p) => p === s.timeFormat) ? s.timeFormat : 'custom'} onchange={(e) => e.currentTarget.value !== 'custom' && store.updateSettings({ timeFormat: e.currentTarget.value })} aria-label="Time format">
              {#each TIME_PRESETS as p (p)}<option value={p}>{formatDate(sample, p)}</option>{/each}
              <option value="custom">Custom…</option>
            </select>
          </div>
          <label class="form-line"><span>Date pattern</span><input type="text" value={s.dateFormat} onchange={(e) => store.updateSettings({ dateFormat: e.currentTarget.value || 'D MMM YYYY' })} spellcheck="false" /></label>
          <label class="form-line"><span>Time pattern</span><input type="text" value={s.timeFormat} onchange={(e) => store.updateSettings({ timeFormat: e.currentTarget.value || 'HH:mm' })} spellcheck="false" /></label>
          <p class="muted">Today looks like <b>{formatDate(new Date(), s.dateFormat)} {formatDate(new Date(), s.timeFormat)}</b>. Patterns: YYYY year, MMMM/MMM/MM month, DD/D day, dddd weekday, HH/hh hours, mm minutes, A AM/PM, [text] as is.</p>
          <div class="field">
            <span>Weeks start on</span>
            <div class="segmented" role="radiogroup" aria-label="Weeks start on">
              {#each [[1, 'Monday'], [0, 'Sunday']] as [value, label] (value)}
                <button role="radio" aria-checked={s.weekStartsOn === value} class:on={s.weekStartsOn === value} onclick={() => store.updateSettings({ weekStartsOn: value })}>{label}</button>
              {/each}
            </div>
          </div>
        </section>

        <section>
          <h3>Math</h3>
          <label class="toggle">
            <input type="checkbox" checked={s.mathEnabled} onchange={(e) => store.updateSettings({ mathEnabled: e.currentTarget.checked })} />
            <span>Show results for lines ending in “=”</span>
          </label>
          <label class="toggle">
            <input type="checkbox" checked={s.currencyEnabled} disabled={!s.mathEnabled} onchange={(e) => store.updateSettings({ currencyEnabled: e.currentTarget.checked })} />
            <span>Currency conversion (downloads daily exchange rates)</span>
          </label>
          <p class="muted">Try “rent = 1450”, then “rent * 12 =”, “15% of 80 =”, or “5 km to miles =”. {isPhone ? 'Tap a result' : 'Press Tab or click a result'} to write it into the note. Each note can turn math off from its ••• menu.</p>
        </section>
      {:else if store.settingsTab === 'snippets'}
        <section>
          <h3>Snippets</h3>
          <p class="muted">
            Your own slash commands. Type <b>/</b> and the name in a note to insert the text. Markdown works (lists,
            checklists, headings). Placeholders: <code>{'{date}'}</code>, <code>{'{time}'}</code>, <code>{'{datetime}'}</code>, and <code>{'{cursor}'}</code> for where the cursor ends up.
          </p>
          {#each snippets as sn, i (i)}
            <div class="snippet">
              <div class="snippet-head">
                <span class="slash">/</span>
                <input type="text" bind:value={sn.trigger} onblur={saveSnippets} placeholder="name" aria-label="Snippet name" spellcheck="false" />
                <button class="icon-btn small" onclick={() => removeSnippet(i)} aria-label="Remove snippet" title="Remove"><Icon name="trash" size={15} /></button>
              </div>
              <textarea bind:value={sn.text} onblur={saveSnippets} rows="4" placeholder="Text to insert" aria-label="Snippet text" spellcheck="false"></textarea>
            </div>
          {/each}
          <div class="row"><button class="secondary small" onclick={addSnippet}><Icon name="plus" size={15} /> Add Snippet</button></div>
          <p class="muted">Built-in commands: /today, /date (calendar), /time, /datetime, /tomorrow, /yesterday, /checklist, /table, /code, /quote, /divider, /heading and more.</p>
        </section>
      {:else if store.settingsTab === 'sync'}
        <section>
          <h3>Sync</h3>
          <p class="muted">Keep notes in sync between your devices using your own free storage. Your notes are never sent anywhere else.</p>
          <div class="segmented wide" role="radiogroup" aria-label="Sync method">
            {#each [['none', 'Off'], ['s3', 'Cloudflare R2 / S3'], ['webdav', 'WebDAV']] as [value, label] (value)}
              <button role="radio" aria-checked={sync.provider === value} class:on={sync.provider === value} onclick={() => (sync.provider = value as SyncSettings['provider'])}>{label}</button>
            {/each}
          </div>

          {#if sync.provider === 's3'}
            <div class="form">
              <label><span>Endpoint</span><input type="url" bind:value={sync.s3Endpoint} placeholder="https://ACCOUNT_ID.r2.cloudflarestorage.com" spellcheck="false" /></label>
              <label><span>Bucket</span><input type="text" bind:value={sync.s3Bucket} placeholder="my-notes" spellcheck="false" /></label>
              <label><span>Access Key ID</span><input type="text" bind:value={sync.s3AccessKey} spellcheck="false" autocomplete="off" /></label>
              <label><span>Secret Access Key</span><input type="password" bind:value={secret} placeholder={secretHint} autocomplete="off" /></label>
              {#if showAdvanced}
                <label><span>Region</span><input type="text" bind:value={sync.s3Region} placeholder="auto" spellcheck="false" /></label>
                <label><span>Folder in bucket</span><input type="text" bind:value={sync.s3Prefix} placeholder="(optional)" spellcheck="false" /></label>
              {:else}
                <button class="link-btn small-link" onclick={() => (showAdvanced = true)}>Advanced options</button>
              {/if}
            </div>
            <button class="link-btn small-link" onclick={() => (showHelp = !showHelp)}>{showHelp ? 'Hide' : 'How do I get these? (free Cloudflare R2 bucket)'}</button>
            {#if showHelp}
              <ol class="help">
                <li>Go to <b>dash.cloudflare.com</b> and create a free account (or sign in).</li>
                <li>In the left menu, open <b>R2 Object Storage</b>. The first time, Cloudflare asks you to activate R2 and add a payment method. The free plan includes 10&nbsp;GB, far more than notes need, so you won't be charged.</li>
                <li>Click <b>Create bucket</b>. Name it e.g. <code>my-notes</code>, keep the default location, and click <b>Create bucket</b>.</li>
                <li>Go back to <b>R2 Object Storage</b> and click <b>Manage API tokens</b> (top right) → <b>Create API token</b> (or <b>Create Account API token</b>).</li>
                <li>Give it a name, choose permission <b>Object Read &amp; Write</b>, and under <b>Specify bucket(s)</b> pick only your notes bucket. Click <b>Create</b>.</li>
                <li>Copy the <b>Access Key ID</b>, the <b>Secret Access Key</b> (shown only once!) and the endpoint that looks like <code>https://…r2.cloudflarestorage.com</code> into the fields above.</li>
                <li>Click <b>Test Connection</b>, then <b>Save &amp; Sync</b>. Do the same on your other devices with the same details.</li>
              </ol>
            {/if}
          {:else if sync.provider === 'webdav'}
            <div class="form">
              <label><span>Server URL</span><input type="url" bind:value={sync.webdavUrl} placeholder="https://example.com/remote.php/dav/files/me/Notes" spellcheck="false" /></label>
              <label><span>Username</span><input type="text" bind:value={sync.webdavUsername} spellcheck="false" autocomplete="off" /></label>
              <label><span>Password</span><input type="password" bind:value={secret} placeholder={secretHint} autocomplete="off" /></label>
            </div>
          {/if}

          {#if sync.provider !== 'none'}
            <label class="toggle">
              <input type="checkbox" bind:checked={sync.encryption} />
              <span>End-to-end encryption</span>
            </label>
            {#if sync.encryption}
              <p class="warn">
                With encryption on, the copy in your storage is scrambled with your passphrase. You (and anyone else) can
                no longer read or download the notes from the bucket directly: only this app, with the same passphrase on
                every device, can read them. If you forget the passphrase, the synced copy can't be recovered (your local
                notes are not affected).
              </p>
              <label class="form-line"><span>Passphrase</span><input type="password" bind:value={passphrase} placeholder={saved.passphrase ? 'Saved securely — leave empty to keep' : `At least ${MIN_NEW_PASSPHRASE} characters`} autocomplete="new-password" aria-describedby="passphrase-strength" /></label>
              {#if passphrase}
                <p id="passphrase-strength" class="strength s{strength.level}" role="status">
                  <span class="bars" aria-hidden="true"><i></i><i></i><i></i></span>
                  <b>{strength.label}.</b> {strength.hint}
                </p>
              {/if}
            {/if}
            <label class="form-line"><span>This device's name</span><input type="text" bind:value={deviceName} placeholder="Laptop" /></label>
          {/if}

          <div class="row">
            {#if sync.provider !== 'none'}
              <button class="secondary small" onclick={testConnection} disabled={busy}>Test Connection</button>
            {/if}
            <button class="primary small" onclick={saveSync} disabled={busy}>{sync.provider === 'none' ? 'Save' : 'Save & Sync'}</button>
          </div>
          {#if syncMsg}<p class={syncMsg.ok ? 'ok' : 'err'} role="status">{syncMsg.text}</p>{/if}
        </section>
        {#if store.info?.platform === 'android' && (store.settings as Settings).sync.provider !== 'none'}
          <BackgroundSyncSettings />
        {/if}
      {:else if store.settingsTab === 'lock'}
        <LockSettings />
      {:else if store.settingsTab === 'ai'}
        <AiSettings />
      {:else if store.settingsTab === 'addons'}
        <AddonSettings />
      {:else if store.settingsTab === 'backup'}
        <section>
          <h3>Import &amp; export</h3>
          <p class="muted">
            {#if isPhone}A copy of all your notes in one step, to keep somewhere safe.{:else}Your notes are already plain files in your notes folder, so any backup tool works. These make a copy in one step.{/if}
          </p>
          <div class="row">
            <button class="secondary small" onclick={() => backUpAllNotes()}><Icon name="download" size={15} /> Back Up All Notes…</button>
            <button class="secondary small" onclick={importFolder}><Icon name="upload" size={15} /> Import a Folder of .md Files</button>
          </div>
        </section>
      {:else}
        <section>
          <h3>About</h3>
          <p class="muted">
            {store.info?.name} {store.info?.version}{#if store.startupMs} · started in {store.startupMs} ms{/if}
          </p>
          {#if !store.solo}
            <div class="row">
              <button class="secondary small" onclick={checkUpdates}>Check for Updates</button>
              {#if updateMsg}<span class="muted">{updateMsg}</span>{/if}
            </div>
          {/if}
          {#if isPhone}
            <p class="muted spaced">A new version is offered at the top of the screen; it downloads from the release page. To see everything Notter can do, open a note and tap ••• → All Commands.</p>
          {:else}
            <p class="muted spaced">Press <b>{isMac ? '⌘/' : 'Ctrl+/'}</b> anywhere to see every command and keyboard shortcut.</p>
          {/if}
        </section>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    background: rgba(0, 0, 0, 0.28);
    animation: fade 160ms ease-out;
  }

  .panel {
    position: fixed;
    z-index: 31;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(760px, calc(100vw - 24px));
    height: min(680px, calc(100vh - 40px));
    display: flex;
    flex-direction: column;
    border-radius: 16px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-lg);
    animation: pop 180ms ease-out;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 14px 6px 22px;
  }

  h2 {
    margin: 0;
    font-size: 1.15rem;
  }

  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 170px minmax(0, 1fr);
  }

  .tabs {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 4px 8px 16px 12px;
    overflow-y: auto;
  }

  .tabs button {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 7px 10px;
    border: 0;
    border-radius: 8px;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.88rem;
    text-align: left;
    cursor: pointer;
    white-space: nowrap;
  }

  .tabs button :global(svg) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .tabs button:hover {
    background: var(--hover);
  }

  .tabs button.on {
    background: var(--selected);
    font-weight: 600;
  }

  .tabs button.on :global(svg) {
    color: var(--accent);
  }

  .content {
    overflow-y: auto;
    padding: 0 22px 22px 10px;
  }

  .spaced {
    margin-top: 16px;
  }

  select {
    max-width: 60%;
    padding: 5px 8px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: 0.85rem;
  }

  .size-row {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .size-row .icon-btn {
    width: auto;
    padding: 0 8px;
    font-weight: 600;
  }

  .font-preview {
    margin: 2px 0 10px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--hover);
    border: 1px solid var(--border);
    font-family: var(--note-font, inherit);
    font-size: var(--note-font-size, 16px);
    line-height: 1.5;
  }

  .size-value {
    min-width: 42px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .snippet {
    display: grid;
    gap: 6px;
    margin: 10px 0;
    padding: 10px;
    border-radius: 10px;
    background: var(--field);
  }

  .snippet-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .slash {
    color: var(--text-muted);
    font-weight: 700;
  }

  .snippet-head input {
    flex: 1;
    min-width: 0;
  }

  .snippet textarea {
    width: 100%;
    resize: vertical;
    min-height: 70px;
    padding: 8px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font: 0.85rem/1.45 ui-monospace, 'Cascadia Mono', Consolas, monospace;
  }

  section {
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
  }

  section:last-child {
    border-bottom: 0;
  }

  h3 {
    margin: 0 0 8px;
    font-size: 0.95rem;
  }

  .muted {
    margin: 0 0 10px;
    color: var(--text-muted);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .path {
    padding: 8px 10px;
    border-radius: 8px;
    background: var(--field);
    font-family: ui-monospace, 'Cascadia Mono', Consolas, monospace;
    font-size: 0.8rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin-bottom: 10px;
    user-select: text;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }

  .row button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 8px 0;
    font-size: 0.9rem;
  }

  .segmented {
    display: inline-flex;
    padding: 2px;
    border-radius: 9px;
    background: var(--field);
  }

  .segmented.wide {
    display: flex;
    margin-bottom: 12px;
  }

  .segmented.wide button {
    flex: 1;
  }

  .segmented button {
    padding: 5px 12px;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: 0.85rem;
    cursor: pointer;
  }

  .segmented button.on {
    background: var(--surface);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.12);
    font-weight: 600;
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .swatch {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 0;
    padding: 0;
    cursor: pointer;
    box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.12);
  }

  .swatch.on {
    box-shadow:
      0 0 0 2px var(--surface),
      0 0 0 4px var(--text-muted);
  }

  .swatch.custom {
    position: relative;
    overflow: hidden;
    background: conic-gradient(#e66, #ec6, #6c6, #6ce, #66e, #c6e, #e66);
  }

  .swatch.custom input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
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

  .form {
    display: grid;
    gap: 8px;
    margin-bottom: 8px;
  }

  .form label,
  .form-line {
    display: grid;
    grid-template-columns: 140px 1fr;
    align-items: center;
    gap: 10px;
    font-size: 0.85rem;
    color: var(--text-muted);
  }

  .form-line {
    margin: 8px 0;
  }

  .form input,
  .form-line input {
    width: 100%;
    min-width: 0;
  }

  .small-link {
    font-size: 0.82rem;
    font-weight: 500;
    justify-self: start;
  }

  .help {
    margin: 10px 0;
    padding-left: 20px;
    font-size: 0.85rem;
    line-height: 1.55;
    color: var(--text);
  }

  .help li {
    margin-bottom: 6px;
  }

  .help code {
    font-size: 0.8rem;
  }

  .warn {
    margin: 4px 0 8px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--accent-soft);
    font-size: 0.83rem;
    line-height: 1.5;
  }

  /* Passphrase strength: three bars, coloured by level, then a short hint. */
  .strength {
    margin: -2px 0 8px;
    font-size: 0.8rem;
    line-height: 1.45;
    color: var(--text-muted);
  }

  .strength .bars {
    display: inline-flex;
    gap: 3px;
    margin-right: 6px;
    vertical-align: middle;
  }

  .strength .bars i {
    width: 18px;
    height: 4px;
    border-radius: 2px;
    background: var(--border);
  }

  .strength.s0 b,
  .strength.s1 b {
    color: var(--danger);
  }

  .strength.s1 .bars i:nth-child(1),
  .strength.s0 .bars i:nth-child(1) {
    background: var(--danger);
  }

  .strength.s2 .bars i:nth-child(-n + 2),
  .strength.s3 .bars i {
    background: var(--accent);
  }

  .ok,
  .err {
    margin: 10px 0 0;
    font-size: 0.85rem;
  }

  .ok {
    color: var(--text-muted);
  }

  .err {
    color: var(--danger);
    user-select: text;
  }

  @media (max-width: 640px) {
    .body {
      grid-template-columns: 1fr;
      grid-template-rows: auto 1fr;
    }

    .tabs {
      flex-direction: row;
      overflow-x: auto;
      padding: 0 12px 8px;
      scrollbar-width: none;
    }

    .content {
      padding: 0 16px 22px;
    }
  }

  @media (max-width: 520px) {
    .form label,
    .form-line {
      grid-template-columns: 1fr;
      gap: 4px;
    }

    .panel {
      width: 100vw;
      max-height: 100vh;
      height: 100%;
      border-radius: 0;
      top: 0;
      left: 0;
      transform: none;
      padding: max(env(safe-area-inset-top), var(--notter-inset-top, 0px))
        max(env(safe-area-inset-right), var(--notter-inset-right, 0px))
        max(env(safe-area-inset-bottom), var(--notter-inset-bottom, 0px))
        max(env(safe-area-inset-left), var(--notter-inset-left, 0px));
    }
  }

  @keyframes fade {
    from {
      opacity: 0;
    }
  }

  @keyframes pop {
    from {
      opacity: 0;
      scale: 0.98;
    }
  }
</style>
