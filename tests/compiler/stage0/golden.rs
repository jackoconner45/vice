use std::fs;
use std::path::{Path, PathBuf};

use vice::{check_source, run_source};

fn dir(sub: &str) -> PathBuf {
    let path = match sub {
        "pass" => "tests/language/pass",
        "errors" => "tests/diagnostics/errors",
        "check_ok" => "tests/runtime/check_ok",
        _ => panic!("unknown golden category {sub}"),
    };
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn cases(sub: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir(sub))
        .unwrap_or_else(|e| panic!("read {sub}: {e}"))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "vc"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no golden cases in tests/compiler/{sub}");
    files
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn golden_pass_cases() {
    for vc in cases("pass") {
        let src = read(&vc);
        let expected = read(&vc.with_extension("stdout"));
        let mut out = Vec::new();
        run_source(&src, &mut out).unwrap_or_else(|d| panic!("{}: {d:?}", vc.display()));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            expected,
            "stdout mismatch for {}",
            vc.display()
        );
    }
}

#[test]
fn golden_error_cases() {
    for vc in cases("errors") {
        let src = read(&vc);
        let expected: Vec<String> = read(&vc.with_extension("codes"))
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        let diags = check_source(&src).expect_err(&format!("{} should fail", vc.display()));
        let codes: Vec<String> = diags.iter().map(|d| d.code.to_string()).collect();
        assert_eq!(codes, expected, "codes mismatch for {}", vc.display());

        let json_path = vc.with_extension("json");
        if json_path.exists() {
            let actual = diags.iter().map(|d| d.to_json()).collect::<Vec<_>>().join("\n");
            assert_eq!(
                actual.trim_end(),
                read(&json_path).trim_end(),
                "json mismatch for {}",
                vc.display()
            );
        }
    }
}

#[test]
fn golden_check_does_not_execute_main() {
    for vc in cases("check_ok") {
        let src = read(&vc);
        check_source(&src).unwrap_or_else(|d| panic!("{} should check: {d:?}", vc.display()));
        // These fixtures trap at runtime, so a passing check proves main was not run.
        let mut out = Vec::new();
        assert!(
            run_source(&src, &mut out).is_err(),
            "{} should fail at runtime",
            vc.display()
        );
    }
}
