# Style

mg should look like the rest of Manu's setup (nvim-lean, tmux, lazygit fork, eza,
starship): minimal, hacker-y, Flexoki. When in doubt, look at how those do
it in `~/.dotfiles/config`.

## Rules

- **Icons are fine where they help.** Nerd Font ones follow the `icons` setting
  (`src/icons.rs`), and with it off everything has to work without them.
  The current branch has a blue `●` before its name.
- **No frame lines.** No rounded or box borders around panels. Separate areas with
  spacing and background blocks, not lines. Lazygit runs with `border: hidden`; tmux
  pane separators are blank spaces.
- **No layout shift.** Fixed column widths, nothing reflows when data arrives, and the
  first frame is the full frame.
- **Readable contrast.** Text people need to read is never darker than `#878580`
  (tx2) on dark backgrounds. `#575653` (tx3) and below are for decoration only
  (track lines, separators), never for hints, counters or labels.
- **Lowercase UI text.** Hints, titles and labels are lowercase. Mode labels are the
  exception (see blocks).

## Palette (Flexoki dark)

This is the default theme. Source of truth:
`~/.dotfiles/config/nvim-lean/colors/flexoki.lua`.

| role                         | hex       |
| ---------------------------- | --------- |
| background (terminal)        | `#100F0F` |
| background in tmux popup     | `#161514` (nvim float bg; the tmux popup sets this) |
| modal / input bar            | `#1C1B1A` |
| selected line                | `#282726` |
| selected line, unfocused     | `#1C1B1A` |
| decoration (tracks, rules)   | `#403E3C` / `#343331` |
| text                         | `#CECDC3` |
| secondary text, hints        | `#878580` |
| active / focus accent        | `#4385BE` (blue) |
| search / attention           | `#DA702C` (orange) |

Draw on the terminal's default background (don't paint `#100F0F` over everything), so
mg inherits whatever the popup or terminal uses. Only paint backgrounds for blocks,
selection and modals.

## Themes

- Drawing code only uses the constants in `src/theme.rs`. They are the default theme and
  also the names of the roles, so never check the theme while drawing.
- `src/themes.rs` recolors the finished frame for every other theme, which is why the
  list can preview live. The default theme skips this step.
- A theme is two backgrounds, three text colors, eight accents and eight code colors,
  all from its official palette. Popups, selection, diff backgrounds, buttons and tags
  are blended from those. Colors that are hard to read on them are made darker or
  lighter until they aren't, and a test checks the contrast of every theme.
- Code highlighting carries the `CODE` marker, so a theme can color a keyword
  differently from a staged file even though both are `GREEN` in Flexoki.
- A new constant in `src/theme.rs` also needs a color in `Palette::theme` and in
  `terminal`. A test fails if it has none.
- `terminal` only uses the terminal's own 16 colors and default background, and has to
  work on dark and light ones. Selected rows and changed words are reversed.

| theme       | palette taken from |
| ----------- | ------------------ |
| flexoki     | `kepano/flexoki` README |
| catppuccin  | `catppuccin/palette` palette.json |
| gruvbox     | `morhetz/gruvbox` colors/gruvbox.vim |
| tokyo-night | `folke/tokyonight.nvim` colors/storm.lua, night.lua |
| nord        | `nordtheme/nord` src/nord.css, `nordtheme/vim` for the comment gray |
| dracula     | `dracula/visual-studio-code` src/dracula.yml |
| rose-pine   | `rose-pine/neovim` palette.lua |
| kanagawa    | `rebelot/kanagawa.nvim` colors.lua, themes.lua (wave) |
| everforest  | `sainnhe/everforest` autoload/everforest.vim (medium) |
| github      | `@primer/primitives` 11.10.1, dark.css and light.css |

Nord has no background darker than `#2E3440`, so its left column is that color, 15%
darker.

## Red, yellow and green are reserved for git

Red, yellow and green mean git state everywhere (deleted/conflict, modified,
added/untracked), in nvim-tree, mini.diff, lazygit and starship. This holds in every
theme. Code highlighting and file icons are the only exceptions: git colors the name, the
file type colors the icon, so an icon can use its real brand color.

Keep the extension table in sync with `~/.dotfiles/config/nvim/lua/ext.lua`, which is the
single source of truth (eza's theme is generated from it by
`~/.dotfiles/config/eza/generate.lua`). `matches_dotfiles_ext_lua` checks it.

## File names

- With `extension_colors` on (off by default, like lazygit), color only the extension part
  of a name (`main.`**`rs`**), not the whole name. The
  name stays in the normal text color.
- Dotfiles (`.gitignore`, `.env`) are plain `#878580`.
- Directories: a gray `+` (collapsed) or blue `-` (expanded) before the name, like
  nvim-tree and eza; the name itself in blue with a blue trailing `/`. With icons on, a
  closed or open folder icon takes the place of the `+` or `-`, blue either way, and
  file icons sit in that same column, so names never move.
- Folders that hold nothing but one other folder share its row (`apps/web/src/`), like
  GitHub and VS Code. When the row is too narrow, the start goes first (`…/web/src/`).
- Tree guides are faint: `├` for each thing in a folder, `└` for the last one, and `│`
  only while the folder above still has more below. Nothing at the top level.
- Git status as a single letter before or after the name: `M A D R ? U`, in the git
  colors. Renames as `old -> new`.

## Blocks

Colored background blocks with dark text (`#100F0F`) are the one "loud" element, used
sparingly for state:

- mode / context label, 3 uppercase letters, padded by one space: ` NOR `, ` INS `,
  ` CMD `. Blue for normal, green for insert, purple for visual, orange for replace,
  yellow for command (same as the nvim statusline).
- the tmux session name uses the same style (green `#879A39`, red while the prefix is
  held).

Leave two spaces between a block and the text after it.

## Lists and tabs

- Pointer for the selected row: `>` in orange, or just the `#282726` row background.
- Tabs (like the tmux window list): ` 1 name  `, inactive number `#575653` and name
  `#878580`; the active tab sits on a `#282726` block with its name in `#B7B5AC`. No
  orange, no bold white.
- No `3 of 12` counters, the scrollbar shows where you are.

## Diffs

Match the delta setup used in lazygit (`~/.dotfiles/config/lazygit/config.yml`):

- one column of line numbers in `#878580`, from the new file, like an nvim buffer. Removed
  lines have none. The `+`, `-` or mark goes left of the number, no `│` separators
- no `@@` headers, a blank line between the changed parts
- the title row is the open file or folder, bold blue with its icon like the file headings in
  a folder, then `unstaged changes`, `staged changes` or `partly staged`. `0 diff` is at the
  right end, above the scrollbar, and an empty row follows
- the panel has three empty columns on both sides
- file labels: modified none, added `+`, removed `-`, renamed `>`
- added / removed lines as subtle green / red backgrounds, with stronger
  backgrounds for the changed words
- staged parts collapse to their result, with marks like mini.diff in nvim: green `▎` for
  added and changed lines, red `▁` on the line above every removal, also when
  something replaced it. A replaced first line has both. No yellow, no backgrounds.
  A fully deleted file still shows its removed lines
- a file shows whole, scrolled to its first change, also when it's partly staged: staged
  parts are marks and the rest is red and green. Folders and commits show only the
  changed parts
- selected lines get the visual mode gray from nvim (`#343331`) over their own background.
  Copying them flashes orange, which fades into whatever is below it within 0.3 seconds
- edits staged on top of an already staged version are hunks of their own, also inside a new
  file, so `space` takes them out and leaves the older version staged. In the file list
  `space` does that for the whole file and `u` unstages everything. mg only remembers the
  older version while it's open
- in the diff, `space` takes the hunk and `a` the whole file it's in. In the file list `space`
  takes the selected file or folder, and `/` at the top is everything
- staging never moves the view or the cursor. Only `d` and `u` go to the next and
  previous hunk

## Review bar

The files panel shows how much is staged: ten `━` in the middle of its title row, green for
staged files, yellow for partly staged ones and `#343331` for the rest. No number. It counts
files, not lines, and ignores the grep filter. Once everything is staged, a green `^.^` sits
where the spinner goes.

## Scrollbar

The same one as the fff picker in nvim (`lua/picker.lua` there): a 1-column track of thin `│`
in `#282726` with a `┃` thumb in `#575653`, only shown when the content overflows. Every
list has it in the empty column at its right edge, so rows never move, with one more empty
column between it and the diff panel. Dragging the thumb or clicking the track scrolls, and
the selected row moves along only when it would leave the screen.

Text always stops two columns before the bar, in the lists and the diff.

The diff panel has the same one at its right edge. For files and folders in the files panel, a
second line left of it shows where the changes are, with an empty column between them. It's
only the colors, a `┃` per change and nothing in between:

- added or changed `#434A23`, only removed `#612B26`
- already staged `#252D09` and `#3E1715`

The colors never move while scrolling: each one sits where its line is in the whole diff, so
the ones beside the thumb are on screen, give or take a row. A file that's entirely new or
deleted has none, and neither do commits, where a big one would just be a solid line.

## Spinner and status

- Spinner: `| / - \` at 80ms.
- Background work (fetch, push) shows as a short lowercase status in `#878580`, never
  a modal.

## Search

`/` searches the panel that has focus, and each search stays on until its own `esc`:

- files: the tree keeps the files whose changes contain the term
- commits, or a file's history: the list keeps the commits whose message, author or hash match
- the diff, or a commit's: nothing is hidden, `n` / `N` go through the matches
- all lowercase ignores case, a capital makes it exact
- the term sits in cyan next to the panel's title, and the prompt with its count (`3 of 51`)
  replaces the start of the hints
- matches are black on yellow, the one `n` / `N` landed on is black on orange with an orange
  line number
- with both a files and a diff search on, the diff marks the one whose panel has focus, and
  the diff's term turns `#878580` while it's the files'

## Going back

`q` does what `esc` does: it leaves the diff, a commit, a log, a search or a popup. It
quits only when there is nothing left to leave. The last hint says which, `q back` or
`q quit`.

## Hints

One line at the bottom, lowercase `key action` pairs separated by two spaces, keys in
`#CECDC3` and actions in `#878580` (not `#575653`):

```
space stage  c commit  d discard  tab panel  q quit
```
