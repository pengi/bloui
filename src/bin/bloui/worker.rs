// SPDX-License-Identifier: GPL-2.0-only
//! Runs pipelines off the GUI thread.

use crate::choices::Usable;
use crate::editor::Draft;
use bloui::engine::{AnalysisTree, Preview, Runner, StageReport};
use bloui::model::Metric;
use bloui::pipeline::{Pipeline, Selection};
use bloui::registry::Registry;
use bloui::render::ColorBy;
use gtk::gio;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the draft of a block does.
pub struct Previewed {
    /// The draft's filter for its dimension, or why there is none.
    pub filter: Result<Selection, String>,
    /// What the block does, or why it can't run.
    pub preview: Result<Preview, String>,
    /// Which dimensions can be used in its place.
    pub usable: Vec<Usable>,
}

pub struct Output {
    pub tree: Arc<AnalysisTree>,
    pub reports: Vec<StageReport>,
    /// The colors of the pipeline's coloring block.
    pub color: Result<ColorBy, String>,
    /// The files the pipeline read.
    pub files: Vec<PathBuf>,
}

/// Owns the `Runner`, so its per-stage cache survives between runs.
#[derive(Clone)]
pub struct Worker {
    runner: Arc<Mutex<Runner>>,
    /// The number of the newest preview asked for.
    preview: Arc<AtomicU64>,
}

impl Worker {
    pub fn new(registry: Arc<Registry>) -> Self {
        Worker {
            runner: Arc::new(Mutex::new(Runner::new(registry))),
            preview: Arc::default(),
        }
    }

    /// Run `pipeline` on a worker thread. With `reload`, forget cached
    /// stage outputs and files first.
    pub async fn run(&self, pipeline: Pipeline, base_dir: PathBuf, reload: bool) -> Output {
        let runner = self.runner.clone();
        gio::spawn_blocking(move || {
            let mut runner = runner.lock().unwrap_or_else(|e| e.into_inner());
            if reload {
                runner.invalidate();
            }
            set_base_dir(&mut runner, base_dir);
            let result = runner.run(&pipeline);
            let tree = AnalysisTree::build(&result.state, &runner.ctx.interner, Metric::Size);
            let color = ColorBy::of_pipeline(&mut runner.ctx, &pipeline, &result, &tree)
                .map_err(|e| e.to_string());
            Output {
                tree: Arc::new(tree),
                files: result.files(),
                reports: result.reports,
                color,
            }
        })
        .await
        .expect("pipeline worker panicked")
    }

    /// What `draft` does at `index`. `None` if a newer preview was asked for
    /// meanwhile.
    pub async fn preview(
        &self,
        pipeline: Pipeline,
        base_dir: PathBuf,
        index: usize,
        draft: Draft,
    ) -> Option<Previewed> {
        let number = self.preview.fetch_add(1, Ordering::Relaxed) + 1;
        let (runner, newest) = (self.runner.clone(), self.preview.clone());
        let stale = move || newest.load(Ordering::Relaxed) != number;
        let stale_now = stale.clone();
        let out = gio::spawn_blocking(move || {
            let mut runner = runner.lock().unwrap_or_else(|e| e.into_inner());
            if stale() {
                return None;
            }
            set_base_dir(&mut runner, base_dir);
            let filter = runner.regroup(&pipeline, index, draft.made(), draft.by());
            let preview = filter.clone().and_then(|filter| {
                let block = draft.finish(filter);
                runner.preview(&pipeline, index, &block)
            });
            Some(Previewed {
                filter,
                preview,
                usable: runner.availability(&pipeline, index),
            })
        })
        .await
        .expect("preview worker panicked");
        out.filter(|_| !stale_now())
    }

    /// The filter of `draft` at `index` for its dimension.
    pub async fn regroup(
        &self,
        pipeline: Pipeline,
        base_dir: PathBuf,
        index: usize,
        draft: Draft,
    ) -> Result<Selection, String> {
        let runner = self.runner.clone();
        gio::spawn_blocking(move || {
            let mut runner = runner.lock().unwrap_or_else(|e| e.into_inner());
            set_base_dir(&mut runner, base_dir);
            runner.regroup(&pipeline, index, draft.made(), draft.by())
        })
        .await
        .expect("preview worker panicked")
    }

    /// Which dimensions can be used at `index`.
    pub async fn usable(&self, pipeline: Pipeline, base_dir: PathBuf, index: usize) -> Vec<Usable> {
        let runner = self.runner.clone();
        gio::spawn_blocking(move || {
            let mut runner = runner.lock().unwrap_or_else(|e| e.into_inner());
            set_base_dir(&mut runner, base_dir);
            runner.availability(&pipeline, index)
        })
        .await
        .expect("pipeline worker panicked")
    }

    /// Drop the results of the previews that still run.
    pub fn cancel_previews(&self) {
        self.preview.fetch_add(1, Ordering::Relaxed);
    }
}

fn set_base_dir(runner: &mut Runner, base_dir: PathBuf) {
    if runner.ctx.base_dir != base_dir {
        runner.invalidate();
        runner.ctx.base_dir = base_dir;
    }
}
