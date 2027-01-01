# Blocks and dimensions

A pipeline has two types of stage: open file and block. `bloui-cli --list`
prints the dimensions from the code, with every parameter's type and
default.

The keys below are those of [project files](project-files.md).

## Open file

Loads a binary and adds all its bytes. In a project file, `id =
"open-file"`.

| Key | Default | Meaning | `bloui-cli` |
|-----|---------|---------|-------------|
| `path` | | the file; relative paths are relative to the project file | `-i`, `--base` |
| `enabled` | `true` | whether the stage runs | |
| `name` | file name | name shown in the tree (`file` dimension) | |
| `reader` | detected | `elf` | |
| `role` | `current` | `current`, or `base`: a build to compare with, which only gives the deltas (see [Diffs](concepts.md#diffs)) | `--base` |
| `map` | `auto` | `auto`: attach `fw.map` or `fw.elf.map` next to `fw.elf` if there is one; `off`; `{ file = "x.map" }` | `--map` |
| `debug` | `auto` | `auto`: use the file's DWARF debug info, or else a [debug file](#debug-files); `off`; `{ file = "x.debug" }` | |
| `regions` | | memory regions entered by hand, a list of `{ name, origin, length, attrs }` (`attrs` may be left out); they replace the linker map's | `--region` |
| `free_space` | `false` | add the unused part of each memory region as `[free]` bytes (in the `memory` metric); used means taken by anything at its runtime or load address | `--free` |

A linker map or debug file that is missing or doesn't match the binary is
left out with a warning. `free_space` without memory regions gives a
warning too. Tree levels split before a file are applied to its bytes;
filters before it are not.

### Debug files

A separate debug file, as made by `objcopy --only-keep-debug`, gives an
input its DWARF debug info. The file must match: the same build id if both
have one, else the same address and size for every allocated section. With
`debug = "auto"`, an input without DWARF of its own looks for one, in this
order: by build id in `/usr/lib/debug/.build-id/xx/rest.debug`; by the name
in `.gnu_debuglink`, next to the input, in `.debug/` there, and under
`/usr/lib/debug/<input's directory>/`; then `fw.debug` and `fw.elf.debug`
next to `fw.elf`. Files found that don't match are reported and skipped.

## Block

A block filters and splits by one dimension. A project file `[[stage]]`
without `id` is a block.

| Key | Default | Meaning | `bloui-cli` |
|-----|---------|---------|-------------|
| `enabled` | `true` | whether the block runs | |
| `by` | | the dimension: an id, or a table with `id` and its parameters | `-s`, `--color-by` |
| `only` | | keep the listed labels; labels that a later build adds are left out | `--only` |
| `except` | | remove the listed labels; labels that a later build adds are kept | `--except` |
| `matching` | | keep the labels that a regex matches | `--include` |
| `not_matching` | | remove the labels that a regex matches | `--exclude` |
| `split` | `false` | add a tree level, named after the dimension, with a node per kept label | `-s` |
| `color` | `false` | color the treemap by the dimension; one block at most | `--color-by` |

A block skips as a whole, with a reason, if its dimension is not available
on the input.

### Filter

A block has at most one of `only`, `except`, `matching` and `not_matching`.
Without any of them, or with `except = []`, it keeps everything. `only = []`
removes everything.

A listed item selects the label equal to it, with path parts joined by `/`,
and nothing below it: `src` and `src/module` are separate items. A regex
matches anywhere in the label's text (anchor it with `^` and `$`).

A filter doesn't need a split: "keep only `.text`" is a block of its own,
before a block that splits by symbol.

### Color

A coloring block with a split colors the tiles by its tree level. Without a
split, it adds no level and colors each tile by the label with the most
bytes in it.

## Dimensions

| Id | Name | Labels | Unattributed bytes |
|----|------|--------|--------------------|
| `file` | file | the input's name | |
| `segment` | segment | loadable segment, `LOAD #<phdr index> [RWX]`, by runtime address | `[no segment]` |
| `section` | section | output section; also `[ELF header]`, `[program headers]`, `[section headers]` | `[no section]` (padding) |
| `placement` | placement | where a byte ends up: `flash`, `flash > RAM`, `RAM`, `not loaded` | |
| `category` | category | `code`, `rodata`, `data`, `bss`, `unwind`, `debug`, `symtab`, `reloc`, `meta`, `headers` | `[unmapped]` |
| `symbol` | symbol | symbol name, demangled (Rust, C++); the smallest symbol wins where symbols overlap | `[<section>]`, or `[no symbol]` with `fallback=none` |
| `symbol-path` | symbol path | the demangled symbol name as a path: `hw` › `uart` › `Port` › `write` | like `symbol` |
| `symbol-prefix` | name prefix | the first parts of the symbol name: `uart` for `uart_init` | like `symbol` |
| `symbol-kind` | symbol kind | `function`, `object`, `tls`, `other` | like `symbol` |
| `symbol-binding` | symbol binding | `global`, `weak`, `local` | like `symbol` |
| `memory-region` | memory region | memory region, from the linker map or the open file's `regions` | `[no region]` |
| `object-file` | object file | object file from the linker map; archive members as `libhal.a` › `gpio.o` | `[<section>]`, `[fill]` for padding |
| `input-section` | input section | input section from the linker map, like `.text.uart_init` | `[<section>]`, `[fill]` for padding |
| `compile-unit` | compile unit | DWARF compile unit: `main.c`, `hal/gpio.c`; Rust units as `crate: path`. Code by the unit's ranges, variables by the unit they are defined in | `[<section>]`, `[no debug info]` |
| `source-file` | source file | file from the DWARF line table (code inlined from a header is the header's), variables by where they are declared; as a path: `hal` › `gpio.c`, absolute paths under `/` | `[<section>]`, `[no debug info]` |
| `function` | function | function from DWARF, demangled from its linkage name; inlined code by the function it came from (`inlines`); variables by name | `[<section>]`, `[no debug info]` |
| `rules` | rules | another dimension's labels, renamed by [rules](#rules) | the other dimension's, renamed too |
| `regex` | regex | another dimension's labels, grouped by what a regex finds in them | `[other]` for labels not matched |

The name is what tree levels and stage summaries show. A summary adds the
parameters that differ from their defaults: `split by source file
(drop=1)`.

The `placement` labels come from the program headers, so no linker map is
needed:

| Label | Condition | Typical sections |
|-------|-----------|------------------|
| `flash` | content, load address = runtime address | `.text`, `.rodata` |
| `flash > RAM` | content, load address differs | `.data` |
| `RAM` | allocated, no content | `.bss`, heap, stack |
| `not loaded` | not allocated | `.debug_*`, `.symtab` |

A program with an interpreter or a dynamic section (a host program) gets
`image`, `image > memory`, `memory` and `not loaded` instead.

Parameters:

- `symbol`: `demangle` = `auto` (Rust legacy and v0, C++ Itanium) or
  `off` (raw names); `hash` = `strip` (drop Rust hashes like
  `::h0123…` and crate disambiguators) or `keep`; `fallback` = `section`
  or `none`. C++ template arguments are shown as `cpp_demangle` prints
  them (`(unsigned int)64` where `c++filt` prints `64u`).
- `symbol-path`: `split` = `namespace` (at `::` outside brackets; C++
  argument lists and return types are dropped; a Rust `<Type as Trait>::f`
  goes under the type's path, or the trait's when the type has none, like
  `<u32 as core::fmt::Display>`), `chars` (at any of the characters in
  `chars`, default `_`) or `regex` (the capture groups of `regex` that
  match are the parts; names that don't match stay whole); `depth` = at
  most this many parts, 0 for all (`depth=1`: crate or top namespace);
  `leaf` = `keep` or `drop` (group by namespace and type only; names
  without one are `[no namespace]`); and `demangle`, `hash`, `fallback`
  as for `symbol`.
- `symbol-prefix`: `separators` = the characters that separate two parts of
  a name (default `_`; `::` always does; separators inside brackets don't);
  `depth` = the number of leading parts kept, 1 to 64 (default 1); and
  `demangle`, `hash`, `fallback` as for `symbol`. A name with no more parts
  than `depth` is its own group. Leading separators belong to the first
  part, so `__aeabi_uidiv` gives `__aeabi`.
- `symbol-kind`, `symbol-binding`: `fallback` as for `symbol`.
- `compile-unit`, `source-file`: `paths` = `relative` (relative to the
  compile directory if inside it, else absolute), `name` (file name only)
  or `full`. `drop` = the number of levels removed from the end of the
  path, 0 to 32; `keep` = the number of levels then kept from the start, 0
  to 32, where 0 keeps all (the root of an absolute path is not counted, so
  `keep=2` keeps `/usr/include`). With either set, each group is one label,
  and files directly in the compile directory are `[top folder]` after
  `drop=1`; see [grouping by directory](concepts.md#grouping-by-directory).
  `source-file`: `lines` = `off` or `on` (a last level `:<line>` per source
  line; still bytes, so it shows which lines cost the most); no source
  lines with `drop` or `keep` set.
- `function`: `inlines` = `inner` (inlined code by the inlined function:
  whose source the bytes are), `outer` (by the function it is inlined
  into; like `symbol`, but static functions without a symbol count too)
  or `chain` (a path: function › inlined › …, the function's own bytes as
  `[self]`); `demangle`, `hash` as for `symbol`.
- `rules`: `dimension` = the dimension whose labels are renamed (default
  `symbol`), with its own parameters; `rules`; `unmatched` = `keep` (the
  label as it is) or `other` (`[other]`).
- `regex`: `dimension` as for `rules`; `pattern` = a regex, matched
  anywhere. The label is the capture groups that match, joined by `/`, or
  the whole match without any groups. An empty pattern keeps all labels.
  `unmatched` = `other` (`[other]`) or `keep`. Labels in brackets, like
  `[.text]`, are always kept.
- `memory-region`: `by` = `auto` (load address for bytes with content, so
  `.data` is in flash; runtime address otherwise), `vma` or `lma`.
- `object-file`: `archives` = `nest` (`libhal.a` › `gpio.o`), `flat`
  (`libhal.a(gpio.o)`) or `archive` (`libhal.a` only); `paths` = `short`
  (file names) or `full` (as in the map).

`rules` and `regex` are available where their source dimension is.
`object-file` and `input-section` need a linker map; `memory-region` needs
a linker map or memory regions; `compile-unit`, `source-file` and
`function` need DWARF debug info.

DWARF entries outside the binary's allocated sections are ignored: with
`--gc-sections`, the debug info of dropped functions stays, at address 0.
A variable's size is its symbol's, or its type's if it has no symbol.
Rust code inlined from the standard library is named by the local
`rust-src` path in the app's units and by `library/core/...` in core's
own; `rules` can merge them, e.g.
`rules=.*/(library/.*)=>$1` over `source-file`.

Categories come from the section type and flags: `unwind` is `.ARM.exidx`,
`.ARM.extab`, `.eh_frame*` and `.gcc_except_table`; `debug` is `.debug*`,
`.zdebug*`, `.stab*` and `.line`; `symtab` includes string tables; `meta` is
notes, `.comment`, `.ARM.attributes` and other non-allocated sections.

## Rules

The `rules` dimension takes an ordered list of rules: a regex
`pattern` and a `label`. The first rule whose pattern matches a label (path
labels as their parts joined by `/`, like `libhal.a/gpio.o`) gives the new
label, which replaces the whole old one:

- `$1`, `${name}` insert capture groups; `$$` is a `$`.
- A `/` in the label makes a path: `drivers/$1` gives `drivers` › `uart`.
- A label that comes out empty keeps the old label.

On the command line, a rule is `PATTERN=>LABEL`, e.g.
`rules=^libhal\.a/(.*)=>hal/$1`. In a project file, rules are either such
rows or a table:

```toml
[[stage]]
by = { id = "rules", dimension = "object-file", rules = ['^libhal\.a/(.*)=>hal/$1'] }
split = true

# or
[[stage]]
split = true

[stage.by]
id = "rules"
dimension = "object-file"

[[stage.by.rules]]
pattern = '^libhal\.a/(.*)'
label = "hal/$1"
```
