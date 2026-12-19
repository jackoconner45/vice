pub mod ast;
mod checker;
mod interp;
mod lexer;
mod parser;

use std::fmt;
use std::io::Write;

/// Upper bound on diagnostics reported per phase/file.
pub const MAX_DIAGS: usize = 20;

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
pub struct Diag {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub notes: Vec<String>,
}

impl Diag {
    pub fn new(code: &'static str, message: impl Into<String>, line: u32, col: u32) -> Self {
        Diag {
            severity: Severity::Error,
            code,
            message: message.into(),
            line,
            col,
            end_line: line,
            end_col: col,
            notes: Vec::new(),
        }
    }

    pub fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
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
        out.push_str("]}");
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
        )
    }
}

impl std::error::Error for Diag {}

pub fn check_source(src: &str) -> Result<(), Vec<Diag>> {
    let tokens = lexer::lex(src)?;
    let program = parser::parse(&tokens)?;
    checker::check(&program)
}

pub fn run_source(src: &str, out: &mut dyn Write) -> Result<(), Vec<Diag>> {
    let tokens = lexer::lex(src)?;
    let program = parser::parse(&tokens)?;
    checker::check(&program)?;
    interp::run(&program, out).map_err(|d| vec![d])
}
