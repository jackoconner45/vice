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

#[test]
fn functions_with_mixed_types_and_native_calls() {
    let src = r#"
        fn add8(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64) -> i64 {
            return a + b + c + d + e + f + g + h;
        }
        fn half(x: f64) -> f64 { return x / 2.0; }
        fn echo(s: String) -> String { return s; }
        fn main() {
            print(add8(1, 2, 3, 4, 5, 6, 7, 8));
            print(half(7.5));
            print(echo("native"));
            print(7 % 3);
            print(-3.5);
            print(2.0 >= 2.0);
        }
    "#;
    assert_eq!(run(src).unwrap(), "36\n3.75\nnative\n1\n-3.5\ntrue\n");
}

#[test]
fn string_rc_paths() {
    let src = r#"
        fn id(s: String) -> String { return s; }
        fn greet(prefix: String) -> String { let out = prefix; return out; }
        fn main() {
            var a = "hello";
            let b = a;
            a = "world";
            print(a);
            print(b);
            print(id("passed"));
            print(a == "world");
            print(b != a);
            let c = "hello";
            print(b == c);
            print(greet("greet"));
            "unused literal";
        }
    "#;
    assert_eq!(
        run(src).unwrap(),
        "world\nhello\npassed\ntrue\ntrue\ntrue\ngreet\n"
    );
}

#[test]
fn string_rc_early_returns() {
    let src = r#"
        fn pick(flag: bool, s: String) -> String {
            let local = "local";
            if (flag) { return s; }
            print(local);
            return "other";
        }
        fn main() {
            print(pick(true, "yes"));
            print(pick(false, "no"));
        }
    "#;
    assert_eq!(run(src).unwrap(), "yes\nlocal\nother\n");
}

#[test]
fn string_rc_loop_allocations() {
    let src = r#"
        fn main() {
            var i = 0;
            var s = "";
            while (i < 50000) {
                s = "a";
                i = i + 1;
            }
            print(s);
        }
    "#;
    assert_eq!(run(src).unwrap(), "a\n");
}

#[test]
fn string_rc_branch_drops_and_repeated_reads() {
    let src = r#"
        fn id(s: String) -> String { return s; }
        fn maybe(flag: bool, s: String) {
            if (flag) { print(s); }
        }
        fn twice(s: String) {
            print(id(s));
            print(id(s));
        }
        fn main() {
            maybe(true, "shown");
            maybe(false, "hidden");
            twice("dup");
        }
    "#;
    assert_eq!(run(src).unwrap(), "shown\ndup\ndup\n");
}

#[test]
fn string_rc_loop_reassignment_and_early_return() {
    let src = r#"
        fn pick(flag: bool, s: String) -> String {
            var out = "init";
            if (flag) { out = s; return out; }
            out = "else";
            return out;
        }
        fn main() {
            var i = 0;
            var s = "a";
            while (i < 1000) {
                if (i % 2 == 0) { s = "even"; } else { s = s; }
                i = i + 1;
            }
            print(s);
            print(pick(true, "yes"));
            print(pick(false, "no"));
        }
    "#;
    assert_eq!(run(src).unwrap(), "even\nyes\nelse\n");
}

#[test]
fn string_rc_calls_with_duplicate_args() {
    let src = r#"
        fn both(a: String, b: String) -> String { return a; }
        fn reuse(s: String) -> String { return both(s, s); }
        fn main() {
            print(reuse("both"));
            print(both("a", "b"));
        }
    "#;
    assert_eq!(run(src).unwrap(), "both\na\n");
}

fn run_file_out(path: &std::path::Path) -> Result<String, Diag> {
    let mut buf: Vec<u8> = Vec::new();
    vice::run_file(path, &mut buf).map_err(|diags| diags.into_iter().next().unwrap())?;
    Ok(String::from_utf8(buf).unwrap())
}

#[test]
fn v02_golden_example_with_modules() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/v02_syntax.vc");
    assert_eq!(run_file_out(&path).unwrap(), "3:true\n6\nx\n");
}

#[test]
fn v02_structs_enums_and_match() {
    let src = r#"
        struct Point { x: i64, y: i64, }
        enum Shape { Circle(i64), Rect(i64, i64), Empty, }
        fn area(shape: Shape) -> i64 {
            var result = 0;
            match (shape) {
                Shape::Circle(r) => { result = 3 * r * r; }
                Shape::Rect(w, h) => { result = w * h; }
                Shape::Empty => { result = 0; }
            }
            return result;
        }
        fn main() {
            var p = Point { x: 1, y: 2, };
            let alias = p;
            p.y = 5;
            print(p.y);
            print(alias.y);
            print(area(Shape::Circle(2)));
            print(area(Shape::Rect(2, 3)));
            print(area(Shape::Empty));
        }
    "#;
    assert_eq!(run(src).unwrap(), "5\n2\n12\n6\n0\n");

    let bad = "fn main() { let b = true; match (b) { true => { print(1); } } }";
    assert_eq!(run(bad).unwrap_err().code, "E0307");
    let bad = "enum E { A, B } fn main() { let e = E::A; match (e) { E::A => { } _ => { } } }";
    assert_eq!(run(bad).unwrap(), "");
}

#[test]
fn v02_option_result_and_try() {
    let src = r#"
        fn parse_positive(s: String) -> Result<i64, String> {
            match (to_i64(s)) {
                Option::Some(n) => {
                    if (n > 0) { return Result::Ok(n); }
                    return Result::Err("not positive");
                }
                Option::None => { return Result::Err("not a number"); }
            }
        }
        fn double_positive(s: String) -> Result<i64, String> {
            let n = parse_positive(s)?;
            return Result::Ok(n * 2);
        }
        fn main() {
            var s = "ok";
            match (double_positive("21")) {
                Result::Ok(n) => { print(n); }
                Result::Err(e) => { print(e); }
            }
            match (double_positive("0")) {
                Result::Ok(n) => { print(n); }
                Result::Err(e) => { print(e); }
            }
            let none: Option<i64> = Option::None;
            match (none) {
                Option::Some(n) => { print(n); }
                Option::None => { print("none"); }
            }
            print(s);
        }
    "#;
    assert_eq!(run(src).unwrap(), "42\nnot positive\nnone\nok\n");

    let bad = "fn f() -> i64 { let x: Result<i64, String> = Result::Ok(1); return x?; } fn main() { print(f()); }";
    assert_eq!(run(bad).unwrap_err().code, "E0410");
    let bad = "fn f() -> Result<i64, i64> { let r: Result<i64, String> = Result::Ok(1); let x = r?; return Result::Ok(x); } fn main() { match (f()) { Result::Ok(_) => { } Result::Err(_) => { } } }";
    assert_eq!(run(bad).unwrap_err().code, "E0410");
}

#[test]
fn v02_collections_cow_and_checked_indexing() {
    let src = r#"
        fn main() {
            var a: Vec<i64> = Vec::new();
            push(a, 1);
            push(a, 2);
            let b = a;
            push(a, 3);
            print(len(a));
            print(len(b));
            print(a[0] + b[1]);
            var m: Map<String, i64> = Map::new();
            insert(m, "a", 1);
            insert(m, "b", 2);
            insert(m, "a", 9);
            print(len(m));
            print(contains_key(m, "a"));
            match (get(m, "b")) {
                Option::Some(v) => { print(v); }
                Option::None => { print(-1); }
            }
            let old = remove(m, "b");
            match (old) {
                Option::Some(v) => { print(v); }
                Option::None => { print(-1); }
            }
            print(len(m));
            var arr: [i64; 3] = [1, 2, 3];
            let arr_alias = arr;
            arr[1] = 20;
            print(arr[1]);
            print(arr_alias[1]);
            clear(a);
            print(len(a));
        }
    "#;
    assert_eq!(run(src).unwrap(), "3\n2\n3\n2\ntrue\n2\n2\n1\n20\n2\n0\n");

    let bad = "fn main() { let v: Vec<i64> = Vec::new(); print(v[0]); }";
    assert_eq!(run(bad).unwrap_err().code, "E0701");
    let bad = "fn main() { let m: Map<bool, i64> = Map::new(); }";
    assert_eq!(run(bad).unwrap_err().code, "E0111");
    let bad = "fn main() { let v: Vec<i64> = Vec::new(); push(v, 1); }";
    assert_eq!(run(bad).unwrap_err().code, "E0302");
}

#[test]
fn v02_strings_and_conversions() {
    let src = r#"
        fn main() {
            print("a" + "b" + "c");
            print("ab" < "b");
            print("ab" == "ab");
            print(len("héllo"));
            print(byte_at("abc", 1));
            print(from_byte(65));
            print(slice("abcdef", 1, 4));
            match (to_i64("123")) {
                Option::Some(v) => { print(v); }
                Option::None => { print("bad"); }
            }
            match (to_i64("x")) {
                Option::Some(v) => { print(v); }
                Option::None => { print("bad"); }
            }
            match (to_f64("1.25")) {
                Option::Some(v) => { print(v); }
                Option::None => { print("bad"); }
            }
            var v: Vec<String> = Vec::new();
            push(v, "a");
            push(v, "b");
            print(join(v, "-"));
            print(to_string(12) + ":" + to_string(true) + ":" + to_string(1.5));
            assert_eq(slice("abc", 0, 3), "abc", "slice");
            assert(1 < 2, "cmp");
        }
    "#;
    assert_eq!(
        run(src).unwrap(),
        "abc\ntrue\ntrue\n6\n98\nA\nbcd\n123\nbad\n1.25\na-b\n12:true:1.5\n"
    );
    let bad = "fn main() { print(slice(\"héllo\", 0, 2)); }";
    assert_eq!(run(bad).unwrap_err().code, "E0702");
    let bad = "fn main() { assert(false, \"nope\"); }";
    assert_eq!(run(bad).unwrap_err().code, "E0703");
}

#[test]
fn v02_file_io_stdlib() {
    let dir = std::env::temp_dir().join(format!("vice-io-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("data.txt");
    let p = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let src = format!(
        r#"
        fn main() {{
            match (write_file("{p}", "hello")) {{
                Result::Ok(u) => {{ }}
                Result::Err(e) => {{ print(e); }}
            }}
            match (read_file("{p}")) {{
                Result::Ok(s) => {{ print(s); }}
                Result::Err(e) => {{ print(e); }}
            }}
            match (remove_file("{p}")) {{
                Result::Ok(u) => {{ print("removed"); }}
                Result::Err(e) => {{ print(e); }}
            }}
        }}
        "#
    );
    assert_eq!(run(&src).unwrap(), "hello\nremoved\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v02_modules_imports_and_errors() {
    let dir = std::env::temp_dir().join(format!("vice-mod-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("util.vc"),
        r#"
        fn helper(x: i64) -> i64 { return x + 1; }
        struct Pair { first: String, second: i64, }
        fn clamp(x: i64, lo: i64, hi: i64) -> i64 {
            if (x < lo) { return lo; }
            if (x > hi) { return hi; }
            return helper(x);
        }
        "#,
    )
    .unwrap();
    let main = dir.join("main.vc");
    std::fs::write(
        &main,
        r#"
        use util::{clamp, Pair};
        fn main() {
            let p = Pair { first: "x", second: 1 };
            print(clamp(5, 0, 10));
            print(p.first);
        }
        "#,
    )
    .unwrap();
    assert_eq!(run_file_out(&main).unwrap(), "6\nx\n");

    std::fs::write(dir.join("a.vc"), "use b::bar;\nfn foo() { bar(); }\n").unwrap();
    std::fs::write(dir.join("b.vc"), "use a::foo;\nfn bar() {}\n").unwrap();
    let cyc = dir.join("cyc.vc");
    std::fs::write(&cyc, "use a::foo;\nfn main() { foo(); }\n").unwrap();
    assert_eq!(run_file_out(&cyc).unwrap_err().code, "E0121");

    let missing = dir.join("missing.vc");
    std::fs::write(&missing, "use nope::x;\nfn main() {}\n").unwrap();
    assert_eq!(run_file_out(&missing).unwrap_err().code, "E0120");
    let badname = dir.join("badname.vc");
    std::fs::write(&badname, "use util::{nope};\nfn main() {}\n").unwrap();
    assert_eq!(run_file_out(&badname).unwrap_err().code, "E0123");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v03_owned_aggregate_cow_and_early_returns() {
    let src = r#"
        struct Node { label: String, items: Vec<i64>, meta: Map<String, i64>, }
        enum Choice { One(String), Many(Vec<i64>), None, }
        fn pick(flag: bool, n: Node, c: Choice) -> String {
            let before = n;
            if (flag) {
                var copy = n;
                var items = copy.items;
                push(items, 99);
                copy.items = items;
                return copy.label + ":" + to_string(len(copy.items)) + ":" + to_string(len(before.items));
            }
            match (c) {
                Choice::One(s) => { return s; }
                Choice::Many(vs) => { return to_string(len(vs)); }
                Choice::None => { return "none"; }
            }
        }
        fn main() {
            var items: Vec<i64> = Vec::new();
            push(items, 1);
            var meta: Map<String, i64> = Map::new();
            insert(meta, "k", 1);
            let n = Node { label: "n", items: items, meta: meta };
            let alias = n;
            insert(meta, "k", 2);
            print(len(meta));
            print(get(alias.meta, "k") == Option::Some(1));
            print(pick(true, n, Choice::None));
            print(pick(false, n, Choice::One("one")));
            match (Choice::Many(items)) {
                Choice::Many(vs) => { print(len(vs)); }
                Choice::One(s) => { print(s); }
                Choice::None => { print("none"); }
            }
            var loop_items: Vec<String> = Vec::new();
            var i = 0;
            while (i < 5) {
                let shared = loop_items;
                push(loop_items, to_string(i));
                if (i == 2) { print(len(shared)); }
                i = i + 1;
            }
            print(len(loop_items));
            assert_eq(join(loop_items, ","), "0,1,2,3,4", "loop");
        }
    "#;
    assert_eq!(run(src).unwrap(), "1\ntrue\nn:2:1\none\n1\n2\n5\n");
}

#[test]
fn v03_run_process_captures_streams_and_errors() {
    let src = r#"
        fn main() {
            var a: Vec<String> = Vec::new();
            push(a, "-c");
            push(a, "echo out; echo err >&2; exit 3");
            match (run_process("/bin/sh", a)) {
                Result::Ok(r) => {
                    print(r.code);
                    print(r.stdout);
                    print(r.stderr);
                }
                Result::Err(e) => { print(e); }
            }
            match (run_process("/definitely/not/a/program", Vec::new())) {
                Result::Ok(r) => { print(-r.code); }
                Result::Err(e) => { print(e); }
            }
        }
    "#;
    assert_eq!(run(src).unwrap(), "3\nout\n\nerr\n\nprocess failed\n");
}


#[test]
fn v04_generics_monomorphization_and_expected_inference() {
    let src = r#"
        struct Box<T> { value: T, }
        enum Maybe<T> { Some(T), None, }
        fn id<T>(x: T) -> T { return x; }
        fn getv<T>(v: Vec<T>) -> Option<T> { return get(v, 0); }
        fn make_box<T>(x: T) -> Box<T> { return Box { value: x }; }
        fn unbox<T>(b: Box<T>) -> T { return b.value; }
        fn count<T>(x: T, n: i64) -> i64 {
            if (n == 0) { return 0; }
            return 1 + count(x, n - 1);
        }
        fn main() {
            print(id(42));
            print(id("hi"));
            var v: Vec<i64> = Vec::new();
            push(v, 7);
            match (getv(v)) {
                Option::Some(x) => { print(x); }
                Option::None => { print(-1); }
            }
            let b: Box<i64> = make_box(5);
            print(unbox(b));
            let m: Maybe<i64> = Maybe::Some(9);
            match (m) {
                Maybe::Some(x) => { print(x); }
                Maybe::None => { print(-1); }
            }
            let inferred = Box { value: 3 };
            print(inferred.value);
            let m2 = Maybe::Some(8);
            match (m2) {
                Maybe::Some(x) => { print(x); }
                Maybe::None => { print(-1); }
            }
            let n: Maybe<String> = Maybe::None;
            match (n) {
                Maybe::Some(s) => { print(s); }
                Maybe::None => { print("none"); }
            }
            print(count(true, 4));
        }
    "#;
    assert_eq!(run(src).unwrap(), "42\nhi\n7\n5\n9\n3\n8\nnone\n4\n");

    // Unused generic definitions, dead concrete functions, and their invalid
    // instantiations are not checked, lowered, or emitted (reachable roots only).
    let src = r#"
        fn unused<T>(x: T) -> T { return x + 1; }
        fn bad<T>(x: T) -> i64 { return x; }
        fn dead() -> i64 { return bad("x"); }
        fn main() { print(1); }
    "#;
    assert_eq!(run(src).unwrap(), "1\n");
}

#[test]
fn v04_traits_impls_and_bounds() {
    let src = r#"
        trait Show { fn show(x: Self) -> String; }
        impl Show for i64 { fn show(x: i64) -> String { return to_string(x); } }
        impl Show for String { fn show(x: String) -> String { return "str:" + x; } }
        fn render<T: Show>(x: T) -> String { return Show::show(x); }
        fn main() {
            print(Show::show(5));
            print(Show::show("hi"));
            print(render(9));
            print(render("yo"));
        }
    "#;
    assert_eq!(run(src).unwrap(), "5\nstr:hi\n9\nstr:yo\n");

    let bad = r#"
        trait Show { fn show(x: Self) -> String; }
        impl Show for i64 { fn show(x: i64) -> String { return to_string(x); } }
        fn render<T: Show>(x: T) -> String { return Show::show(x); }
        fn main() { print(render("nope")); }
    "#;
    assert_eq!(run(bad).unwrap_err().code, "E0902");

    let bad = "trait T { fn m(x: Self) -> i64; } fn main() { print(T::m(1)); }";
    assert_eq!(run(bad).unwrap_err().code, "E0907");

    let bad = "trait T { fn m(x: Self) -> i64; } impl T for i64 { } fn main() {}";
    assert_eq!(run(bad).unwrap_err().code, "E0905");

    let bad = "trait T { fn m(x: Self) -> i64; } impl T for i64 { fn m(x: i64) -> String { return \"x\"; } } fn main() {}";
    assert_eq!(run(bad).unwrap_err().code, "E0906");

    let bad = "trait T { fn m(x: Self) -> i64; } impl T for i64 { fn m(x: i64) -> i64 { return 1; } } impl T for i64 { fn m(x: i64) -> i64 { return 2; } } fn main() {}";
    assert_eq!(run(bad).unwrap_err().code, "E0903");

    let bad = "fn main() { let x = 1; }";
    assert_eq!(run(bad).unwrap(), "");
}

#[test]
fn v04_closures_capture_calls_and_generic_fn_values() {
    let src = r#"
        fn apply(cb: fn (i64) -> i64, x: i64) -> i64 { return cb(x); }
        fn apply_g<T>(f: fn (T) -> T, x: T) -> T { return f(x); }
        fn main() {
            let x = 10;
            let add = fn (y: i64) -> i64 { return x + y; };
            print(add(5));
            print(add(7));
            let s = "hi";
            let greet = fn (name: String) -> String { return s + ":" + name; };
            print(greet("bob"));
            let mk = fn (n: i64) -> fn (i64) -> i64 {
                return fn (m: i64) -> i64 { return n + m; };
            };
            let f = mk(3);
            print(f(4));
            print(apply(add, 2));
            print(apply_g(add, 3));
            var captured: Vec<i64> = Vec::new();
            push(captured, 1);
            let lenv = fn () -> i64 { return len(captured); };
            push(captured, 2);
            print(lenv());
            print(len(captured));
        }
    "#;
    assert_eq!(run(src).unwrap(), "15\n17\nhi:bob\n7\n12\n13\n1\n2\n");

    let bad = "fn main() { var x = 1; let f = fn () -> i64 { x = 2; return x; }; }";
    assert_eq!(run(bad).unwrap_err().code, "E0302");
    let bad = "fn main() { let f = fn () -> i64 { return 1; }; let g = fn () -> i64 { return 1; }; print(f == g); }";
    assert_eq!(run(bad).unwrap_err().code, "E0409");
}

#[test]
fn v04_diagnostics_warnings_labels_and_fixits() {
    let warning = vice::check_source_report("fn main() { return; print(1); }").unwrap();
    assert_eq!(warning.len(), 1);
    assert!(warning[0].is_warning());
    assert_eq!(warning[0].code, "E0313");

    let errs = vice::check_source_report("fn main() { print(1) }").unwrap_err();
    assert_eq!(errs[0].code, "E0010");
    assert!(!errs[0].fixits.is_empty());
    let json = errs[0].to_json();
    assert!(json.contains("\"fixits\""), "json={json}");
    assert!(json.contains("\"col\":22"), "json={json}");

    let errs = vice::check_source_report("fn main() {} fn main() {}").unwrap_err();
    assert_eq!(errs[0].code, "E0101");
    assert!(!errs[0].labels.is_empty());
    let json = errs[0].to_json();
    assert!(json.contains("\"labels\""), "json={json}");
}

#[test]
fn v06_pool_reuse_tagless_enums_and_borrowed_builtins() {
    let src = r#"
        struct S { o: Option<String>, n: i64, }
        enum Tree { Leaf, Node(i64, Tree, Tree), }
        fn sum(t: Tree) -> i64 {
            match (t) {
                Tree::Leaf => { return 0; }
                Tree::Node(v, l, r) => { return v + sum(l) + sum(r); }
            }
        }
        fn main() {
            var i = 0;
            var total = 0;
            while (i < 5000) {
                let s = to_string(i);
                let o: Option<String> = Option::Some(s);
                match (o) {
                    Option::Some(v) => { total = total + len(v); }
                    Option::None => { total = total + 1; }
                }
                let none: Option<i64> = Option::None;
                match (none) { Option::Some(x) => { total = total + x; } Option::None => { total = total + 0; } }
                let t = Tree::Node(i, Tree::Leaf, Tree::Node(1, Tree::Leaf, Tree::Leaf));
                total = total + sum(t);
                i = i + 1;
            }
            print(total);
            var a = S { o: Option::Some("hello"), n: 1 };
            let alias = a;
            a.n = 2;
            var ov = Option::Some("world");
            a.o = ov;
            match (alias.o) {
                Option::Some(v) => { print(v); }
                Option::None => { print("none"); }
            }
            print(alias.n);
            print(a.n);
            var long = "";
            var j = 0;
            while (j < 40) { long = long + "abcdefgh"; j = j + 1; }
            print(len(long));
            print(long == long);
        }
    "#;
    // Per iteration: len(to_string(i)) + (i + 0 + (1 + 0 + 0)).
    let expected_total = 5000 * 5001 / 2 + (10 + 90 * 2 + 900 * 3 + 4000 * 4);
    assert_eq!(
        run(src).unwrap(),
        format!("{}\nhello\n1\n2\n320\ntrue\n", expected_total)
    );
}
