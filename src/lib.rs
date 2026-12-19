pub mod ast;
mod checker;
mod interp;
mod lexer;
mod parser;

use std::fmt;
use std::io::Write;

#[derive(Clone, Debug)]
pub struct Diag {
    pub code: &'static str,
    pub msg: String,
    pub line: u32,
    pub col: u32,
}

impl Diag {
    pub fn new(code: &'static str, msg: impl Into<String>, line: u32, col: u32) -> Self {
        Diag { code, msg: msg.into(), line, col }
    }
}

impl fmt::Display for Diag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "error[{}]: {} (at line {}, col {})", self.code, self.msg, self.line, self.col)
    }
}

impl std::error::Error for Diag {}

pub fn run_source(src: &str, out: &mut dyn Write) -> Result<(), Diag> {
    let tokens = lexer::lex(src)?;
    let program = parser::parse(&tokens)?;
    checker::check(&program)?;
    interp::run(&program, out)
}
