# mdui

A terminal Markdown reader and local note workspace written in Rust. Open a Markdown file like
`mdui ./README.md` and read it rendered — headings, lists, tables, code
blocks, quotes, task lists, and links — with full-color styling in any
terminal that supports ANSI colors (kitty, Alacritty, iTerm2, Terminal.app, …).

## Usage

```sh
mdui ./file.md          # open with the interactive pager
mdui - < notes.md       # read from stdin
cat notes.md | mdui     # same
mdui --plain ./file.md  # plain text, no colors, no pager
mdui --no-pager file.md # styled, but print and exit
mdui --width 100 file.md
mdui --theme paper file.md
mdui ./notes                  # open a folder in the interactive note picker
```

When stdout is not a TTY (piping to a file or another command), `mdui`
automatically falls back to plain text.

## Pager keys

| Key | Action |
|-----|--------|
| `↑` / `↓` or `k` / `j` | scroll one line |
| `space` / `f` / `b`, `PgDn` / `PgUp` | page down / up |
| `Ctrl+d` / `Ctrl+u` | half page down / up |
| `g` / `G`, `Home` / `End` | jump to top / bottom |
| `/`, `n`, `N` | search the document and jump to the next or previous matching row |
| `s` | search all notes in the workspace |
| `o` | open the heading outline |
| `m` / `M` | toggle a bookmark / list bookmarks |
| `p` | find a file by typing part of its path |
| `l` / `L` | open links and attachments / show backlinks |
| `H` | return to the previously opened note |
| `v` | view the workspace link graph |
| `e` | edit the current note in `$VISUAL` or `$EDITOR` |
| `t` | open the theme picker |
| `q` or `Esc` | quit |

## Themes

Press `t` in the pager to open a vim-style theme picker: move with `j`/`k`,
apply with `Enter`, cancel with `Esc`. (`space` then `t` works too — space
pages down first.) The choice re-renders the document immediately and lasts
for the session.

| Theme | Look |
|-------|------|
| `default` | Your terminal's own palette (the classic look) |
| `ayu` | Near-black canvas and gold headings |
| `nord` | Cool slate with frost-blue headings |
| `mocha` | Deep plum with lavender and blue accents |
| `paper` | Warm light canvas with ink-brown text |

Themes respect `NO_COLOR`: when the variable is set, all color escapes are
suppressed regardless of theme. Adding a new theme is one `const Theme` entry
in `src/theme.rs` plus a push into `THEMES`.

## What gets rendered

- Headings (levels 1–6, H1 gets a rule underneath)
- Paragraphs with word wrap at your terminal width
- Bold, italic, strikethrough, inline code, links (with the URL dimmed)
- Ordered, unordered, and nested lists; task lists with ✓ markers
- Fenced code blocks with language-aware syntax highlighting for recognized tags
- Mermaid fences as Unicode diagrams in the pager and plain-text output
- Block quotes with `▌` bars, including nesting
- Tables with column alignment (`:---`, `:---:`, `---:`)
- Horizontal rules, YAML/`+++` front matter (dimmed), footnote references

## Mermaid

Use a fenced code block tagged `mermaid` to draw a diagram inline. Flowcharts,
sequence diagrams, ER diagrams, Gantt charts, pie charts, XY charts, and other
families are supported by the built-in [Mermaid renderer](https://github.com/kingsword09/mermansi#support-matrix).
If a diagram cannot render at the requested width or has invalid syntax, mdui
shows its source in a code block.

## Working with notes

Open a folder to browse its Markdown files and subfolders. The picker accepts
subsequences such as `mtg` for `meetings.md`. Use the arrow keys and Enter to open
a result. Workspace search scans source lines and opens the selected note with
the query highlighted. The pager checks the current file for external changes
and reloads it. Bookmarks and resume positions are stored per file under
`$XDG_STATE_HOME/mdui`, `%LOCALAPPDATA%/mdui` on Windows, or
`~/.local/state/mdui`. They refer to rendered rows and can shift when wrapping or
source content changes.

`[[Note]]`, `[[Note#Heading|label]]`, and relative Markdown links can open
workspace notes. Locally relative matches take precedence over unique names
found elsewhere in the workspace. Put `![[Note]]` on its own line to embed one
level of another note. Write `==important==` to highlight inline prose.
The links picker previews local PNG, JPEG, GIF (first frame), and WebP images in
the terminal. Other local attachments open in the system viewer.

Workspace commands use the current directory by default and accept
`--root PATH`.

```sh
mdui tree --root ./notes
mdui search "model inference" --root ./notes
mdui list --tag work --property status=draft
mdui properties "Meeting notes"
mdui backlinks "Meeting notes"
mdui graph > links.mmd
mdui new "Inbox.md" --template templates/note.md --text "Follow up"
printf '%s\n' "Captured idea" | mdui new "Idea.md" --stdin
mdui annotate "Meeting notes" 12 "Check this assumption."
mdui task "Meeting notes" 18
mdui rename "Meeting notes" "Planning.md"
mdui export "Planning" --html > planning.html
```

Rename works within the same folder and updates Markdown links, link reference
definitions, and wikilinks resolving to that note. Task and annotation commands
use 1-based source line numbers. Annotations are appended as ordinary Markdown
quotes. Press `v` in the pager for the link graph, or use `mdui graph` to export
its Mermaid source.

`mdui plugin NAME -- ARGS` runs `mdui-plugin-NAME` from the executable search
path with `MDUI_ROOT` set to the absolute workspace path. Plugins run as local
programs with the user's permissions. `mdui sync` explicitly fast-forwards and
pushes committed changes using the workspace Git repository's configured
upstream. Commit your edits before syncing.

## Building

```sh
cargo build --release
cargo install --path .   # puts the binary on your PATH (~/.cargo/bin)
```

## Verification and releases

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo build --locked --release
python3 tests/pager.py target/release/mdui   # macOS and Linux
```

GitHub Actions runs the Rust checks on Linux, macOS, and Windows, plus the
pseudoterminal suite on Linux and macOS. Pushing a `v*` tag prepares a draft
release with platform archives and SHA-256 checksums.

## Layout

- `src/main.rs` and `src/commands.rs` — CLI and workspace commands
- `src/vault.rs` — workspace index, links, embeds, and search
- `src/render.rs` — Markdown → styled lines (pulldown-cmark + word wrap)
- `src/theme.rs` — color themes (default, ayu)
- `src/pager.rs` — alternate-screen interactive viewer, theme picker (crossterm)
