# The GUI (`bloui`)

```sh
bloui [FILE.elf | PROJECT.bloui.toml]
```

The window starts empty. Open an ELF file or a project file with the open
button (Ctrl+O), from the command line, or by dropping it on the window.

An ELF file gets a default pipeline: keep what is stored in flash (filter by
placement), split by compile unit, which colors the treemap, then split by
symbol. Without debug info, the split by compile unit is skipped with a
warning, and the symbols color the treemap. A project file brings its own
pipeline (see [project files](project-files.md)). Opening another file
replaces the current one; **+** in the header bar adds files to the open
pipeline instead (Ctrl+Shift+O), or a build to compare with (see
[Diffs](#diffs)). Dropping files on an open pipeline adds them; a dropped
project opens. Either way, the pipeline can then be changed in the pipeline
pane, and the result follows every change.

## Layout

- **Pipeline pane** (left, F9 hides it): the stages, top to bottom. See
  [Pipeline list](#pipeline-list).
- **Header bar**: open, **+**, save (Ctrl+S; Ctrl+Shift+S saves under a new
  name; "Color by change" is saved too), **Presets** (apply a
  [preset](project-files.md#presets) to the open inputs, or save the current
  blocks as one), zoom out and, with a base build, **Color by change** and
  **Only changes**.
- **Tree list**: name, size, percentage of the total, a bar with the share
  of the parent, the number of fragments, and the lowest runtime address.
  Click a column header (name, size, Δ) to sort by it; click again to
  reverse.
- **Treemap**: cushion treemap of the tree, or of the zoomed-in node. The
  tooltip of a tile lists its path from the top of the tree, one level per
  row.
- **Legend** (right of the tree list, F8 hides it): the labels of the colors
  under the zoomed-in node, biggest first, with their sizes (the rest as
  `[other]` after 40). For a coloring block without a split, sizes are all
  bytes with that label, also where another label wins the tile. Hovering a
  label outlines its tiles; clicking it selects the biggest node with it.
- **Status bar**: the node under the mouse (or the selected node): path,
  size, share, address. When zoomed in, the zoom node comes first in
  brackets. On the right, the notes (skipped and failed stages and
  warnings, listed in the tooltip), and **Watch files**: while it is on
  (the default), the result is redone when an input, linker map or debug
  file changes on disk, half a second after the last write. Its tooltip
  lists the watched files. F5 reloads by hand.

Every size counts each byte once, wherever it is: in the file, in memory or
both. Without a filter by placement, totals add up debug info, flash and
RAM. To see one of them, filter by placement.

## Pipeline list

Each row has a checkbox to turn the stage on or off, an icon for its kind,
a summary, the bytes that it adds or removes ("+62.4Ki", "−1.29Ki"), and a
warning or error icon (with the reason as tooltip) when the stage was
skipped or failed. The pencil button opens the stage's dialog. Rows of
blocks end with a **radio button**: the active one marks the block that
colors the treemap. A block without a split can color too; the tiles then
take the colors of its items.

| Summary | Stage |
|---------|-------|
| `open fw.elf` | open file |
| `compare with old.elf` | open file as base build |
| `keep placement: flash, flash > RAM` | filter with checked items |
| `remove section: .bss` | filter with unchecked items |
| `keep symbol ~ ^uart` | filter by pattern |
| `split by compile unit (drop=1)` | split |
| `split by section, except .bss` | filter and split |
| `section: no filter or split` | neither; the block can still color |

The toolbar has undo, redo, remove, and **+**. A click selects a row.
Double-click a row, press Enter, or click its pencil button to edit the
stage. Drag a row, or press Alt+Up or Alt+Down, to move it.

**+** adds a block after the selected row, or at the end if no row is
selected. Its menu lists what a block can filter and split by, and **Open
another file…**. A choice that the file can't support is disabled, and its
tooltip gives the reason.

A new block keeps everything and splits, except for Placement and Section,
which start without a split. A new block that splits colors the treemap if
no other block does.

| Group | Choices |
|-------|---------|
| Target | Section, Placement, Memory region |
| Source | Source file, Compile unit, Function, Object file, Input section |
| Symbol | Symbol, Name prefix, Namespace (`symbol-path`), Symbol kind, Symbol binding |
| Custom | Regex, Regex rules (`rules`) |
| Other | Category, Segment, Input file |

## Block dialog

Adding or editing a block opens a dialog over the main window. The tree
list, the treemap and the legend keep showing the pipeline as it is. The
pipeline changes only on **Apply** (Ctrl+Enter), as one undo step.
**Cancel**, Escape and closing the dialog discard the changes.

A block has one dimension and one list of items, the labels of that
dimension in the bytes that reach the block. The checked items are kept:

- **Split** on: the block filters, and each kept item becomes a node in the
  tree.
- **Split** off: the block only filters.

With all items checked and **New items** on Show, the block doesn't filter.

The button at the top chooses the dimension. Its parameters are beside or
below it, rarer ones in the **⋯** menu. Changing the dimension checks all
items. A field with an invalid value turns red, gives the reason in its
tooltip and disables Apply; the list stays as it was for the last valid
value.

Compile unit and Source file have two fields that group files by path:

| Field | Effect |
|-------|--------|
| Drop from end | removes this many levels from the end; 1 gives the directory |
| Keep from start | then keeps at most this many levels; 2 gives `src/module` for everything below it |

0 turns either off. The list shows the resulting groups at once. A group is
checked if anything in it was checked before. Stepping a field back restores
the items as last checked by hand.

The list shows per item a checkbox, size, bar and placement badge. The badge
tooltip gives the address range and the size per placement. The arrow of a
row, where there is one, shows up to 20 of the item's biggest symbols, then
"+k more"; these are for information only. A click on a row checks or
unchecks it. An item that was selected earlier, but is not in the build, is
listed as "not in this build" and stays selected.

There are two ways to select:

- **Items**: check what to keep. **All** and **None** act on the items that
  match the search. **Flash** and **RAM** (**Image** and **Memory** for host
  programs) check exactly what takes space there. **New items** sets whether
  labels that a later build adds are hidden or shown.
- **Pattern**: **Keep** or **Remove** what a regular expression finds. Items
  that it finds come first.

The line below the list gives the bytes kept of those that reach the block.
If the block can't run, the list area gives the reason.

When a watched file changes while the dialog is open, the list is updated
and the changes in the dialog stay.

## Open file dialog

Editing an open-file row opens a dialog with the same buttons. Fields:

| Field | Value |
|-------|-------|
| File | the input |
| Name | the name in the tree; the file name if empty |
| Format | Detect, or a reader |
| Role | Current build, or Base build |
| Linker map | Automatic, Off, or File |
| Debug info | Automatic, Off, or File |
| Memory regions | rows of name, start, size and attributes; they replace the linker map's. Sizes and addresses take `4096`, `0x1000`, `4K`, `1.5M` |
| Add free space of memory regions | adds `[free]` bytes |

See [the reference](reference.md#open-file) for what each field does.

## Diffs

**+ › Compare with…** in the header bar adds a build to compare with (an
open file with the base role) and turns **Color by change** on. The tree and
the treemap still show the current build, and the base gives the changes:

- The tree list gets **Base**, **Δ** and **Δ%** columns. Names and
  changes are colored: grown red, shrunk green, new orange, removed blue
  and struck through (removed things stay in the list with size 0).
- **Color by change** (header bar) uses the same colors on the tiles,
  fading for small relative changes; unchanged tiles are grey. The legend
  sums the changes per kind. Off, the coloring block gives the colors.
- **Only changes** (header bar) hides the unchanged rows in the list;
  the treemap keeps showing the whole build.
- Sorting by **Δ** puts the biggest changes, either way, first.
- The status bar adds the base size and the change.

## Mouse and keys

| Where     | Input                       | Does                               |
|-----------|-----------------------------|------------------------------------|
| Treemap   | click                       | select (also in the tree list)     |
| Treemap   | double-click                | zoom in one level, towards the tile |
| Treemap   | right click, back button, Backspace | zoom out                   |
| Treemap   | Home                        | zoom out all the way               |
| Treemap   | Enter                       | zoom to the selected node          |
| Treemap   | Up                          | select the parent                  |
| Tree list | select a row                | select it in the treemap           |
| Tree list | double-click, Enter         | zoom to that node                  |
| Pipeline  | click a row                 | select the stage                   |
| Pipeline  | double-click a row, Enter   | edit the stage                     |
| Pipeline  | drag a row, Alt+Up, Alt+Down | move the stage                    |
| Pipeline  | Delete                      | remove the selected stage          |
| Dialog    | Ctrl+Enter                  | apply                              |
| Dialog    | Escape                      | clear the search, or cancel        |
| Anywhere  | Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y | undo, redo pipeline edits         |
| Anywhere  | F9                          | show or hide the pipeline pane     |
| Anywhere  | F8                          | show or hide the legend            |

Selection, zoom and expanded rows are kept by path when the result
changes.

Saving a project writes the pipeline; relative paths in it are rewritten
to be relative to the project's directory.
