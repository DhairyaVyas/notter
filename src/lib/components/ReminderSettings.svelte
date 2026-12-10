<script lang="ts">
  // Settings → General → Reminders.
  import { onMount } from 'svelte'
  import { api, type NotificationPermission, type Settings } from '../api'
  import { store } from '../store.svelte'

  const s = $derived(store.settings as Settings)
  const platform = $derived(store.info?.platform ?? '')
  const android = $derived(platform === 'android')
  const isMac = $derived(platform === 'macos')
  let permission = $state<NotificationPermission | null>(null)

  const check = () =>
    void api
      .reminderPermission(false)
      .then((p) => (permission = p))
      .catch(() => {})

  onMount(() => {
    check()
    // Back from the system settings.
    const onVisible = () => document.visibilityState === 'visible' && check()
    document.addEventListener('visibilitychange', onVisible)
    return () => document.removeEventListener('visibilitychange', onVisible)
  })

  async function toggle(on: boolean) {
    await store.updateSettings({ reminderNotifications: on })
    if (on && android) {
      await store.ensureNotifications()
      check()
    }
  }
</script>

<section>
  <h3>Reminders</h3>
  <p class="muted">
    Type <b>/remind</b> in a note (or write <b>⏰ 2026-12-01 09:00</b>) to be reminded then. On a checklist item, ticking
    the box turns the reminder off (a repeating one moves to its next time). In the picker, <b>Repeat</b> makes it come back every day, weekday, week, month or year. <b>/countdown</b>
    (<b>⏳ 2026-12-25 18:00</b>) shows the time left, ticking every second; <b>/since</b> (<b>⏱ 2026-01-01</b>)
    counts the days since a date. A notification's <b>10 min</b>, <b>1 hour</b> and <b>Tomorrow</b> buttons snooze it. Notes with
    reminders are listed under Reminders in the sidebar.
  </p>
  <label class="toggle">
    <input type="checkbox" checked={s.reminderNotifications} onchange={(e) => toggle(e.currentTarget.checked)} />
    <span>Reminder notifications</span>
  </label>
  <label class="toggle">
    <input
      type="checkbox"
      checked={s.countdownNotifications}
      disabled={!s.reminderNotifications}
      onchange={(e) => store.updateSettings({ countdownNotifications: e.currentTarget.checked })}
    />
    <span>Notify when a countdown reaches zero</span>
  </label>
  {#if android}
    <p class="muted hint">
      Your phone shows them on time, also when Notter is closed. Reminders added on another device arrive with the
      phone's next sync (about every 30 minutes, see Settings → Sync); if that's after their time, they pop up then,
      marked as missed.
    </p>
    {#if s.reminderNotifications && permission && !permission.granted}
      <p class="error hint" role="alert">
        Notifications are turned off for Notter on this phone, so reminders can't pop up.
        <button class="link-btn" onclick={() => api.openNotificationSettings().catch((e) => store.showError(e))}>Open Settings</button>
      </p>
    {/if}
  {:else}
    <p class="muted hint">
      They pop up while Notter is running, also hidden in the {isMac ? 'menu bar' : 'tray'} (see Quick Note above:
      keep it running, and open it when you sign in). Reminders that went off while Notter was closed, or that arrived
      from another device after their time, pop up later, marked as missed, if they're at most a day old.{#if isMac}
        If none appear, allow Notter in System Settings → Notifications.{/if}
    </p>
  {/if}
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
    font-weight: 600;
  }

  .error {
    margin: 4px 0 8px;
    color: var(--danger);
    font-size: 0.85rem;
    line-height: 1.5;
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

  /* Explains the toggle above it, lined up with its text. */
  .hint {
    margin-top: -4px;
    padding-left: 26px;
  }

  .link-btn {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }
</style>
