# Development

## Building

```sh
cargo build                          # lib, bloui-cli, bloui (GUI)
cargo build --no-default-features    # without GTK: lib and bloui-cli only
cargo test
```

The GUI (`bloui`, the `gui` feature, on by default) needs GTK 4.14 or
later with its development files: `sudo apt install libgtk-4-dev`. It uses
gtk4-rs (MIT), plain GTK without libadwaita.

## Checks before each commit

```sh
cargo fmt --check
cargo clippy --all-targets           # must be warning-free
cargo test
scripts/check-licenses.py            # dependencies must be GPL-2.0-only compatible
```

GitHub Actions runs these checks, plus `cargo test --no-default-features`,
on every push and pull request (`.github/workflows/ci.yml`).

## Releasing

Bump `version` in `Cargo.toml`, commit, then tag and push:

```sh
git tag v0.2.0
git push origin v0.2.0
```

`.github/workflows/release.yml` checks that the tag matches the version,
runs the tests and publishes to crates.io. It needs a crates.io API token
in the repository secret `CARGO_REGISTRY_TOKEN`.

## Licensing

Bloui is GPL-2.0-only. Every dependency must be compatible with that:
MIT, BSD, ISC, Zlib, Unicode, MPL-2.0, LGPL-2.1, or a dual license with one
of those. **Plain Apache-2.0 is not compatible with GPL-2.0**, so a crate
that is Apache-2.0 only can't be used. `scripts/check-licenses.py` checks all
packages in `Cargo.lock`. Each source file starts with an SPDX line.

## Code layout

One crate: a library with everything except the user interfaces, and two
binaries. **The library has no GUI code**; anything a GUI needs that isn't
widgets or painting (layouts, hit testing, view state) belongs in the
library, so `bloui-cli` can use it too.

```
src/
  model/       core types: address spaces, RangeMap, interner/labels,
               Binary and its chunk table, fragments, sizes and metrics
  param/       parameter schemas and values (stage/dimension settings)
  reader/      Reader trait; elf/ is the only format-specific code
  linkmap/     linker map parsers (GNU ld) and the map/binary check
  debuginfo/   DWARF reader (gimli) into model::DebugInfo: compile units,
               line ranges, functions and inlined scopes, variables
  symname/     symbol names: demangling (Rust, C++), splitting into paths
  rules/       regex relabeling rules (rules dimension)
  dimension/   Dimension trait; builtin/ has file, segment, section,
               placement, category, symbols, symbol paths and prefixes,
               memory region, object file, input section, the DWARF
               dimensions, rules and regex
  pipeline/    Stage (open file or block), Block and its Selection,
               Pipeline and the coloring block, History, PipelineCtx
               (interner and caches), linker maps, debug files and free
               space
  engine/      label translation, fragment refinement, result tree,
               runner with per-stage cache, preview of a block
  registry/    the lists of readers and dimensions
  project/     *.bloui.toml load/save, presets
  render/      treemap layouts and hit testing, cushion shading, colors,
               images (PNG), scenes (display lists for frontends)
  view/        view state (selection, hover, zoom, keeps them across
               reruns) and the cached treemap view; frontends forward
               input here and paint the scene
  bin/bloui/       GTK frontend: app (startup), window (layout, actions,
                   open/save, undo), pipeline (the stage list and + menu),
                   choices (the dimension menus), editor/ (the dialog for a
                   block or an open file: drafts, apply, fields built
                   from ParamSpecs), tree_view (ColumnView over a lazy
                   TreeListModel), treemap (widget painting the scene),
                   legend, style (CSS), worker (runs the Runner and
                   previews off the GUI thread)
  bin/bloui-cli/   text frontend
data/
  io.github.pengi.bloui.desktop   desktop entry (the app id is
                                  io.github.pengi.bloui)
  icons/hicolor/                  the logo, also the window icon; bloui
                                  adds data/icons to the icon theme when
                                  run from the source tree
docs/images/   the README's screenshot
```

Dependencies go one way: `model`, `param`, `symname`, `rules` → `reader`, `dimension` →
`engine`, `pipeline` → `registry`, `project` → binaries.

### Adding a dimension

Write a factory and the implementation in one file under
`dimension/builtin/`, and add it to the list in that directory's `mod.rs`.
Add its id and name to a group in `bin/bloui/choices.rs`; a test checks
that every dimension is in one. Parameters are declared as `ParamSpec`s;
`ParamValues::resolve` checks and fills them in before `create` is called,
so `create` can read them with the typed getters. The GUI builds its fields
from the same specs: give each a label and help text, and use
`ParamSpec::visible_when(key, value)` for a parameter that only matters for
some value of another.

`DimensionFactory::create` gets the registry, so a dimension can be built
on another one (`rules` and `regex` take a `ParamSpec::dimension` parameter
and create it with `registry.create_dimension`). A dimension that needs
something the binary may not have (a linker map) says so in
`Dimension::availability`; a block of that dimension is then skipped.
Symbol-based dimensions use `label_symbols` in `builtin/symbol.rs`.

A dimension returns a `Labeling`: label entries in any address space, an
overlap policy, and a fallback label. Use tiers for fallbacks that should
lose against real labels (the symbol dimension's `[.text]`). Place a range
in a section with `Binary::places_in_section`, which gives its file range
and its runtime range (the latter covers NOBITS sections like `.bss`).

### Pipeline and preview

The stage types are fixed: `Stage::Open` and `Stage::Block`. A `Block` is a
dimension, a `Selection` of its labels and a `split` flag; `Pipeline` holds
the index of the coloring block. Add a
capability as a dimension, or as an option of open file.

Code that changes a binary (attaches something) makes a copy with
`Binary::derive` through `PipelineCtx::derive_binary`, which caches it so
reruns keep the same binary and its cached labels. It reports with
`ctx.note()` and `ctx.warn()`.

The editor of a block uses three `Runner` methods. Each runs the stages
before an index if their output isn't cached, and none changes the
pipeline:

- `preview(pipeline, index, draft)` returns a `Preview`: the sizes that
  reach the block (`input`), the sizes the filter keeps (`kept`), and one
  list of `items`, every label that reaches the block, biggest first. An
  item has its label, sizes, whether it is kept, its bytes per placement,
  its address range, its biggest `MAX_MEMBERS` symbols and the number of
  all its symbols. A split makes one node of each kept item. `Err` holds
  the reason why the draft can't run.
- `availability(pipeline, index)` tells for each dimension, with default
  parameters, whether it can label the files opened before the index.
- `regroup(pipeline, index, draft, by)` returns the selection for a changed
  parameter that renames the labels, such as `drop`: the selection keeps
  every new item that holds bytes the draft keeps.

## Tests

- Unit tests next to the code (range maps, chunk tables, params, cutting).
- `tests/elf_reader.rs`: reader output against facts from `readelf`/`nm`.
- `tests/embedded.rs`: linker map parsing and checking, memory regions,
  free space, object files.
- `tests/engine.rs`: invariants: totals don't depend on split order,
  children sum to their parent, filter statistics add up, flash/RAM by
  placement, the runner's cache.
- `tests/preview.rs`: preview sizes equal the result after Apply.
- `tests/dimensions.rs`, `tests/rules.rs`, `tests/symbols.rs`: what the
  dimensions label.
- `tests/debuginfo.rs`: DWARF and separate debug files.
- `tests/diff.rs`: comparing two builds.
- `tests/presets.rs`: the built-in and user presets.
- `tests/render.rs`: layout invariants (inside bounds, areas proportional,
  no overlaps), hit testing against brute force, cushion rendering.
- `tests/view.rs`: zoom/selection, surviving a rerun, treemap view caching.
- `tests/cli.rs`: snapshots of `bloui-cli` output in `tests/snapshots/`.
  After an intended output change, run `BLOUI_BLESS=1 cargo test --test cli`
  and review the diff.

### Fixtures

`tests/fixtures/` has the sources and build scripts of the test binaries,
and the built files, so tests don't need the toolchains:

- `cortexm/`: Cortex-M4 firmware built with `arm-none-eabi-gcc` and its own
  linker script (FLASH/RAM, `.data` loaded from flash, NOLOAD `.stack`),
  with a static library (`libhal.a`), libgcc's 64-bit division, and
  startup code in assembly without debug info. `build.sh` rebuilds `fw.elf`
  and `fw.map`.
- `cxx/`: the same kind of firmware in C++ (`arm-none-eabi-g++`):
  namespaces, an anonymous namespace, a class template with two instances,
  an operator, a weak alias, and `.isra` clones.
- `rust/`: a `#![no_std]` Rust firmware for `thumbv7em-none-eabihf`, built
  with plain `rustc` and linked by `arm-none-eabi-gcc` with GNU ld, so the
  map is a GNU ld map. The app crate has legacy-mangled names and `core`
  v0-mangled ones; `core` brings its DWARF along, hence the file size.
- `debugfile/`: stripped builds of the cortexm sources (with a build id)
  and their separate debug files: `linked.elf` (found by debug link),
  `plain.elf` (`plain.debug` next to it), `buildid.elf` (under
  `root/.build-id/`, with `root` as the debug directory).
- `diff/`: two builds of a copy of the cortexm sources, `v1.elf` and
  `v2.elf` (`-DV2`: a function added, one removed, a buffer and a string
  grown), with maps, for diffs.
- `host/`: a small x86-64 PIE built with `gcc`. `build.sh` rebuilds it.

After rebuilding a fixture, update the numbers in the tests and the
snapshots.

### Testing the GUI

Run the GUI on a nested X server, not your own desktop:

```sh
Xephyr :7 -screen 1200x800 -br -ac &
DISPLAY=:7 GDK_BACKEND=x11 GDK_DEBUG=no-portals GTK_A11Y=none \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent HOME=/tmp/bloui-home \
    target/debug/bloui
DISPLAY=:7 import -window root shot.png
```

Without a session bus, file dialogs stay inside Xephyr (GTK uses its own
chooser); with yours, GTK asks the desktop portal and the dialog opens on
your own desktop. Keyboard input via `xdotool` needs `xdotool windowfocus --sync <window>`
first, as there is no window manager.
