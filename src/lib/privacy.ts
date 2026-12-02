// When Android keeps Notter's screen private (see secureScreen.svelte.ts).

/** A locked note is selected and the password session is open, so its text can be on screen. */
export function needsSecureScreen(unlocked: boolean | undefined, selectedLocked: boolean | undefined): boolean {
  return !!unlocked && !!selectedLocked
}
