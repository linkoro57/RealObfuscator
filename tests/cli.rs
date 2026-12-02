use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn binary_source_files_are_lossless_and_invalid_code_preserves_existing_output() {
    let dir = temp_dir();
    let input = dir.join("binary.luau");
    let output = dir.join("binary.obf.luau");
    fs::write(&input, b"return '\xff\x80', [=[\xfe]=]").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args(["--mode", "hardened", "--seed", "42"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let original = fs::read(&output).unwrap();
    fs::write(&input, b"local \xff=1").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read(&output).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn layer_switches_report_applied_work_and_reject_scattering_without_vm() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(
        &input,
        "return 'a sufficiently long string to exercise source fragmentation'",
    )
    .unwrap();
    for enabled in [false, true] {
        let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--mode", "hardened", "--seed", "42", "--stats"])
            .args(if enabled {
                ["--split-strings", "--vm-scatter"]
            } else {
                ["--no-split-strings", "--no-vm-scatter"]
            })
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stats = String::from_utf8_lossy(&result.stdout);
        assert_eq!(
            stats.contains("split strings: 0; scattered VM tables: 0; scattered VM entries: 0"),
            !enabled
        );
    }
    let existing = fs::read(&output).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args(["--mode", "native", "--vm-scatter"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("requires VM mode"));
    assert_eq!(fs::read(&output).unwrap(), existing);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hardened_mode_exposes_coverage_and_preserves_output_on_native_string_fallback() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "return 'prototype-bound literal'").unwrap();
    let invoke = || {
        Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--mode", "hardened", "--seed", "42", "--stats"])
            .output()
            .unwrap()
    };
    let result = invoke();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout)
        .contains("VM bound strings: 1; unbound runtime string references: 0"));
    let existing = fs::read(&output).unwrap();
    fs::write(
        &input,
        "local n=1;receiver:send(`unbound native fragment {n}`)",
    )
    .unwrap();
    let result = invoke();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("outside prototype-bound"));
    assert_eq!(fs::read(&output).unwrap(), existing);
    fs::remove_dir_all(dir).unwrap();
}

fn temp_dir() -> std::path::PathBuf {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!(
        "realobfuscator-{}-{n}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&p).unwrap();
    p
}

#[test]
fn compatible_mode_binds_native_literals_without_claiming_full_vm_coverage() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(
        &input,
        "local function f()return getfenv(),'native fallback literal' end;print(f())",
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args(["--mode", "compatible", "--seed", "42", "--stats"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report = String::from_utf8_lossy(&result.stdout);
    assert!(report.contains("unbound runtime string references: 0"));
    assert!(report.contains("native fallback bound strings:"));
    assert!(report.contains("VM functions: 0"));
    assert!(report.contains("VM main chunks: 0"));
    assert!(String::from_utf8_lossy(&result.stderr).contains("remain native"));
    assert!(fs::metadata(output).unwrap().len() > 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn optimize_flag_is_explicit_reported_and_can_be_disabled() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "local n=2+3;if false then n+=17 end;return n").unwrap();
    let invoke = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--seed", "42", "--stats"])
            .args(options)
            .output()
            .unwrap()
    };
    let baseline = invoke(&[]);
    assert!(baseline.status.success());
    assert!(String::from_utf8_lossy(&baseline.stdout)
        .contains("source optimization: false; expressions simplified: 0"));
    let original = fs::read(&output).unwrap();
    let optimized = invoke(&["--optimize"]);
    assert!(optimized.status.success());
    assert!(String::from_utf8_lossy(&optimized.stdout)
        .contains("source optimization: true; expressions simplified: 1; branches removed: 1"));
    assert_ne!(fs::read(&output).unwrap(), original);
    let disabled = invoke(&["--optimize", "--no-optimize"]);
    assert!(disabled.status.success());
    assert_eq!(fs::read(&output).unwrap(), original);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn maximum_respects_native_dispatch_switches() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "print(1);print(2);print(3)").unwrap();
    for (flag, regions) in [("--no-cff", 0), ("--cff", 1)] {
        let run = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--mode", "maximum", "--vm-functions-only", "--stats", flag])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).contains(&format!("dispatch regions: {regions};"))
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_obfuscates_a_file_and_is_reproducible() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let a = dir.join("a.luau");
    let b = dir.join("b.luau");
    fs::write(&input, "local message='hello';return message,17").unwrap();
    for output in [&a, &b] {
        let status = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .args([
                input.to_str().unwrap(),
                "-o",
                output.to_str().unwrap(),
                "--mode",
                "native",
                "--seed",
                "42",
                "--quiet",
            ])
            .status()
            .unwrap();
        assert!(status.success());
    }
    assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
    assert!(fs::read_to_string(&a)
        .unwrap()
        .starts_with("--!nocheck\n--!nolint"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_rejects_an_input_output_collision() {
    let dir = temp_dir();
    let input = dir.join("input.lua");
    fs::write(&input, "return 1").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .args([input.to_str().unwrap(), "-o", input.to_str().unwrap()])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
    assert_eq!(fs::read_to_string(&input).unwrap(), "return 1");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_rejects_overlapping_directories_before_writing() {
    let dir = temp_dir();
    let input = dir.join("src");
    fs::create_dir_all(&input).unwrap();
    fs::write(input.join("main.luau"), "return 42").unwrap();
    for output in [
        input.join("build"),
        dir.clone(),
        input.join("missing/../build"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
            .arg(&input)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
    }
    assert_eq!(
        fs::read_to_string(input.join("main.luau")).unwrap(),
        "return 42"
    );
    assert!(!input.join("build").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_input_does_not_replace_an_existing_output() {
    let dir = temp_dir();
    let input = dir.join("bad.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "local =").unwrap();
    fs::write(&output, "keep this").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&output).unwrap(), "keep this");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn directory_builds_preserve_paths_and_report_applied_vm_work() {
    let dir = temp_dir();
    let input = dir.join("src");
    let output = dir.join("build");
    fs::create_dir_all(input.join("nested")).unwrap();
    fs::write(
        input.join("nested/module.LUAU"),
        "local x=1;x+=1;x*=2;print(x,'hello')",
    )
    .unwrap();
    fs::write(input.join("skip.obf.luau"), "invalid").unwrap();
    fs::write(input.join("notes.txt"), "invalid").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args(["--mode", "vm", "--vm-cached", "--stats", "--seed", "9"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(output.join("nested/module.LUAU").exists());
    assert!(!output.join("skip.obf.luau").exists());
    assert!(!output.join("notes.txt").exists());
    assert!(String::from_utf8_lossy(&result.stdout).contains("VM main chunks: 1"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vm_fallbacks_are_visible_without_stats_unless_quiet() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "local function f()return getfenv(1)end;return f").unwrap();
    for quiet in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_realobfuscator"));
        command
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--mode", "vm"]);
        if quiet {
            command.arg("--quiet");
        }
        let result = command.output().unwrap();
        assert!(result.status.success());
        assert!(output.is_file());
        let diagnostics = String::from_utf8_lossy(&result.stderr);
        if quiet {
            assert!(diagnostics.is_empty());
        } else {
            assert!(diagnostics.contains("main chunk remains native"));
            assert!(diagnostics.contains("1 functions remain native"));
            assert!(diagnostics.contains("--require-chunk-vm"));
            assert!(diagnostics.contains("--require-function-vm"));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn strict_function_vm_reports_coverage_and_preserves_output_on_fallback() {
    let dir = temp_dir();
    let input = dir.join("input.luau");
    let output = dir.join("output.luau");
    fs::write(&input, "local function f(x)return x*17+3 end;print(f(2))").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args([
            "--mode",
            "vm",
            "--require-function-vm",
            "--require-chunk-vm",
            "--stats",
            "--seed",
            "42",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("VM functions: 1"));
    let previous = fs::read(&output).unwrap();
    fs::write(&input, "local function f()return getfenv(1)end;return f").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_realobfuscator"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .args(["--mode", "vm", "--require-function-vm"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("environment or stack introspection"));
    assert_eq!(fs::read(&output).unwrap(), previous);
    fs::remove_dir_all(dir).unwrap();
}
