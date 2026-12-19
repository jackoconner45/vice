use vice::{run_source, Diag};

fn run(src: &str) -> Result<String, Diag> {
    let mut buf: Vec<u8> = Vec::new();
    run_source(src, &mut buf).map_err(|diags| diags.into_iter().next().unwrap())?;
    Ok(String::from_utf8(buf).unwrap())
}

#[test]
fn hello() {
    let src = r#"
        // comment
        fn main() {
            print("Hello, Vice!");
        }
    "#;
    assert_eq!(run(src).unwrap(), "Hello, Vice!\n");
}

#[test]
fn recursion_and_if() {
    let src = r#"
        fn fib(n: i64) -> i64 {
            if (n < 2) { return n; }
            return fib(n - 1) + fib(n - 2);
        }
        fn main() { print(fib(10)); }
    "#;
    assert_eq!(run(src).unwrap(), "55\n");
}

#[test]
fn while_loop_and_var() {
    let src = r#"
        fn main() {
            var i = 0;
            var sum = 0;
            while (i < 5) {
                sum = sum + i;
                i = i + 1;
            }
            print(sum);
        }
    "#;
    assert_eq!(run(src).unwrap(), "10\n");
}

#[test]
fn precedence_and_scalars() {
    let src = r#"
        fn main() {
            print(1 + 2 * 3);
            print(10 / 2 - 3);
            print(1.5 + 2.25);
            print(true && !false);
            print(-2 * 3);
            print("a" == "a");
        }
    "#;
    assert_eq!(run(src).unwrap(), "7\n2\n3.75\ntrue\n-6\ntrue\n");
}

#[test]
fn else_if_else() {
    let src = r#"
        fn main() {
            var x = 2;
            if (x == 1) { print("one"); } else if (x == 2) { print("two"); } else { print("other"); }
        }
    "#;
    assert_eq!(run(src).unwrap(), "two\n");
}

#[test]
fn rejects_assign_to_let() {
    let src = "fn main() { let x = 1; x = 2; }";
    assert_eq!(run(src).unwrap_err().code, "E0302");
}

#[test]
fn rejects_type_mismatch() {
    let src = "fn f(a: i64) {} fn main() { f(true); }";
    assert_eq!(run(src).unwrap_err().code, "E0204");

    let src = "fn main() { let x = 1; while (x) {} }";
    assert_eq!(run(src).unwrap_err().code, "E0305");

    let src = "fn main() { print(1 + true); }";
    assert_eq!(run(src).unwrap_err().code, "E0401");
}

#[test]
fn rejects_undefined_names() {
    let src = "fn main() { print(y); }";
    assert_eq!(run(src).unwrap_err().code, "E0201");

    let src = "fn main() { nope(); }";
    assert_eq!(run(src).unwrap_err().code, "E0202");
}

#[test]
fn rejects_missing_return() {
    let src = "fn f(b: bool) -> i64 { if (b) { return 1; } } fn main() { print(f(true)); }";
    assert_eq!(run(src).unwrap_err().code, "E0104");
}

#[test]
fn rejects_missing_main_and_syntax_errors() {
    let src = "fn f() {}";
    assert_eq!(run(src).unwrap_err().code, "E0102");

    let src = "fn main() { print(1) }";
    assert_eq!(run(src).unwrap_err().code, "E0010");
}

#[test]
fn runtime_division_by_zero() {
    let src = "fn main() { print(1 / 0); }";
    assert_eq!(run(src).unwrap_err().code, "E0601");
}
