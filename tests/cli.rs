// SPDX-License-Identifier: GPL-2.0-only
//! Snapshot tests of `bloui-cli` output. Run with `BLOUI_BLESS=1` to
//! update the files in `tests/snapshots/`.

use std::path::Path;
use std::process::Command;

fn cli(name: &str, args: &[&str]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new(env!("CARGO_BIN_EXE_bloui-cli"))
        .args(args)
        .current_dir(root.join("tests/fixtures"))
        .output()
        .unwrap();
    let mut text = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    if !stderr.is_empty() {
        text.push_str("--- stderr\n");
        text.push_str(&stderr);
    }
    let path = root.join("tests/snapshots").join(format!("{name}.txt"));
    if std::env::var_os("BLOUI_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "missing snapshot {}; run with BLOUI_BLESS=1",
            path.display()
        )
    });
    assert!(
        text == want,
        "snapshot {name} differs:\n--- got\n{text}\n--- want\n{want}"
    );
}

#[test]
fn fw_sections() {
    cli(
        "fw_sections",
        &[
            "-i",
            "cortexm/fw.elf",
            "-s",
            "section",
            "-n",
            "0",
            "--bytes",
        ],
    );
}

#[test]
fn fw_legend_by_object_file() {
    cli(
        "fw_legend_by_object_file",
        &[
            "-i",
            "cortexm/fw.elf",
            "-k",
            "load",
            "-s",
            "section",
            "-m",
            "load",
            "--bytes",
            "--legend",
            "--color-by",
            "object-file:archives=flat",
        ],
    );
}

#[test]
fn fw_color_by_level() {
    // The dimension of a level selects that level: archives as a whole.
    cli(
        "fw_color_by_level",
        &[
            "-i",
            "cortexm/fw.elf",
            "--only",
            "section=.text",
            "--only",
            "section=.rodata",
            "-s",
            "section",
            "-s",
            "object-file",
            "--color-by",
            "object-file",
            "-d",
            "1",
            "--bytes",
            "--legend",
            "--stats",
        ],
    );
}

#[test]
fn fw_only_and_except() {
    // Items in a row form one filter; a filter of another kind or
    // dimension starts a new one.
    cli(
        "fw_only_and_except",
        &[
            "-i",
            "cortexm/fw.elf",
            "--only",
            "section=.text",
            "--only",
            "section=.rodata",
            "--only",
            "section=.bss",
            "--except",
            "object-file:archives=flat=libgcc.a(_udivmoddi4.o)",
            "--except",
            "object-file=libhal.a/gpio.o",
            "--except",
            "object-file=libhal.a/clock.o",
            "-s",
            "object-file",
            "--bytes",
            "--stats",
        ],
    );
}

#[test]
fn fw_preset_flash_by_source() {
    cli(
        "fw_preset_flash_by_source",
        &[
            "-i",
            "cortexm/fw.elf",
            "-p",
            "flash-by-source",
            "-d",
            "1",
            "--bytes",
            "--legend",
        ],
    );
}

#[test]
fn fw_preset_flash_by_object_file() {
    cli(
        "fw_preset_flash_by_object_file",
        &[
            "-i",
            "cortexm/fw.elf",
            "-p",
            "flash-by-object-file",
            "-d",
            "1",
            "--bytes",
        ],
    );
}

#[test]
fn fw_flash_symbols() {
    cli(
        "fw_flash_symbols",
        &[
            "-i",
            "cortexm/fw.elf",
            "-k",
            "load",
            "-s",
            "section",
            "-s",
            "symbol",
            "-m",
            "load",
            "-n",
            "5",
        ],
    );
}

#[test]
fn fw_default_metric() {
    // Without -m, percentages and order count every byte once.
    cli(
        "fw_default_metric",
        &["-i", "cortexm/fw.elf", "-s", "placement", "--bytes"],
    );
}

#[test]
fn stripped_preset_default() {
    // No DWARF: the compile units are skipped, and the symbols color.
    cli(
        "stripped_preset_default",
        &[
            "-i",
            "debugfile/buildid.elf",
            "-p",
            "default",
            "-n",
            "5",
            "--bytes",
            "--legend",
            "--stats",
        ],
    );
}

#[test]
fn fw_preset_default() {
    cli(
        "fw_preset_default",
        &[
            "-i",
            "cortexm/fw.elf",
            "-p",
            "default",
            "-n",
            "3",
            "--bytes",
            "--legend",
            "--stats",
        ],
    );
}

#[test]
fn fw_segments_stats() {
    cli(
        "fw_segments_stats",
        &[
            "-i",
            "cortexm/fw.elf",
            "--exclude",
            r"section=^\.debug",
            "-s",
            "segment",
            "-s",
            "category",
            "--stats",
        ],
    );
}

#[test]
fn fw_csv() {
    cli(
        "fw_csv",
        &[
            "-i",
            "cortexm/fw.elf",
            "-k",
            "memory",
            "-s",
            "section",
            "-s",
            "symbol:fallback=none",
            "--csv",
        ],
    );
}

#[test]
fn host_segments() {
    cli(
        "host_segments",
        &[
            "-i",
            "host/hello.elf",
            "-k",
            "memory",
            "-s",
            "segment",
            "-d",
            "1",
        ],
    );
}

#[test]
fn project_file() {
    cli(
        "project_file",
        &["project.bloui.toml", "-s", "symbol", "-d", "2", "-n", "3"],
    );
}

#[test]
fn fw_regions_free() {
    cli(
        "fw_regions_free",
        &[
            "-i",
            "cortexm/fw.elf",
            "-s",
            "memory-region",
            "--free",
            "-s",
            "object-file",
            "-d",
            "2",
        ],
    );
}

#[test]
fn fw_manual_regions() {
    cli(
        "fw_manual_regions",
        &[
            "-i",
            "cortexm/fw.elf",
            "--region",
            "BOOT:0x08000000:4K",
            "--region",
            "APP:0x08001000:60K",
            "-s",
            "memory-region",
            "--free",
            "-k",
            "memory",
            "--stats",
            "-d",
            "1",
        ],
    );
}

#[test]
fn errors() {
    cli("error_metric", &["-i", "cortexm/fw.elf", "-m", "flash"]);
    cli("error_no_input", &["-s", "section"]);
    cli("error_bad_stage", &["-i", "cortexm/fw.elf", "-s", "nope"]);
    cli(
        "error_free_without_input",
        &["--free", "-i", "cortexm/fw.elf"],
    );
    cli(
        "error_color_by",
        &["-i", "cortexm/fw.elf", "-s", "section", "--color-by", "1"],
    );
    cli(
        "error_change_without_base",
        &["-i", "cortexm/fw.elf", "--color-by", "change", "--legend"],
    );
}

#[test]
fn cxx_flash_symbols() {
    cli(
        "cxx_flash_symbols",
        &[
            "-i",
            "cxx/fw.elf",
            "-k",
            "load",
            "-s",
            "symbol",
            "-m",
            "load",
            "--bytes",
        ],
    );
}

#[test]
fn rust_regions_symbols() {
    cli(
        "rust_regions_symbols",
        &[
            "-i",
            "rust/fw.elf",
            "-s",
            "memory-region",
            "--free",
            "-s",
            "symbol",
            "-d",
            "2",
            "-n",
            "8",
        ],
    );
}

#[test]
fn cxx_symbol_paths() {
    cli(
        "cxx_symbol_paths",
        &[
            "-i",
            "cxx/fw.elf",
            "-k",
            "load",
            "-s",
            "symbol-path",
            "-m",
            "load",
            "--bytes",
        ],
    );
}

#[test]
fn cxx_rules() {
    // Nested dimension parameters and repeated keys in -s.
    cli(
        "cxx_rules",
        &[
            "-i",
            "cxx/fw.elf",
            "-k",
            "load",
            "-m",
            "load",
            "--bytes",
            "-s",
            "rules:dimension=symbol-path,dimension.depth=2,rules=^hw/uart=>drivers/uart,\
             rules=^hw/RingBuffer=>containers,rules=^(app)=>$1,unmatched=other",
            "--stats",
        ],
    );
}

#[test]
fn fw_rename_regions() {
    cli(
        "fw_rename_regions",
        &[
            "-i",
            "cortexm/fw.elf",
            "--free",
            "-s",
            "rules:dimension=memory-region,rules=^FLASH$=>flash,rules=^RAM$=>ram",
            "-d",
            "1",
        ],
    );
}

#[test]
fn rust_crates_top() {
    cli(
        "rust_crates_top",
        &[
            "-i",
            "rust/fw.elf",
            "-k",
            "load",
            "-m",
            "load",
            "-s",
            "symbol-path:depth=1",
            "-s",
            "symbol",
            "-n",
            "3",
            "--stats",
        ],
    );
}

#[test]
fn fw_compile_units() {
    cli(
        "fw_compile_units",
        &[
            "-i",
            "cortexm/fw.elf",
            "-s",
            "memory-region",
            "-s",
            "compile-unit",
            "-d",
            "2",
        ],
    );
}

#[test]
fn cxx_source_files() {
    cli(
        "cxx_source_files",
        &[
            "-i",
            "cxx/fw.elf",
            "-k",
            "load",
            "-m",
            "load",
            "-s",
            "source-file",
            "-s",
            "symbol",
            "--bytes",
        ],
    );
}

#[test]
fn fw_function_chain() {
    cli(
        "fw_function_chain",
        &[
            "-i",
            "cortexm/fw.elf",
            "-k",
            "load",
            "-m",
            "load",
            "-s",
            "function:inlines=chain",
            "--bytes",
        ],
    );
}

#[test]
fn diff_symbols() {
    cli(
        "diff_symbols",
        &[
            "-i",
            "diff/v2.elf",
            "--base",
            "diff/v1.elf",
            "-k",
            "load",
            "-m",
            "load",
            "-s",
            "symbol",
            "--bytes",
            "--order",
            "delta",
            "--changed",
            "--stats",
        ],
    );
}

#[test]
fn diff_csv() {
    cli(
        "diff_csv",
        &[
            "-i",
            "diff/v2.elf",
            "--base",
            "diff/v1.elf",
            "-s",
            "memory-region",
            "-s",
            "object-file",
            "--csv",
            "-d",
            "2",
        ],
    );
}

#[test]
fn diff_change_legend() {
    cli(
        "diff_change_legend",
        &[
            "-i",
            "diff/v2.elf",
            "--base",
            "diff/v1.elf",
            "-k",
            "load",
            "-m",
            "load",
            "-s",
            "section",
            "--color-by",
            "change",
            "--legend",
            "--bytes",
        ],
    );
}

#[test]
fn saved_projects_give_the_same_output() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join("saved.bloui.toml");
    let file = file.to_str().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_bloui-cli"))
            .args(args)
            .current_dir(root.join("tests/fixtures"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let saved = run(&[
        "-i",
        "diff/v2.elf",
        "--region",
        "FLASH:0x08000000:64K",
        "--free",
        "--base",
        "diff/v1.elf",
        "--map",
        "diff/v1.map",
        "--exclude",
        r"section=^\.debug",
        "-s",
        "section",
        "-m",
        "load",
        "--color-by",
        "object-file:archives=flat",
        "--legend",
        "--save",
        file,
    ]);
    assert_eq!(run(&[file, "-m", "load", "--legend"]), saved);
    let text = std::fs::read_to_string(file).unwrap();
    let last = text.rsplit("[[stage]]").next().unwrap();
    assert!(
        last.contains("object-file") && last.contains("color = true"),
        "{text}"
    );
    assert!(!last.contains("split"), "{text}");
}

#[test]
fn save_takes_a_bare_file_name() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("bare");
    std::fs::create_dir_all(&dir).unwrap();
    let fw = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cortexm/fw.elf");
    let out = Command::new(env!("CARGO_BIN_EXE_bloui-cli"))
        .arg("-i")
        .arg(fw)
        .args(["--save", "bare.bloui.toml"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(dir.join("bare.bloui.toml").is_file());
}
