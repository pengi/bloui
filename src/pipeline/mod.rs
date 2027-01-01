// SPDX-License-Identifier: GPL-2.0-only
//! The processing pipeline: its stages, and the context they run in.

mod attach;
mod block;
mod free_space;
mod history;
mod open_file;
mod stages;

pub use attach::{attach_debug_file, attach_linkmap, find_debug_file};
pub use block::{Block, Selection, Selector};
pub use history::History;
pub use open_file::{Attach, OpenFile};
pub(crate) use open_file::{is_default, is_true, yes};
pub use stages::Pipeline;

use crate::Result;
use crate::dimension::Dimension;
use crate::engine::{ResolvedLabels, translate};
use crate::model::{Binary, BinaryId, Fragment, FragmentSet, Interner, Label};
use crate::registry::{DimHandle, Registry};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// A step of a [`Pipeline`].
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Adds a binary and all its bytes.
    Open(OpenFile),
    /// Filters and splits the bytes before it by a dimension.
    Block(Block),
}

impl From<OpenFile> for Stage {
    fn from(open: OpenFile) -> Self {
        Stage::Open(open)
    }
}

impl From<Block> for Stage {
    fn from(block: Block) -> Self {
        Stage::Block(block)
    }
}

/// What running a stage gave.
pub(crate) enum Outcome {
    Done(PipelineState),
    /// The stage can't run on its input, for this reason.
    Unavailable(String),
}

impl Stage {
    pub fn enabled(&self) -> bool {
        match self {
            Stage::Open(o) => o.enabled,
            Stage::Block(b) => b.enabled,
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        match self {
            Stage::Open(o) => o.enabled = enabled,
            Stage::Block(b) => b.enabled = enabled,
        }
    }

    pub fn block(&self) -> Option<&Block> {
        match self {
            Stage::Open(_) => None,
            Stage::Block(b) => Some(b),
        }
    }

    /// One line about the stage, like `split by section`.
    pub fn summary(&self, registry: &Registry) -> String {
        match self {
            Stage::Open(o) => o.summary(),
            Stage::Block(b) => b.summary(registry),
        }
    }

    pub(crate) fn apply(&self, ctx: &mut PipelineCtx, input: PipelineState) -> Result<Outcome> {
        match self {
            Stage::Open(o) => o.apply(ctx, input).map(Outcome::Done),
            Stage::Block(b) => b.apply(ctx, input),
        }
    }
}

/// What flows between stages.
#[derive(Clone, Debug, Default)]
pub struct PipelineState {
    /// Indexed by [`BinaryId`].
    pub binaries: Vec<Arc<Binary>>,
    pub set: FragmentSet,
}

impl PipelineState {
    /// The sizes of the current build's fragments (a base build only
    /// gives deltas).
    pub fn current_total(&self) -> crate::model::Sizes {
        self.set
            .fragments
            .iter()
            .filter(|f| {
                self.binaries
                    .get(f.bin.0 as usize)
                    .is_none_or(|b| b.role == crate::model::Role::Current)
            })
            .fold(crate::model::Sizes::default(), |acc, f| acc + f.sizes)
    }

    pub fn binary(&self, id: BinaryId) -> &Arc<Binary> {
        &self.binaries[id.0 as usize]
    }
}

/// Path, reader id and display name of a loaded file.
type FileKey = (PathBuf, String, String);

/// State that lives across runs: the interner and caches.
pub struct PipelineCtx {
    pub registry: Arc<Registry>,
    pub interner: Interner,
    /// Relative input paths are resolved against this.
    pub base_dir: PathBuf,
    labels: HashMap<(u64, String), Arc<ResolvedLabels>>,
    /// Keys in `labels` that only previews use, oldest first.
    previewed: Vec<String>,
    files: HashMap<FileKey, (Option<SystemTime>, Arc<Binary>)>,
    derived: HashMap<(u64, String), Arc<Binary>>,
    notes: Vec<String>,
    /// Files the running stage read (or tried to).
    read: Vec<PathBuf>,
}

impl PipelineCtx {
    pub fn new(registry: Arc<Registry>) -> Self {
        PipelineCtx {
            registry,
            interner: Interner::new(),
            base_dir: PathBuf::from("."),
            labels: HashMap::new(),
            previewed: Vec::new(),
            files: HashMap::new(),
            derived: HashMap::new(),
            notes: Vec::new(),
            read: Vec::new(),
        }
    }

    /// Add a note to the running stage's report ("attached fw.map").
    pub fn note(&mut self, text: impl Into<String>) {
        self.notes.push(text.into());
    }

    /// A note that is a warning; frontends show these more prominently.
    pub fn warn(&mut self, text: impl Into<String>) {
        self.notes.push(format!("warning: {}", text.into()));
    }

    pub(crate) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Record that the running stage reads `path`, so frontends can watch
    /// it. Done before reading, so a missing file is watched too.
    pub fn reads_file(&mut self, path: &Path) {
        if !self.read.iter().any(|p| p == path) {
            self.read.push(path.to_owned());
        }
    }

    pub(crate) fn take_read_files(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.read)
    }

    /// A dimension's labels for a binary, cached by binary and `key`.
    pub fn labels(
        &mut self,
        bin: &Binary,
        key: &str,
        dim: &dyn Dimension,
    ) -> Result<Arc<ResolvedLabels>> {
        self.previewed.retain(|p| p != key);
        let k = (bin.uid, key.to_owned());
        if let Some(l) = self.labels.get(&k) {
            return Ok(l.clone());
        }
        let labeling = dim.label(bin, &mut self.interner)?;
        let resolved = Arc::new(translate::resolve(bin, labeling));
        self.labels.insert(k, resolved.clone());
        Ok(resolved)
    }

    /// Run `f` for a preview. Labels that only previews use are dropped
    /// after a few previews without them: typing a pattern makes new ones
    /// on every keystroke.
    pub(crate) fn previewing<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        const KEPT: usize = 8;
        let keys = |ctx: &Self| -> BTreeSet<String> {
            let all = ctx.labels.keys().map(|(_, key)| key);
            all.filter(|k| !ctx.previewed.contains(k))
                .cloned()
                .collect()
        };
        let used_by_runs = keys(self);
        let out = f(self);
        // Using labels takes them off the list, so these are new or used
        // again.
        let used = keys(self);
        self.previewed
            .extend(used.difference(&used_by_runs).cloned());
        let excess = self.previewed.len().saturating_sub(KEPT);
        for key in self.previewed.drain(..excess) {
            self.labels.retain(|(_, k), _| *k != key);
        }
        out
    }

    /// Labels for every binary in a state, indexed by [`BinaryId`].
    pub fn labels_for_all(
        &mut self,
        state: &PipelineState,
        key: &str,
        dim: &dyn Dimension,
    ) -> Result<Vec<Arc<ResolvedLabels>>> {
        state
            .binaries
            .iter()
            .map(|b| self.labels(b, key, dim))
            .collect()
    }

    /// A modified binary, cached by the original's uid and `key`, so that
    /// reruns give the same binary (and keep label caches valid). `key`
    /// must cover everything `f` depends on.
    pub fn derive_binary(
        &mut self,
        bin: &Arc<Binary>,
        key: &str,
        f: impl FnOnce(&Binary) -> Result<Binary>,
    ) -> Result<Arc<Binary>> {
        let k = (bin.uid, key.to_owned());
        if let Some(b) = self.derived.get(&k) {
            return Ok(b.clone());
        }
        let b = Arc::new(f(bin)?);
        self.derived.insert(k, b.clone());
        Ok(b)
    }

    /// Drop cached data of binaries that are no longer in use. The
    /// binaries that a live one derives from stay, so opening a file again
    /// with other options doesn't read its debug info again.
    pub fn retain_binaries(&mut self, live: &HashSet<u64>) {
        self.labels.retain(|(uid, _), _| live.contains(uid));
        let mut used = live.clone();
        loop {
            let before = used.len();
            for ((from, _), b) in &self.derived {
                if used.contains(&b.uid) {
                    used.insert(*from);
                }
            }
            if used.len() == before {
                break;
            }
        }
        self.derived.retain(|_, b| used.contains(&b.uid));
    }

    pub fn resolve_path(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_owned()
        } else {
            self.base_dir.join(path)
        }
    }

    /// Open a file, reusing an earlier load while the file is unchanged.
    pub fn open_binary(
        &mut self,
        path: &Path,
        reader: Option<&str>,
        name: &str,
    ) -> Result<Arc<Binary>> {
        self.reads_file(path);
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let key = (
            path.to_owned(),
            reader.unwrap_or("").to_owned(),
            name.to_owned(),
        );
        if let Some((t, b)) = self.files.get(&key)
            && *t == mtime
            && mtime.is_some()
        {
            return Ok(b.clone());
        }
        let bin = Arc::new(crate::reader::read_file(
            &self.registry.readers,
            path,
            reader,
            name.to_owned(),
        )?);
        self.files.insert(key, (mtime, bin.clone()));
        Ok(bin)
    }

    pub fn forget_files(&mut self) {
        self.files.clear();
        self.derived.clear();
    }

    /// Cut every fragment by a dimension, and call `f` with each piece and
    /// its label. `f` also gets the interner, to look at label text.
    ///
    /// Free space is labeled `[free]`, unless the dimension labels free
    /// space itself (memory regions do).
    pub fn cut_all(
        &mut self,
        state: &PipelineState,
        fragments: &[Fragment],
        key: &str,
        dim: &dyn Dimension,
        mut f: impl FnMut(Fragment, &Label, &Interner),
    ) -> Result<()> {
        let labels = self.labels_for_all(state, key, dim)?;
        let free = Label::single(self.interner.intern("[free]"));
        let own_free = dim.labels_free_space();
        for frag in fragments {
            let bin = state.binary(frag.bin);
            if !own_free && bin.chunks.chunk(frag.chunk as usize).free {
                f(frag.clone(), &free, &self.interner);
                continue;
            }
            let l = &labels[frag.bin.0 as usize];
            crate::engine::refine::cut(frag, l, |piece, label| f(piece, label, &self.interner));
        }
        Ok(())
    }

    /// Cut every fragment by a dimension, and add the label to each piece.
    pub(crate) fn label_all(
        &mut self,
        state: &PipelineState,
        fragments: &[Fragment],
        dim: &DimHandle,
    ) -> Result<Vec<Fragment>> {
        let mut out = Vec::with_capacity(fragments.len());
        self.cut_all(state, fragments, &dim.key, &*dim.dim, |mut f, label, _| {
            f.labels.push(label.clone());
            out.push(f);
        })?;
        Ok(out)
    }

    /// Label new fragments (of a file opened late, or free space) by the
    /// dimensions of the existing tree levels, as if they had been there
    /// when those levels were split. Filters before are not applied.
    pub fn apply_levels(
        &mut self,
        state: &PipelineState,
        mut fragments: Vec<Fragment>,
    ) -> Result<Vec<Fragment>> {
        let registry = self.registry.clone();
        for level in &state.set.levels {
            let dim = registry.create_dimension(&level.dim)?;
            fragments = self.label_all(state, &fragments, &dim)?;
        }
        Ok(fragments)
    }
}
