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
    assert_eq!(String::from_utf8_lossy(&out.stdout), "vice 0.6.0\n");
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

#[test]
fn run_prints_output() {
    let path = temp_file("run_ok.vc", r#"fn main() { print("ran"); }"#);
    let out = vice(&["run", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
    assert!(out.stderr.is_empty());
}

#[test]
fn build_produces_working_native_executable() {
    let dir = std::env::temp_dir().join(format!("vice-build-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.vc");
    let bin = dir.join("prog");
    std::fs::write(&src, r#"fn main() { print("built"); }"#).unwrap();
    let out = vice(&["build", src.to_str().unwrap(), "-o", bin.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&bin).output().expect("run built binary");
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout), "built\n");
    let _ = std::fs::remove_dir_all(&dir);
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vice-{}-{}", name, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn fmt_is_idempotent_and_preserves_comments() {
    let dir = temp_dir("fmt");
    let path = dir.join("f.vc");
    let src = "// hello\nfn main(){let x:Vec<i64>=Vec::new();if(x==x){print(1);}else{print(2);}/* c */}\n";
    std::fs::write(&path, src).unwrap();
    let p = path.to_str().unwrap();
    let out = vice(&["fmt", p]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let once = std::fs::read_to_string(&path).unwrap();
    assert!(once.contains("// hello"));
    assert!(once.contains("/* c */"));
    let out = vice(&["fmt", p]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), once);
    let out = vice(&["fmt", "--check", p]);
    assert_eq!(out.status.code(), Some(0));
    std::fs::write(&path, src).unwrap();
    let out = vice(&["fmt", "--check", p]);
    assert_eq!(out.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_runner_discovers_tests_in_order() {
    let dir = temp_dir("testrun");
    let path = dir.join("tests.vc");
    std::fs::write(
        &path,
        r#"
        fn test_first() { assert_eq(1 + 1, 2, "one"); }
        fn test_second() { assert(true, "two"); }
        fn main() { print("MAIN MUST NOT RUN"); }
        "#,
    )
    .unwrap();
    let out = vice(&["test", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "ok test_first\nok test_second\n2 tests passed\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_runner_failure_and_signature_errors() {
    let dir = temp_dir("testfail");
    let path = dir.join("bad.vc");
    std::fs::write(&path, "fn test_bad() { assert(false, \"boom\"); }\n").unwrap();
    let out = vice(&["test", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("E0703"), "stderr={err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");

    let path2 = dir.join("sig.vc");
    std::fs::write(&path2, "fn test_bad(x: i64) {}\n").unwrap();
    let out = vice(&["test", path2.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("E0106"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reachable_roots_skip_dead_functions_and_main_under_test() {
    let dir = temp_dir("reach");
    let path = dir.join("dead.vc");
    std::fs::write(
        &path,
        r#"
        fn id<T>(x: T) -> T { return x; }
        fn dead() -> String { return id("x"); }
        fn main() { print(1); }
        "#,
    )
    .unwrap();
    let bin = dir.join("dead_bin");
    let out = vice(&["build", path.to_str().unwrap(), "-o", bin.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let nm = std::process::Command::new("nm").arg(&bin).output().unwrap();
    let syms = String::from_utf8_lossy(&nm.stdout);
    assert!(!syms.contains("vfn_dead"), "dead function emitted");
    assert!(!syms.contains("vfn_id"), "dead generic instantiation emitted");

    let test_path = dir.join("t.vc");
    std::fs::write(
        &test_path,
        r#"
        fn id<T>(x: T) -> T { return x; }
        fn main() { let x: i64 = id("x"); }
        fn test_ok() { assert(true, "ok"); }
        "#,
    )
    .unwrap();
    let out = vice(&["test", test_path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ok test_ok\n1 tests passed\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_passes_program_args_env_and_exit_code() {
    let dir = temp_dir("runargs");
    let path = dir.join("args.vc");
    std::fs::write(
        &path,
        r#"
        fn main() {
            let a = args();
            print(len(a));
            print(a[1]);
            match (get_env("VICE_TEST_VAR")) {
                Option::Some(v) => { print(v); }
                Option::None => { print("none"); }
            }
            exit(5);
        }
        "#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vice"))
        .args(["run", path.to_str().unwrap(), "hello"])
        .env("VICE_TEST_VAR", "world")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5), "stderr={}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2\nhello\nworld\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manifest_project_build_run_check_test() {
    let dir = temp_dir("manifest");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("vice.toml"),
        "name = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/util.vc"),
        "fn twice(x: i64) -> i64 { return x * 2; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.vc"),
        "use util::twice;\nfn test_demo() { assert_eq(twice(2), 4, \"twice\"); }\nfn main() { print(twice(21)); }\n",
    )
    .unwrap();
    let bin = dir.join("demo");
    let out = Command::new(env!("CARGO_BIN_EXE_vice"))
        .current_dir(&dir)
        .args(["build"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&bin).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), "42\n");
    let out = Command::new(env!("CARGO_BIN_EXE_vice"))
        .current_dir(&dir)
        .args(["run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
    let out = Command::new(env!("CARGO_BIN_EXE_vice"))
        .current_dir(&dir)
        .args(["check"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let out = Command::new(env!("CARGO_BIN_EXE_vice"))
        .current_dir(&dir)
        .args(["test"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "ok test_demo\n1 tests passed\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_warnings_labels_and_fixits() {
    let dir = temp_dir("diagx");
    let warn = dir.join("w.vc");
    std::fs::write(&warn, "fn main() { return; print(1); }\n").unwrap();
    let out = vice(&["--json", "check", warn.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("\"severity\":\"warning\""), "stderr={err}");
    assert!(err.contains("\"code\":\"E0313\""), "stderr={err}");

    let fix = dir.join("fix.vc");
    std::fs::write(&fix, "fn main() { print(1) }\n").unwrap();
    let out = vice(&["--json", "check", fix.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("\"fixits\""), "stderr={err}");
    assert!(err.contains("\"line\":1,\"col\":22"), "stderr={err}");

    let dup = dir.join("dup.vc");
    std::fs::write(&dup, "fn main() {}\nfn main() {}\n").unwrap();
    let out = vice(&["--json", "check", dup.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("\"labels\""), "stderr={err}");
    let _ = std::fs::remove_dir_all(&dir);
}
