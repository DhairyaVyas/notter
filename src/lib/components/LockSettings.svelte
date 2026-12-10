<script lang="ts">
  // Settings → Locked Notes.
  import { onMount } from 'svelte'
  import { api, type BiometricStatus } from '../api'
  import { store } from '../store.svelte'

  // Android: fingerprint unlock.
  let bio = $state<BiometricStatus | null>(null)
  let bioPw = $state('')
  let bioAsking = $state(false)
  let bioBusy = $state(false)
  let bioErr = $state<string | null>(null)

  const checkBio = () => {
    if (store.info?.platform === 'android') void api.biometricStatus().then((b) => (bio = b)).catch(() => {})
  }

  onMount(() => {
    void api
      .lockStatus()
      .then((s) => (store.lockStatus = s))
      .catch(() => {})
    if (store.info?.platform !== 'android') return
    checkBio()
    // Back from Android's settings (a fingerprint added or removed).
    const onVisible = () => document.visibilityState === 'visible' && checkBio()
    document.addEventListener('visibilitychange', onVisible)
    return () => document.removeEventListener('visibilitychange', onVisible)
  })

  async function bioToggle(on: boolean) {
    bioErr = null
    if (!on) {
      await api.biometricDisable().catch((e) => store.showError(e))
      bio = await api.biometricStatus().catch(() => bio)
      return
    }
    bioAsking = true
  }

  async function bioTurnOn(e: SubmitEvent) {
    e.preventDefault()
    if (!bioPw || bioBusy) return
    bioBusy = true
    bioErr = null
    const pw = bioPw
    try {
      // The right password? (Opens locked notes too, like typing it on a locked note.)
      store.lockStatus = await api.unlockSession(pw)
      await api.biometricEnable(pw)
      bioAsking = false
      bioPw = ''
    } catch (err) {
      bioErr = String(err instanceof Error ? err.message : err)
    } finally {
      bioBusy = false
      bio = await api.biometricStatus().catch(() => bio)
    }
  }

  const st = $derived(store.lockStatus)
  const isMac = $derived(store.info?.platform === 'macos')
</script>

<section>
  <h3>Locked notes</h3>
  <p class="muted">
    Lock a note from its ••• menu ({store.info?.platform === 'android' ? 'or press and hold it in the list' : `or ${isMac ? '⌘/' : 'Ctrl+/'} → Lock Note`}). Its text, pictures and files are encrypted on
    disk and in sync, so other programs, AI apps and anyone with your files see only a short title (just “Locked note” for
    a note of one line). One password opens all locked notes.
  </p>

  {#if !st?.hasPassword}
    <p class="muted">No password yet. You'll create one the first time you lock a note.</p>
  {:else}
    <div class="status">
      <span class="dot" class:open={st.unlocked}></span>
      {st.unlocked ? 'Unlocked: locked notes open without the password right now.' : 'Locked: the password is needed to open locked notes.'}
    </div>
    <p class="muted">Locked notes lock again by themselves after 15 minutes without use, and when the app closes.</p>
    {#if st.unlocked && st.otherPassword}
      <p class="suggest" role="note">
        Some locked notes use a different password, maybe one changed on another device. They stay locked until you
        enter that password. To make it this device's password too, choose Lock Now and unlock with it.
      </p>
    {/if}
    {#if st.shortPassword}
      <p class="suggest" role="note">
        Your password is shorter than 8 characters, which makes it easier to guess. It keeps working, but a longer one is
        safer: choose Change Password… below.
      </p>
    {/if}
    <div class="row">
      {#if st.unlocked}<button class="secondary small" onclick={() => store.lockNow()}>Lock Now</button>{/if}
      <button class="secondary small" onclick={async () => {
          await store.changeLockPassword()
          // It turns fingerprint unlock off (that kept the old password).
          checkBio()
        }}>Change Password…</button>
    </div>
    {#if bio?.available || bio?.enabled}
      <label class="toggle">
        <input type="checkbox" checked={bio.enabled || bioAsking} onchange={(e) => bioToggle(e.currentTarget.checked)} />
        <span>Unlock with fingerprint</span>
      </label>
      {#if bioAsking && !bio.enabled}
        <form class="bio-form" onsubmit={bioTurnOn}>
          <input type="password" bind:value={bioPw} placeholder="Password for locked notes" aria-label="Password for locked notes" autocomplete="current-password" />
          <button type="submit" class="primary small" disabled={!bioPw || bioBusy}>{bioBusy ? 'Checking…' : 'Turn On'}</button>
          <button type="button" class="link-btn" onclick={() => ((bioAsking = false), (bioPw = ''), (bioErr = null))}>Cancel</button>
        </form>
      {/if}
      {#if bioErr}<p class="bio-err" role="alert">{bioErr}</p>{/if}
      <p class="muted">
        Locked notes open with your fingerprint instead of the password. The password stays on this phone, encrypted so that
        only a fingerprint check can read it; adding a new fingerprint turns this off.
      </p>
    {/if}
  {/if}

  <p class="warn">
    There is no way to recover a forgotten password: not by us, not from a backup. Use a hint, or keep the password in a
    password manager.
  </p>
</section>

<style>
  section {
    padding: 14px 0;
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

  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 6px 0 8px;
    font-size: 0.9rem;
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-muted);
  }

  .dot.open {
    background: var(--accent);
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }

  .suggest {
    margin: 0 0 10px;
    padding: 8px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    font-size: 0.85rem;
    line-height: 1.5;
  }

  .bio-form {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin: 4px 0 8px;
  }
  .bio-form input {
    flex: 1;
    min-width: 160px;
  }
  .bio-err {
    margin: 0 0 8px;
    color: var(--danger, #d6453d);
    font-size: 0.85rem;
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 4px 0 6px;
  }

  .warn {
    margin: 8px 0 0;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--accent-soft);
    font-size: 0.83rem;
    line-height: 1.5;
  }
</style>
