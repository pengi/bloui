# Concepts

## The pipeline

An analysis is a list of **stages** that run in order. The pipeline starts
empty, with no bytes at all. There are two types:

1. **Open file** loads a binary and adds all its bytes. It also holds the
   data that belongs to the file: linker map, debug file, memory regions
   and free space.
2. A **block** has one *dimension* and a list of its labels. The filter
   keeps the bytes with the selected labels. With `split` on, each kept
   label also becomes a node of a new level in the result tree. A block
   filters and splits by the same dimension: keeping `.text` and splitting
   by compile unit takes two blocks.

One block of the pipeline can also **color** the treemap by its dimension,
with or without a split.

A newly opened file gets this pipeline:

1. Open file.
2. Filter by placement: what is stored in flash.
3. Split by compile unit, which colors.
4. Split by symbol.

Without debug info, block 3 is skipped and the symbols color the treemap.

The final bytes are aggregated into a tree. Each stage reports the bytes it
got and the bytes it passed on, so you can see what a filter removed.

A block is skipped, with a reason, if its dimension is not available on its
input (object files without a linker map, say). A stage that fails is
skipped too. The pipeline continues in both cases.

A file opened after a split gets the labels of the tree levels that exist.
Filters before it do not apply to it, so open files come first.

Reruns are cheap: each stage's output is cached, and editing stage *k* only
reruns stages *k* and later. A dimension's labels are cached per binary.

## Dimensions

A **dimension** labels the bytes of a binary: `section` gives `.text`,
`.data`, …; `symbol` gives function and object names. Blocks filter, split
and color by dimensions. Bytes a dimension can't attribute get an explicit
label in brackets, like `[no symbol]` or `[ELF header]`.

A label can be a path (`a/b/c`), which becomes several tree levels. Filters
match the whole label, with the parts joined by `/`: the item `vendor` does
not select `vendor/x/y.c`. A pattern like `^vendor/`, or a
[grouping](#grouping-by-directory), selects a whole directory. When one
label is a prefix of another (`fw › main` and `fw › main › {{closure}}`),
the shorter one's bytes go to a `[self]` node under it, so children always
add up to their parent.

See [the reference](reference.md) for all dimensions.

## Address spaces

A byte can live in up to three address spaces:

| Space | Meaning | Example on Cortex-M |
|-------|---------|---------------------|
| file  | offset in the ELF file | everything, including debug info |
| VMA   | address at runtime | `.data` in RAM at `0x20000000` |
| LMA   | address it is loaded from (ELF `p_paddr`) | `.data`'s initial values in flash |

Bloui cuts a binary into **chunks**, runs of bytes that have the same length
in every space they're in. The chunks come from the loadable segments
(program headers). A file range outside the segments, like debug info, has no
VMA or LMA. The memory-only part of a segment (`.bss`, `.stack`) has a VMA
but no file offset and no LMA, as nothing is loaded for it.

### Where `.data` counts

On a microcontroller, `.data` is stored in flash (its LMA) and copied to RAM
(its VMA) at startup. Bloui counts it **once, where it is stored: in flash**.
A split by section still shows it as `.data`, and the `placement` dimension
labels it `flash > RAM`. Its runtime copy in RAM is not counted as used (or
as free), so RAM adds up to its size minus `.data`.

Dimensions label ranges in whichever space suits them, and Bloui translates
the labels through the chunk table. That's why a split by section (labeled by
file offset) and a filter by memory region (by load or runtime address)
work together.

## Sizes

Every node in the tree has three sizes, and a fourth computed from them:

| Metric   | What it counts |
|----------|----------------|
| `file`   | bytes in the ELF file |
| `memory` | bytes allocated at runtime: code, constants, `.data`, `.bss`, stack (and free space, when added) |
| `load`   | bytes with content that are allocated: the flash image |
| `size`   | every byte once, in the file or in memory: `file` + `memory` − `load` |

The GUI shows `size`. `bloui-cli` prints `file`, `memory` and `load`, and
`-m` selects the metric that sorts and that percentages refer to (default:
`size`). Dynamically allocated memory (heap) isn't visible.

### Why one size is enough

A filter by placement already decides which bytes count. Within one
placement, each of `file`, `memory` and `load` is either the full size or
zero:

```console
$ bloui-cli -i fw.elf -s placement --bytes
     FILE    MEMORY      LOAD      %S  placement
    18976      3108      1668  100.0%  TOTAL
    17308         0         0   84.8%  ├─ not loaded
     1660      1660      1660    8.1%  ├─ flash
        0      1440         0    7.1%  ├─ RAM
        8         8         8    0.0%  └─ flash > RAM
```

Choosing the placements therefore replaces choosing a metric:

- the flash image (`load`) is `flash` and `flash > RAM`;
- RAM use at runtime is `RAM` and `flash > RAM`;
- without a placement filter, the total adds debug info, flash and RAM.

## Memory regions and free space

Memory regions (`FLASH`, `RAM`, …) come from the linker map's "Memory
Configuration", or are entered by hand in the open file (`regions`). The
`memory-region` dimension places each byte where it is stored: by its load
address if it has content, otherwise (`.bss`, stack) by its runtime
address.

The `free_space` option of the open file adds the unused part of each
region as `[free]` bytes, so a region's `memory` size is its full length
(RAM less the runtime copy of `.data`):

```console
$ bloui-cli -i fw.elf --free -s memory-region -d 1
     FILE    MEMORY      LOAD      %S  memory region
   18.5Ki    80.0Ki    1.63Ki  100.0%  TOTAL
   1.63Ki    64.0Ki    1.63Ki   66.1%  ├─ FLASH
   16.9Ki         0         0   17.4%  ├─ [no region]
        0    16.0Ki         0   16.5%  └─ RAM
```

Free space is labeled `[free]` by every dimension except `memory-region`
(and `rules` or `regex` over it).

Without any memory regions, the `placement` dimension still tells flash
from RAM. It reads the program headers.

## Linker maps

A GNU ld map file (`-Wl,-Map=fw.map`) adds what the ELF file doesn't say:
which object file and archive member each byte came from, the input
sections (`.text.uart_init` with `-ffunction-sections`), padding (`*fill*`),
and the memory regions. It works without debug info, so it also covers
startup assembly and precompiled libraries.

An open file attaches `fw.map` or `fw.elf.map` automatically when it sits
next to `fw.elf`. Its `map` option names one elsewhere, or turns the map
off. Bloui checks that the map matches the binary (every section in both
must have the same address and size), so a map from an older build isn't
used by mistake. The file then opens without the map, with a warning.

## Debug info

With DWARF debug info (`-g`), bytes can be traced back to the source:
`compile-unit` (the file given to the compiler: everything it produced,
code and variables), `source-file` (the file each byte of code comes from
by the line table, so a `static inline` function or a C++ template from a
header is counted in the header; with `lines=on`, down to source lines)
and `function` (the function each byte was written in: code the compiler
inlined counts for the inlined function, or as a chain under the
function it was inlined into).
Code without debug info (assembly built without `-g`, libgcc) keeps its
section label, like `[.text]`. Debug info is read only when a pipeline
uses it. It can also come from a separate debug file (see [Debug files](reference.md#debug-files)),
found automatically for stripped binaries.

## Grouping by directory

`compile-unit` and `source-file` give one label per file. Two parameters
group the files by directory instead. Both default to 0, which is off.

| Parameter | Effect |
|-----------|--------|
| `drop` | removes this many levels from the end of the path; 1 gives the directory |
| `keep` | then keeps at most this many levels from the beginning |

| File | `drop=1` | `keep=2` | `drop=1,keep=2` |
|------|----------|----------|-----------------|
| `src/module/a/x.c` | `src/module/a` | `src/module` | `src/module` |
| `src/module/y.c` | `src/module` | `src/module` | `src/module` |
| `src/main.c` | `src` | `src/main.c` | `src` |
| `main.c` | `[top folder]` | `main.c` | `[top folder]` |

A group is one label, whatever its depth: one tree node with one color, and
one item to filter on. The root of an absolute path does not count as a
level. Labels in brackets, like `[.text]`, stay as they are. A Rust crate
prefix stays in front of the path (`core: library/core/src`).

`source-file` counts inline code for the header it is written in;
`compile-unit` counts it for the `.c` file that includes the header.

## Diffs

Two builds can be compared: one input is the **current** build, another
(an open file with `role = "base"`, `--base` on the command line) the **base**. Every
stage works on both; the tree adds up each node's size in the current
build and, separately, in the base, so each node knows its change: grown,
shrunk, new, removed or unchanged. The current build is what the tree and
the treemap show; something removed stays in the tree with size 0 and a
negative change. Labels are matched by name (sections, symbols with
demangled names and stripped Rust hashes, object files, …), not by
address. Several inputs of the same role add up (bootloader and app).
Tiles can be colored by change: new orange, grown red, shrunk green,
unchanged grey, with weaker colors for small relative changes; removed
code (blue in the legend and the list) has no tiles.

## Treemap

The treemap shows the result tree as nested rectangles, each with an area
proportional to its size (in `bloui-cli`, the `-m` metric). It's drawn
WinDirStat-style, with cushion shading: each level adds a "bump", so the
nesting is visible without borders.

- Layouts: *squarified* (Bruls et al.; tiles as square as possible, the
  default) or *slice and dice* (alternating rows and columns per level).
- Tiles smaller than a pixel are folded into their parent.
- Colors come from the coloring block: from its tree level, or, without a
  split, from the label with the most bytes in each tile. Without a coloring
  block, or if it is disabled, skipped or fails, the first level colors.
  Each label has its own color from a hash of its name, so it keeps it when
  the pipeline changes; but labels are colored biggest first, and one whose
  color a bigger label already has takes the next free one, so the 12
  biggest labels always differ. Zooming doesn't change colors. Bracketed
  labels such as `[no symbol]` are grey; free space is flat light grey, so
  how full a memory region is shows at a glance.

## Symbols

For ARM, the Thumb bit (bit 0) of function addresses is cleared, and the
mapping symbols `$t`, `$a` and `$d` are ignored. Where symbols overlap, the
smallest one wins. For aliases with the same range, a global name is
preferred over a weak one, then a local one, then the first by name.

Bytes in a section that no symbol covers are labeled `[<section>]` (for
example `[.text]` for padding or assembly code without a size), or
`[no symbol]` with `fallback=none`.
