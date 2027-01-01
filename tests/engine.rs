// SPDX-License-Identifier: GPL-2.0-only
//! Pipeline and engine invariants on the fixtures.

mod common;
use bloui::engine::{AnalysisTree, StageStatus};
use bloui::model::{Metric, Role, Sizes};
use bloui::param::{DimRef, ParamValue, ParamValues};
use bloui::pipeline::{Attach, Block, Pipeline, Selection, Stage};
use bloui::render::ColorBy;
use common::*;
use std::collections::BTreeMap;
use std::sync::Arc;

fn total(stages: Vec<Stage>) -> Sizes {
    tree(stages, Metric::Memory).root().sizes
}

#[test]
fn split_order_keeps_totals() {
    for fixture in [FW, HOST] {
        let base = total(vec![open(fixture)]);
        assert_eq!(base.file, read(fixture).data.len() as u64);
        let mut dims = vec!["file", "segment", "section", "category", "symbol"];
        if fixture == FW {
            // Need the linker map.
            dims.extend(["memory-region", "object-file", "input-section"]);
        }
        for &a in &dims {
            for &b in &dims {
                let t = total(vec![open(fixture), split(a), split(b)]);
                assert_eq!(t, base, "{fixture}: {a} then {b}");
            }
        }
    }
}

#[test]
fn children_sum_to_parent() {
    let t = tree(
        vec![open(FW), split("section"), split("symbol")],
        Metric::Load,
    );
    for (i, n) in t.nodes.iter().enumerate() {
        if n.children.is_empty() {
            continue;
        }
        let sum = n
            .children
            .iter()
            .fold(Sizes::default(), |a, &c| a + t.node(c).sizes);
        assert_eq!(sum, n.sizes, "node {i} {}", n.name);
    }
}

#[test]
fn filter_stats_match() {
    let stages = vec![
        open(FW),
        Block::filter_by(
            DimRef::new("section"),
            Selection::NotMatching(r"^\.debug".into()),
        )
        .into(),
        split("section"),
    ];
    let (result, _) = run(stages);
    let r = &result.reports[1];
    let debug = read(FW)
        .sections
        .iter()
        .filter(|s| s.name.starts_with(".debug"))
        .map(|s| s.size)
        .sum::<u64>();
    assert_eq!(r.stats.removed().file, debug);
    assert_eq!(r.stats.input - r.stats.output, r.stats.removed());
    assert_eq!(result.state.set.total(), r.stats.output);
}

#[test]
fn exact_filters() {
    let sections = |filter: Stage| -> Vec<String> {
        let t = tree(vec![open(FW), split("section"), filter], Metric::Memory);
        t.children(bloui::engine::AnalysisTree::ROOT)
            .iter()
            .map(|&c| t.node(c).name.to_string())
            .collect()
    };
    assert_eq!(
        sections(only("section", &[".text", ".data"])),
        [".text", ".data"]
    );
    let items = vec![".text".into(), ".data".into()];
    let except = Block::filter_by(DimRef::new("section"), Selection::AllExcept(items));
    let rest = sections(except.into());
    assert!(rest.contains(&".bss".into()) && !rest.contains(&".text".into()));
    assert_eq!(sections(only("section", &[])), [""; 0]);
}

#[test]
fn items_match_exactly() {
    let load = |items: &[&str]| total(vec![open(FW), only("object-file", items)]).load;
    let t = tree(vec![open(FW), split("object-file")], Metric::Load);
    let hal = find(&t, &["libhal.a"]).unwrap();
    assert!(hal.children.len() > 1);
    // A path above some labels is no label.
    assert_eq!(load(&["libhal.a"]), 0);
    let gpio = find(&t, &["libhal.a", "gpio.o"]).unwrap();
    assert_eq!(load(&["libhal.a/gpio.o"]), gpio.sizes.load);
    let clock = find(&t, &["libhal.a", "clock.o"]).unwrap();
    assert_eq!(
        load(&["libhal.a/gpio.o", "libhal.a/clock.o"]),
        gpio.sizes.load + clock.sizes.load
    );
}

/// `src` and `src/module` are separate items when both are labels.
#[test]
fn a_folder_item_does_not_select_what_is_below_it() {
    let by = || {
        let rows = [("^uart_read$", "src"), ("^uart_", "src/module")].map(|(pattern, label)| {
            ParamValues::new()
                .with("pattern", text(pattern))
                .with("label", text(label))
        });
        DimRef::new("rules").with("rules", ParamValue::Table(rows.to_vec()))
    };
    let symbols = |select| -> Vec<String> {
        let filter = Block::filter_by(by(), select);
        let t = tree(vec![open(FW), filter.into(), split("symbol")], Metric::Size);
        let mut names: Vec<String> = t
            .children(AnalysisTree::ROOT)
            .iter()
            .map(|&c| t.node(c).name.to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(symbols(Selection::Only(vec!["src".into()])), ["uart_read"]);
    let module = symbols(Selection::Only(vec!["src/module".into()]));
    assert!(module.len() > 1 && !module.contains(&"uart_read".into()));
    let rest = symbols(Selection::AllExcept(vec!["src".into()]));
    assert!(module.iter().all(|m| rest.contains(m)));
    assert!(!rest.contains(&"uart_read".into()));
}

#[test]
fn flash_and_ram_by_placement() {
    let t = tree(vec![open(FW), in_flash(), split("section")], Metric::Load);
    assert_eq!(t.root().sizes.load, 0x67c + 8);
    assert!(find(&t, &[".bss"]).is_none());
    assert_eq!(find(&t, &[".data"]).unwrap().sizes.load, 8);
    let ram = only("placement", &["RAM", "flash > RAM"]);
    let t = tree(vec![open(FW), ram, split("section")], Metric::Memory);
    assert_eq!(t.root().sizes.memory, 0x1a4 + 0x404);
    // .data by its runtime address, with its content.
    assert_eq!(t.root().sizes.load, 8);
}

/// Every stage passes on what the next one gets; blocks only remove what
/// their filter doesn't keep, and splits keep the totals.
#[test]
fn totals_per_block() {
    let stages = vec![
        open(FW),
        split("segment"),
        only("section", &[".text"]),
        split("symbol"),
        Block::new(DimRef::new("object-file")).into(),
    ];
    let (result, _) = run(stages);
    let stats: Vec<_> = result.reports.iter().map(|r| r.stats).collect();
    assert_eq!(stats[0].output.file, read(FW).data.len() as u64);
    for w in stats.windows(2) {
        assert_eq!(w[1].input, w[0].output);
    }
    let text = Sizes {
        file: 0x528,
        memory: 0x528,
        load: 0x528,
    };
    let out: Vec<Sizes> = stats.iter().map(|s| s.output).collect();
    assert_eq!(out[1..], [out[0], text, text, text]);
    // The block without filter or split adds no pieces and no level.
    assert_eq!(stats[4].fragments_out, stats[3].fragments_out);
    let levels: Vec<&str> = result
        .state
        .set
        .levels
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(levels, ["segment", "symbol"]);
    assert_eq!(result.state.set.total(), text);
}

/// Filter, split and color are independent of each other.
#[test]
fn every_combination_of_filter_split_and_color() {
    let text = || vec![".text".into()];
    type Keeps = fn(&str) -> bool;
    let filters: [(Selection, Keeps); 6] = [
        (Selection::everything(), |_| true),
        (Selection::Only(text()), |l| l == ".text"),
        (Selection::Only(vec![]), |_| false),
        (Selection::AllExcept(text()), |l| l != ".text"),
        (Selection::Matching("debug".into()), |l| l.contains("debug")),
        (Selection::NotMatching("debug".into()), |l| {
            !l.contains("debug")
        }),
    ];
    let all = {
        let t = tree(vec![open(FW), split("section")], Metric::Size);
        t.children(AnalysisTree::ROOT)
            .iter()
            .map(|&c| (t.node(c).name.to_string(), t.node(c).sizes))
            .collect::<BTreeMap<String, Sizes>>()
    };
    for (filter, kept) in filters {
        let mut want = all.clone();
        want.retain(|name, _| kept(name));
        let total = want.values().fold(Sizes::default(), |a, &b| a + b);
        for split in [false, true] {
            let block = Block {
                filter: filter.clone(),
                split,
                ..Block::new(DimRef::new("section"))
            };
            let mut p: Pipeline = [open(FW), common::split("category"), block.into()]
                .into_iter()
                .collect();
            for color in [None, Some(2)] {
                p.set_color(color);
                let what = format!("{filter:?} split {split} color {color:?}");
                let (result, mut runner) = run_pipeline(&p);
                assert_eq!(result.state.set.total(), total, "{what}");
                assert_eq!(result.state.set.levels.len(), 1 + split as usize, "{what}");
                let t = AnalysisTree::build(&result.state, &runner.ctx.interner, Metric::Size);
                let by = ColorBy::of_pipeline(&mut runner.ctx, &p, &result, &t).unwrap();
                match (color, split) {
                    (None, _) => assert_eq!(by, ColorBy::Level(0), "{what}"),
                    (Some(_), true) => assert_eq!(by, ColorBy::Level(1), "{what}"),
                    (Some(_), false) => {
                        let ColorBy::Labels(labels) = by else {
                            panic!("no labels: {what}");
                        };
                        let got: BTreeMap<String, Sizes> = labels
                            .labels(AnalysisTree::ROOT)
                            .iter()
                            .map(|(l, s)| (l.to_string(), *s))
                            .collect();
                        assert_eq!(got, want, "{what}");
                    }
                }
            }
        }
    }
}

/// The single size counts each byte once: the file, and the memory that is
/// not in it.
#[test]
fn size_counts_every_byte_once() {
    for (rel, zeroed) in [(FW, 0x19c + 0x404), (HOST, 0x12b0 - 0x284)] {
        let bin = read(rel);
        let t = tree(vec![open(rel), split("placement")], Metric::default());
        assert_eq!(t.sorted_by.metric(), Some(Metric::Size));
        let root = t.root().sizes;
        assert_eq!(root.size(), bin.data.len() as u64 + zeroed, "{rel}");
        assert_eq!(root.size(), bin.chunks.total(), "{rel}");
        for &c in t.children(AnalysisTree::ROOT) {
            let n = t.node(c);
            let size = n.sizes.size();
            let (file, memory, load) = match &*n.name {
                "RAM" | "memory" => (0, size, 0),
                "not loaded" => (size, 0, 0),
                _ => (size, size, size),
            };
            assert_eq!(n.sizes, Sizes { file, memory, load }, "{rel} {}", n.name);
            assert!(size > 0);
        }
    }
    // Free space counts too.
    let open = open_with(FW, |o| o.free_space = true);
    let t = tree(vec![open, split("placement")], Metric::Size);
    let free = find(&t, &["[free]"]).unwrap().sizes;
    assert!(free.size() > 0);
    assert_eq!(free.size(), free.memory);
}

#[test]
fn an_unavailable_block_is_skipped() {
    let by = || DimRef::new("object-file");
    for block in [
        Block::new(by()),
        Block::split_by(by()),
        Block::filter_by(by(), Selection::Only(vec![])),
    ] {
        let no_map = open_with(FW, |o| o.map = Attach::Off);
        let r = runner().run(&[no_map, block.into()].into_iter().collect());
        assert!(matches!(
            &r.reports[1].status,
            StageStatus::Unavailable(why) if why.contains("linker map")
        ));
        assert_eq!(r.reports[1].stats.output, r.reports[0].stats.output);
        assert!(r.state.set.levels.is_empty());
    }
}

#[test]
fn symbols_with_fallback() {
    let t = tree(
        vec![open(FW), split("section"), split("symbol")],
        Metric::Memory,
    );
    assert_eq!(find(&t, &[".text", "main"]).unwrap().sizes.memory, 0x88);
    // Weak aliases of Default_Handler: one name wins, stably.
    assert!(find(&t, &[".text", "HardFault_Handler"]).is_some());
    assert!(find(&t, &[".text", "[.text]"]).is_some());
    assert_eq!(
        find(&t, &[".stack", "[.stack]"]).unwrap().sizes.memory,
        0x404
    );
    assert_eq!(find(&t, &[".bss", "scratch"]).unwrap().sizes.memory, 256);
    assert!(find(&t, &[".text", "main"]).unwrap().vma == Some(0x0800_00f4));
}

#[test]
fn two_inputs() {
    let t = tree(vec![open(FW), open(HOST), split("file")], Metric::File);
    assert_eq!(t.root().children.len(), 2);
    assert_eq!(
        t.root().sizes.file,
        read(FW).data.len() as u64 + read(HOST).data.len() as u64
    );
}

#[test]
fn reruns_use_the_cache() {
    let mut runner = runner();
    let mut p: Pipeline = [open(FW), split("section")].into_iter().collect();
    let a = runner.run(&p);
    p.push(split("symbol"));
    let b = runner.run(&p);
    // The first two stages' outputs are reused.
    p.remove(2);
    assert!(Arc::ptr_eq(&a.state, &runner.run(&p).state));
    assert_eq!(b.state.set.levels.len(), 2);
}

#[test]
fn changing_the_color_keeps_the_cache() {
    let mut runner = runner();
    let mut p: Pipeline = [
        open(FW),
        split("section"),
        only("section", &[".text"]),
        Block::new(DimRef::new("object-file")).into(),
        split("symbol"),
    ]
    .into_iter()
    .collect();
    let state = runner.run(&p).state;
    for color in [Some(1), Some(2), Some(3), Some(4), None] {
        assert!(p.set_color(color));
        assert!(Arc::ptr_eq(&runner.run(&p).state, &state), "{color:?}");
    }
    // A change of a block does run.
    p.replace(2, only("section", &[".data"]));
    assert!(!Arc::ptr_eq(&runner.run(&p).state, &state));
}

#[test]
fn reopening_with_other_options_keeps_the_debug_info() {
    let mut runner = runner();
    let mut debug = |free: bool| {
        let open = open_with(FW, |o| o.free_space = free);
        let state = runner.run(&[open].into_iter().collect()).state;
        state.binaries[0].attachments.debug.clone().unwrap()
    };
    let first = debug(false);
    assert!(Arc::ptr_eq(&debug(true), &first));
    assert!(Arc::ptr_eq(&debug(false), &first));
}

#[test]
fn color_by_counts_the_levels_that_were_made() {
    let color = |p: &Pipeline| {
        let mut runner = runner();
        let result = runner.run(p);
        let tree = AnalysisTree::build(&result.state, &runner.ctx.interner, Metric::Load);
        ColorBy::of_pipeline(&mut runner.ctx, p, &result, &tree).unwrap()
    };
    let mut p: Pipeline = [
        open_with(FW, |o| o.map = Attach::Off),
        split("section"),
        // Disabled below.
        split("category"),
        // Skipped: no linker map.
        split("object-file"),
        // Failed.
        split("no-such-dimension"),
        only("section", &[".text", ".rodata"]),
        split("symbol"),
    ]
    .into_iter()
    .collect();
    p.set_enabled(2, false);
    assert_eq!(color(&p), ColorBy::Level(0));
    for (index, level) in [(1, 0), (6, 1), (2, 0), (3, 0), (4, 0)] {
        assert!(p.set_color(Some(index)));
        assert_eq!(color(&p), ColorBy::Level(level), "stage {index}");
    }
    p.push(Block::new(DimRef::new("compile-unit")));
    assert!(p.set_color(Some(7)));
    let ColorBy::Labels(labels) = color(&p) else {
        panic!("no labels");
    };
    assert_eq!(labels.name, "compile unit");
    let units = labels.labels(AnalysisTree::ROOT);
    assert!(units.iter().any(|(l, _)| &**l == "main.c"));
    // A filter without split colors by what it keeps.
    assert!(p.set_color(Some(5)));
    let ColorBy::Labels(labels) = color(&p) else {
        panic!("no labels");
    };
    let sections = labels.labels(AnalysisTree::ROOT).iter();
    assert_eq!(
        sections.map(|(l, _)| &**l).collect::<Vec<_>>(),
        [".rodata", ".text"]
    );
    assert!(p.set_color(Some(7)));
    p.set_enabled(7, false);
    assert_eq!(color(&p), ColorBy::Level(0));
}

#[test]
fn bad_stage_is_reported() {
    let bad_regex = Block::filter_by(DimRef::new("section"), Selection::Matching("(".into()));
    let p: Pipeline = [
        open(FW),
        split("no-such-dimension"),
        split_with("symbol", &[("bogus", "1")]),
        bad_regex.into(),
        open_with(FW, |o| o.path = "".into()),
    ]
    .into_iter()
    .collect();
    let r = runner().run(&p);
    let failed = |s: &StageStatus| matches!(s, StageStatus::Failed(_));
    assert!(r.reports[1..].iter().all(|r| failed(&r.status)));
    assert_eq!(r.state.set.levels.len(), 0);
    assert_eq!(r.reports[4].stats.output, r.reports[0].stats.output);
}

#[test]
fn stage_summaries() {
    let reg = bloui::registry::Registry::builtin();
    let sum = |s: &Stage| s.summary(&reg);
    let filter = |select| sum(&Block::filter_by(DimRef::new("section"), select).into());
    let items = |n: usize| -> Vec<String> { (0..n).map(|i| format!("i{i}")).collect() };
    assert_eq!(sum(&open(FW)), "open fw.elf");
    let all = open_with(FW, |o| {
        o.role = Role::Base;
        o.map = Attach::File("x/a.map".into());
        o.debug = Attach::Off;
        o.regions = vec!["FLASH:0:64K".parse().unwrap(), "RAM:1M:4K".parse().unwrap()];
        o.free_space = true;
    });
    assert_eq!(
        sum(&all),
        "compare with fw.elf (map a.map; no debug info; regions FLASH, RAM; free space)"
    );
    assert_eq!(
        sum(&open_with(FW, |o| o.path = "".into())),
        "open (no file)"
    );
    assert_eq!(sum(&split("section")), "split by section");
    assert_eq!(
        sum(&split_with("symbol", &[("fallback", "none")])),
        "split by symbol (fallback=none)"
    );
    assert_eq!(
        filter(Selection::Only(items(4))),
        "keep section: i0, i1, i2, i3"
    );
    assert_eq!(
        filter(Selection::AllExcept(items(6))),
        "remove section: i0, i1, i2, +3 more"
    );
    assert_eq!(filter(Selection::Only(vec![])), "keep section: nothing");
    assert_eq!(
        filter(Selection::everything()),
        "section: no filter or split"
    );
    assert_eq!(
        filter(Selection::Matching("^a".into())),
        "keep section ~ ^a"
    );
    assert_eq!(
        filter(Selection::NotMatching("^\\.debug".into())),
        "remove section ~ ^\\.debug"
    );
    let both = |filter| {
        let block = Block {
            filter,
            ..Block::split_by(DimRef::new("section"))
        };
        sum(&block.into())
    };
    assert_eq!(
        both(Selection::Only(items(5))),
        "split by section, only i0, i1, i2, +2 more"
    );
    assert_eq!(
        both(Selection::Only(vec![])),
        "split by section, only nothing"
    );
    assert_eq!(
        both(Selection::AllExcept(items(2))),
        "split by section, except i0, i1"
    );
    assert_eq!(
        both(Selection::Matching("^a".into())),
        "split by section, matching ^a"
    );
    assert_eq!(
        both(Selection::NotMatching("^a".into())),
        "split by section, not matching ^a"
    );
    assert_eq!(both(Selection::everything()), "split by section");
    assert_eq!(sum(&split("nope")), "split by nope");
    assert_eq!(
        sum(&split_with("section", &[("x", "y")])),
        "split by section (invalid)"
    );
}
