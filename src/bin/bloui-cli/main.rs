// SPDX-License-Identifier: GPL-2.0-only
//! `bloui-cli`: run a pipeline and print the result tree as text or CSV.

mod output;

use bloui::engine::{AnalysisTree, Runner, SortKey, StageStatus};
use bloui::model::{MemoryRegion, Metric, Role};
use bloui::param::{DimRef, ParamKind, ParamSpec, ParamValue, ParamValues};
use bloui::pipeline::{Attach, Block, OpenFile, Pipeline, Selection, Stage};
use bloui::project::{Project, preset};
use bloui::registry::Registry;
use bloui::render::ColorBy;
use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

/// Size analysis of ELF files, as a pipeline of stages.
///
/// Stages from a project file run first, then the files (-i, --base) and
/// the blocks (-s, -k, --only, --except, --include, --exclude, -p) given
/// as options, in command-line order.
#[derive(Parser)]
#[command(name = "bloui-cli", version)]
struct Cli {
    /// Project file (*.bloui.toml) with a pipeline.
    project: Option<PathBuf>,

    /// Open an input file.
    #[arg(short, long, value_name = "FILE")]
    input: Vec<String>,

    /// Compare with this build: an input that only gives the deltas. Its map and debug info are found as for -i.
    #[arg(long, value_name = "FILE")]
    base: Vec<String>,

    /// Split by a dimension, adding a tree level: `section`,
    /// `symbol:fallback=none`.
    #[arg(short, long, value_name = "DIM[:K=V,..]")]
    split: Vec<String>,

    /// Keep only bytes whose DIM label is ITEM, the whole label with path
    /// parts joined by `/` (`vendor/x/y.c`). In a row with the same DIM:
    /// any of the items.
    #[arg(long, value_name = "DIM=ITEM")]
    only: Vec<String>,

    /// Remove bytes whose DIM label is ITEM. In a row with the same DIM: any
    /// of the items.
    #[arg(long, value_name = "DIM=ITEM")]
    except: Vec<String>,

    /// Keep only bytes whose DIM label matches REGEX.
    #[arg(long, value_name = "DIM=REGEX")]
    include: Vec<String>,

    /// Remove bytes whose DIM label matches REGEX.
    #[arg(long, value_name = "DIM=REGEX")]
    exclude: Vec<String>,

    /// Keep only bytes in the file, in memory, or loaded (flash image): a
    /// filter by placement.
    #[arg(short, long, value_name = "file|memory|load")]
    keep: Vec<String>,

    /// The linker map of the input before it. A map next to the input
    /// (fw.map) is attached automatically.
    #[arg(long, value_name = "FILE")]
    map: Vec<String>,

    /// A memory region of the input before it: `FLASH:0x08000000:64K`.
    /// Repeat for more; they replace the linker map's.
    #[arg(long, value_name = "NAME:ORIGIN:LENGTH")]
    region: Vec<String>,

    /// Add the free part of each memory region of the input before it.
    #[arg(long, num_args = 0, default_missing_value = "true")]
    free: Vec<bool>,

    /// Add the stages of a preset (see --list-presets).
    #[arg(short, long, value_name = "NAME")]
    preset: Vec<String>,

    /// Sort by, and show percentages of, this metric. `size` counts every
    /// byte once, in the file or in memory.
    #[arg(
        short = 'm',
        long,
        default_value = "size",
        value_name = "size|file|memory|load"
    )]
    sort: String,

    /// Order of children: by size, by change from the base (biggest
    /// either way first), or by name.
    #[arg(long, default_value = "size", value_name = "size|delta|name")]
    order: String,

    /// With --base: show only what changed.
    #[arg(long)]
    changed: bool,

    /// Show at most this many tree levels.
    #[arg(short, long)]
    depth: Option<usize>,

    /// Show at most this many children per node (0: all).
    #[arg(short = 'n', long, default_value_t = 20)]
    limit: usize,

    /// Print CSV: one row per leaf, one column per level.
    #[arg(long)]
    csv: bool,

    /// Print exact byte counts.
    #[arg(long)]
    bytes: bool,

    /// Print what each stage did.
    #[arg(long)]
    stats: bool,

    /// List the dimensions to filter and split by, with their parameters.
    #[arg(long)]
    list: bool,

    /// Also render a cushion treemap to this PNG file.
    #[arg(long, value_name = "FILE.png")]
    treemap: Option<PathBuf>,

    /// Treemap size in pixels.
    #[arg(long, default_value = "1024x640", value_name = "WxH")]
    size: String,

    /// Treemap layout.
    #[arg(long, default_value = "squarified", value_name = "squarified|slice")]
    layout: String,

    /// Color treemap tiles (and the legend) by a tree level, by name or
    /// index, or by any dimension: `section`, `1`, `object-file:archives=flat`;
    /// or by `change` from the base build (with --base).
    /// Default: the last preset's or the project's, else the first level.
    #[arg(long, value_name = "LEVEL|DIM[:K=V,..]")]
    color_by: Option<String>,

    /// Print a legend for the colors: labels with their sizes.
    #[arg(long)]
    legend: bool,

    /// Save the pipeline (and --color-by) as a project file.
    #[arg(long, value_name = "FILE")]
    save: Option<PathBuf>,

    /// Save the pipeline without its inputs as a user preset.
    #[arg(long, value_name = "NAME")]
    save_preset: Option<String>,

    /// List the presets.
    #[arg(long)]
    list_presets: bool,
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(c) => c,
        Err(e) => e.exit(),
    };
    match run(&cli, &matches) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("bloui-cli: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli, matches: &ArgMatches) -> Result<ExitCode, String> {
    let registry = Arc::new(Registry::builtin());
    if cli.list {
        output::list(&registry);
        return Ok(ExitCode::SUCCESS);
    }
    let preset_dir = preset::user_dir();
    if cli.list_presets {
        output::presets(&preset::all(preset_dir.as_deref()), &registry);
        return Ok(ExitCode::SUCCESS);
    }

    let sort =
        Metric::from_name(&cli.sort).ok_or_else(|| format!("unknown metric '{}'", cli.sort))?;
    let mut project = Project::default();
    let mut base_dir = PathBuf::from(".");
    if let Some(p) = &cli.project {
        project = bloui::project::load(p).map_err(|e| e.to_string())?;
        base_dir = p.parent().map_or_else(|| ".".into(), Path::to_path_buf);
    }
    let edits = edits(
        cli,
        matches,
        &registry,
        preset_dir.as_deref(),
        cli.project.is_some(),
    )?;
    for e in edits {
        e.apply(&mut project)?;
    }
    // Options win over presets, presets over the project file.
    if let Some(text) = &cli.color_by {
        project.view.color_by_change = text == "change";
        if !project.view.color_by_change {
            set_color(&mut project.pipeline, text, &registry)?;
        }
    }
    if let Some(path) = &cli.save {
        // Paths are relative to `base_dir`; in the file, to its directory.
        let abs = |p: &Path| std::path::absolute(p).map_err(|e| e.to_string());
        // The parent of a bare file name is empty, which can't be made absolute.
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        let dir = abs(parent.unwrap_or(Path::new(".")))?;
        let mut saved = project.clone();
        bloui::project::rebase_paths(&mut saved.pipeline, &abs(&base_dir)?, &dir);
        bloui::project::save(path, &saved).map_err(|e| e.to_string())?;
    }
    if let Some(name) = &cli.save_preset {
        let dir = preset_dir.ok_or("no config directory: set HOME or XDG_CONFIG_HOME")?;
        let path = preset::save(&dir, name, &project).map_err(|e| e.to_string())?;
        eprintln!("bloui-cli: saved preset '{name}' as {}", path.display());
    }
    let pipeline = project.pipeline;
    if pipeline.open_files().next().is_none() {
        return Err("no input: use -i FILE or a project file (see --help)".into());
    }

    let mut runner = Runner::new(registry.clone());
    runner.ctx.base_dir = base_dir;
    let result = runner.run(&pipeline);
    let mut failed = false;
    for (i, report) in result.reports.iter().enumerate() {
        let summary = pipeline.stages()[i].summary(&registry);
        for w in report.notes.iter().filter(|n| n.starts_with("warning: ")) {
            eprintln!("bloui-cli: stage {} ({summary}): {w}", i + 1);
        }
        match &report.status {
            StageStatus::Failed(e) => {
                eprintln!("bloui-cli: stage {} ({summary}) failed: {e}", i + 1);
                failed = true;
            }
            StageStatus::Unavailable(e) => {
                eprintln!("bloui-cli: stage {} ({summary}) skipped: {e}", i + 1)
            }
            _ => {}
        }
    }
    let mut tree = AnalysisTree::build(&result.state, &runner.ctx.interner, sort);
    tree.sort_by(match cli.order.as_str() {
        "size" => SortKey::Size(sort),
        "delta" => SortKey::Delta(sort),
        "name" => SortKey::Name,
        o => return Err(format!("--order expects size, delta or name, got '{o}'")),
    });
    if cli.changed {
        tree = tree.changed_only();
    }
    let opts = output::Options {
        sort,
        depth: cli.depth,
        limit: cli.limit,
        bytes: cli.bytes,
    };
    let mut out = String::new();
    if cli.stats {
        output::stats(&mut out, &pipeline, &result.reports, &registry, &opts);
    }
    if cli.csv {
        output::csv(&mut out, &tree, &opts);
    } else {
        output::tree(&mut out, &tree, &opts);
    }
    let color_by = if !cli.legend && cli.treemap.is_none() {
        ColorBy::default()
    } else if !project.view.color_by_change {
        ColorBy::of_pipeline(&mut runner.ctx, &pipeline, &result, &tree)
            .map_err(|e| e.to_string())?
    } else if tree.has_base {
        ColorBy::Change
    } else {
        return Err("color by change needs a base build (--base)".into());
    };
    if cli.legend {
        let entries = bloui::render::legend(&tree, &color_by, AnalysisTree::ROOT, sort, 20);
        output::legend(&mut out, &entries, tree.root().sizes.get(sort), &opts);
    }
    print!("{out}");
    if let Some(path) = &cli.treemap {
        treemap(cli, &tree, &color_by, sort, path)?;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// What one option does to the project.
enum Edit {
    Add(Stage),
    Preset(Project),
    Map(PathBuf),
    Region(MemoryRegion),
    FreeSpace,
    /// Keep (or remove) items of a dimension.
    Pick {
        by: DimRef,
        items: Vec<String>,
        keep: bool,
    },
}

impl Edit {
    fn apply(self, project: &mut Project) -> Result<(), String> {
        let pipeline = &mut project.pipeline;
        match self {
            Edit::Add(stage) => pipeline.push(stage),
            Edit::Preset(p) => {
                pipeline.append(preset::strip_inputs(&p.pipeline));
                project.view.color_by_change |= p.view.color_by_change;
            }
            Edit::Map(path) => last_input(pipeline, "map")?.map = Attach::File(path),
            Edit::Region(region) => last_input(pipeline, "region")?.regions.push(region),
            Edit::FreeSpace => last_input(pipeline, "free")?.free_space = true,
            Edit::Pick { by, items, keep } => {
                let select = if keep {
                    Selection::Only(items)
                } else {
                    Selection::AllExcept(items)
                };
                pipeline.push(Block::filter_by(by, select));
            }
        }
        Ok(())
    }
}

fn last_input<'a>(pipeline: &'a mut Pipeline, option: &str) -> Result<&'a mut OpenFile, String> {
    pipeline
        .open_files_mut()
        .next_back()
        .ok_or(format!("--{option} needs an input before it (-i FILE)"))
}

/// What the pipeline options do, in command-line order.
fn edits(
    cli: &Cli,
    matches: &ArgMatches,
    registry: &Registry,
    preset_dir: Option<&Path>,
    absolute_inputs: bool,
) -> Result<Vec<Edit>, String> {
    let mut edits: Vec<(usize, Edit)> = Vec::new();
    let mut add = |id: &str, values: &[String], f: &dyn Fn(&str) -> Result<Edit, String>| {
        let indices = matches.indices_of(id).into_iter().flatten();
        for (v, i) in values.iter().zip(indices) {
            edits.push((i, f(v)?));
        }
        Ok::<_, String>(())
    };
    // With a project file, relative paths there are relative to the
    // project, so make paths given here absolute.
    let path = |v: &str| -> Result<PathBuf, String> {
        if absolute_inputs {
            std::path::absolute(v).map_err(|e| e.to_string())
        } else {
            Ok(PathBuf::from(v))
        }
    };
    add("input", &cli.input, &|v| {
        Ok(Edit::Add(OpenFile::new(path(v)?).into()))
    })?;
    add("base", &cli.base, &|v| {
        let open = OpenFile {
            role: Role::Base,
            ..OpenFile::new(path(v)?)
        };
        Ok(Edit::Add(open.into()))
    })?;
    add("map", &cli.map, &|v| Ok(Edit::Map(path(v)?)))?;
    add("region", &cli.region, &|v| {
        v.parse().map(Edit::Region).map_err(|e| e.to_string())
    })?;
    add("free", &vec![String::new(); cli.free.len()], &|_| {
        Ok(Edit::FreeSpace)
    })?;
    add("split", &cli.split, &|v| {
        Ok(Edit::Add(Block::split_by(dim_ref(v, registry)).into()))
    })?;
    for (option, values, keep) in [("only", &cli.only, true), ("except", &cli.except, false)] {
        add(option, values, &|v| {
            let (dim, item) =
                split_dim(v).ok_or(format!("--{option} expects DIM=ITEM, got '{v}'"))?;
            Ok(Edit::Pick {
                by: dim_ref(dim, registry),
                items: vec![item.to_owned()],
                keep,
            })
        })?;
    }
    for (option, values, select) in [
        (
            "include",
            &cli.include,
            Selection::Matching as fn(String) -> Selection,
        ),
        ("exclude", &cli.exclude, Selection::NotMatching),
    ] {
        add(option, values, &|v| {
            let (dim, regex) =
                split_dim(v).ok_or(format!("--{option} expects DIM=REGEX, got '{v}'"))?;
            let block = Block::filter_by(dim_ref(dim, registry), select(regex.to_owned()));
            Ok(Edit::Add(block.into()))
        })?;
    }
    add("keep", &cli.keep, &|v| Ok(Edit::Add(keep_block(v)?.into())))?;
    add("preset", &cli.preset, &|name| {
        preset::find(name, preset_dir)
            .map(|p| Edit::Preset(p.project))
            .ok_or(format!("unknown preset '{name}' (see --list-presets)"))
    })?;
    edits.sort_by_key(|(i, _)| *i);
    let mut edits: Vec<Edit> = edits.into_iter().map(|(_, e)| e).collect();
    edits.dedup_by(|next, prev| match (next, prev) {
        (
            Edit::Pick { by, items, keep },
            Edit::Pick {
                by: prev_by,
                items: prev_items,
                keep: prev_keep,
            },
        ) if by == prev_by && keep == prev_keep => {
            prev_items.append(items);
            true
        }
        _ => false,
    });
    Ok(edits)
}

/// The filter for `--keep`, by placement.
fn keep_block(what: &str) -> Result<Block, String> {
    const LOADED: [&str; 4] = ["flash", "flash > RAM", "image", "image > memory"];
    let more: &[&str] = match what {
        "load" => &[],
        "memory" => &["RAM", "memory", "[free]"],
        "file" => &["not loaded"],
        _ => {
            return Err(format!("--keep expects file, memory or load, got '{what}'"));
        }
    };
    let items = LOADED.iter().chain(more).map(|s| (*s).to_owned()).collect();
    Ok(Block::filter_by(
        DimRef::new("placement"),
        Selection::Only(items),
    ))
}

/// Splits `DIM=REST`, where DIM can have parameters: `symbol:hash=keep=x`
/// is `symbol:hash=keep` and `x`.
fn split_dim(text: &str) -> Option<(&str, &str)> {
    let mut at = text.find('=')?;
    if text[..at].contains(':') {
        // `at` ends a key; the value ends at `,` (more follow) or `=`.
        loop {
            let end = at + 1 + text[at + 1..].find([',', '='])?;
            if text[end..].starts_with('=') {
                at = end;
                break;
            }
            at = end + text[end..].find('=')?;
        }
    }
    Some((&text[..at], &text[at + 1..]))
}

/// `symbol:fallback=none,x=y` → a dimension. Keys work as in
/// [`set_param`].
fn dim_ref(text: &str, registry: &Registry) -> DimRef {
    let (id, rest) = text.split_once(':').unwrap_or((text, ""));
    let specs = registry
        .dimension(id)
        .map(|f| f.params())
        .unwrap_or_default();
    let mut dim = DimRef::new(id);
    for kv in rest.split(',').filter(|s| !s.is_empty()) {
        let (k, v) = kv.split_once('=').unwrap_or((kv, "true"));
        set_param(&mut dim.params, &specs, registry, k, v);
    }
    dim
}

/// Sets one `key=value` from the command line. `dim.key=value` sets a
/// parameter of the dimension parameter `dim` (nesting works for
/// dimensions of dimensions), and a repeated key makes a list.
fn set_param(
    params: &mut ParamValues,
    specs: &[ParamSpec],
    registry: &Registry,
    key: &str,
    value: &str,
) {
    if let Some((base, sub)) = key.split_once('.') {
        let mut map = match params.get(base) {
            Some(ParamValue::Map(m)) => m.clone(),
            Some(ParamValue::Text(id)) => {
                ParamValues::new().with("id", ParamValue::Text(id.clone()))
            }
            _ => match specs.iter().find(|s| s.key == base).map(|s| &s.default) {
                Some(ParamValue::Map(m)) => m.clone(),
                _ => ParamValues::new(),
            },
        };
        let sub_specs = match map.get("id") {
            Some(ParamValue::Text(id)) => registry.dimension(id).map(|f| f.params()),
            _ => None,
        };
        set_param(
            &mut map,
            &sub_specs.unwrap_or_default(),
            registry,
            sub,
            value,
        );
        params.set(base, ParamValue::Map(map));
        return;
    }
    let value = ParamValue::Text(value.into());
    let is_dim = specs
        .iter()
        .any(|s| s.key == key && s.kind == ParamKind::Dimension);
    let new = match (params.get(key), value) {
        (Some(ParamValue::Map(m)), ParamValue::Text(id)) if is_dim => {
            ParamValue::Map(m.clone().with("id", ParamValue::Text(id)))
        }
        (Some(ParamValue::Text(old)), ParamValue::Text(v)) => {
            ParamValue::List(vec![old.clone(), v])
        }
        (Some(ParamValue::List(old)), ParamValue::Text(v)) => {
            let mut l = old.clone();
            l.push(v);
            ParamValue::List(l)
        }
        (_, v) => v,
    };
    params.set(key, new);
}

/// Lets the block that makes a tree level color, by the level's index,
/// its name or its dimension. Another dimension gets a block that only colors.
fn set_color(pipeline: &mut Pipeline, text: &str, registry: &Registry) -> Result<(), String> {
    let levels: Vec<(usize, &DimRef)> = pipeline
        .stages()
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let block = s.block().filter(|b| b.enabled && b.split)?;
            Some((i, &block.by))
        })
        .collect();
    let by = dim_ref(text, registry);
    let named = |dim: &DimRef| {
        let factory = registry.dimension(&dim.id);
        factory.is_some_and(|f| f.name() == text)
    };
    let level = match text.parse::<usize>() {
        Ok(n) => Some(
            levels
                .get(n)
                .ok_or(format!("--color-by: no tree level {n}"))?,
        ),
        Err(_) => levels
            .iter()
            .find(|(_, dim)| named(dim))
            .or_else(|| levels.iter().find(|(_, dim)| **dim == by)),
    };
    if let Some(&(index, _)) = level {
        pipeline.set_color(Some(index));
        return Ok(());
    }
    registry
        .create_dimension(&by)
        .map_err(|e| format!("--color-by: {e}"))?;
    pipeline.push(Block::new(by));
    pipeline.set_color(Some(pipeline.stages().len() - 1));
    Ok(())
}

fn treemap(
    cli: &Cli,
    tree: &AnalysisTree,
    color_by: &ColorBy,
    sort: Metric,
    path: &Path,
) -> Result<(), String> {
    use bloui::render::{self, LayoutOptions, Rect, TreemapLayout};
    let (w, h) = cli
        .size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .filter(|&(w, h)| w > 0 && h > 0 && w <= 16384 && h <= 16384)
        .ok_or(format!("--size expects WxH, got '{}'", cli.size))?;
    let layout: &dyn TreemapLayout = match cli.layout.as_str() {
        "squarified" => &render::Squarified,
        "slice" => &render::SliceAndDice,
        l => return Err(format!("unknown layout '{l}'")),
    };
    let bounds = Rect::new(0.0, 0.0, w as f64, h as f64);
    let map = layout.layout(
        tree,
        AnalysisTree::ROOT,
        sort,
        bounds,
        &LayoutOptions::default(),
    );
    let colors = color_by.scheme(tree, sort);
    let img = render::cushion::render(&map, tree, &colors, w, h, &Default::default());
    img.write_png(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::split_dim;

    #[test]
    fn dimension_and_item() {
        for (text, want) in [
            ("section=.text", Some(("section", ".text"))),
            ("symbol=^a::b=c", Some(("symbol", "^a::b=c"))),
            ("symbol=", Some(("symbol", ""))),
            (
                "symbol-path:depth=1=src",
                Some(("symbol-path:depth=1", "src")),
            ),
            (
                "symbol:hash=keep,demangle=off=a,b=c",
                Some(("symbol:hash=keep,demangle=off", "a,b=c")),
            ),
            ("section", None),
            ("symbol-path:depth=1", None),
        ] {
            assert_eq!(split_dim(text), want, "{text}");
        }
    }
}
