// SPDX-License-Identifier: GPL-2.0-only
#![allow(dead_code)]

use bloui::engine::{AnalysisTree, RunResult, Runner};
use bloui::model::{Binary, Metric};
use bloui::param::{DimRef, ParamValue};
use bloui::pipeline::{Block, OpenFile, Pipeline, Selection, Stage};
use bloui::registry::Registry;
use std::path::PathBuf;
use std::sync::Arc;

pub fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

pub const FW: &str = "cortexm/fw.elf";
pub const HOST: &str = "host/hello.elf";

pub fn read(rel: &str) -> Binary {
    let reg = Registry::builtin();
    bloui::reader::read_file(&reg.readers, &fixture(rel), None, rel.into()).unwrap()
}

pub fn open(rel: &str) -> Stage {
    open_with(rel, |_| {})
}

/// Like [`open`], with changed options.
pub fn open_with(rel: &str, change: impl FnOnce(&mut OpenFile)) -> Stage {
    let mut open = OpenFile::new(fixture(rel));
    change(&mut open);
    open.into()
}

/// A dimension with parameters.
pub fn dim(id: &str, params: &[(&str, &str)]) -> DimRef {
    params
        .iter()
        .fold(DimRef::new(id), |d, (k, v)| d.with(k, text(v)))
}

pub fn split(dim: &str) -> Stage {
    split_with(dim, &[])
}

pub fn split_with(id: &str, params: &[(&str, &str)]) -> Stage {
    Block::split_by(dim(id, params)).into()
}

pub fn only(dim: &str, items: &[&str]) -> Stage {
    let items = items.iter().map(|i| (*i).to_owned()).collect();
    Block::filter_by(DimRef::new(dim), Selection::Only(items)).into()
}

/// Keeps what is stored in flash.
pub fn in_flash() -> Stage {
    only("placement", &["flash", "flash > RAM"])
}

pub fn runner() -> Runner {
    Runner::new(Arc::new(Registry::builtin()))
}

pub fn text(s: &str) -> ParamValue {
    ParamValue::Text(s.into())
}

pub fn run(stages: Vec<Stage>) -> (RunResult, Runner) {
    run_pipeline(&stages.into_iter().collect())
}

/// Panics if a stage fails or is skipped.
pub fn run_pipeline(pipeline: &Pipeline) -> (RunResult, Runner) {
    let mut runner = runner();
    let result = runner.run(pipeline);
    if let Some((i, e)) = result.errors().next() {
        panic!("stage {i}: {e}");
    }
    (result, runner)
}

pub fn tree(stages: Vec<Stage>, metric: Metric) -> AnalysisTree {
    let (result, runner) = run(stages);
    AnalysisTree::build(&result.state, &runner.ctx.interner, metric)
}

/// Child of the root (or deeper, by path) with this name.
pub fn find<'a>(tree: &'a AnalysisTree, path: &[&str]) -> Option<&'a bloui::engine::Node> {
    let mut cur = AnalysisTree::ROOT;
    for name in path {
        cur = *tree
            .children(cur)
            .iter()
            .find(|&&c| &*tree.node(c).name == *name)?;
    }
    Some(tree.node(cur))
}

/// Like [`find`], but the node's id.
pub fn find_id(tree: &AnalysisTree, path: &[&str]) -> bloui::engine::NodeId {
    let mut cur = AnalysisTree::ROOT;
    for name in path {
        cur = *tree
            .children(cur)
            .iter()
            .find(|&&c| &*tree.node(c).name == *name)
            .unwrap_or_else(|| panic!("no node {path:?}"));
    }
    cur
}
