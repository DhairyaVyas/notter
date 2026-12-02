// "Sync wants to delete N notes": what sync sends while many deletions wait
// for the user's answer, and the words the question is asked in.

/** Mirrors `DeleteQuestion` in notter-core (sync/mod.rs). */
export interface DeleteQuestion {
  /** Identifies this exact set of notes (sent back with the answer). */
  token: string
  count: number
  /** How many of them disappeared from the notes folder on this device. */
  fromHere: number
  /** A few of their titles. */
  titles: string[]
  /** The other devices the deletions came from. */
  devices: string[]
}

export interface SyncStatusInfo {
  state: 'off' | 'idle' | 'syncing' | 'offline' | 'error' | 'waiting'
  message: string | null
  lastSync: number | null
  question?: DeleteQuestion | null
}

function notes(n: number): string {
  return n === 1 ? '1 note' : `${n} notes`
}

function names(list: string[]): string {
  const q = list.map((d) => `“${d}”`)
  return q.length <= 1 ? (q[0] ?? '') : `${q.slice(0, -1).join(', ')} and ${q[q.length - 1]}`
}

export interface QuestionText {
  title: string
  /** Why: where the deletions come from. */
  why: string
  /** "For example: …" (empty when there are no titles). */
  examples: string
  keep: string
  remove: string
}

export function questionText(q: DeleteQuestion): QuestionText {
  const elsewhere = q.count - q.fromHere
  const from = q.devices.length ? `on ${names(q.devices)}` : 'on another device'
  const why: string[] = []
  if (q.fromHere === 0) {
    why.push(`${q.count === 1 ? 'It was' : 'They were'} deleted ${from}.`)
  } else if (elsewhere === 0) {
    why.push(
      `${q.count === 1 ? 'It is' : 'They are'} no longer in the notes folder on this device (deleted while sync wasn’t running, or removed by another program).`,
    )
  } else {
    why.push(`${notes(elsewhere)} ${elsewhere === 1 ? 'was' : 'were'} deleted ${from}.`)
    why.push(`${notes(q.fromHere)} ${q.fromHere === 1 ? 'is' : 'are'} no longer in the notes folder on this device.`)
  }
  const more = q.count > q.titles.length ? ', …' : '.'
  return {
    title: `Sync wants to delete ${notes(q.count)}`,
    why: why.join(' '),
    examples: q.titles.length ? `For example: ${q.titles.join(', ')}${more}` : '',
    keep: 'Nothing is deleted, and your other devices get them back.',
    remove: 'They move to Recently Deleted, where you can still restore them for 30 days.',
  }
}
