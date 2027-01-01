// SPDX-License-Identifier: GPL-2.0-only
//! The stage that opens a file, with the data that belongs to it: linker
//! map, debug info and memory regions.

use super::attach::{attach_linkmap, find_debug_file, use_debug_file};
use super::free_space::add_free_space;
use super::{PipelineCtx, PipelineState};
use crate::model::{Binary, BinaryId, Fragment, MemoryRegion, Role};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a linker map or debug info comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Attach {
    /// The file itself, or a file found by its name (or build id).
    #[default]
    Auto,
    Off,
    /// This file. Left out with a warning if it is missing or doesn't match
    /// the binary: a build writes the two at different moments.
    File(PathBuf),
}

/// Loads a binary and adds all its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenFile {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    pub path: PathBuf,
    /// Shown in the tree; the file name if not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The id of the reader; detected if not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub role: Role,
    #[serde(default, skip_serializing_if = "is_default")]
    pub map: Attach,
    #[serde(default, skip_serializing_if = "is_default")]
    pub debug: Attach,
    /// Memory regions entered by hand; if there are any, they replace the
    /// linker map's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<MemoryRegion>,
    /// Add the unused part of each memory region as `[free]`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub free_space: bool,
}

pub(crate) fn yes() -> bool {
    true
}

pub(crate) fn is_true(b: &bool) -> bool {
    *b
}

pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl OpenFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        OpenFile {
            enabled: true,
            path: path.into(),
            name: None,
            reader: None,
            role: Role::default(),
            map: Attach::default(),
            debug: Attach::default(),
            regions: Vec::new(),
            free_space: false,
        }
    }

    /// The name shown in the tree.
    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| file_name(&self.path))
    }

    /// The paths of the files the stage names, relative ones included.
    pub fn paths_mut(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        let attached = [&mut self.map, &mut self.debug]
            .into_iter()
            .filter_map(|a| match a {
                Attach::File(p) => Some(p),
                Attach::Auto | Attach::Off => None,
            });
        std::iter::once(&mut self.path).chain(attached)
    }

    pub(super) fn summary(&self) -> String {
        if self.path.as_os_str().is_empty() {
            return "open (no file)".into();
        }
        let verb = match self.role {
            Role::Current => "open",
            Role::Base => "compare with",
        };
        let mut extras = Vec::new();
        for (what, attach) in [("map", &self.map), ("debug info", &self.debug)] {
            match attach {
                Attach::Auto => {}
                Attach::Off => extras.push(format!("no {what}")),
                Attach::File(p) => extras.push(format!("{what} {}", file_name(p))),
            }
        }
        if !self.regions.is_empty() {
            let names: Vec<&str> = self.regions.iter().map(|r| r.name.as_str()).collect();
            extras.push(format!("regions {}", names.join(", ")));
        }
        if self.free_space {
            extras.push("free space".into());
        }
        let name = file_name(&self.path);
        if extras.is_empty() {
            format!("{verb} {name}")
        } else {
            format!("{verb} {name} ({})", extras.join("; "))
        }
    }

    pub(super) fn apply(
        &self,
        ctx: &mut PipelineCtx,
        mut state: PipelineState,
    ) -> Result<PipelineState> {
        if self.path.as_os_str().is_empty() {
            return Err(Error::param("path", "no file given"));
        }
        if self.regions.iter().any(|r| r.name.is_empty()) {
            return Err(Error::param("regions", "region without name"));
        }
        let path = ctx.resolve_path(&self.path);
        let mut bin = ctx.open_binary(&path, self.reader.as_deref(), &self.display_name())?;
        bin = self.with_map(ctx, bin, &path);
        bin = self.with_debug(ctx, bin)?;
        if self.role == Role::Base {
            bin =
                ctx.derive_binary(&bin, "role:base", |b| Ok(b.derive(|d| d.role = Role::Base)))?;
        }
        if !self.regions.is_empty() {
            let key = format!("regions:{:?}", self.regions);
            bin = ctx.derive_binary(&bin, &key, |b| {
                let regions = Arc::new(self.regions.clone());
                Ok(b.derive(|d| d.attachments.memory_regions = Some(regions)))
            })?;
        }
        if self.free_space {
            if bin.memory_regions().is_empty() {
                ctx.warn("free space not added: no memory regions");
            } else {
                bin = add_free_space(ctx, &bin)?;
            }
        }
        let id = BinaryId(state.binaries.len() as u32);
        let fragments = bin
            .chunks
            .chunks()
            .iter()
            .enumerate()
            .map(|(i, chunk)| Fragment::new(id, i, chunk, chunk.unified))
            .collect();
        state.binaries.push(bin);
        // Levels split before this file was added are applied to it too.
        let fragments = ctx.apply_levels(&state, fragments)?;
        state.set.fragments.extend(fragments);
        Ok(state)
    }

    fn with_map(&self, ctx: &mut PipelineCtx, bin: Arc<Binary>, path: &Path) -> Arc<Binary> {
        let map = match &self.map {
            Attach::Off => None,
            Attach::Auto => crate::linkmap::find_next_to(path),
            Attach::File(map) => Some(ctx.resolve_path(map)),
        };
        let Some(map) = map else {
            return bin;
        };
        match attach_linkmap(ctx, &bin, &map) {
            Ok(b) => {
                ctx.note(format!("attached {}", map.display()));
                b
            }
            Err(e) => {
                ctx.warn(format!("linker map not attached: {e}"));
                bin
            }
        }
    }

    fn with_debug(&self, ctx: &mut PipelineCtx, bin: Arc<Binary>) -> Result<Arc<Binary>> {
        match &self.debug {
            Attach::Off => Ok(bin),
            Attach::Auto if crate::debuginfo::own_source(&bin).is_some() => {
                ctx.derive_binary(&bin, "debug:own", |b| {
                    let src = crate::debuginfo::own_source(b).map(Arc::new);
                    Ok(b.derive(|d| d.attachments.debug = src))
                })
            }
            Attach::Auto => Ok(find_debug_file(ctx, &bin).unwrap_or(bin)),
            Attach::File(file) => {
                let file = ctx.resolve_path(file);
                Ok(use_debug_file(ctx, &bin, &file).unwrap_or(bin))
            }
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
