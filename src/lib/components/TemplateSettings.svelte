<script lang="ts">
  // Settings → General → Today's Note & Templates: the daily note's folder,
  // title and template, and which folder holds the templates.
  import type { Settings } from '../api'
  import { formatDate } from '../editor'
  import { store } from '../store.svelte'
  import { folderChoices } from '../capture'
  import { openTemplatesFolder } from '../templateMenus'
  import {
    DAILY_TITLE_PRESETS,
    DEFAULT_DAILY_FOLDER,
    DEFAULT_DAILY_TITLE,
    DEFAULT_TEMPLATES_FOLDER,
    cleanFolderPath,
    dailyTitle,
    templateList,
    templatesFolder,
  } from '../templates'

  const s = $derived(store.settings as Settings)
  const isMac = $derived(store.info?.platform === 'macos')
  const isPhone = $derived(store.info?.platform === 'android')
  const format = $derived(s.dailyTitleFormat?.trim() || DEFAULT_DAILY_TITLE)
  const templates = $derived(templateList(store.notes.values(), s))
  /** Every folder, plus the chosen one even before it exists (it's made on first use). */
  function folderOptions(current: string): { path: string; label: string }[] {
    const paths = new Set(store.folders)
    if (current) paths.add(current)
    return folderChoices([...paths])
  }
  const today = new Date()

  function setFolder(key: 'dailyFolder' | 'templatesFolder', value: string, fallback: string) {
    void store.updateSettings({ [key]: cleanFolderPath(value) || fallback })
  }

  const NEW_FOLDER = '\u0000new'

  async function pickFolder(e: Event, key: 'dailyFolder' | 'templatesFolder', fallback: string) {
    const select = e.currentTarget as HTMLSelectElement
    if (select.value !== NEW_FOLDER) return setFolder(key, select.value, fallback)
    // Show the current choice again while asking (and if the dialog is cancelled).
    select.value = s[key] || fallback
    const name = await store.ask({
      title: 'New Folder',
      message: "Notter makes the folder when it's first needed.",
      input: '',
      placeholder: 'Folder name (Work/Daily for a folder inside Work)',
      confirm: 'Use',
    })
    if (name?.trim()) setFolder(key, name, fallback)
  }
</script>

<section>
  <h3>Today's Note &amp; Templates</h3>
  <p class="muted">
    {#if isPhone}The calendar button at the top of the folders{:else}{isMac ? '⌘D' : 'Ctrl+D'} (or the calendar button in the
      sidebar){/if} opens today's note, and makes it the first time each day.
  </p>
  <div class="field">
    <span>Folder for daily notes</span>
    <select value={s.dailyFolder || DEFAULT_DAILY_FOLDER} onchange={(e) => pickFolder(e, 'dailyFolder', DEFAULT_DAILY_FOLDER)} aria-label="Folder for daily notes">
      {#each folderOptions(s.dailyFolder || DEFAULT_DAILY_FOLDER) as f (f.path)}<option value={f.path}>{f.label}</option>{/each}
      <option value={NEW_FOLDER}>New Folder…</option>
    </select>
  </div>
  <div class="field">
    <span>Title</span>
    <select
      value={DAILY_TITLE_PRESETS.includes(format) ? format : 'custom'}
      onchange={(e) => e.currentTarget.value !== 'custom' && store.updateSettings({ dailyTitleFormat: e.currentTarget.value })}
      aria-label="Daily note title"
    >
      {#each DAILY_TITLE_PRESETS as p (p)}<option value={p}>{formatDate(today, p)}</option>{/each}
      <option value="custom">Custom…</option>
    </select>
  </div>
  <label class="form-line">
    <span>Title pattern</span>
    <input
      type="text"
      value={format}
      onchange={(e) => store.updateSettings({ dailyTitleFormat: e.currentTarget.value.trim() || DEFAULT_DAILY_TITLE })}
      spellcheck="false"
    />
  </label>
  <p class="muted">Today's note is called <b>{dailyTitle(today, s)}</b>. Patterns work like the date format in Settings → Editor.</p>
  <div class="field">
    <span>Start daily notes from</span>
    <select value={templates.some((m) => m.id === s.dailyTemplate) ? s.dailyTemplate : ''} onchange={(e) => store.updateSettings({ dailyTemplate: e.currentTarget.value })} aria-label="Template for daily notes">
      <option value="">An empty note</option>
      {#each templates as m (m.id)}<option value={m.id}>{m.title || 'New Note'}</option>{/each}
    </select>
  </div>

  <div class="field spaced">
    <span>Templates folder</span>
    <select value={templatesFolder(s)} onchange={(e) => pickFolder(e, 'templatesFolder', DEFAULT_TEMPLATES_FOLDER)} aria-label="Templates folder">
      {#each folderOptions(templatesFolder(s)) as f (f.path)}<option value={f.path}>{f.label}</option>{/each}
      <option value={NEW_FOLDER}>New Folder…</option>
    </select>
  </div>
  <p class="muted">
    Every note in “{templatesFolder(s)}” is a template ({templates.length === 1 ? '1 template' : `${templates.length} templates`}).
    {#if isPhone}Use one by pressing and holding the new-note button, or press and hold a folder → Template for New
      Notes.{:else}Use one with the arrow next to the new-note button, or right-click a folder → Template for New Notes.{/if}
    In a template,
    <code>{'{date}'}</code>, <code>{'{time}'}</code>, <code>{'{datetime}'}</code> and <code>{'{title}'}</code> are filled in, and
    <code>{'{cursor}'}</code> is where typing starts.
  </p>
  <div class="row">
    <button class="secondary small" onclick={() => { store.settingsOpen = false; void openTemplatesFolder(templates.length === 0) }}>
      {templates.length ? 'Show Templates' : 'Make a Template'}
    </button>
  </div>
</section>

<style>
  section {
    padding: 14px 0;
    border-bottom: 1px solid var(--border);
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

  .muted b {
    color: var(--text);
  }

  .field,
  .form-line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 8px 0;
    font-size: 0.9rem;
  }

  .form-line input {
    width: min(260px, 60%);
  }

  .spaced {
    margin-top: 18px;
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

  .row {
    display: flex;
    gap: 8px;
    margin-top: 6px;
  }
</style>
