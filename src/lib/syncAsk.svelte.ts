// Whether "Sync wants to delete N notes" is on screen. Shared by the sync
// button (which opens it again) and the question itself.
export const syncAsk = $state<{ open: boolean }>({ open: false })
