// Folders hidden from All Notes (synced with the notes, see
// crates/notter-core/src/hidden_folders.rs). A hidden folder's subfolders are
// hidden with it.

/** The hidden folder that hides notes in `folder` (itself or one above it), or null. */
export function hiddenBy(hidden: ReadonlySet<string>, folder: string): string | null {
  let f = folder
  while (f) {
    if (hidden.has(f)) return f
    const cut = f.lastIndexOf('/')
    f = cut < 0 ? '' : f.slice(0, cut)
  }
  return null
}
