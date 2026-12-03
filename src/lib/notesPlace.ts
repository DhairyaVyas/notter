// Android: where the notes are kept, inside Notter (only Notter sees them) or
// in a visible folder, Documents/Notter, that other apps can open and edit
// (needs Android's "All files access"). See src-tauri/src/notes_place.rs.

import { call } from './api'

export interface NotesPlace {
  /** Android 11 or newer: the notes can be kept in a visible folder. */
  supported: boolean
  /** The notes are inside Notter (else in `folder`). */
  inside: boolean
  folder: string
  /** Where "Move to a Visible Folder…" puts them. */
  visibleFolder: string
  /** Notter has "All files access". */
  access: boolean
  /** Why the visible folder couldn't be opened: no access, or it's gone. */
  problem: 'access' | 'missing' | null
}

export const notesPlace = (): Promise<NotesPlace> => call<NotesPlace>('notes_place')

/** Opens Android's "All files access" screen for Notter; true once it's allowed. */
export const askForAccess = (): Promise<boolean> => call<boolean>('notes_place_access')

/** Moves the notes to the visible folder (`visible`) or back inside Notter; returns where they are now. */
export const moveNotes = (visible: boolean): Promise<string> => call<string>('notes_place_move', { visible })

/** "/storage/emulated/0/Documents/Notter" -> "Documents/Notter", as file managers show it. */
export function shortPath(path: string): string {
  return path.replace(/^\/storage\/emulated\/\d+\//, '')
}
