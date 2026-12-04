// marked for HTML made from a note (a saved web page, printing a folder):
// pictures keep their size, and ==highlights== become <mark> as in the editor.

import { Marked, type Tokens } from 'marked'
import { linearEmphasis } from './emphasis'
import { sizedImages } from './imagesize'
import { highlightSyntax } from './parse'

export const htmlMarked = new Marked(sizedImages, linearEmphasis, {
  extensions: [
    {
      ...highlightSyntax,
      renderer(token) {
        return `<mark>${this.parser.parseInline((token as Tokens.Generic).tokens ?? [])}</mark>`
      },
    },
  ],
})
