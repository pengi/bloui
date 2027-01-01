// SPDX-License-Identifier: GPL-2.0-only
//! Linker maps, memory regions and free space on the Cortex-M fixture.

mod common;
use bloui::engine::{AnalysisTree, StageStatus};
use bloui::model::Metric;
use bloui::pipeline::{Attach, Stage};
use common::*;

fn no_map() -> Stage {
    open_with(FW, |o| o.map = Attach::Off)
}

fn with_free() -> Stage {
    open_with(FW, |o| o.free_space = true)
}

fn map() -> bloui::model::LinkMap {
    bloui::linkmap::load(&fixture("cortexm/fw.map")).unwrap()
}

#[test]
fn parse_fixture_map() {
    let m = map();
    let regions: Vec<_> = m
        .regions
        .iter()
        .map(|r| (r.name.as_str(), r.origin, r.length))
        .collect();
    assert_eq!(
        regions,
        [
            ("FLASH", 0x0800_0000, 0x10000),
            ("RAM", 0x2000_0000, 0x4000)
        ]
    );
    let text = m.output(".text").unwrap();
    assert_eq!((text.addr, text.size), (0x0800_00a0, 0x528));
    assert_eq!(m.output(".data").unwrap().load_addr, Some(0x0800_067c));
    // Input sections of .text add up to it, fill included.
    let sum: u64 = m
        .inputs
        .iter()
        .filter(|i| m.outputs[i.output].name == ".text")
        .map(|i| i.size)
        .sum();
    assert_eq!(sum, 0x528);
    let gpio = m.objects.iter().find(|o| o.member == "gpio.o").unwrap();
    assert_eq!(gpio.archive.as_deref(), Some("build/libhal.a"));
    assert!(m.objects.iter().any(|o| o.member == "_udivmoddi4.o"));
    assert!(
        m.discarded
            .iter()
            .any(|d| d.name == ".text.unused_function")
    );
}

#[test]
fn map_check() {
    let m = map();
    assert!(bloui::linkmap::check(&m, &read(FW)).is_ok());
    assert!(bloui::linkmap::check(&m, &read(HOST)).is_err());
    let mut stale = m.clone();
    stale
        .outputs
        .iter_mut()
        .find(|o| o.name == ".text")
        .unwrap()
        .size += 4;
    let err = bloui::linkmap::check(&stale, &read(FW))
        .unwrap_err()
        .to_string();
    assert!(err.contains(".text"), "{err}");
}

#[test]
fn map_is_attached_automatically() {
    let (result, _) = run(vec![open(FW)]);
    assert!(result.state.binaries[0].attachments.linkmap.is_some());
    assert!(result.reports[0].notes[0].starts_with("attached "));
    let (result, _) = run(vec![no_map()]);
    assert!(result.state.binaries[0].attachments.linkmap.is_none());
}

#[test]
fn regions_add_up_with_free_space() {
    let t = tree(
        vec![with_free(), split("memory-region"), split("section")],
        Metric::Memory,
    );
    assert_eq!(find(&t, &["FLASH"]).unwrap().sizes.memory, 64 * 1024);
    // .data counts where it is stored, in flash. Its runtime copy in RAM
    // isn't shown, and isn't free either, so RAM adds up to 8 bytes less.
    assert_eq!(find(&t, &["RAM"]).unwrap().sizes.memory, 16 * 1024 - 8);
    assert_eq!(find(&t, &["FLASH", ".data"]).unwrap().sizes.load, 8);
    assert!(find(&t, &["RAM", ".data"]).is_none());
    let flash_free = find(&t, &["FLASH", "[free]"]).unwrap().sizes.memory;
    assert_eq!(flash_free, 0x10000 - 0x67c - 8);
    let ram_free = find(&t, &["RAM", "[free]"]).unwrap().sizes.memory;
    assert_eq!(ram_free, 0x4000 - 0x1a4 - 0x404);
}

#[test]
fn free_space_in_later_blocks() {
    let free = 0x10000 - 0x67c - 8 + 0x4000 - 0x1a4 - 0x404;
    let t = tree(vec![with_free(), split("section")], Metric::Memory);
    assert_eq!(find(&t, &["[free]"]).unwrap().sizes.memory, free);
    // Filters see it too.
    let only_free = vec![with_free(), only("section", &["[free]"])];
    assert_eq!(tree(only_free, Metric::Memory).root().sizes.memory, free);
    // Opened after a split, it gets that level.
    let t = tree(
        vec![open(HOST), split("section"), with_free()],
        Metric::Memory,
    );
    assert_eq!(find(&t, &["[free]"]).unwrap().sizes.memory, free);
}

#[test]
fn free_space_needs_regions() {
    let open = open_with(HOST, |o| o.free_space = true);
    let (result, _) = run(vec![open]);
    assert_eq!(
        result.reports[0].notes,
        ["warning: free space not added: no memory regions"]
    );
    assert_eq!(result.reports[0].status, StageStatus::Ok);
}

#[test]
fn object_files_cover_flash() {
    let t = tree(
        vec![open(FW), in_flash(), split("object-file")],
        Metric::Load,
    );
    let total = t.root().sizes.load;
    assert_eq!(total, 0x67c + 8);
    assert_eq!(
        find(&t, &["libhal.a", "gpio.o"]).unwrap().sizes.load,
        0x14 + 0x1c
    );
    assert_eq!(
        find(&t, &["libgcc.a", "_udivmoddi4.o"]).unwrap().sizes.load,
        0x310 + 8
    );
    // Reset_Handler with its literal pool, though the symbol is smaller.
    assert_eq!(find(&t, &["startup.o"]).unwrap().sizes.load, 0x40);
    assert_eq!(find(&t, &["[fill]"]).unwrap().sizes.load, 2);
    assert!(find(&t, &["[no object]"]).is_none());
    assert!(find(&t, &["[.text]"]).is_none());
}

#[test]
fn input_sections() {
    let t = tree(vec![open(FW), split("input-section")], Metric::Memory);
    assert_eq!(
        find(&t, &[".text.startup.main"]).unwrap().sizes.memory,
        0x88
    );
    assert_eq!(find(&t, &[".bss.scratch"]).unwrap().sizes.memory, 0x100);
}

#[test]
fn manual_regions_replace_the_maps() {
    let regions = ["CODE:0x08000000:1K", "REST:0x08000400:63K"];
    let open = |regions: &[&str]| {
        let regions = regions.iter().map(|r| r.parse().unwrap()).collect();
        open_with(FW, |o| o.regions = regions)
    };
    let t = tree(vec![open(&regions), split("memory-region")], Metric::Memory);
    let names: Vec<_> = t
        .children(AnalysisTree::ROOT)
        .iter()
        .map(|&c| &*t.node(c).name)
        .collect();
    assert!(names.contains(&"CODE") && names.contains(&"REST") && !names.contains(&"FLASH"));
    assert_eq!(find(&t, &["CODE"]).unwrap().sizes.memory, 1024);
    for bad in ["CODE", ":0:1K", "CODE:x:1K", "CODE:0:1Q", "A:0:1:rx:2"] {
        assert!(bad.parse::<bloui::model::MemoryRegion>().is_err(), "{bad}");
    }
}

#[test]
fn region_unavailable_without_map() {
    let r = runner().run(&[no_map(), split("memory-region")].into_iter().collect());
    assert!(matches!(r.reports[1].status, StageStatus::Unavailable(_)));
}

#[test]
fn late_input_gets_existing_levels() {
    let t = tree(vec![open(FW), split("section"), open(HOST)], Metric::File);
    assert!(find(&t, &[".text"]).unwrap().sizes.file > 0x528);
    assert!(find(&t, &[".dynsym"]).is_some());
    assert!(find(&t, &["[not split]"]).is_none());
}

/// A build writes the map and the binary at different moments.
#[test]
fn a_map_by_hand_that_does_not_fit_is_left_out() {
    let dir = std::env::temp_dir().join(format!("bloui-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text_map = std::fs::read_to_string(fixture("cortexm/fw.map")).unwrap();
    let stale = text_map.replace(
        ".text           0x080000a0      0x528",
        ".text           0x080000a0      0x52c",
    );
    assert_ne!(stale, text_map);
    let path = dir.join("stale.map");
    std::fs::write(&path, stale).unwrap();
    let missing = dir.join("missing.map");
    let mut runner = runner();
    let mut open = |map: &std::path::Path| {
        let open = open_with(FW, |o| o.map = Attach::File(map.into()));
        runner.run(&[open].into_iter().collect())
    };
    for (map, why) in [(&path, "doesn't match"), (&missing, "missing.map")] {
        let r = open(map);
        let report = &r.reports[0];
        assert_eq!(report.status, StageStatus::Ok);
        let [note] = &report.notes[..] else {
            panic!("{:?}", report.notes);
        };
        assert!(note.starts_with("warning: linker map not attached: "));
        assert!(note.contains(why), "{note}");
        assert!(r.state.binaries[0].attachments.linkmap.is_none());
        assert_eq!(r.state.set.total().file, read(FW).data.len() as u64);
        // Watched, so the view recovers when the map is there.
        assert!(r.files().contains(map));
    }
    let map = fixture("cortexm/fw.map");
    let r = open(&map);
    assert_eq!(r.reports[0].notes, [format!("attached {}", map.display())]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn default_pipeline_for_an_input() {
    for (input, load, unit) in [
        (FW, 0x67c + 8, "main.c"),
        (HOST, read_loaded(HOST), "hello.c"),
    ] {
        let p = bloui::project::for_input(&fixture(input));
        assert_eq!(p.color(), Some(2));
        let (result, runner) = run_pipeline(&p);
        let t = AnalysisTree::build(&result.state, &runner.ctx.interner, Metric::Memory);
        let levels: Vec<&str> = t.levels.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(levels, ["compile unit", "symbol"]);
        // Everything that is stored, and nothing else.
        assert_eq!(t.root().sizes.load, load, "{input}");
        assert_eq!(t.root().sizes.memory, load, "{input}");
        assert!(find(&t, &[unit, "main"]).is_some(), "{input}");
    }
}

fn read_loaded(rel: &str) -> u64 {
    tree(vec![open(rel)], Metric::Load).root().sizes.load
}

#[test]
fn files_read_are_reported() {
    let mut runner = runner();
    let p = [open(FW), split("section")].into_iter().collect();
    let want = [fixture("cortexm/fw.elf"), fixture("cortexm/fw.map")];
    assert_eq!(runner.run(&p).files(), want);
    // Cached stages keep their files.
    assert_eq!(runner.run(&p).files(), want);
    // A missing input is reported too, so it can be watched.
    let p = [open("cortexm/missing.elf")].into_iter().collect();
    let result = runner.run(&p);
    assert!(result.errors().next().is_some());
    assert_eq!(result.files(), [fixture("cortexm/missing.elf")]);
}
