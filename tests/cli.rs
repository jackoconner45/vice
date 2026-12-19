use std::path::PathBuf;
use std::process::{Command, Output};

fn vice(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vice"))
        .args(args)
        .output()
        .expect("run vice binary")
}

fn temp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vice-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn version_flag() {
    let out = vice(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "vice 0.1.0\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn usage_errors_exit_2() {
    for args in [vec![], vec!["nope"], vec!["run"], vec!["check", "a", "b"]] {
        let out = vice(&args);
        assert_eq!(out.status.code(), Some(2), "args={args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"));
    }
}

#[test]
fn missing_file_exits_2() {
    let out = vice(&["check", "/definitely/not/a/file.vc"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read"));
}

#[test]
fn check_is_silent_and_does_not_run_main() {
    let path = temp_file("check_ok.vc", r#"fn main() { print("must not run"); }"#);
    let out = vice(&["check", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
}

#[test]
fn check_type_error_exits_1_with_diag_on_stderr() {
    let path = temp_file("check_bad.vc", "fn main() { print(missing); }");
    let p = path.to_str().unwrap();

    let out = vice(&["check", p]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("error[E0201]"), "stderr={err}");

    let out = vice(&["--json", "check", p]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let err = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "stderr={err}");
    assert!(lines[0].starts_with('{') && lines[0].ends_with('}'));
    assert!(lines[0].contains("\"code\":\"E0201\""), "stderr={err}");
}

#[test]
fn json_diagnostics_leave_runtime_stdout_untouched() {
    let path = temp_file("run_err.vc", r#"fn main() { print("hello"); print(1 / 0); }"#);
    let p = path.to_str().unwrap();

    let out = vice(&["--json", "run", p]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "hello\n");
    let err = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "stderr={err}");
    assert!(lines[0].contains("\"code\":\"E0601\""), "stderr={err}");
}
