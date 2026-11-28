import { getSchema } from '@tiptap/core'
import type { Schema } from '@tiptap/pm/model'
import { createExtensions } from '../extensions'
import { parseMarkdown } from './parse'
import { serializeMarkdown } from './serialize'

export { parseMarkdown } from './parse'
export { equivalentDocs, serializeMarkdown } from './serialize'

let headlessSchema: Schema | null = null

/** The editor schema, built once, for converting Markdown without an editor. */
export function getHeadlessSchema(): Schema {
  headlessSchema ??= getSchema(createExtensions())
  return headlessSchema
}

/** Parses and re-serializes Markdown exactly as opening and saving a note would. */
export function markdownRoundTrip(md: string): string {
  return serializeMarkdown(parseMarkdown(md, getHeadlessSchema()))
}
