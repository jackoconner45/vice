use crate::ast::*;
use crate::lexer::{Tok, Token};
use crate::{Diag, MAX_DIAGS};

enum Sync {
    Stmt,
    BlockEnd,
    Fn,
    Eof,
}

pub fn parse(toks: &[Token]) -> Result<Program, Vec<Diag>> {
    let mut p = Parser { toks, pos: 0, diags: Vec::new() };
    let mut funcs = Vec::new();
    while !p.at(&Tok::Eof) && p.diags.len() < MAX_DIAGS {
        if p.at(&Tok::Semi) {
            p.bump();
            continue;
        }
        let start = p.pos;
        match p.fn_decl() {
            Ok(f) => funcs.push(f),
            Err(d) => {
                p.push(d);
                p.sync_top();
                if p.pos == start {
                    p.bump();
                }
            }
        }
    }
    if p.diags.is_empty() {
        Ok(Program { funcs })
    } else {
        Err(p.diags)
    }
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    diags: Vec<Diag>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.toks[self.pos]
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        self.pos += 1;
        t
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek().tok == *t
    }

    fn push(&mut self, d: Diag) {
        if self.diags.len() < MAX_DIAGS {
            self.diags.push(d);
        }
    }

    fn err(&self, msg: impl Into<String>) -> Diag {
        let t = self.peek();
        Diag::new("E0010", msg, t.line, t.col)
    }

    fn expect(&mut self, t: Tok, what: &str) -> Result<Token, Diag> {
        if self.at(&t) {
            Ok(self.bump())
        } else {
            Err(self.err(format!("expected {what}, found {}", self.peek().tok.describe())))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<(String, u32, u32), Diag> {
        if let Tok::Ident(_) = self.peek().tok {
            let t = self.bump();
            if let Tok::Ident(name) = t.tok {
                return Ok((name, t.line, t.col));
            }
            unreachable!();
        }
        Err(self.err(format!("expected {what}, found {}", self.peek().tok.describe())))
    }

    fn fn_decl(&mut self) -> Result<Func, Diag> {
        let kw = self.expect(Tok::Fn, "`fn`")?;
        let (name, _, _) = self.expect_ident("function name")?;
        self.expect(Tok::LParen, "`(` after function name")?;
        let mut params: Vec<(String, Ty)> = Vec::new();
        if !self.at(&Tok::RParen) {
            loop {
                let (pname, pl, pc) = self.expect_ident("parameter name")?;
                self.expect(Tok::Colon, "`:` after parameter name")?;
                let ty = self.parse_type()?;
                if params.iter().any(|(n, _)| *n == pname) {
                    return Err(Diag::new("E0110", format!("duplicate parameter `{pname}`"), pl, pc));
                }
                params.push((pname, ty));
                if self.at(&Tok::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        self.expect(Tok::RParen, "`)` after parameters")?;
        let ret = if self.at(&Tok::Arrow) {
            self.bump();
            self.parse_type()?
        } else {
            Ty::Unit
        };
        let body = self.parse_block()?;
        Ok(Func { name, params, ret, body, line: kw.line, col: kw.col })
    }

    fn parse_type(&mut self) -> Result<Ty, Diag> {
        if self.at(&Tok::LParen) {
            self.bump();
            self.expect(Tok::RParen, "`)`")?;
            return Ok(Ty::Unit);
        }
        if let Tok::Ident(name) = &self.peek().tok {
            let ty = match name.as_str() {
                "i64" => Ty::I64,
                "f64" => Ty::F64,
                "bool" => Ty::Bool,
                "String" => Ty::String,
                other => {
                    let t = self.peek();
                    return Err(Diag::new("E0111", format!("unknown type `{other}`"), t.line, t.col));
                }
            };
            self.bump();
            return Ok(ty);
        }
        Err(self.err(format!("expected a type, found {}", self.peek().tok.describe())))
    }

    fn parse_block(&mut self) -> Result<Block, Diag> {
        self.expect(Tok::LBrace, "`{`")?;
        let mut stmts = Vec::new();
        loop {
            if self.at(&Tok::RBrace) {
                self.bump();
                break;
            }
            if self.at(&Tok::Eof) {
                let d = self.err("unexpected end of file inside block, expected `}`");
                self.push(d);
                break;
            }
            if self.at(&Tok::Fn) {
                let d = self.err("expected `}` before `fn`");
                self.push(d);
                break;
            }
            if self.diags.len() >= MAX_DIAGS {
                break;
            }
            let start = self.pos;
            match self.stmt() {
                Ok(s) => stmts.push(s),
                Err(d) => {
                    self.push(d);
                    match self.sync_stmt(start) {
                        Sync::Eof | Sync::Fn => break,
                        Sync::Stmt | Sync::BlockEnd => {}
                    }
                }
            }
        }
        Ok(Block { stmts })
    }

    fn sync_stmt(&mut self, start: usize) -> Sync {
        if self.pos == start {
            self.bump();
        }
        loop {
            match self.peek().tok {
                Tok::Semi => {
                    self.bump();
                    return Sync::Stmt;
                }
                Tok::RBrace => return Sync::BlockEnd,
                Tok::Fn => return Sync::Fn,
                Tok::Eof => return Sync::Eof,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn sync_top(&mut self) {
        while !self.at(&Tok::Eof) && !self.at(&Tok::Fn) {
            self.bump();
        }
    }

    fn stmt(&mut self) -> Result<Stmt, Diag> {
        match &self.peek().tok {
            Tok::Let | Tok::Var => {
                let mutable = matches!(self.peek().tok, Tok::Var);
                self.bump();
                let (name, nl, nc) = self.expect_ident("variable name")?;
                self.expect(Tok::Assign, "`=` after variable name")?;
                let init = self.expr()?;
                self.expect(Tok::Semi, "`;` after statement")?;
                Ok(Stmt::Let { name, mutable, init, line: nl, col: nc })
            }
            Tok::If => {
                let kw = self.bump();
                self.expect(Tok::LParen, "`(` after `if`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)` after condition")?;
                let then = self.parse_block()?;
                let els = self.else_branch()?;
                Ok(Stmt::If { cond, then, els, line: kw.line, col: kw.col })
            }
            Tok::While => {
                let kw = self.bump();
                self.expect(Tok::LParen, "`(` after `while`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)` after condition")?;
                let body = self.parse_block()?;
                Ok(Stmt::While { cond, body, line: kw.line, col: kw.col })
            }
            Tok::Return => {
                let kw = self.bump();
                let value = if self.at(&Tok::Semi) { None } else { Some(self.expr()?) };
                self.expect(Tok::Semi, "`;` after `return`")?;
                Ok(Stmt::Return { value, line: kw.line, col: kw.col })
            }
            Tok::Ident(_) if self.toks.get(self.pos + 1).map_or(false, |t| t.tok == Tok::Assign) => {
                let t = self.bump();
                let Tok::Ident(name) = t.tok else { unreachable!() };
                self.bump();
                let value = self.expr()?;
                self.expect(Tok::Semi, "`;` after statement")?;
                Ok(Stmt::Assign { name, value, line: t.line, col: t.col })
            }
            _ => {
                let e = self.expr()?;
                self.expect(Tok::Semi, "`;` after expression")?;
                Ok(Stmt::Expr(e))
            }
        }
    }

    fn else_branch(&mut self) -> Result<Option<Block>, Diag> {
        if !self.at(&Tok::Else) {
            return Ok(None);
        }
        self.bump();
        if self.at(&Tok::If) {
            let nested = self.stmt()?;
            Ok(Some(Block { stmts: vec![nested] }))
        } else {
            Ok(Some(self.parse_block()?))
        }
    }

    fn expr(&mut self) -> Result<Expr, Diag> {
        self.bin_expr(1)
    }

    fn bin_expr(&mut self, min_prec: u8) -> Result<Expr, Diag> {
        let mut lhs = self.unary()?;
        loop {
            let Some((op, prec)) = bin_op(&self.peek().tok) else { break };
            if prec < min_prec {
                break;
            }
            let t = self.bump();
            let rhs = self.bin_expr(prec + 1)?;
            lhs = Expr {
                kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)),
                line: t.line,
                col: t.col,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, Diag> {
        match self.peek().tok {
            Tok::Minus => {
                let t = self.bump();
                let inner = self.unary()?;
                Ok(Expr { kind: ExprKind::Unary(UnOp::Neg, Box::new(inner)), line: t.line, col: t.col })
            }
            Tok::Bang => {
                let t = self.bump();
                let inner = self.unary()?;
                Ok(Expr { kind: ExprKind::Unary(UnOp::Not, Box::new(inner)), line: t.line, col: t.col })
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Expr, Diag> {
        let t = self.peek().clone();
        let line = t.line;
        let col = t.col;
        let kind = match t.tok {
            Tok::Int(v) => {
                self.bump();
                ExprKind::Int(v)
            }
            Tok::Float(v) => {
                self.bump();
                ExprKind::Float(v)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Str(s)
            }
            Tok::Ident(name) => {
                self.bump();
                if self.at(&Tok::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    if !self.at(&Tok::RParen) {
                        loop {
                            args.push(self.expr()?);
                            if self.at(&Tok::Comma) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(Tok::RParen, "`)` after arguments")?;
                    ExprKind::Call(name, args)
                } else {
                    ExprKind::Var(name)
                }
            }
            Tok::LParen => {
                self.bump();
                let inner = self.expr()?;
                self.expect(Tok::RParen, "`)`")?;
                return Ok(inner);
            }
            other => return Err(self.err(format!("expected expression, found {}", other.describe()))),
        };
        Ok(Expr { kind, line, col })
    }
}

fn bin_op(t: &Tok) -> Option<(BinOp, u8)> {
    Some(match t {
        Tok::OrOr => (BinOp::Or, 1),
        Tok::AndAnd => (BinOp::And, 2),
        Tok::Eq => (BinOp::Eq, 3),
        Tok::Ne => (BinOp::Ne, 3),
        Tok::Lt => (BinOp::Lt, 4),
        Tok::Le => (BinOp::Le, 4),
        Tok::Gt => (BinOp::Gt, 4),
        Tok::Ge => (BinOp::Ge, 4),
        Tok::Plus => (BinOp::Add, 5),
        Tok::Minus => (BinOp::Sub, 5),
        Tok::Star => (BinOp::Mul, 6),
        Tok::Slash => (BinOp::Div, 6),
        Tok::Percent => (BinOp::Rem, 6),
        _ => return None,
    })
}
