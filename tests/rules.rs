// SPDX-License-Identifier: GPL-2.0-only
//! The rules dimension.

mod common;
use bloui::engine::AnalysisTree;
use bloui::model::Metric;
use bloui::param::{DimRef, ParamValue};
use bloui::pipeline::{Block, Stage};
use common::*;

fn rule_rows(rules: &[&str]) -> ParamValue {
    ParamValue::List(rules.iter().map(|r| (*r).to_owned()).collect())
}

fn split_by_rules(source: DimRef, rules: &[&str], unmatched: &str) -> Stage {
    let by = DimRef::new("rules")
        .with("dimension", source.to_value())
        .with("rules", rule_rows(rules))
        .with("unmatched", text(unmatched));
    Block::split_by(by).into()
}

#[test]
fn rules_over_symbol_paths() {
    let by_rules = split_by_rules(
        dim("symbol-path", &[("depth", "2")]),
        &[
            "^hw/uart=>drivers/uart",
            "^hw/RingBuffer=>containers",
            "^(app)=>$1",
        ],
        "other",
    );
    let t = tree(vec![open("cxx/fw.elf"), by_rules], Metric::Load);
    let load = |p: &[&str]| find(&t, p).map(|n| n.sizes.load);
    assert_eq!(load(&["drivers", "uart"]), Some(6 + 0x10 + 8));
    assert_eq!(load(&["containers"]), Some(0x16 + 0x18 + 2 * 0x1e));
    assert_eq!(load(&["app"]), Some(0x18 + 0x1a));
    // The rest, fallbacks included.
    let all = tree(vec![open("cxx/fw.elf"), split("symbol")], Metric::Load);
    let total = all.node(AnalysisTree::ROOT).sizes.load;
    assert_eq!(t.node(AnalysisTree::ROOT).sizes.load, total);
    assert_eq!(
        load(&["[other]"]),
        Some(
            total
                - load(&["drivers"]).unwrap()
                - load(&["containers"]).unwrap()
                - load(&["app"]).unwrap()
        )
    );
}

#[test]
fn rules_keep_unmatched_and_need_a_map() {
    let by_rules = split_by_rules(
        DimRef::new("object-file"),
        &[r"^libhal\.a/(.*)=>hal/$1"],
        "keep",
    );
    let t = tree(vec![open(FW), by_rules.clone()], Metric::Load);
    assert!(find(&t, &["hal", "gpio.o"]).is_some());
    assert!(find(&t, &["main.o"]).is_some());
    // Like object-file, unavailable without a linker map: the split is
    // skipped.
    let result = runner().run(&[open(HOST), by_rules].into_iter().collect());
    let errors: Vec<_> = result.errors().map(|(i, e)| (i, e.to_string())).collect();
    assert_eq!(errors, [(1, "needs a linker map".to_owned())]);
    assert!(result.state.set.levels.is_empty());
}

#[test]
fn rules_over_regions_rename_free_space_too() {
    let regions = |by: Stage| {
        let open = open_with(FW, |o| o.free_space = true);
        tree(vec![open, by], Metric::Memory)
    };
    let t = regions(split_by_rules(
        DimRef::new("memory-region"),
        &["^FLASH$=>flash", "^RAM$=>ram"],
        "keep",
    ));
    let plain = regions(split("memory-region"));
    let memory = |t: &AnalysisTree, name| find(t, &[name]).map(|n| n.sizes.memory);
    assert_eq!(memory(&t, "flash"), Some(64 * 1024));
    assert_eq!(memory(&t, "ram"), memory(&plain, "RAM"));
    assert!(find(&t, &["FLASH"]).is_none());
    assert!(find(&t, &["[no region]"]).is_some());
}

#[test]
fn rules_apply_below_other_levels() {
    let t = tree(
        vec![
            open(FW),
            split_by_rules(
                DimRef::new("section"),
                &[r"^\.(text|rodata)$=>code/$1"],
                "keep",
            ),
            split("symbol"),
        ],
        Metric::Load,
    );
    assert!(find(&t, &["code", "text", "main"]).is_some());
    assert!(find(&t, &[".data"]).is_some());
}

#[test]
fn bad_rules_are_errors() {
    for rule in ["(=>x", "a=>b=>c"] {
        let by_rules = split_by_rules(DimRef::new("section"), &[rule], "keep");
        let result = runner().run(&[open(FW), by_rules].into_iter().collect());
        assert!(result.errors().any(|(i, _)| i == 1), "{rule}");
    }
}
