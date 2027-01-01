# `bloui-cli`

`bloui-cli` runs a pipeline and prints the result tree as text or CSV. It
has the same backend as the GUI.

```
bloui-cli [OPTIONS] [PROJECT]
```

The pipeline is built from a project file (`PROJECT`), if given, followed by
the stages given as options, **in command-line order**:

| Option | What it adds |
|--------|--------------|
| `-i, --input FILE` | open a file |
| `--base FILE` | open a build to compare with (see [Diffs](#diffs)) |
| `--map FILE` | linker map of the input before it (a map next to the input is attached anyway) |
| `--region NAME:ORIGIN:LENGTH` | a memory region of the input before it; repeat for more, they replace the map's |
| `--free` | free space of the memory regions of the input before it |
| `-s, --split DIM[:K=V,..]` | a block that splits by a dimension, e.g. `-s section`, `-s symbol:fallback=none` |
| `--only DIM=ITEM` | a block that keeps bytes labeled exactly ITEM (path labels joined by `/`); several in a row with the same DIM keep any of the items |
| `--except DIM=ITEM` | a block that removes bytes labeled ITEM; combines in the same way |
| `--include DIM=REGEX` | a block that keeps bytes whose label matches |
| `--exclude DIM=REGEX` | a block that removes bytes whose label matches |
| `-k, --keep file\|memory\|load` | a filter by placement: `load` keeps what is stored in flash (or the image), `memory` adds `.bss`, the stack and free space, `file` adds what is not loaded to `load` |
| `-p, --preset NAME` | the blocks of a preset (see `--list-presets` and [project files](project-files.md#presets)) |

Put `-i` before the blocks: a file opened after a filter is not filtered.

Output options:

| Option | Meaning |
|--------|---------|
| `-m, --sort METRIC` | sort by `size`, `file`, `memory` or `load` (see [sizes](concepts.md#sizes)); percentages, diff columns, legend and treemap use it too. Default: `size` |
| `--order size\|delta\|name` | order of children: by size (default), by change from the base (biggest either way first), or by name |
| `--changed` | with a base: only what changed |
| `-d, --depth N` | show at most N levels |
| `-n, --limit N` | show at most N children per node, the rest as `[k more]` (default 20, 0 = all) |
| `--bytes` | exact byte counts instead of `1.23Ki` |
| `--csv` | CSV, one row per leaf, one column per level |
| `--stats` | what each stage did, before the tree |
| `--save FILE` | save the pipeline (and `--color-by`) as a project file; relative paths are rewritten for the file's directory |
| `--save-preset NAME` | save the pipeline without its inputs as a user preset |
| `--list-presets` | list the built-in and user presets |
| `--list` | list all dimensions with their parameters |
| `--treemap FILE.png` | also render a cushion treemap (by the `--sort` metric) |
| `--size WxH` | treemap size in pixels (default `1024x640`) |
| `--layout squarified\|slice` | treemap layout (default `squarified`) |
| `--color-by L` | color treemap tiles and the legend by a tree level (name or index), any dimension (`object-file:archives=flat`), or `change`. Default: the coloring block of the last preset or the project, else the first level |
| `--legend` | print the colors' legend: labels with their sizes (up to 20, the rest as `[other]`) |

The tree has the columns `FILE`, `MEMORY` and `LOAD`, and the percentage of
the total in the `-m` metric (`%S` for `size`).

A split that `--color-by` names becomes the coloring block. A dimension
that no tree level uses gets a block without a split, which colors.

Without any blocks, the tree has only the total. `-p default` gives the
pipeline the GUI starts with.

If a stage fails, `bloui-cli` prints the error, shows the result without that
stage, and exits with status 1. A block whose dimension is not available
(object files without a linker map) is skipped with a message on stderr.
Warnings (a linker map that doesn't match) go to stderr too; `--stats` also
shows the other notes ("attached fw.map").

## Dimension parameters

`-s DIM:K=V,..`, `--color-by` and the `DIM` of `--only`, `--except`,
`--include` and `--exclude` take the parameters listed by `--list`,
separated by commas (so values can't contain commas there):

- Repeat a key to give a list.
- Set a parameter of a dimension parameter with a dot:
  `rules:dimension=symbol-path,dimension.depth=2`.
- Tables take one row per key, columns joined by the separator `--list`
  shows: `rules=^hw/uart=>drivers`.

```sh
# Group symbols by namespace two levels deep, then rename some groups.
bloui-cli -i fw.elf -s 'rules:dimension=symbol-path,dimension.depth=2,rules=^hw/uart=>drivers/uart,rules=^(app)=>$1,unmatched=other'

# Rename memory regions; free space gets the new names too.
bloui-cli -i fw.elf --free -s 'rules:dimension=memory-region,rules=^FLASH$=>flash,rules=^RAM$=>ram'

# Group symbols by the part before the first underscore.
bloui-cli -i fw.elf -k load -s 'regex:pattern=^([a-z]+)_' -s symbol

# Group compile units by directory.
bloui-cli -i fw.elf -k load -s compile-unit:drop=1

# Keep one top-level source directory, by symbol.
bloui-cli -i fw.elf --only 'source-file:keep=1=hal' -s symbol

# Only what is in RAM, by runtime address.
bloui-cli -i fw.elf --only 'memory-region:by=vma=RAM' -s symbol
```

## Diffs

`--base FILE` adds a build to compare with. The tree shows the current
build (`-i`); the base only gives the changes. Labels are matched by
name, so the usual splits work (section, symbol, object file, …), but
not `file`, which keeps the two builds apart.

```sh
bloui-cli -i v2.elf --base v1.elf -k load -s symbol --order delta --changed
```

```
     BASE      SIZE     DELTA  CHANGE  symbol
    1.63Ki    1.66Ki       +32   +1.9%  TOTAL
        0        44       +44     new  ├─ report (new)
       44         0       -44 -100.0%  ├─ uart_put_hex (removed)
       ...
```

`--color-by change` colors the treemap (`--treemap`) and the legend
(`--legend`) by change: new orange, grown red, shrunk green, unchanged
grey; grown and shrunk fade towards grey for small relative changes. The
legend's sizes are the changes (removed code has no tiles, but is listed).

The columns are the base size, the current size, the change and the
change in percent of the base, all for the metric (`-m`). Removed things
stay in the tree with size 0. CSV output gets `base_file`, `base_memory`
and `base_load` columns. `--stats` counts the current build only.

## Examples

```sh
# Flash usage by compile unit and symbol: the GUI's default.
bloui-cli -i fw.elf -p default

# Flash usage by section and symbol.
bloui-cli -i fw.elf -k load -s section -s symbol

# RAM and flash per segment and kind of content, without debug info.
bloui-cli -i fw.elf --exclude 'section=^\.debug' -s segment -s category

# Every section, exact sizes, sorted by size in the file.
bloui-cli -i fw.elf -s section -m file --bytes -n 0

# How full are FLASH and RAM, and what's in them by object file.
bloui-cli -i fw.elf --free -s memory-region -s object-file -d 2

# Regions by hand, when there's no map.
bloui-cli -i fw.elf --region FLASH:0x08000000:64K --region RAM:0x20000000:16K \
    --free -s memory-region

# Flash usage by source directory and symbol.
bloui-cli -i fw.elf -p flash-by-source

# Flash usage per object file and input section.
bloui-cli -i fw.elf -k load -s object-file -s input-section

# A treemap of the flash image, colored by object file.
bloui-cli -i fw.elf -k load -s object-file -s input-section -n 0 \
    --treemap flash.png

# Two files side by side.
bloui-cli -i old.elf -i new.elf -s file -s section

# Save the pipeline, and run it again later with extra stages.
bloui-cli -i fw.elf -k load -s section --save flash.bloui.toml
bloui-cli flash.bloui.toml -s symbol
```
