# Speed test results

Measured with the 10,000-note generator:

```sh
cargo run --release -p notter-core --example bench -- <empty folder> 10000
```

It writes 10,000 realistic notes (headings, lists, checklists, math lines, accented
words) into 11 folders, then measures the core operations. Search terms are
deliberately common: half of all notes match most queries, the worst case for ranking.

## Windows 11 (native .exe on NTFS, 2026-11-28)

| What | Result | Target |
|---|---|---|
| Open the library from the index + list all notes (cold start work before the window shows) | **35 ms** | whole app < 1 s |
| Open a note | **0.06 ms** avg, 0.2 ms worst | < 50 ms |
| Search, 3+ letters (5,000 hits) | **9–15 ms** avg, ~20 ms worst | < 30 ms |
| Search, 1–2 letters | **9–15 ms** | < 30 ms |
| Save a note (autosave, includes fsync) | 8 ms | — |
| Re-check the folder for outside changes (no changes) | 20 ms | background |
| First-ever index build (one time, background) | 2.9 s in the app (files read in parallel; the first notes show after ~0.3 s, with a progress bar) | background |
| Switching back to a folder opened before | instant (each folder keeps its own index) | — |

## Linux (WSL2, ext4)

| What | Result |
|---|---|
| Cold open from index + list | 22 ms |
| Open a note | 0.01 ms |
| Search (5,000 hits) | 11–18 ms avg, 22 ms worst |
| Save a note | 2.9 ms |

Links and tags (0.3; about half the generated notes have `#tags` from 13 nested
names and a third have `[[links]]` to earlier notes):

| What | Result |
|---|---|
| All tags with counts (`tags()`, 15 tags) | 0.9 ms avg, 1.3 ms worst |
| Notes with a tag (2,428 notes for `#work` and its nested tags) | 1.2 ms |
| Backlinks of a note | 0.04 ms |
| Resolve a `[[link]]`, links of a note | 0.01–0.02 ms |
| Finding links and tags in all 10,000 notes (part of the first index build) | 44 ms |
| First index build | 2.7 s (2.4–2.5 s before links and tags; disk-bound and noisy) |

## Notes

- The app opens the cached index before showing the window, so start-up does not
  read 10,000 files. A background rescan picks up anything changed while the app was closed.
- Search uses SQLite FTS5 with the trigram tokenizer over accent- and case-folded
  text; ranking is "all terms in title" first, then most recently edited. Only the
  first 60 results get a body snippet.
- The note list renders only the visible rows (virtualized), so 10,000 notes scroll
  like 10.
- Math is evaluated in Rust off the UI thread: a 300-line note takes ~10 ms; every
  line has a 30 ms time limit.
- Windows desktop `.exe` (development build): 5.9 MB before math/sync were added.
