// SPDX-License-Identifier: GPL-2.0-only
//! Project files (`*.bloui.toml`): a pipeline and view settings, stored
//! as TOML. Presets are project files without inputs.

mod format;
pub mod preset;

use crate::pipeline::{OpenFile, Pipeline};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A project file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    /// What it is for; shown for presets.
    pub description: Option<String>,
    pub view: ViewSettings,
    pub pipeline: Pipeline,
}

impl From<Pipeline> for Project {
    fn from(pipeline: Pipeline) -> Self {
        Project {
            pipeline,
            ..Default::default()
        }
    }
}

/// How to look at the result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewSettings {
    /// Color by the change from the base build, not by the pipeline's
    /// coloring block.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub color_by_change: bool,
}

/// Whether a path names a project file rather than an input.
pub fn is_project(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".bloui.toml")
}

/// The pipeline for a newly opened input: the input, then the default
/// preset (what is stored in flash, by compile unit and symbol).
pub fn for_input(path: &Path) -> Pipeline {
    let mut pipeline = Pipeline::new();
    pipeline.push(OpenFile::new(path));
    pipeline.append(preset::default_preset().project.pipeline);
    pipeline
}

pub fn from_str(text: &str) -> Result<Project> {
    format::parse(text).map_err(Error::Project)
}

pub fn to_string(project: &Project) -> Result<String> {
    format::write(project).map_err(Error::Project)
}

pub fn load(path: &Path) -> Result<Project> {
    let text = std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    from_str(&text).map_err(|e| Error::Project(format!("{}: {e}", path.display())))
}

pub fn save(path: &Path, project: &Project) -> Result<()> {
    std::fs::write(path, to_string(project)?).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// Rewrite the relative paths of a pipeline (inputs, linker maps, debug
/// files) that are relative to `from`, so they work relative to `to` (e.g.
/// when saving a project in another directory). Paths below `to` become
/// (or stay) relative, others absolute.
pub fn rebase_paths(pipeline: &mut Pipeline, from: &Path, to: &Path) {
    for path in pipeline.open_files_mut().flat_map(OpenFile::paths_mut) {
        if path.as_os_str().is_empty() {
            continue;
        }
        let abs = from.join(&*path);
        *path = abs.strip_prefix(to).map_or(abs.clone(), Path::to_path_buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MemoryRegion, Role};
    use crate::param::{DimRef, ParamValue};
    use crate::pipeline::{Attach, Block, Selection, Stage};

    fn dim(id: &str) -> DimRef {
        DimRef::new(id)
    }

    fn assert_roundtrip(p: &Project) -> String {
        let text = to_string(p).unwrap();
        assert_eq!(from_str(&text).unwrap(), *p, "{text}");
        text
    }

    #[test]
    fn roundtrip() {
        let mut p = Pipeline::new();
        p.push(OpenFile {
            enabled: false,
            name: Some("new".into()),
            reader: Some("elf".into()),
            role: Role::Base,
            map: Attach::File("fw.map".into()),
            debug: Attach::Off,
            regions: vec![
                MemoryRegion {
                    name: "FLASH".into(),
                    origin: 0x0800_0000,
                    length: 0x10000,
                    attrs: "rx".into(),
                },
                MemoryRegion {
                    name: "KERNEL".into(),
                    origin: 0xffff_ffff_8000_0000,
                    length: 0,
                    attrs: String::new(),
                },
            ],
            free_space: true,
            ..OpenFile::new("fw.elf")
        });
        p.push(OpenFile::new("fw.elf"));
        let depth = dim("symbol-path").with("depth", ParamValue::Int(2));
        for filter in [
            Selection::everything(),
            Selection::Only(vec![".text".into(), ".data".into()]),
            Selection::Only(vec![]),
            Selection::AllExcept(vec![".bss".into()]),
            Selection::Matching("^a".into()),
            Selection::NotMatching("^\\.debug".into()),
        ] {
            for split in [false, true] {
                for by in [&depth, &dim("symbol")] {
                    p.push(Block {
                        enabled: split,
                        by: by.clone(),
                        filter: filter.clone(),
                        split,
                    });
                }
            }
        }
        let mut project = Project {
            description: Some("Test".into()),
            view: ViewSettings {
                color_by_change: true,
            },
            pipeline: p,
        };
        assert_roundtrip(&project);
        for color in 2..project.pipeline.stages().len() {
            assert!(project.pipeline.set_color(Some(color)));
            assert_roundtrip(&project);
        }
        // Without view settings, there is no [view] table.
        let bare = assert_roundtrip(&Project::from(project.pipeline));
        assert!(!bare.contains("[view]"), "{bare}");
        assert_roundtrip(&Project::default());
    }

    #[test]
    fn rebase() {
        let paths = |p: &mut Pipeline| -> Vec<String> {
            p.open_files_mut()
                .flat_map(OpenFile::paths_mut)
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        };
        let open = |paths: &[&str]| -> Pipeline { paths.iter().map(OpenFile::new).collect() };
        let mut p = open(&["fw.elf", "/abs/x.elf", "sub/y.elf"]);
        rebase_paths(&mut p, Path::new("/a/b"), Path::new("/a"));
        rebase_paths(&mut p, Path::new("/a"), Path::new("/c"));
        assert_eq!(
            paths(&mut p),
            ["/a/b/fw.elf", "/abs/x.elf", "/a/b/sub/y.elf"]
        );
        let mut p = open(&["fw.elf"]);
        rebase_paths(&mut p, Path::new("/a/b"), Path::new("/a"));
        assert_eq!(paths(&mut p), ["b/fw.elf"]);
        // Absolute paths below the new directory become relative.
        let mut p = open(&["/a/b/fw.elf"]);
        rebase_paths(&mut p, Path::new("/x"), Path::new("/a"));
        assert_eq!(paths(&mut p), ["b/fw.elf"]);
        // The files that go with an input move along.
        let mut p = Pipeline::new();
        p.push(OpenFile {
            map: Attach::File("fw.map".into()),
            debug: Attach::File("/dbg/fw.debug".into()),
            ..OpenFile::new("fw.elf")
        });
        rebase_paths(&mut p, Path::new("/a/b"), Path::new("/a"));
        assert_eq!(paths(&mut p), ["b/fw.elf", "b/fw.map", "/dbg/fw.debug"]);
    }

    #[test]
    fn hand_written() {
        let p = from_str(
            r#"
            [view]
            color_by_change = true

            [[stage]]
            id = "open-file"
            path = "fw.elf"
            map = { file = "x.map" }
            debug = "off"
            regions = [
                { name = "FLASH", origin = 0x08000000, length = "64K" },
                { name = "RAM", origin = "0x20000000", length = 16384, attrs = "rwx" },
            ]

            [[stage]]
            by = "placement"
            only = ["flash", "flash > RAM"]

            [[stage]]
            by = { id = "compile-unit", drop = 1, keep = 2 }
            except = ["vendor/x"]
            split = true
            color = true

            [[stage]]
            enabled = false
            by = "symbol"
            matching = "^uart_"
            "#,
        )
        .unwrap();
        assert!(p.view.color_by_change);
        let p = p.pipeline;
        assert_eq!(p.color(), Some(2));
        let Stage::Open(open) = &p.stages()[0] else {
            panic!("{p:?}");
        };
        assert_eq!(open.map, Attach::File("x.map".into()));
        assert_eq!(open.debug, Attach::Off);
        let regions: Vec<_> = open.regions.iter().map(|r| (r.origin, r.length)).collect();
        assert_eq!(regions, [(0x0800_0000, 0x10000), (0x2000_0000, 0x4000)]);
        assert_eq!(
            p.stages()[1],
            Block::filter_by(
                dim("placement"),
                Selection::Only(vec!["flash".into(), "flash > RAM".into()])
            )
            .into()
        );
        assert_eq!(
            p.stages()[2],
            Block {
                filter: Selection::AllExcept(vec!["vendor/x".into()]),
                ..Block::split_by(
                    dim("compile-unit")
                        .with("drop", ParamValue::Int(1))
                        .with("keep", ParamValue::Int(2))
                )
            }
            .into()
        );
        assert_eq!(
            p.stages()[3],
            Block {
                enabled: false,
                ..Block::filter_by(dim("symbol"), Selection::Matching("^uart_".into()))
            }
            .into()
        );
    }

    #[test]
    fn errors_say_what_and_where() {
        let color = "[[stage]]\nby = \"symbol\"\ncolor = true\n";
        let more_than_one =
            "stage 1: more than one of `only`, `except`, `matching`, `not_matching`";
        for (text, want) in [
            (
                [color, "[[stage]]\nby = \"section\"\n", color].concat(),
                "more than one stage with `color = true`: stages 1 and 3",
            ),
            (
                "[[stage]]\nsplit = true".into(),
                "stage 1: missing field `by`",
            ),
            (
                "[[stage]]\nby = \"symbol\"\n[[stage]]\nid = \"split\"".into(),
                "stage 2: unknown id \"split\": expected \"open-file\"",
            ),
            (
                "[[stage]]\nby = \"symbol\"\nsplt = true".into(),
                "stage 1: unknown field `splt`, expected one of `enabled`, `by`, `only`, `except`, \
                 `matching`, `not_matching`, `split`, `color`",
            ),
            (
                "[[stage]]\nby = \"symbol\"\nsplit = \"yes\"".into(),
                "stage 1: invalid type: string \"yes\", expected a boolean in `split`",
            ),
            (
                "[[stage]]\nby = \"symbol\"\nonly = \"main\"".into(),
                "stage 1: invalid type: string \"main\", expected a sequence in `only`",
            ),
            (
                "[[stage]]\nby = 3".into(),
                "expected a dimension id or a table with `id` in `by`",
            ),
            (
                "[[stage]]\nby = { depth = 2 }".into(),
                "stage 1: missing field `id` in `by`",
            ),
            (
                "[[stage]]\nby = { id = \"symbol-path\", depth = 2.5 }".into(),
                "unsupported value of dimension parameter `depth`",
            ),
            (
                "[[stage]]\nby = \"section\"\nonly = []\nmatching = \"x\"".into(),
                more_than_one,
            ),
            (
                "[[stage]]\nby = \"section\"\nexcept = []\nonly = []".into(),
                more_than_one,
            ),
            (
                "[view]\nmetric = \"load\"".into(),
                "unknown field `metric`",
            ),
            (
                "[[stage]]\nid = \"open-file\"".into(),
                "stage 1: missing field `path`",
            ),
            (
                "[[stage]]\nid = \"open-file\"\npath = \"x\"\ncolor = true".into(),
                "stage 1: unknown field `color`",
            ),
            (
                "[[stage]]\nid = \"open-file\"\npath = \"x\"\nmap = \"on\"".into(),
                "stage 1: unknown variant `on`, expected one of `auto`, `off`, `file` in `map`",
            ),
            (
                "[[stage]]\nid = \"open-file\"\npath = \"x\"\nregions = [{ name = \"R\", origin = \"x\", length = 1 }]"
                    .into(),
                "expected an address or size like 4096",
            ),
            ("stages = []".into(), "unknown field `stages`"),
            (
                "[view]\ncolor_by = \"section\"".into(),
                "unknown field `color_by`",
            ),
        ] {
            let e = from_str(&text).unwrap_err().to_string();
            assert!(e.contains(want), "{text}\n{e}\nwant: {want}");
        }
    }
}
