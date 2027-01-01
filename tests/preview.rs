// SPDX-License-Identifier: GPL-2.0-only
//! Block previews: the same numbers as a run with the draft in place.

mod common;
use bloui::engine::preview::MAX_MEMBERS;
use bloui::engine::{Preview, PreviewItem, Runner};
use bloui::model::{Metric, Role, Sizes};
use bloui::param::DimRef;
use bloui::pipeline::{Attach, Block, Pipeline, Selection, Stage};
use common::*;
use std::collections::BTreeMap;
use std::sync::Arc;

const RUST: &str = "rust/fw.elf";

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| (*i).to_owned()).collect()
}

fn filter(dim: &str, select: Selection) -> Block {
    Block::filter_by(DimRef::new(dim), select)
}

/// A draft that keeps everything.
fn all(dim: &str) -> Block {
    Block::new(DimRef::new(dim))
}

fn pipeline(stages: Vec<Stage>) -> Pipeline {
    stages.into_iter().collect()
}

/// A preview at the end of the pipeline.
fn try_preview(stages: Vec<Stage>, draft: &Block) -> Result<Preview, String> {
    let index = stages.len();
    runner().preview(&pipeline(stages), index, draft)
}

fn preview(stages: Vec<Stage>, draft: &Block) -> Preview {
    try_preview(stages, draft).unwrap()
}

fn item<'a>(p: &'a Preview, label: &str) -> &'a PreviewItem {
    p.items.iter().find(|i| i.label == label).unwrap()
}

fn sum(sizes: impl IntoIterator<Item = Sizes>) -> Sizes {
    sizes.into_iter().fold(Sizes::default(), |a, b| a + b)
}

fn size(v: u64) -> Sizes {
    Sizes {
        file: v,
        memory: v,
        load: v,
    }
}

/// Sizes by the labels of the last tree level.
fn last_level(runner: &mut Runner, p: &Pipeline) -> BTreeMap<String, Sizes> {
    let state = runner.run(p).state;
    let mut out: BTreeMap<String, Sizes> = BTreeMap::new();
    for f in &state.set.fragments {
        let label = f.labels.last().unwrap().text(&runner.ctx.interner);
        *out.entry(label).or_default() += f.sizes;
    }
    out
}

fn regex(source: &str, pattern: &str) -> DimRef {
    DimRef::new("regex")
        .with("dimension", DimRef::new(source).to_value())
        .with("pattern", text(pattern))
}

#[test]
fn kept_items_equal_the_level_of_a_run() {
    let dims = [
        "section",
        "placement",
        "symbol",
        "symbol-prefix",
        "symbol-path",
        "memory-region",
        "object-file",
        "source-file",
        "compile-unit",
        "function",
    ];
    let mut dims: Vec<DimRef> = dims.into_iter().map(DimRef::new).collect();
    dims.push(regex("symbol", "^(uart|gpio|core)"));
    let filters = [
        Selection::everything(),
        Selection::NotMatching("main|init|text".into()),
    ];
    for rel in [FW, RUST] {
        let mut runner = runner();
        let befores = [vec![open(rel)], vec![open(rel), split("segment")]].map(pipeline);
        for by in &dims {
            for filter in &filters {
                let draft = Block {
                    filter: filter.clone(),
                    ..Block::split_by(by.clone())
                };
                for before in &befores {
                    let mut p = before.clone();
                    let preview = runner.preview(&p, p.stages().len(), &draft).unwrap();
                    let kept = preview.items.iter().filter(|i| i.kept);
                    let got: BTreeMap<String, Sizes> =
                        kept.clone().map(|i| (i.label.clone(), i.sizes)).collect();
                    assert_eq!(got.len(), kept.count());
                    p.push(draft.clone());
                    let want = last_level(&mut runner, &p);
                    assert_eq!(got, want, "{rel} {by:?} {filter:?}");
                }
            }
        }
    }
}

#[test]
fn kept_and_removed_add_up_to_the_input() {
    let selections = [
        Selection::everything(),
        Selection::Only(strings(&[".text", ".data"])),
        Selection::AllExcept(strings(&[".text"])),
        Selection::Matching(r"^\.debug".into()),
        Selection::NotMatching("x".into()),
        Selection::Only(vec![]),
    ];
    for select in selections {
        let draft = filter("section", select);
        let p = preview(vec![open(FW)], &draft);
        let part = |kept| {
            let items = p.items.iter().filter(move |i| i.kept == kept);
            sum(items.map(|i| i.sizes))
        };
        assert_eq!(p.input.file, read(FW).data.len() as u64);
        assert_eq!(part(true), p.kept);
        assert_eq!(part(true) + part(false), p.input);
        // The same as in a run.
        let (run, _) = run(vec![open(FW), draft.into()]);
        assert_eq!(run.reports[1].stats.input, p.input);
        assert_eq!(run.reports[1].stats.output, p.kept);
    }
}

#[test]
fn items_match_exactly() {
    let only = |items: &[&str]| {
        let draft = filter("object-file", Selection::Only(strings(items)));
        let p = preview(vec![open(FW)], &draft);
        let kept = p.items.into_iter().filter(|i| i.kept).map(|i| i.label);
        kept.collect::<Vec<_>>()
    };
    assert_eq!(only(&["libhal.a"]), [""; 0]);
    assert_eq!(only(&["libhal.a/gpio.o"]), ["libhal.a/gpio.o"]);
}

#[test]
fn split_and_enabled_do_not_change_the_preview() {
    let plain = filter("section", Selection::Only(strings(&[".text"])));
    let want = preview(vec![open(FW)], &plain);
    for (enabled, split) in [(true, true), (false, false), (false, true)] {
        let draft = Block {
            enabled,
            split,
            ..plain.clone()
        };
        assert_eq!(preview(vec![open(FW)], &draft), want);
    }
}

#[test]
fn placement_and_addresses_of_items() {
    let p = preview(vec![open(FW)], &all("section"));
    let place = |label: &str| -> Vec<(String, Sizes)> {
        let places = item(&p, label).placement.iter();
        places.map(|(l, s)| (l.to_string(), *s)).collect()
    };
    assert_eq!(place(".text"), [("flash".into(), size(0x528))]);
    assert_eq!(place(".data"), [("flash > RAM".into(), size(8))]);
    assert_eq!(place(".bss")[0].0, "RAM");
    assert_eq!(place(".debug_info")[0].0, "not loaded");
    let addresses = |label: &str| item(&p, label).addresses;
    assert_eq!(addresses(".text"), Some((0x0800_00a0, 0x0800_05c8)));
    assert_eq!(addresses(".data"), Some((0x2000_0000, 0x2000_0008)));
    assert_eq!(addresses(".debug_info"), None);
    // An item in several places: biggest first.
    let p = preview(vec![open(FW)], &all("file"));
    let places: Vec<&str> = p.items[0].placement.iter().map(|(l, _)| &**l).collect();
    assert_eq!(places, ["not loaded", "flash", "RAM", "flash > RAM"]);
    assert_eq!(sum(p.items[0].placement.iter().map(|p| p.1)), p.input);
}

#[test]
fn items_are_sorted_by_size_then_label() {
    for dim in ["section", "symbol"] {
        let p = preview(vec![open(FW)], &all(dim));
        let list: Vec<(u64, &str)> = p
            .items
            .iter()
            .map(|i| (i.sizes.get(Metric::Size), i.label.as_str()))
            .collect();
        assert!(list.len() > 10);
        assert!(
            list.windows(2)
                .all(|w| w[0].0 > w[1].0 || (w[0].0 == w[1].0 && w[0].1 < w[1].1))
        );
    }
    // Sections in RAM and in the file only are in one order.
    let p = preview(vec![open(FW)], &all("section"));
    for label in [".bss", ".debug_info"] {
        assert!(item(&p, label).sizes.size() > 0);
    }
}

#[test]
fn members_are_the_symbols_inside() {
    let names = |i: &PreviewItem| -> Vec<String> {
        i.members.iter().map(|(label, _)| label.clone()).collect()
    };
    let p = preview(vec![open(FW)], &Block::new(regex("symbol", "^(uart)_")));
    let uart = item(&p, "uart");
    assert_eq!(uart.member_count, 4);
    assert_eq!(names(uart)[0], "uart_read");
    assert_eq!(sum(uart.members.iter().map(|m| m.1)), uart.sizes);

    // Symbols also for dimensions of files.
    let p = preview(vec![open(FW)], &all("compile-unit"));
    let gpio = item(&p, "hal/gpio.c");
    assert!(names(gpio).contains(&"gpio_init".into()));
    assert_eq!(gpio.member_count, gpio.members.len());

    // Members are those of the whole item, kept or not.
    let none = preview(vec![open(FW)], &filter("section", Selection::Only(vec![])));
    let main = item(&none, ".text").members.iter().find(|m| m.0 == "main");
    assert_eq!(main.unwrap().1, size(0x88));

    for by in [
        DimRef::new("symbol"),
        dim("symbol", &[("fallback", "none")]),
    ] {
        let p = preview(vec![open(FW)], &Block::new(by));
        let empty = |i: &PreviewItem| i.members.is_empty() && i.member_count == 0;
        assert!(p.items.iter().all(empty));
    }

    let p = preview(vec![open(RUST)], &all("placement"));
    let flash = item(&p, "flash");
    assert_eq!(flash.members.len(), MAX_MEMBERS);
    assert!(flash.member_count > MAX_MEMBERS);
    let sizes: Vec<u64> = flash.members.iter().map(|m| m.1.size()).collect();
    assert!(sizes.is_sorted_by(|a, b| a >= b));
}

#[test]
fn a_draft_that_cannot_run_gives_the_reason() {
    let bare = || {
        vec![open_with(FW, |o| {
            o.map = Attach::Off;
            o.debug = Attach::Off;
        })]
    };
    for (draft, why) in [
        (filter("symbol", Selection::Matching("(".into())), "regex"),
        (all("object-file"), "linker map"),
        (all("compile-unit"), "no DWARF"),
        (all("nope"), "unknown dimension"),
        (Block::new(dim("section", &[("x", "1")])), "x"),
    ] {
        let error = try_preview(bare(), &draft).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn availability_of_dimensions() {
    let p = pipeline(vec![
        open_with(FW, |o| {
            o.map = Attach::Off;
            o.debug = Attach::Off;
        }),
        split("section"),
        open(FW),
    ]);
    let mut runner = runner();
    let before = runner.availability(&p, 2);
    assert_eq!(before.len(), runner.ctx.registry.dimensions.len());
    let reason = |id: &str| {
        let (_, r) = before.iter().find(|(d, _)| d == id).unwrap();
        r.clone().err().unwrap_or_default()
    };
    assert!(reason("source-file").contains("no DWARF"));
    assert!(reason("object-file").contains("linker map"));
    for id in ["section", "symbol", "placement", "regex", "rules"] {
        assert_eq!(reason(id), "");
    }
    assert!(runner.availability(&p, 3).iter().all(|(_, r)| r.is_ok()));
}

/// Object files by archive member, and by archive.
fn regroup_objects(select: Selection, to_archives: bool) -> Selection {
    let members = DimRef::new("object-file");
    let archives = dim("object-file", &[("archives", "archive")]);
    let (from, to) = if to_archives {
        (members, archives)
    } else {
        (archives, members)
    };
    let p = pipeline(vec![open(FW)]);
    runner()
        .regroup(&p, 1, &Block::filter_by(from, select), &to)
        .unwrap()
}

#[test]
fn regroup_keeps_groups_with_kept_bytes() {
    // One member is enough to keep the archive.
    let only = Selection::Only(strings(&["main.o", "libhal.a/gpio.o"]));
    assert_eq!(
        regroup_objects(only, true),
        Selection::Only(strings(&["libhal.a", "main.o"]))
    );
    let except = Selection::AllExcept(strings(&["main.o", "libhal.a/gpio.o"]));
    assert_eq!(
        regroup_objects(except, true),
        Selection::AllExcept(strings(&["main.o"]))
    );
    let both = ["libhal.a/clock.o", "libhal.a/gpio.o"];
    assert_eq!(
        regroup_objects(Selection::AllExcept(strings(&both)), true),
        Selection::AllExcept(strings(&["libhal.a"]))
    );
    // To finer groups: all members.
    assert_eq!(
        regroup_objects(Selection::Only(strings(&["libhal.a"])), false),
        Selection::Only(strings(&both))
    );
    assert_eq!(
        regroup_objects(Selection::AllExcept(strings(&["libhal.a"])), false),
        Selection::AllExcept(strings(&both))
    );
}

#[test]
fn regroup_keeps_the_kind_of_selection() {
    for select in [
        Selection::everything(),
        Selection::Only(vec![]),
        Selection::Matching("gpio".into()),
        Selection::NotMatching("(".into()),
    ] {
        assert_eq!(regroup_objects(select.clone(), true), select);
    }
    // The same labels: items that no label has now stay too.
    let p = pipeline(vec![open(FW)]);
    let select = Selection::Only(strings(&["libhal.a", "gone.o"]));
    let draft = filter("object-file", select.clone());
    let same = dim("object-file", &[("archives", "nest")]);
    assert_eq!(runner().regroup(&p, 1, &draft, &same), Ok(select));
    let error = runner().regroup(&p, 1, &draft, &DimRef::new("nope"));
    assert!(error.unwrap_err().contains("unknown dimension"));
}

/// Files to folders, as an editor does when `drop` changes.
#[test]
fn regroup_after_a_change_of_drop() {
    let p = pipeline(vec![open(FW)]);
    let folders = dim("compile-unit", &[("drop", "1")]);
    let draft = filter("compile-unit", Selection::Only(strings(&["hal/gpio.c"])));
    let select = runner().regroup(&p, 1, &draft, &folders).unwrap();
    assert_eq!(select, Selection::Only(strings(&["hal"])));
    let back = Block::filter_by(folders, select);
    assert_eq!(
        runner().regroup(&p, 1, &back, &DimRef::new("compile-unit")),
        Ok(Selection::Only(strings(&["hal/clock.c", "hal/gpio.c"])))
    );
}

#[test]
fn a_run_after_previews_is_cached() {
    let mut runner = runner();
    let p = pipeline(vec![
        open(FW),
        in_flash(),
        split("section"),
        split("symbol"),
    ]);
    let before = runner.run(&p);
    let bin = before.state.binaries[0].clone();
    let section = runner
        .ctx
        .registry
        .create_dimension(&DimRef::new("section"))
        .unwrap();
    let labels = |r: &mut Runner| r.ctx.labels(&bin, &section.key, &*section.dim).unwrap();
    let section_labels = labels(&mut runner);
    let text = filter("section", Selection::Only(strings(&[".text"])));
    for index in 0..=4 {
        for i in 0..10 {
            let by = regex("symbol", &format!("^{i}"));
            runner.preview(&p, index, &Block::new(by.clone())).unwrap();
            runner.regroup(&p, index, &text, &by).unwrap();
        }
    }
    assert!(Arc::ptr_eq(&section_labels, &labels(&mut runner)));
    let after = runner.run(&p);
    assert!(Arc::ptr_eq(&before.state, &after.state));
    // Stages that weren't run yet run once.
    let mut fresh = common::runner();
    fresh.preview(&p, 4, &text).unwrap();
    let a = fresh.run(&p);
    fresh.preview(&p, 1, &text).unwrap();
    assert!(Arc::ptr_eq(&a.state, &fresh.run(&p).state));
}

#[test]
fn changed_stages_before_the_block_run_again() {
    let mut runner = runner();
    let mut p = pipeline(vec![open(FW), only("section", &[".text"]), split("symbol")]);
    runner.run(&p);
    p.replace(1, all("section"));
    let input = runner.preview(&p, 2, &all("symbol")).unwrap().input;
    assert_eq!(input.file, read(FW).data.len() as u64);
    let (want, _) = run_pipeline(&p);
    assert_eq!(runner.run(&p).state.set.total(), want.state.set.total());
}

#[test]
fn the_base_build_is_not_counted() {
    let base = open_with("diff/v1.elf", |o| o.role = Role::Base);
    let p = preview(vec![open("diff/v2.elf"), base], &all("symbol"));
    let alone = preview(vec![open("diff/v2.elf")], &all("symbol"));
    assert_eq!(p.input, alone.input);
    assert_eq!(p.kept, alone.input);
    assert_eq!(item(&p, "report"), item(&alone, "report"));
    // Only in the base build.
    let gone = item(&p, "uart_put_hex");
    assert!(gone.sizes.is_zero() && gone.kept);
    assert_eq!(gone.addresses, None);
    assert_eq!(gone.placement, [("flash".into(), Sizes::default())]);
}

#[test]
fn free_space_is_an_item() {
    let stages = vec![open_with(FW, |o| o.free_space = true)];
    let p = preview(
        stages,
        &filter("section", Selection::Only(strings(&[".text"]))),
    );
    let free = item(&p, "[free]");
    assert!(!free.kept && free.sizes.memory > 0);
    assert_eq!(free.sizes.size(), free.sizes.memory);
    assert_eq!(&*free.placement[0].0, "[free]");
}
