// SPDX-License-Identifier: GPL-2.0-only
//! The TOML form of a project.

use super::{Project, ViewSettings};
use crate::param::DimRef;
use crate::pipeline::{Block, OpenFile, Pipeline, Selection, Stage, is_default, is_true, yes};
use serde::{Deserialize, Serialize};
use toml::Table;

const OPEN_ID: &str = "open-file";

/// `S` is [`Table`] when reading: which kind of stage it is only shows
/// from its `id`, and serde's untagged enums don't say what is wrong.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile<S> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    view: ViewSettings,
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    stage: Vec<S>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum StageTable<'a> {
    Open {
        id: &'static str,
        #[serde(flatten)]
        open: &'a OpenFile,
    },
    Block(Box<BlockTable>),
}

/// At most one of the selections is set.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockTable {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    enabled: bool,
    by: DimRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    except: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matching: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    not_matching: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    split: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    color: bool,
}

pub fn parse(text: &str) -> Result<Project, String> {
    let file: ProjectFile<Table> =
        toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())?;
    Ok(Project {
        description: file.description,
        view: file.view,
        pipeline: pipeline(file.stage)?,
    })
}

pub fn write(project: &Project) -> Result<String, String> {
    let p = &project.pipeline;
    let stages = p.stages().iter().enumerate();
    let file = ProjectFile {
        description: project.description.clone(),
        view: project.view.clone(),
        stage: stages
            .map(|(i, s)| match s {
                Stage::Open(open) => StageTable::Open { id: OPEN_ID, open },
                Stage::Block(b) => {
                    StageTable::Block(Box::new(block_table(b, p.color() == Some(i))))
                }
            })
            .collect(),
    };
    toml::to_string(&file).map_err(|e| e.to_string())
}

fn pipeline(tables: Vec<Table>) -> Result<Pipeline, String> {
    let mut pipeline = Pipeline::new();
    let mut color: Option<usize> = None;
    for (i, table) in tables.into_iter().enumerate() {
        let (stage, colors) = stage(table).map_err(|e| format!("stage {}: {e}", i + 1))?;
        if colors {
            if let Some(first) = color {
                return Err(format!(
                    "more than one stage with `color = true`: stages {} and {}",
                    first + 1,
                    i + 1
                ));
            }
            color = Some(i);
        }
        pipeline.push(stage);
    }
    pipeline.set_color(color);
    Ok(pipeline)
}

/// A stage, and whether it colors.
fn stage(mut table: Table) -> Result<(Stage, bool), String> {
    match table.remove("id") {
        None => {
            let b: BlockTable = from_table(table)?;
            let color = b.color;
            Ok((block(b)?.into(), color))
        }
        Some(toml::Value::String(id)) if id == OPEN_ID => {
            Ok((from_table::<OpenFile>(table)?.into(), false))
        }
        Some(id) => Err(format!(
            "unknown id {id}: expected \"{OPEN_ID}\", or no id for a block"
        )),
    }
}

fn from_table<T: serde::de::DeserializeOwned>(table: Table) -> Result<T, String> {
    // The error ends with a line `in `by``.
    table
        .try_into()
        .map_err(|e: toml::de::Error| e.to_string().trim_end().replace("\nin ", " in "))
}

fn block(b: BlockTable) -> Result<Block, String> {
    let filter = match (b.only, b.except, b.matching, b.not_matching) {
        (None, None, None, None) => Selection::everything(),
        (Some(items), None, None, None) => Selection::Only(items),
        (None, Some(items), None, None) => Selection::AllExcept(items),
        (None, None, Some(pattern), None) => Selection::Matching(pattern),
        (None, None, None, Some(pattern)) => Selection::NotMatching(pattern),
        _ => {
            return Err("more than one of `only`, `except`, `matching`, `not_matching`".into());
        }
    };
    Ok(Block {
        enabled: b.enabled,
        by: b.by,
        filter,
        split: b.split,
    })
}

fn block_table(b: &Block, color: bool) -> BlockTable {
    let mut t = BlockTable {
        enabled: b.enabled,
        by: b.by.clone(),
        only: None,
        except: None,
        matching: None,
        not_matching: None,
        split: b.split,
        color,
    };
    match b.filter.clone() {
        _ if b.filter.is_everything() => {}
        Selection::Only(items) => t.only = Some(items),
        Selection::AllExcept(items) => t.except = Some(items),
        Selection::Matching(pattern) => t.matching = Some(pattern),
        Selection::NotMatching(pattern) => t.not_matching = Some(pattern),
    }
    t
}
