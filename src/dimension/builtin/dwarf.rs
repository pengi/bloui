// SPDX-License-Identifier: GPL-2.0-only
//! Dimensions from DWARF debug information: compile unit, source file,
//! function.

use super::symbol::{NameStyle, demangle_params};
use crate::Result;
use crate::dimension::{Dimension, DimensionFactory, Labeling};
use crate::model::debuginfo::{DebugInfo, Function, Scope, SourceFile, Variable};
use crate::model::{AddrSpace, Availability, Binary, Interner, Label, Overlap, Span, Sym};
use crate::param::{ParamSpec, ParamValues};
use crate::registry::Registry;
use std::collections::HashMap;
use std::num::NonZeroUsize;

pub struct CompileUnitDim;

impl DimensionFactory for CompileUnitDim {
    fn id(&self) -> &'static str {
        "compile-unit"
    }
    fn name(&self) -> &'static str {
        "compile unit"
    }
    fn description(&self) -> &'static str {
        "Compile unit from the DWARF debug info: the source file given to the \
         compiler, with the code and variables it produced"
    }
    fn params(&self) -> Vec<ParamSpec> {
        let mut params = grouping_params();
        params.push(paths_param());
        params
    }
    fn create(&self, params: &ParamValues, _registry: &Registry) -> Result<Box<dyn Dimension>> {
        Ok(Box::new(CompileUnits {
            paths: Paths::from_params(params),
            grouping: Grouping::from_params(params),
        }))
    }
}

struct CompileUnits {
    paths: Paths,
    /// `None`: one label per unit.
    grouping: Option<Grouping>,
}

impl CompileUnits {
    /// The label of the unit `name`.
    fn show(&self, name: &str, comp_dir: Option<&str>) -> String {
        let path = |path| {
            let shown = self.paths.show(path, comp_dir);
            match self.grouping {
                Some(g) => g.group(&shown),
                None => shown,
            }
        };
        // Rust names a unit `src/lib.rs/@/crate.hash-cgu.0`. The crate stays
        // outside the grouped path, so that two crates never share a group.
        match name.split_once("/@/") {
            Some((file, cgu)) => {
                let krate = cgu.split('.').next().unwrap_or(cgu);
                format!("{krate}: {}", path(file))
            }
            None => path(name),
        }
    }
}

impl Dimension for CompileUnits {
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        let info = crate::debuginfo::get(bin)?;
        let mut l = new_labeling(bin, interner);
        let labels: Vec<Label> = info
            .units
            .iter()
            .map(|u| Label::single(interner.intern(&self.show(&u.name, u.comp_dir.as_deref()))))
            .collect();
        for (u, label) in info.units.iter().zip(&labels) {
            for &r in &u.ranges {
                l.push(AddrSpace::Vma, r, label.clone());
            }
        }
        for v in &info.variables {
            if let Some(span) = variable_span(bin, v) {
                l.push(AddrSpace::Vma, span, labels[v.unit as usize].clone());
            }
        }
        Ok(l)
    }

    fn availability(&self, bin: &Binary) -> Availability {
        needs_debug_info(bin)
    }
}

pub struct SourceFileDim;

impl DimensionFactory for SourceFileDim {
    fn id(&self) -> &'static str {
        "source-file"
    }
    fn name(&self) -> &'static str {
        "source file"
    }
    fn description(&self) -> &'static str {
        "Source file of each byte from the DWARF line table (code inlined \
         from a header is the header's), and of each variable"
    }
    fn params(&self) -> Vec<ParamSpec> {
        let mut params = grouping_params();
        params.push(paths_param());
        params.push(
            ParamSpec::choice(
                "lines",
                "Lines",
                &[("off", "Files only"), ("on", "Split files by source line")],
            )
            .help("No source lines with drop or keep set: one group per path"),
        );
        params
    }
    fn create(&self, params: &ParamValues, _registry: &Registry) -> Result<Box<dyn Dimension>> {
        let levels = match Grouping::from_params(params) {
            Some(g) => Levels::Groups(g),
            None => Levels::Files {
                lines: params.text("lines") == "on",
            },
        };
        Ok(Box::new(SourceFiles {
            paths: Paths::from_params(params),
            levels,
        }))
    }
}

struct SourceFiles {
    paths: Paths,
    levels: Levels,
}

/// The tree levels of a source file label.
#[derive(Clone, Copy)]
enum Levels {
    /// One level per part of the path, and with `lines` one for the line.
    Files { lines: bool },
    /// One level: the group of the path.
    Groups(Grouping),
}

impl SourceFiles {
    fn file_label(&self, f: &SourceFile, line: u32, interner: &mut Interner) -> Label {
        let text = self.paths.show(&f.path, f.comp_dir.as_deref());
        let lines = match self.levels {
            Levels::Groups(g) => return Label::single(interner.intern(&g.group(&text))),
            Levels::Files { lines } => lines,
        };
        let mut parts = Vec::new();
        if text.starts_with('/') {
            parts.push(interner.intern("/"));
        }
        parts.extend(
            text.split('/')
                .filter(|p| !p.is_empty())
                .map(|p| interner.intern(p)),
        );
        if lines {
            parts.push(interner.intern(&format!(":{line}")));
        }
        Label::from_path(parts)
    }
}

impl Dimension for SourceFiles {
    /// Labels code by the line table and variables by their declaring file.
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        let info = crate::debuginfo::get(bin)?;
        let mut l = new_labeling(bin, interner);
        let by_line = matches!(self.levels, Levels::Files { lines: true });
        let mut labels: HashMap<(u32, u32), Label> = HashMap::new();
        let mut label = |file: u32, line: u32, interner: &mut Interner| {
            let line = if by_line { line } else { 0 };
            labels
                .entry((file, line))
                .or_insert_with(|| self.file_label(&info.files[file as usize], line, interner))
                .clone()
        };
        // A file has many more line ranges than files alternate: one entry per
        // run of ranges keeps the labels small.
        let mut lines = info.lines.iter().peekable();
        while let Some(first) = lines.next() {
            let mut span = first.span;
            while let Some(next) = lines.next_if(|r| {
                r.span.start == span.end
                    && r.file == first.file
                    && (!by_line || r.line == first.line)
            }) {
                span.end = next.span.end;
            }
            l.push(
                AddrSpace::Vma,
                span,
                label(first.file, first.line, interner),
            );
        }
        for v in &info.variables {
            if let (Some(span), Some(file)) = (variable_span(bin, v), v.file) {
                l.push(AddrSpace::Vma, span, label(file, v.line, interner));
            }
        }
        Ok(l)
    }

    fn availability(&self, bin: &Binary) -> Availability {
        needs_debug_info(bin)
    }
}

pub struct FunctionDim;

impl DimensionFactory for FunctionDim {
    fn id(&self) -> &'static str {
        "function"
    }
    fn name(&self) -> &'static str {
        "function"
    }
    fn description(&self) -> &'static str {
        "Function from the DWARF debug info, with code inlined into it by the \
         function it came from; variables by name"
    }
    fn params(&self) -> Vec<ParamSpec> {
        let mut params = vec![ParamSpec::choice(
            "inlines",
            "Inlined code",
            &[
                (
                    "inner",
                    "By the inlined function: whose source the bytes are",
                ),
                ("outer", "By the function it is inlined into"),
                ("chain", "As a path: function › inlined › …"),
            ],
        )];
        params.extend(demangle_params());
        params
    }
    fn create(&self, params: &ParamValues, _registry: &Registry) -> Result<Box<dyn Dimension>> {
        let inlines = match params.text("inlines") {
            "outer" => Inlines::Outer,
            "chain" => Inlines::Chain,
            _ => Inlines::Inner,
        };
        Ok(Box::new(Functions {
            inlines,
            names: NameStyle::from_params(params),
        }))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Inlines {
    Inner,
    Outer,
    Chain,
}

struct Functions {
    inlines: Inlines,
    names: NameStyle,
}

impl Functions {
    fn show(&self, f: &Function) -> String {
        match &f.linkage_name {
            Some(raw) => self.names.show(raw).into_owned(),
            None => f.name.clone(),
        }
    }
}

impl Dimension for Functions {
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        let info = crate::debuginfo::get(bin)?;
        let mut l = new_labeling(bin, interner);
        let names: Vec<Sym> = info
            .functions
            .iter()
            .map(|f| interner.intern(&self.show(f)))
            .collect();
        let mut labels: HashMap<Vec<u32>, Label> = HashMap::new();
        for (span, chain) in scope_segments(&info) {
            let key: Vec<u32> = match self.inlines {
                Inlines::Inner => chain.last().into_iter().copied().collect(),
                Inlines::Outer => chain.first().into_iter().copied().collect(),
                Inlines::Chain => chain,
            };
            let label = labels
                .entry(key)
                .or_insert_with_key(|k| Label::from_path(k.iter().map(|&f| names[f as usize])))
                .clone();
            l.push(AddrSpace::Vma, span, label);
        }
        for v in &info.variables {
            if let Some(span) = variable_span(bin, v) {
                let name = self.show(&Function {
                    name: v.name.clone(),
                    linkage_name: v.linkage_name.clone(),
                });
                l.push(AddrSpace::Vma, span, Label::single(interner.intern(&name)));
            }
        }
        Ok(l)
    }

    fn availability(&self, bin: &Binary) -> Availability {
        needs_debug_info(bin)
    }
}

/// The code ranges cut where scopes start and end, each with the
/// functions of the scopes covering it, outermost first.
fn scope_segments(info: &DebugInfo) -> Vec<(Span, Vec<u32>)> {
    let mut scopes: Vec<&Scope> = info.scopes.iter().collect();
    scopes.sort_by_key(|s| (s.span.start, s.depth));
    let mut bounds: Vec<u64> = scopes
        .iter()
        .flat_map(|s| [s.span.start, s.span.end])
        .collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut out = Vec::new();
    let mut active: Vec<&Scope> = Vec::new();
    let mut next = 0;
    for w in bounds.windows(2) {
        let seg = Span::new(w[0], w[1]);
        active.retain(|s| s.span.end > seg.start);
        while next < scopes.len() && scopes[next].span.start <= seg.start {
            active.push(scopes[next]);
            next += 1;
        }
        if active.is_empty() {
            continue;
        }
        let mut covering: Vec<&Scope> = active.clone();
        covering.sort_by_key(|s| s.depth);
        out.push((seg, covering.iter().map(|s| s.function).collect()));
    }
    out
}

fn needs_debug_info(bin: &Binary) -> Availability {
    if bin.attachments.debug.is_some() {
        Availability::Available
    } else {
        Availability::Unavailable("no DWARF debug info".into())
    }
}

/// Bytes without debug info are labeled by section, like `[.text]`.
fn new_labeling(bin: &Binary, interner: &mut Interner) -> Labeling {
    let mut l = Labeling::new(
        Overlap::SmallestWins,
        Label::single(interner.intern("[no debug info]")),
    );
    super::push_section_fallback(&mut l, bin, interner);
    l
}

/// A variable's bytes: the size of the symbol at its address if there is
/// one, else of its type.
fn variable_span(bin: &Binary, v: &Variable) -> Option<Span> {
    let size = bin
        .symbols
        .iter()
        .filter(|s| s.addr == v.addr && s.size > 0)
        .map(|s| s.size)
        .max()
        .or(v.size)?;
    Some(Span::at(v.addr, size))
}

fn grouping_params() -> Vec<ParamSpec> {
    vec![
        ParamSpec::int("drop", "Drop from end", 0, 32, 0).help(
            "Levels removed from the end of the path: 1 gives the directory, one group \
             per directory; 0 removes none",
        ),
        ParamSpec::int("keep", "Keep from start", 0, 32, 0).help(
            "Levels then kept from the start of the path, the root of an absolute path \
             not counted: 2 gives src/module for all below it; 0 keeps all",
        ),
    ]
}

/// How a path is cut to the group it belongs to: levels are dropped from
/// the end, then at most `keep` are kept from the start.
#[derive(Clone, Copy)]
enum Grouping {
    Drop(NonZeroUsize),
    Keep { drop: usize, keep: NonZeroUsize },
}

impl Grouping {
    /// `None` if the parameters leave paths whole.
    fn from_params(p: &ParamValues) -> Option<Self> {
        let drop = p.int("drop") as usize;
        match NonZeroUsize::new(p.int("keep") as usize) {
            Some(keep) => Some(Grouping::Keep { drop, keep }),
            None => NonZeroUsize::new(drop).map(Grouping::Drop),
        }
    }

    /// The group of `path`. The root of an absolute path is no level; a
    /// placeholder like `[unknown file]` is no path.
    fn group(self, path: &str) -> String {
        if path.starts_with('[') && path.ends_with(']') {
            return path.to_owned();
        }
        let (drop, keep) = match self {
            Grouping::Drop(drop) => (drop.get(), usize::MAX),
            Grouping::Keep { drop, keep } => (drop, keep.get()),
        };
        let mut parts: Vec<&str> = path
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect();
        parts.truncate(parts.len().saturating_sub(drop).min(keep));
        let joined = parts.join("/");
        match (path.starts_with('/'), joined.is_empty()) {
            (true, _) => format!("/{joined}"),
            (false, true) => "[top folder]".into(),
            (false, false) => joined,
        }
    }
}

fn paths_param() -> ParamSpec {
    ParamSpec::choice(
        "paths",
        "Paths",
        &[
            (
                "relative",
                "Relative to the compile directory, if inside it",
            ),
            ("name", "File names only"),
            ("full", "Full paths"),
        ],
    )
}

#[derive(Clone, Copy)]
enum Paths {
    Relative,
    Name,
    Full,
}

impl Paths {
    fn from_params(p: &ParamValues) -> Self {
        match p.text("paths") {
            "name" => Paths::Name,
            "full" => Paths::Full,
            _ => Paths::Relative,
        }
    }

    /// `path` (relative to `comp_dir` or absolute) as shown.
    fn show(self, path: &str, comp_dir: Option<&str>) -> String {
        let full = match comp_dir {
            Some(dir) if !path.starts_with('/') => format!("{}/{path}", dir.trim_end_matches('/')),
            _ => path.to_owned(),
        };
        let full = normalize(&full);
        match self {
            Paths::Full => full,
            Paths::Name => full.rsplit('/').next().unwrap_or(&full).to_owned(),
            Paths::Relative => match comp_dir.map(normalize) {
                Some(dir) if dir != "." => full
                    .strip_prefix(&dir)
                    .and_then(|p| p.strip_prefix('/'))
                    .map_or_else(|| full.clone(), str::to_owned),
                _ => full,
            },
        }
    }
}

/// Drops `.` parts and resolves `..` where possible.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let joined = parts.join("/");
    match (path.starts_with('/'), joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".into(),
        (false, false) => joined,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ParamValue;

    fn grouping(drop: i64, keep: i64) -> Option<Grouping> {
        Grouping::from_params(
            &ParamValues::new()
                .with("drop", ParamValue::Int(drop))
                .with("keep", ParamValue::Int(keep)),
        )
    }

    fn group(path: &str, drop: i64, keep: i64) -> String {
        grouping(drop, keep).unwrap().group(path)
    }

    #[test]
    fn grouped_paths() {
        assert!(grouping(0, 0).is_none());
        // Path, then drop 1, keep 2, and both.
        for (path, dropped, kept, both) in [
            (
                "src/module/a/x.c",
                "src/module/a",
                "src/module",
                "src/module",
            ),
            ("src/module/y.c", "src/module", "src/module", "src/module"),
            ("src/main.c", "src", "src/main.c", "src"),
            ("main.c", "[top folder]", "main.c", "[top folder]"),
        ] {
            assert_eq!(group(path, 1, 0), dropped, "{path}");
            assert_eq!(group(path, 0, 2), kept, "{path}");
            assert_eq!(group(path, 1, 2), both, "{path}");
        }
        assert_eq!(group("src/module/a.c", 2, 0), "src");
        assert_eq!(group("src/module/a.c", 9, 0), "[top folder]");
        assert_eq!(group("src/module/a.c", 9, 2), "[top folder]");
        assert_eq!(group(".", 1, 0), "[top folder]");
        assert_eq!(group("[unknown file]", 1, 1), "[unknown file]");
    }

    #[test]
    fn grouped_absolute_and_parent_paths() {
        assert_eq!(group("/usr/include/x.h", 0, 2), "/usr/include");
        assert_eq!(group("/usr/include/x.h", 1, 0), "/usr/include");
        assert_eq!(group("/usr/include/x.h", 1, 1), "/usr");
        assert_eq!(group("/a.c", 1, 0), "/");
        assert_eq!(group("/usr/a.c", 9, 2), "/");
        // `..` is a level like any other.
        assert_eq!(group("../lib/a.c", 1, 0), "../lib");
        assert_eq!(group("../../lib/a.c", 0, 2), "../..");
    }

    #[test]
    fn grouped_rust_units() {
        let unit = |drop, keep, name, dir| {
            CompileUnits {
                paths: Paths::Relative,
                grouping: grouping(drop, keep),
            }
            .show(name, Some(dir))
        };
        let lib = "src/lib.rs/@/serde.1a2b-cgu.0";
        assert_eq!(unit(0, 0, lib, "/reg/serde"), "serde: src/lib.rs");
        assert_eq!(unit(1, 0, lib, "/reg/serde"), "serde: src");
        assert_eq!(unit(0, 1, lib, "/reg/serde"), "serde: src");
        assert_eq!(unit(2, 0, lib, "/reg/serde"), "serde: [top folder]");
        assert_eq!(unit(1, 0, "main.rs/@/fw.1-cgu.0", "."), "fw: [top folder]");
        assert_eq!(unit(1, 0, "hal/gpio.c", "."), "hal");
    }

    #[test]
    fn paths() {
        let p = |mode, path, dir| Paths::show(mode, path, dir);
        assert_eq!(p(Paths::Relative, "hal/gpio.c", Some(".")), "hal/gpio.c");
        assert_eq!(p(Paths::Relative, "./hal/../gpio.c", Some(".")), "gpio.c");
        assert_eq!(
            p(Paths::Full, "hal/gpio.c", Some("/src/fw")),
            "/src/fw/hal/gpio.c"
        );
        assert_eq!(p(Paths::Name, "hal/gpio.c", Some("/src/fw")), "gpio.c");
        assert_eq!(
            p(Paths::Relative, "/usr/include/stdio.h", Some("/src/fw")),
            "/usr/include/stdio.h"
        );
        assert_eq!(
            p(
                Paths::Relative,
                "/rustc/abc/library/core/src/lib.rs",
                Some("/rustc/abc")
            ),
            "library/core/src/lib.rs"
        );
    }
}
