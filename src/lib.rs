pub mod ast;
mod backend;
mod checker;
pub mod format;
pub mod manifest;
mod ir;
mod lexer;
mod loader;
mod parser;

use std::fmt;
use std::io::Write;
use std::path::Path;

/// Upper bound on diagnostics reported per phase/file.
pub const MAX_DIAGS: usize = 20;

/// Half-open byte range into the source text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }
}

/// Maps byte offsets to 1-based line and character-column coordinates.
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(src: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        LineIndex { line_starts }
    }

    pub fn line_col(&self, src: &str, offset: usize) -> (u32, u32) {
        let offset = offset.min(src.len());
        let line = self.line_starts.partition_point(|&s| s <= offset).saturating_sub(1);
        let line_start = self.line_starts[line];
        let col = src[line_start..offset].chars().count() + 1;
        ((line + 1) as u32, col as u32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub message: String,
    pub primary: bool,
}

impl Label {
    pub fn new(span: Span, message: impl Into<String>, primary: bool) -> Self {
        Label {
            span,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
            message: message.into(),
            primary,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixIt {
    pub span: Span,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub replacement: String,
    pub message: String,
}

impl FixIt {
    pub fn new(span: Span, replacement: impl Into<String>, message: impl Into<String>) -> Self {
        FixIt {
            span,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
            replacement: replacement.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub notes: Vec<String>,
    pub labels: Vec<Label>,
    pub fixits: Vec<FixIt>,
}

impl Diag {
    /// Creates a diagnostic at a byte span. Line/col fields are filled in at
    /// the `check_source`/`run_source` boundary via `LineIndex`.
    pub fn new(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Diag {
            severity: Severity::Error,
            code,
            message: message.into(),
            span,
            line: 0,
            col: 0,
            end_line: 0,
            end_col: 0,
            notes: Vec::new(),
            labels: Vec::new(),
            fixits: Vec::new(),
        }
    }

    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        let mut d = Diag::new(code, message, span);
        d.severity = Severity::Warning;
        d
    }

    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }

    pub fn with_label(mut self, label: Label) -> Self {
        self.labels.push(label);
        self
    }

    pub fn with_fixit(mut self, fixit: FixIt) -> Self {
        self.fixits.push(fixit);
        self
    }

    pub fn is_warning(&self) -> bool {
        self.severity == Severity::Warning
    }

    /// Hand-written JSON serialization (no external dependencies).
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\"severity\":");
        json_string(&mut out, self.severity.as_str());
        out.push_str(",\"code\":");
        json_string(&mut out, self.code);
        out.push_str(",\"message\":");
        json_string(&mut out, &self.message);
        out.push_str(&format!(
            ",\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{},\"notes\":[",
            self.line, self.col, self.end_line, self.end_col
        ));
        for (i, note) in self.notes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            json_string(&mut out, note);
        }
        out.push(']');
        if !self.labels.is_empty() {
            out.push_str(",\"labels\":[");
            for (i, l) in self.labels.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(
                    "{{\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{},\"message\":",
                    l.line, l.col, l.end_line, l.end_col
                ));
                json_string(&mut out, &l.message);
                out.push_str(&format!(",\"primary\":{}}}", l.primary));
            }
            out.push(']');
        }
        if !self.fixits.is_empty() {
            out.push_str(",\"fixits\":[");
            for (i, f) in self.fixits.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&format!(
                    "{{\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{},\"replacement\":",
                    f.line, f.col, f.end_line, f.end_col
                ));
                json_string(&mut out, &f.replacement);
                out.push_str(",\"message\":");
                json_string(&mut out, &f.message);
                out.push('}');
            }
            out.push(']');
        }
        out.push('}');
        out
    }
}

fn json_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

impl fmt::Display for Diag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}[{}]: {} (at line {}, col {})",
            self.severity.as_str(),
            self.code,
            self.message,
            self.line,
            self.col
        )?;
        for l in &self.labels {
            write!(f, "\n  label: {} (at line {}, col {})", l.message, l.line, l.col)?;
        }
        for fx in &self.fixits {
            write!(
                f,
                "\n  fix-it: replace with `{}` ({}) at line {}, col {}",
                fx.replacement, fx.message, fx.line, fx.col
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Diag {}

fn resolve(diags: Vec<Diag>, src: &str) -> Vec<Diag> {
    let index = LineIndex::new(src);
    diags
        .into_iter()
        .map(|mut d| {
            let (line, col) = index.line_col(src, d.span.start);
            let (end_line, end_col) = index.line_col(src, d.span.end);
            d.line = line;
            d.col = col;
            d.end_line = end_line;
            d.end_col = end_col;
            for l in &mut d.labels {
                let (ll, lc) = index.line_col(src, l.span.start);
                let (lel, lec) = index.line_col(src, l.span.end);
                l.line = ll;
                l.col = lc;
                l.end_line = lel;
                l.end_col = lec;
            }
            for fx in &mut d.fixits {
                let (fl, fc) = index.line_col(src, fx.span.start);
                let (fel, fec) = index.line_col(src, fx.span.end);
                fx.line = fl;
                fx.col = fc;
                fx.end_line = fel;
                fx.end_col = fec;
            }
            d
        })
        .collect()
}

#[derive(Debug)]
pub enum BuildError {
    Diags(Vec<Diag>),
    Backend(String),
}

fn front_end_report(src: &str) -> Result<(ast::Program, Vec<Diag>), Vec<Diag>> {
    let tokens = lexer::lex(src).map_err(|d| resolve(d, src))?;
    let mut program = parser::parse(&tokens).map_err(|d| resolve(d, src))?;
    let warnings = checker::check_full(&mut program, true)
        .map_err(|d| resolve(d, src))?;
    Ok((program, resolve(warnings, src)))
}

fn front_end(src: &str) -> Result<ast::Program, Vec<Diag>> {
    front_end_report(src).map(|(p, _)| p)
}

pub fn check_source(src: &str) -> Result<(), Vec<Diag>> {
    front_end(src).map(|_| ())
}

pub fn check_source_report(src: &str) -> Result<Vec<Diag>, Vec<Diag>> {
    front_end_report(src).map(|(_, warnings)| warnings)
}

pub fn check_file_report_with(entry: &Path, require_main: bool) -> Result<Vec<Diag>, Vec<Diag>> {
    let proj = loader::load_project(entry)?;
    let mut program = proj.program;
    let warnings = checker::check_full(&mut program, require_main)
        .map_err(|d| proj.sources.resolve(d))?;
    Ok(proj.sources.resolve(warnings))
}

pub fn check_file_report(entry: &Path) -> Result<Vec<Diag>, Vec<Diag>> {
    check_file_report_with(entry, true)
}

pub fn check_file(entry: &Path) -> Result<(), Vec<Diag>> {
    check_file_report(entry).map(|_| ())
}

pub fn build_file(entry: &Path, output: &Path) -> Result<(), BuildError> {
    let proj = loader::load_project(entry).map_err(BuildError::Diags)?;
    let mut program = proj.program;
    checker::check(&mut program).map_err(|d| BuildError::Diags(proj.sources.resolve(d)))?;
    let ir = ir::lower(&program);
    let src = proj.sources.combined_source();
    backend::build(&ir, &src, output).map_err(BuildError::Backend)
}

fn collect_tests(program: &ast::Program) -> (Vec<(String, String)>, Vec<Diag>) {
    let mut tests = Vec::new();
    let mut diags = Vec::new();
    for item in &program.items {
        let ast::Item::Func(f) = item else { continue };
        let local = f.name.rsplit('$').next().unwrap_or(&f.name);
        if !local.starts_with("test_") {
            continue;
        }
        if !f.params.is_empty() || f.ret != ast::Ty::Unit {
            diags.push(Diag::new(
                "E0106",
                format!("test function `{}` must take no parameters and return `()`", local),
                f.span,
            ));
            continue;
        }
        let display = f.name.replace('$', "::");
        tests.push((f.name.clone(), display));
    }
    (tests, diags)
}

/// Compile and run all `fn test_*` functions in deterministic module/source order.
pub fn test_file(entry: &Path, json: bool) -> Result<i32, BuildError> {
    let proj = loader::load_project(entry).map_err(BuildError::Diags)?;
    let mut program = proj.program;
    checker::check_with(&mut program, false)
        .map_err(|d| BuildError::Diags(proj.sources.resolve(d)))?;
    let (tests, tdiags) = collect_tests(&program);
    if !tdiags.is_empty() {
        return Err(BuildError::Diags(proj.sources.resolve(tdiags)));
    }
    let ir = ir::lower_tests(&program, &tests);
    let exe = backend::temp_path("vice-test");
    backend::build(&ir, &proj.sources.combined_source(), &exe).map_err(BuildError::Backend)?;
    let mut cmd = std::process::Command::new(&exe);
    if json {
        cmd.env("VICE_JSON", "1");
    } else {
        cmd.env_remove("VICE_JSON");
    }
    let status = cmd.status();
    let _ = std::fs::remove_file(&exe);
    match status {
        Ok(s) => Ok(s.code().unwrap_or(1)),
        Err(e) => Err(BuildError::Backend(format!("run test executable: {e}"))),
    }
}

pub fn run_file(entry: &Path, out: &mut dyn Write) -> Result<(), Vec<Diag>> {
    let exe = backend::temp_path("vice");
    if let Err(e) = build_file(entry, &exe) {
        let _ = std::fs::remove_file(&exe);
        return Err(match e {
            BuildError::Diags(diags) => diags,
            BuildError::Backend(msg) => {
                vec![Diag::new("E0000", format!("backend error: {msg}"), Span::new(0, 0))]
            }
        });
    }
    let output = std::process::Command::new(&exe).env_remove("VICE_JSON").output();
    let _ = std::fs::remove_file(&exe);
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            return Err(vec![Diag::new(
                "E0000",
                format!("run compiled program: {e}"),
                Span::new(0, 0),
            )])
        }
    };
    if let Err(e) = out.write_all(&output.stdout) {
        return Err(vec![Diag::new(
            "E0602",
            format!("failed to write output: {e}"),
            Span::new(0, 0),
        )]);
    }
    if output.status.success() {
        Ok(())
    } else {
        Err(vec![parse_runtime_diag(&output.stderr)])
    }
}

pub fn run_file_native(entry: &Path, json: bool) -> Result<i32, BuildError> {
    run_file_native_args(entry, &[], json)
}

pub fn run_file_native_args(entry: &Path, args: &[String], json: bool) -> Result<i32, BuildError> {
    let exe = backend::temp_path("vice");
    if let Err(e) = build_file(entry, &exe) {
        let _ = std::fs::remove_file(&exe);
        return Err(e);
    }
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(args);
    if json {
        cmd.env("VICE_JSON", "1");
    } else {
        cmd.env_remove("VICE_JSON");
    }
    let status = cmd.status();
    let _ = std::fs::remove_file(&exe);
    match status {
        Ok(s) => Ok(s.code().unwrap_or(1)),
        Err(e) => Err(BuildError::Backend(format!("run compiled program: {e}"))),
    }
}

/// Compile a checked source file to a native executable at `output`.
pub fn build_source(src: &str, output: &Path) -> Result<(), BuildError> {
    let program = front_end(src).map_err(BuildError::Diags)?;
    let ir = ir::lower(&program);
    backend::build(&ir, src, output).map_err(BuildError::Backend)
}

/// Compile and run natively with inherited stdio; returns the process exit code.
pub fn run_native(src: &str, json: bool) -> Result<i32, BuildError> {
    let exe = backend::temp_path("vice");
    if let Err(e) = build_source(src, &exe) {
        let _ = std::fs::remove_file(&exe);
        return Err(e);
    }
    let mut cmd = std::process::Command::new(&exe);
    if json {
        cmd.env("VICE_JSON", "1");
    } else {
        cmd.env_remove("VICE_JSON");
    }
    let status = cmd.status();
    let _ = std::fs::remove_file(&exe);
    match status {
        Ok(s) => Ok(s.code().unwrap_or(1)),
        Err(e) => Err(BuildError::Backend(format!("run compiled program: {e}"))),
    }
}

pub fn run_source(src: &str, out: &mut dyn Write) -> Result<(), Vec<Diag>> {
    let exe = backend::temp_path("vice");
    if let Err(e) = build_source(src, &exe) {
        let _ = std::fs::remove_file(&exe);
        return Err(match e {
            BuildError::Diags(diags) => diags,
            BuildError::Backend(msg) => {
                vec![Diag::new("E0000", format!("backend error: {msg}"), Span::new(0, 0))]
            }
        });
    }
    let output = std::process::Command::new(&exe).env_remove("VICE_JSON").output();
    let _ = std::fs::remove_file(&exe);
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            return Err(vec![Diag::new(
                "E0000",
                format!("run compiled program: {e}"),
                Span::new(0, 0),
            )])
        }
    };
    if let Err(e) = out.write_all(&output.stdout) {
        return Err(vec![Diag::new(
            "E0602",
            format!("failed to write output: {e}"),
            Span::new(0, 0),
        )]);
    }
    if output.status.success() {
        Ok(())
    } else {
        Err(vec![parse_runtime_diag(&output.stderr)])
    }
}

fn parse_runtime_diag(stderr: &[u8]) -> Diag {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("error[E0601]: runtime error");
    let mut code: &'static str = "E0601";
    let mut rest = line.trim();
    if let Some(after) = rest.strip_prefix("error[") {
        if let Some(end) = after.find(']') {
            code = match &after[..end] {
                "E0601" => "E0601",
                "E0701" => "E0701",
                "E0702" => "E0702",
                "E0703" => "E0703",
                "E0704" => "E0704",
                _ => "E0601",
            };
            rest = after[end + 1..].trim_start();
            if let Some(r) = rest.strip_prefix(':') {
                rest = r.trim_start();
            }
        }
    }
    let mut msg = rest.to_string();
    let mut line_no = 0u32;
    let mut col_no = 0u32;
    if let Some(i) = rest.rfind(" (at line ") {
        let loc = &rest[i + 10..];
        if let Some(j) = loc.find(", col ") {
            if let (Ok(lv), Ok(cv)) = (
                loc[..j].parse::<u32>(),
                loc[j + 6..].trim_end_matches(')').parse::<u32>(),
            ) {
                line_no = lv;
                col_no = cv;
            }
        }
        msg = rest[..i].to_string();
    }
    let mut d = Diag::new(code, msg, Span::new(0, 0));
    d.line = line_no;
    d.col = col_no;
    d.end_line = line_no;
    d.end_col = col_no;
    d
}
