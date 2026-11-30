// The fonts a note can be shown in (Settings → Editor → Font). "System", "Serif" and
// "Monospaced" use the device's own fonts; the others are small open-licence fonts
// built into Notter (src/assets/fonts), so a note looks the same on every device.
// Easy to Read is Atkinson Hyperlegible, Handwriting is Caveat, and "Rounded" uses the
// Mac's own rounded font there and Nunito elsewhere.

export interface NoteFont {
  id: string
  label: string
  /** Heading in the font menu. */
  group: 'Sans-serif' | 'Serif' | 'Other'
  css: string
  /** Text size multiplier (handwriting fonts are small for their size). */
  scale?: number
}

export const NOTE_FONTS: readonly NoteFont[] = [
  { id: 'system', label: 'System', group: 'Sans-serif', css: 'inherit' },
  { id: 'inter', label: 'Inter', group: 'Sans-serif', css: "'Inter Variable', system-ui, sans-serif" },
  {
    id: 'legible',
    label: 'Easy to Read',
    group: 'Sans-serif',
    css: "'Atkinson Hyperlegible Next Variable', system-ui, sans-serif",
  },
  {
    id: 'rounded',
    label: 'Rounded',
    group: 'Sans-serif',
    css: "ui-rounded, 'SF Pro Rounded', 'Nunito Variable', system-ui, sans-serif",
  },
  {
    id: 'serif',
    label: 'Serif',
    group: 'Serif',
    css: "'Iowan Old Style', 'Palatino Linotype', Palatino, Georgia, 'Times New Roman', serif",
  },
  { id: 'lora', label: 'Lora', group: 'Serif', css: "'Lora Variable', Georgia, serif" },
  {
    id: 'handwriting',
    label: 'Handwriting',
    group: 'Other',
    css: "'Caveat Variable', 'Segoe Print', 'Bradley Hand', cursive",
    scale: 1.25,
  },
  {
    id: 'mono',
    label: 'Monospaced',
    group: 'Other',
    css: "ui-monospace, 'Cascadia Mono', 'SF Mono', Menlo, Consolas, monospace",
  },
]

export const NOTE_FONT_GROUPS = ['Sans-serif', 'Serif', 'Other'] as const
