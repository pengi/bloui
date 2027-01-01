// SPDX-License-Identifier: GPL-2.0-only
//! Placement, grouped source path, name prefix and regex dimensions, run directly
//! on the fixtures. Expected numbers come from `readelf`, `nm` and
//! `addr2line`.

use bloui::dimension::Dimension;
use bloui::engine::translate;
use bloui::model::{Binary, Interner, Sizes, Span};
use bloui::param::{DimRef, ParamValue};
use bloui::registry::Registry;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const FW: &str = "cortexm/fw.elf";
const CXX: &str = "cxx/fw.elf";
const RUST: &str = "rust/fw.elf";
const HOST: &str = "host/hello.elf";
const STRIPPED: &str = "debugfile/plain.elf";

fn read(rel: &str) -> Binary {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    let registry = Registry::builtin();
    let bin = bloui::reader::read_file(&registry.readers, &path, None, rel.into()).unwrap();
    match bloui::debuginfo::own_source(&bin) {
        Some(debug) => bin.derive(|b| b.attachments.debug = Some(Arc::new(debug))),
        None => bin,
    }
}

fn dim(id: &str, params: &[(&str, ParamValue)]) -> DimRef {
    let mut r = DimRef::new(id);
    for (k, v) in params {
        r.params.set(k, v.clone());
    }
    r
}

fn text(s: &str) -> ParamValue {
    ParamValue::Text(s.into())
}

fn create(r: &DimRef) -> Box<dyn Dimension> {
    Registry::builtin().create_dimension(r).unwrap().dim
}

/// The sizes per label text of the bytes of `bin` that `keep` accepts, by
/// unified address. Every such byte counts once.
fn sum_where(bin: &Binary, r: &DimRef, keep: impl Fn(u64) -> bool) -> BTreeMap<String, Sizes> {
    let mut interner = Interner::new();
    let labeling = create(r).label(bin, &mut interner).unwrap();
    let labels = translate::resolve(bin, labeling);
    let mut out: BTreeMap<String, Sizes> = BTreeMap::new();
    for c in bin.chunks.chunks() {
        for u in (c.unified.start..c.unified.end).filter(|&u| keep(u)) {
            let sum = out.entry(labels.label_at(u).text(&interner)).or_default();
            *sum += c.sizes(1);
        }
    }
    out
}

fn sum(bin: &Binary, r: &DimRef) -> BTreeMap<String, Sizes> {
    sum_where(bin, r, |_| true)
}

/// Like [`sum`], for the bytes of one section.
fn sum_section(bin: &Binary, r: &DimRef, name: &str) -> BTreeMap<String, Sizes> {
    let sec = bin.sections.iter().find(|s| s.name == name).unwrap();
    let spans: Vec<Span> = bin
        .section_places(sec)
        .into_iter()
        .flat_map(|(space, span)| bin.chunks.to_unified(space, span))
        .collect();
    sum_where(bin, r, |u| spans.iter().any(|s| s.contains(u)))
}

fn total(sums: &BTreeMap<String, Sizes>) -> Sizes {
    sums.values().fold(Sizes::default(), |a, &b| a + b)
}

fn sizes(file: u64, memory: u64, load: u64) -> Sizes {
    Sizes { file, memory, load }
}

fn code(n: u64) -> Sizes {
    sizes(n, n, n)
}

fn ram(n: u64) -> Sizes {
    sizes(0, n, 0)
}

fn map<const N: usize>(items: [(&str, Sizes); N]) -> BTreeMap<String, Sizes> {
    items.into_iter().map(|(k, v)| (k.into(), v)).collect()
}

/// File length, loadable `MemSiz` and loadable `FileSiz` from `readelf -l`.
const TOTALS: [(&str, u64, u64, u64); 5] = [
    (FW, 18976, 0x67c + 0x1a4 + 0x404, 0x67c + 8),
    (CXX, 15160, 0x1bc + 0x94 + 0x404, 0x1bc),
    (RUST, 629812, 0x1df0 + 0x9c + 0x404, 0x1df0 + 8),
    (
        HOST,
        19136,
        0x6e8 + 0x201 + 0x108 + 0x12b0,
        0x6e8 + 0x201 + 0x108 + 0x284,
    ),
    (STRIPPED, 10824, 0x6a0 + 0x1a4 + 0x404, 0x6a0 + 8),
];

#[test]
fn every_byte_once() {
    let dims = [
        dim("placement", &[]),
        dim("symbol-prefix", &[]),
        dim("regex", &[("pattern", text("^(\\w)"))]),
    ];
    for (rel, file, memory, load) in TOTALS {
        let bin = read(rel);
        for r in &dims {
            assert_eq!(
                total(&sum(&bin, r)),
                sizes(file, memory, load),
                "{rel} {}",
                r.id
            );
        }
        if rel != STRIPPED {
            for id in PATH_DIMS {
                for (drop, keep) in [(1, 0), (0, 1), (1, 2)] {
                    let r = grouped(id, drop, keep);
                    assert_eq!(
                        total(&sum(&bin, &r)),
                        sizes(file, memory, load),
                        "{rel} {id} {drop} {keep}"
                    );
                }
            }
        }
    }
}

#[test]
fn placement_firmware() {
    let p = dim("placement", &[]);
    // `.data` is 8 bytes; `.bss` and `.stack` follow from the section headers.
    assert_eq!(
        sum(&read(FW), &p),
        map([
            ("RAM", ram(0x19c + 0x404)),
            ("flash", code(0x67c)),
            ("flash > RAM", code(8)),
            ("not loaded", sizes(18976 - 0x67c - 8, 0, 0)),
        ])
    );
    let bin = read(FW);
    let one = |name| sum_section(&bin, &p, name).into_keys().collect::<Vec<_>>();
    assert_eq!(one(".data"), ["flash > RAM"]);
    assert_eq!(one(".bss"), ["RAM"]);
    assert_eq!(one(".stack"), ["RAM"]);
    assert_eq!(one(".text"), ["flash"]);
    assert_eq!(one(".debug_info"), ["not loaded"]);
    // An empty `.data`.
    assert_eq!(
        sum(&read(CXX), &p),
        map([
            ("RAM", ram(0x94 + 0x404)),
            ("flash", code(0x1bc)),
            ("not loaded", sizes(15160 - 0x1bc, 0, 0)),
        ])
    );
    assert_eq!(
        sum(&read(RUST), &p),
        map([
            ("RAM", ram(0x94 + 0x404)),
            ("flash", code(0x1df0)),
            ("flash > RAM", code(8)),
            ("not loaded", sizes(629812 - 0x1df8, 0, 0)),
        ])
    );
    assert_eq!(sum(&read(STRIPPED), &p)["flash"], code(0x6a0));
}

#[test]
fn placement_host() {
    let image = 0x6e8 + 0x201 + 0x108 + 0x284;
    assert_eq!(
        sum(&read(HOST), &dim("placement", &[])),
        map([
            ("image", code(image)),
            ("memory", ram(0x12b0 - 0x284)),
            ("not loaded", sizes(19136 - image, 0, 0)),
        ])
    );
}

const PATH_DIMS: [&str; 2] = ["compile-unit", "source-file"];

fn grouped(id: &str, drop: i64, keep: i64) -> DimRef {
    dim(
        id,
        &[
            ("drop", ParamValue::Int(drop)),
            ("keep", ParamValue::Int(keep)),
        ],
    )
}

/// `sums` with each label replaced by `group` of it. Placeholders such as
/// `[.text]` stay, and so does the crate before a Rust unit's path.
fn regroup(
    sums: &BTreeMap<String, Sizes>,
    group: impl Fn(&str) -> String,
) -> BTreeMap<String, Sizes> {
    let mut out: BTreeMap<String, Sizes> = BTreeMap::new();
    for (label, &size) in sums {
        let key = if label.starts_with('[') {
            label.clone()
        } else if let Some((krate, path)) = label.split_once(": ") {
            format!("{krate}: {}", group(path))
        } else {
            group(label)
        };
        *out.entry(key).or_default() += size;
    }
    out
}

/// The directory of a path, as `dirname` gives it.
fn directory(path: &str) -> String {
    match path.rsplit_once('/') {
        // The root is a part of its own in a nested label: `//usr/include`.
        Some((dir, _)) if dir.starts_with("//") => dir[1..].into(),
        Some((dir, _)) => dir.into(),
        None => "[top folder]".into(),
    }
}

/// The first `n` folders or file of a relative path.
fn first(path: &str, n: usize) -> String {
    path.split('/').take(n).collect::<Vec<_>>().join("/")
}

#[test]
fn drop_one_sums_directories() {
    for rel in [FW, CXX, RUST, HOST] {
        let bin = read(rel);
        for id in PATH_DIMS {
            let plain = sum(&bin, &dim(id, &[]));
            assert_eq!(
                sum(&bin, &grouped(id, 1, 0)),
                regroup(&plain, directory),
                "{rel} {id}"
            );
        }
    }
}

#[test]
fn keep_levels() {
    // The relative paths only; the host and Rust line tables have absolute ones.
    for (rel, id) in [
        (FW, "compile-unit"),
        (FW, "source-file"),
        (CXX, "compile-unit"),
        (CXX, "source-file"),
        (RUST, "compile-unit"),
    ] {
        let bin = read(rel);
        let plain = sum(&bin, &dim(id, &[]));
        for keep in [1, 2] {
            assert_eq!(
                sum(&bin, &grouped(id, 0, keep)),
                regroup(&plain, |p| first(p, keep as usize)),
                "{rel} {id} {keep}"
            );
        }
    }
}

#[test]
fn groups_cortexm() {
    let bin = read(FW);
    for id in PATH_DIMS {
        let sums = sum(&bin, &grouped(id, 1, 0));
        // From `nm -S`: `clock_init`, `gpio_init` and `gpio_toggle`, the
        // variable `system_core_clock` in `.data` and `gpio_state` in `.bss`.
        assert_eq!(sums["hal"], sizes(60 + 4, 60 + 4 + 16, 60 + 4), "{id}");
        assert!(sums.contains_key("[top folder]"));
        assert!(sums.contains_key("[.text]"));
        assert!(!sums.keys().any(|k| k.ends_with(".c")));
        assert_eq!(sum(&bin, &grouped(id, 1, 1)), sums);
        assert_eq!(sum(&bin, &grouped(id, 0, 2)), sum(&bin, &dim(id, &[])));
    }
}

#[test]
fn groups_rust_units() {
    let bin = read(RUST);
    let keys = |drop, keep| {
        sum(&bin, &grouped("compile-unit", drop, keep))
            .into_keys()
            .filter(|k| !k.starts_with('['))
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(0, 0), ["core: library/core/src/lib.rs", "fw: main.rs"]);
    assert_eq!(keys(1, 0), ["core: library/core/src", "fw: [top folder]"]);
    assert_eq!(keys(0, 1), ["core: library", "fw: main.rs"]);
    assert_eq!(keys(1, 2), ["core: library/core", "fw: [top folder]"]);
}

/// The sizes of the `.text` bytes whose label starts with `prefix`.
fn starting(sums: &BTreeMap<String, Sizes>, prefix: &str) -> Sizes {
    sums.iter()
        .filter(|(k, _)| k.starts_with(prefix))
        .fold(Sizes::default(), |a, (_, &b)| a + b)
}

#[test]
fn source_directories_rust() {
    let bin = read(RUST);
    let text = |keep| sum_section(&bin, &grouped("source-file", 1, keep), ".text");
    let one = text(1);
    // Per folder of `addr2line` over `.text`.
    assert_eq!(one["library"], code(3064));
    assert_eq!(one["/home"], code(280));
    let two = text(2);
    assert_eq!(two["library/core"], code(3064));
    assert_eq!(starting(&two, "/home/"), code(280));
    assert!(!two.contains_key("/home"));
    let four = text(4);
    assert_eq!(four["library/core/src"], code(138));
    assert_eq!(four["library/core/src/fmt"], code(830));
    assert_eq!(four["library/core/src/str"], code(1272));
    assert_eq!(four["library/core/src/slice"], code(26 + 446));
}

#[test]
fn source_directories_absolute() {
    let bin = read(HOST);
    // 57 bytes of `.text` are from headers in /usr/include/x86_64-linux-gnu/bits.
    for (drop, keep, name) in [
        (1, 1, "/usr"),
        (1, 2, "/usr/include"),
        (0, 1, "/usr"),
        (0, 2, "/usr/include"),
    ] {
        let r = grouped("source-file", drop, keep);
        assert_eq!(sum_section(&bin, &r, ".text")[name], code(57));
    }
}

#[test]
fn grouped_labels_are_flat() {
    let bin = read(RUST);
    let lines = |id, drop, keep| {
        let r = grouped(id, drop, keep).with("lines", text("on"));
        sum(&bin, &r)
    };
    // Grouping wins over source lines.
    assert_eq!(
        lines("source-file", 1, 0),
        sum(&bin, &grouped("source-file", 1, 0))
    );
    for id in PATH_DIMS {
        let mut interner = Interner::new();
        let labeling = create(&grouped(id, 1, 2))
            .label(&bin, &mut interner)
            .unwrap();
        assert!(labeling.entries.iter().all(|e| e.label.parts().len() == 1));
        assert!(
            labeling
                .entries
                .iter()
                .any(|e| e.label.text(&interner).ends_with("library/core"))
        );
    }
}

#[test]
fn groups_need_debug_info() {
    use bloui::model::Availability;
    for id in PATH_DIMS {
        assert!(matches!(
            create(&grouped(id, 1, 0)).availability(&read(STRIPPED)),
            Availability::Unavailable(_)
        ));
    }
}

fn prefix(separators: &str, depth: i64) -> DimRef {
    dim(
        "symbol-prefix",
        &[
            ("separators", text(separators)),
            ("depth", ParamValue::Int(depth)),
        ],
    )
}

#[test]
fn prefix_c() {
    let bin = read(FW);
    let one = sum(&bin, &prefix("_", 1));
    // `uart_init`, `uart_put_hex`, `uart_puts`, `uart_read`.
    assert_eq!(one["uart"], code(20 + 44 + 28 + 76));
    // `gpio_init`, `gpio_toggle`, and `gpio_state` in `.bss`.
    assert_eq!(one["gpio"], sizes(48, 64, 48));
    assert_eq!(one["__udivmoddi4"], code(0x310));
    assert_eq!(one["__aeabi"], code(2));
    assert_eq!(one["vector"], code(0xa0));
    assert_eq!(one["digits.0"], code(17));
    assert!(!one.contains_key(""));
    assert!(one.contains_key("[.text]"));
    let two = sum(&bin, &prefix("_", 2));
    assert_eq!(two["uart_put"], code(44));
    assert_eq!(two["uart_puts"], code(28));
    assert_eq!(two["uart_init"], code(20));
    assert_eq!(two["__aeabi_idiv0"], code(2));
    assert_eq!(sum(&bin, &prefix("_.", 1))["digits"], code(17));
}

#[test]
fn prefix_host_leading_separators() {
    let one = sum(&read(HOST), &prefix("_", 1));
    assert_eq!(one["_start"], code(0x26));
    assert_eq!(one["__abi"], code(0x20));
}

#[test]
fn prefix_namespaces() {
    let bin = read(CXX);
    let one = sum(&bin, &prefix("_", 1));
    // Two `pop`, two `push`, two `write` and `operator<<`.
    assert_eq!(one["hw"], code(30 + 30 + 22 + 24 + 6 + 16 + 8));
    // The global name wins over the weak alias `HardFault_Handler`.
    assert_eq!(one["board"], code(2));
    assert_eq!(one["vector"], code(0x40));
    let two = sum(&bin, &prefix("_", 2));
    assert_eq!(two["hw::uart"], code(6 + 16 + 8));
    assert_eq!(
        two["hw::RingBuffer<unsigned char, (unsigned int)64>"],
        code(30 + 22)
    );
    assert_eq!(two["board::default"], code(2));
}

#[test]
fn prefix_fallback() {
    let none = sum(
        &read(FW),
        &dim("symbol-prefix", &[("fallback", text("none"))]),
    );
    assert!(none.contains_key("[no symbol]"));
    assert!(!none.contains_key("[.text]"));
}

fn regex(source: &str, pattern: &str, unmatched: &str) -> DimRef {
    dim(
        "regex",
        &[
            ("dimension", DimRef::new(source).to_value()),
            ("pattern", text(pattern)),
            ("unmatched", text(unmatched)),
        ],
    )
}

#[test]
fn regex_groups() {
    let bin = read(FW);
    let s = sum(&bin, &regex("symbol", "^(uart|gpio)_", "other"));
    assert_eq!(s["uart"], code(168));
    assert_eq!(s["gpio"], sizes(48, 64, 48));
    assert!(s.contains_key("[other]"));
    assert!(s.contains_key("[.text]"));
    assert!(!s.contains_key("main"));
    // Several groups make one label.
    let s = sum(&bin, &regex("symbol", "^(uart)_(put)", "other"));
    assert_eq!(s["uart/put"], code(44 + 28));
}

#[test]
fn regex_without_groups() {
    let bin = read(FW);
    let s = sum(&bin, &regex("symbol", "^uart_", "keep"));
    assert_eq!(s["uart_"], code(168));
    assert_eq!(s["main"], code(0x88));
    assert!(!s.contains_key("[other]"));
}

#[test]
fn regex_placeholders() {
    let bin = read(FW);
    let plain = sum(&bin, &dim("symbol", &[]));
    let s = sum(&bin, &regex("symbol", r"^\[\.(text)\]$", "other"));
    assert_eq!(s["text"], plain["[.text]"]);
    assert_eq!(s["[.debug_info]"], sizes(0x829, 0, 0));
    // An empty pattern keeps everything.
    assert_eq!(sum(&bin, &regex("symbol", "", "other")), plain);
}

#[test]
fn regex_default_source_and_errors() {
    let bin = read(FW);
    let s = sum(&bin, &dim("regex", &[("pattern", text("^uart"))]));
    assert_eq!(s["uart"], code(168));
    assert!(
        Registry::builtin()
            .create_dimension(&dim("regex", &[("pattern", text("("))]))
            .is_err()
    );
}
