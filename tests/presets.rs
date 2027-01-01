// SPDX-License-Identifier: GPL-2.0-only
//! Presets: built-in ones run, apply keeps inputs, saving and listing.

mod common;
use bloui::engine::{AnalysisTree, RunResult, StageStatus};
use bloui::model::Metric;
use bloui::pipeline::{Attach, Pipeline, Stage};
use bloui::project::{self, Project, ViewSettings, preset};
use bloui::render::ColorBy;
use common::*;

fn with_input(p: &preset::Preset) -> Vec<Stage> {
    let mut stages = vec![open(FW)];
    stages.extend(p.project.pipeline.stages().to_vec());
    stages
}

#[test]
fn builtin_presets_run_on_the_firmware() {
    for p in preset::builtin() {
        assert!(p.project.description.is_some(), "{}", p.name);
        // `run` panics on any failed or skipped stage.
        let (result, _) = run(with_input(&p));
        assert!(result.state.set.total().memory > 0, "{}", p.name);
    }
}

/// Runs the default pipeline of an input.
fn default_run(rel: &str, debug: Attach) -> (RunResult, AnalysisTree, ColorBy) {
    let mut pipeline = project::for_input(&fixture(rel));
    for open in pipeline.open_files_mut() {
        open.debug = debug.clone();
    }
    let mut runner = runner();
    let result = runner.run(&pipeline);
    let tree = AnalysisTree::build(&result.state, &runner.ctx.interner, Metric::default());
    let color = ColorBy::of_pipeline(&mut runner.ctx, &pipeline, &result, &tree).unwrap();
    (result, tree, color)
}

fn level_names(tree: &AnalysisTree) -> Vec<&str> {
    tree.levels.iter().map(|l| l.name.as_str()).collect()
}

#[test]
fn default_pipeline_with_debug_info() {
    let (result, tree, color) = default_run(FW, Attach::Auto);
    assert_eq!(result.errors().count(), 0);
    assert_eq!(level_names(&tree), ["compile unit", "symbol"]);
    assert_eq!(tree.root().sizes.size(), 0x67c + 8);
    assert_eq!(color, ColorBy::Level(0));
    let main = find_id(&tree, &["main.c", "main"]);
    let label = color.label_of(&tree, main, Metric::Size);
    assert_eq!(label.as_deref(), Some("main.c"));
}

#[test]
fn default_pipeline_without_debug_info() {
    let image = 0x6e8 + 0x201 + 0x108 + 0x284;
    for (rel, debug, size) in [
        (HOST, Attach::Off, image),
        (FW, Attach::Off, 0x67c + 8),
        ("debugfile/buildid.elf", Attach::Auto, 0x6a0 + 8),
    ] {
        let (result, tree, color) = default_run(rel, debug);
        let errors: Vec<_> = result.errors().collect();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, 2);
        assert!(errors[0].1.contains("no DWARF"), "{errors:?}");
        assert!(matches!(
            result.reports[2].status,
            StageStatus::Unavailable(_)
        ));
        assert_eq!(level_names(&tree), ["symbol"]);
        assert_eq!(tree.root().sizes.size(), size);
        // The symbols color.
        let main = find_id(&tree, &["main"]);
        let label = color.label_of(&tree, main, Metric::Size);
        assert_eq!(label.as_deref(), Some("main"));
    }
}

#[test]
fn ram_preset_leaves_out_flash() {
    let ram = preset::find("ram", None).unwrap();
    let t = tree(with_input(&ram), Metric::Memory);
    assert!(find(&t, &[".text"]).is_none());
    // .data takes RAM at runtime.
    assert_eq!(find(&t, &[".data"]).unwrap().sizes.memory, 8);
    assert_eq!(t.root().sizes.memory, 0x1a4 + 0x404);
}

#[test]
fn builtin_presets_color_by_a_level() {
    for p in preset::builtin() {
        let pipeline = &p.project.pipeline;
        let color = pipeline.color().map(|c| &pipeline.stages()[c]);
        assert!(
            color.is_some_and(|s| s.block().unwrap().split),
            "{}",
            p.name
        );
    }
}

#[test]
fn apply_keeps_the_inputs() {
    let mut current: Pipeline = [open(FW), split("segment"), open(HOST)]
        .into_iter()
        .collect();
    current.set_color(Some(1));
    let sections = preset::find("sections", None).unwrap();
    let p = preset::apply(&current, &sections.project.pipeline);
    assert_eq!(
        p.stages(),
        [open(FW), open(HOST), split("section"), split("symbol")]
    );
    // The preset's color, moved along.
    assert_eq!(p.color(), Some(2));
}

#[test]
fn save_and_list_user_presets() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("presets-test");
    let _ = std::fs::remove_dir_all(&dir);
    let project = Project {
        description: Some("Mine".into()),
        view: ViewSettings {
            color_by_change: true,
        },
        pipeline: [open(FW), split("category")].into_iter().collect(),
    };
    let path = preset::save(&dir, "mine", &project).unwrap();
    assert!(path.ends_with("mine.bloui.toml"));
    // Same name as a built-in: replaces it.
    preset::save(&dir, "sections", &project).unwrap();
    std::fs::write(dir.join("broken.bloui.toml"), "[[stage]]\nid = 3\n").unwrap();
    assert!(preset::save(&dir, "a/b", &project).is_err());

    let (all, errors) = preset::all(Some(&dir));
    assert_eq!(errors.len(), 1);
    let mine = all.iter().find(|p| p.name == "mine").unwrap();
    assert!(!mine.builtin);
    // Saved without the input.
    assert_eq!(mine.project.pipeline.stages(), [split("category")]);
    assert!(mine.project.view.color_by_change);
    let sections = all.iter().find(|p| p.name == "sections").unwrap();
    assert!(!sections.builtin);
    assert_eq!(all.iter().filter(|p| p.name == "sections").count(), 1);
}
