# Project files

A project file (`*.bloui.toml`) stores a pipeline: an array of `[[stage]]`
tables. A table with `id = "open-file"` opens a file; a table without `id`
is a block: a dimension (`by`) with an optional filter and split. See
[the reference](reference.md) for all keys. Optionally, a `description` and
a `[view]` table with how to look at the result.

```toml
description = "Flash usage of the firmware, by source directory and symbol"

[view]
color_by_change = false  # true: color by the change from the base build

[[stage]]
id = "open-file"
path = "build/fw.elf"

[[stage]]
by = "placement"
only = ["flash", "flash > RAM"]

[[stage]]
by = { id = "compile-unit", drop = 1, keep = 2 }
except = ["vendor/x"]
split = true
color = true

[[stage]]
by = "symbol"
not_matching = '^__'
split = true

[[stage]]
enabled = false
by = "section"
split = true
```

- Relative paths are relative to the project file's directory.
- A dimension (`by`) is either its id (`"section"`) or a table with `id`
  and the dimension's parameters.
- A block has at most one of `only`, `except`, `matching` and
  `not_matching`, and adds a tree level with `split = true`.
- A block colors with `color = true`, with or without a split; one block at
  most.
- Sizes and addresses can be integers or text: `0x20000000`, `"64K"`.
- Unknown keys and parameters are errors, so typos don't go unnoticed.

An open file with all its data:

```toml
[[stage]]
id = "open-file"
path = "build/fw.elf"
name = "app"
map = { file = "build/app.map" }
debug = "off"
regions = [
    { name = "FLASH", origin = 0x08000000, length = "64K" },
    { name = "RAM", origin = "0x20000000", length = "16K" },
]
free_space = true
```

`bloui-cli --save FILE` writes the current pipeline as a project file.
Stages given on the command line after a project file are appended to it.
`--color-by` wins over the project's `[view]`.

## Presets

A preset is a project file without open-file stages: a way of looking at
any input. Applying one in the GUI keeps the open files and replaces all
blocks; its `[view]` is applied too. `bloui-cli -p` appends the preset's
blocks to the pipeline.

Built in:

| Name | Blocks |
|------|--------|
| `default` | keep what is stored in flash (by placement), split by compile unit (colors), then by symbol; used for newly opened files |
| `flash-by-source` | keep what is stored in flash, split by source directory (`source-file` with `drop = 1, keep = 2`, colors), then by symbol |
| `flash-by-object-file` | keep what is stored in flash, split by object file (colors), then by symbol |
| `sections` | split by section (colors), then by symbol |
| `ram` | keep what takes RAM at runtime (`RAM`, `flash > RAM`), split by section (colors), then by symbol |

The placement filters also list the `image` and `memory` labels, so the
presets work on host programs. `sections` shows the whole file.

User presets live in `~/.config/bloui/presets/NAME.bloui.toml` (or under
`$XDG_CONFIG_HOME`); one with a built-in's name replaces it. Save one with
`bloui-cli --save-preset NAME` or the GUI's Presets menu, or write it by
hand.
