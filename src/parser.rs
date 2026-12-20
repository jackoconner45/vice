use crate::ast::*;
use crate::lexer::{Tok, Token};
use crate::{Diag, FixIt, Span, MAX_DIAGS};

enum Sync {
    Stmt,
    BlockEnd,
    Item,
    Eof,
}

enum ParsedTop {
    Item(Item),
    Use(UseDecl),
}

fn is_item_start(t: &Tok) -> bool {
    matches!(t, Tok::Fn | Tok::Struct | Tok::Enum | Tok::Use | Tok::Trait | Tok::Impl)
}

pub fn parse(toks: &[Token]) -> Result<Program, Vec<Diag>> {
    let mut p = Parser { toks, pos: 0, diags: Vec::new(), type_params: Vec::new() };
    let mut items = Vec::new();
    let mut uses = Vec::new();
    while !p.at(&Tok::Eof) && p.diags.len() < MAX_DIAGS {
        if p.at(&Tok::Semi) || p.at(&Tok::Pub) {
            p.bump();
            continue;
        }
        let start = p.pos;
        let res = match &p.peek().tok {
            Tok::Fn => p.fn_decl().map(|f| ParsedTop::Item(Item::Func(f))),
            Tok::Struct => p.struct_decl().map(|s| ParsedTop::Item(Item::Struct(s))),
            Tok::Enum => p.enum_decl().map(|e| ParsedTop::Item(Item::Enum(e))),
            Tok::Trait => p.trait_decl().map(|t| ParsedTop::Item(Item::Trait(t))),
            Tok::Impl => p.impl_decl().map(|i| ParsedTop::Item(Item::Impl(i))),
            Tok::Use => p.use_decl().map(ParsedTop::Use),
            _ => Err(p.err(format!(
                "expected top-level `fn`, `struct`, `enum`, `trait`, `impl`, or `use`, found {}",
                p.peek().tok.describe()
            ))),
        };
        match res {
            Ok(ParsedTop::Item(item)) => items.push(item),
            Ok(ParsedTop::Use(u)) => uses.push(u),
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
        Ok(Program { items, uses })
    } else {
        Err(p.diags)
    }
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    diags: Vec<Diag>,
    type_params: Vec<String>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        &self.toks[self.pos]
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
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
        Diag::new("E0010", msg, self.peek().span)
    }

    fn expect(&mut self, t: Tok, what: &str) -> Result<Token, Diag> {
        if self.at(&t) {
            Ok(self.bump())
        } else {
            let mut d = self.err(format!("expected {what}, found {}", self.peek().tok.describe()));
            if t == Tok::Semi {
                let pos = self.peek().span.start;
                d = d.with_fixit(FixIt::new(Span::new(pos, pos), ";", "insert `;`"));
            }
            Err(d)
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<(String, Span), Diag> {
        if let Tok::Ident(_) = self.peek().tok {
            let t = self.bump();
            if let Tok::Ident(name) = t.tok {
                return Ok((name, t.span));
            }
            unreachable!();
        }
        Err(self.err(format!("expected {what}, found {}", self.peek().tok.describe())))
    }

    fn use_decl(&mut self) -> Result<UseDecl, Diag> {
        let kw = self.expect(Tok::Use, "`use`")?;
        let (module, _) = self.expect_ident("module name")?;
        self.expect(Tok::ColonColon, "`::` after module name")?;
        let mut names = Vec::new();
        if self.at(&Tok::LBrace) {
            self.bump();
            while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
                let (name, _) = self.expect_ident("imported name")?;
                names.push(name);
                if self.at(&Tok::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
            self.expect(Tok::RBrace, "`}` after import list")?;
        } else {
            let (name, _) = self.expect_ident("imported name")?;
            names.push(name);
        }
        self.expect(Tok::Semi, "`;` after `use`")?;
        Ok(UseDecl { module, names, span: kw.span })
    }

    fn parse_type_params(&mut self) -> Result<Vec<TypeParam>, Diag> {
        let mut out = Vec::new();
        if !self.at(&Tok::Lt) {
            return Ok(out);
        }
        self.bump();
        while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
            let (name, span) = self.expect_ident("type parameter name")?;
            let mut bounds = Vec::new();
            if self.at(&Tok::Colon) {
                self.bump();
                loop {
                    let (path, _) = self.parse_path("trait bound")?;
                    bounds.push(path.join("::"));
                    if self.at(&Tok::Plus) {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            if out.iter().any(|p: &TypeParam| p.name == name) {
                return Err(Diag::new(
                    "E0110",
                    format!("duplicate type parameter `{name}`"),
                    span,
                ));
            }
            out.push(TypeParam { name, bounds, span });
            if self.at(&Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(Tok::Gt, "`>` after type parameters")?;
        Ok(out)
    }

    fn with_type_params<T>(
        &mut self,
        params: &[TypeParam],
        f: impl FnOnce(&mut Self) -> Result<T, Diag>,
    ) -> Result<T, Diag> {
        let saved = self.type_params.clone();
        for p in params {
            self.type_params.push(p.name.clone());
        }
        let res = f(self);
        self.type_params = saved;
        res
    }

    fn parse_params(&mut self) -> Result<Vec<(String, Ty, Span)>, Diag> {
        self.expect(Tok::LParen, "`(` after function name")?;
        let mut params: Vec<(String, Ty, Span)> = Vec::new();
        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
            let (pname, pspan) = self.expect_ident("parameter name")?;
            self.expect(Tok::Colon, "`:` after parameter name")?;
            let ty = self.parse_type()?;
            if params.iter().any(|(n, _, _)| *n == pname) {
                return Err(Diag::new("E0110", format!("duplicate parameter `{pname}`"), pspan));
            }
            params.push((pname, ty, pspan));
            if self.at(&Tok::Comma) {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(Tok::RParen, "`)` after parameters")?;
        Ok(params)
    }

    fn fn_decl(&mut self) -> Result<Func, Diag> {
        let kw = self.expect(Tok::Fn, "`fn`")?;
        let (name, _) = self.expect_ident("function name")?;
        let type_params = self.parse_type_params()?;
        let (params, ret, body) = self.with_type_params(&type_params, |p| {
            let params = p.parse_params()?;
            let ret = if p.at(&Tok::Arrow) {
                p.bump();
                p.parse_type()?
            } else {
                Ty::Unit
            };
            let body = p.parse_block()?;
            Ok((params, ret, body))
        })?;
        Ok(Func { name, type_params, params, ret, body, span: kw.span })
    }

    fn trait_decl(&mut self) -> Result<TraitDef, Diag> {
        let kw = self.expect(Tok::Trait, "`trait`")?;
        let (name, _) = self.expect_ident("trait name")?;
        self.expect(Tok::LBrace, "`{` after trait name")?;
        let mut methods = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            let fkw = self.expect(Tok::Fn, "`fn` in trait")?;
            let (mname, _) = self.expect_ident("method name")?;
            let params = self.with_type_params(&[], |p| p.parse_params())?;
            let ret = if self.at(&Tok::Arrow) {
                self.bump();
                self.parse_type()?
            } else {
                Ty::Unit
            };
            self.expect(Tok::Semi, "`;` after trait method signature")?;
            methods.push(TraitMethod { name: mname, params, ret, span: fkw.span });
        }
        self.expect(Tok::RBrace, "`}` after trait methods")?;
        Ok(TraitDef { name, methods, span: kw.span })
    }

    fn impl_decl(&mut self) -> Result<ImplDef, Diag> {
        let kw = self.expect(Tok::Impl, "`impl`")?;
        let (trait_path, _) = self.parse_path("trait name")?;
        let trait_name = trait_path.join("::");
        self.expect(Tok::For, "`for` in impl")?;
        let target_ty = self.parse_type()?;
        self.expect(Tok::LBrace, "`{` after impl target")?;
        let mut methods = Vec::new();
        while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
            methods.push(self.fn_decl()?);
        }
        self.expect(Tok::RBrace, "`}` after impl methods")?;
        Ok(ImplDef { trait_name, target_ty, methods, span: kw.span })
    }

    fn parse_path(&mut self, what: &str) -> Result<(Vec<String>, Span), Diag> {
        let (first, span) = self.expect_ident(what)?;
        let mut path = vec![first];
        while self.at(&Tok::ColonColon) {
            self.bump();
            let (seg, _) = self.expect_ident("path segment")?;
            path.push(seg);
        }
        Ok((path, span))
    }

    fn parse_type(&mut self) -> Result<Ty, Diag> {
        if self.at(&Tok::Fn) {
            self.bump();
            self.expect(Tok::LParen, "`(` in function type")?;
            let mut args = Vec::new();
            while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                args.push(self.parse_type()?);
                if self.at(&Tok::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
            self.expect(Tok::RParen, "`)` in function type")?;
            let ret = if self.at(&Tok::Arrow) {
                self.bump();
                self.parse_type()?
            } else {
                Ty::Unit
            };
            return Ok(Ty::Fn(args, Box::new(ret)));
        }
        if self.at(&Tok::LParen) {
            self.bump();
            self.expect(Tok::RParen, "`)`")?;
            return Ok(Ty::Unit);
        }
        if self.at(&Tok::LBracket) {
            self.bump();
            let elem = self.parse_type()?;
            self.expect(Tok::Semi, "`;` in array type")?;
            let n_tok = self.bump();
            let Tok::Int(n) = n_tok.tok else {
                return Err(Diag::new("E0111", "array length must be a non-negative integer literal", n_tok.span));
            };
            if n < 0 {
                return Err(Diag::new("E0111", "array length must be non-negative", n_tok.span));
            }
            self.expect(Tok::RBracket, "`]` after array type")?;
            return Ok(Ty::Array(Box::new(elem), n as usize));
        }
        let (path, span) = self.parse_path("a type")?;
        let mut args = Vec::new();
        if self.at(&Tok::Lt) {
            self.bump();
            while !self.at(&Tok::Gt) && !self.at(&Tok::Eof) {
                args.push(self.parse_type()?);
                if self.at(&Tok::Comma) {
                    self.bump();
                } else {
                    break;
                }
            }
            self.expect(Tok::Gt, "`>` after type arguments")?;
        }
        let name = path.join("::");
        if name == "Self" && args.is_empty() {
            return Ok(Ty::Var("Self".into()));
        }
        if path.len() == 1 && self.type_params.contains(&name) && args.is_empty() {
            return Ok(Ty::Var(name));
        }
        let ty = match (name.as_str(), args.len()) {
            ("i64", 0) => Ty::I64,
            ("f64", 0) => Ty::F64,
            ("bool", 0) => Ty::Bool,
            ("String", 0) => Ty::String,
            ("Vec", 1) => Ty::Vec(Box::new(args.into_iter().next().unwrap())),
            ("Map", 2) => {
                let mut it = args.into_iter();
                Ty::Map(Box::new(it.next().unwrap()), Box::new(it.next().unwrap()))
            }
            ("Option", 1) => Ty::Enum("Option".into(), args),
            ("Result", 2) => Ty::Enum("Result".into(), args),
            ("Vec" | "Map" | "Option" | "Result", _) => {
                return Err(Diag::new(
                    "E0111",
                    format!("wrong number of type arguments for `{name}`"),
                    span,
                ));
            }
            _ => Ty::Named(name, args),
        };
        Ok(ty)
    }

    fn struct_decl(&mut self) -> Result<StructDef, Diag> {
        let kw = self.expect(Tok::Struct, "`struct`")?;
        let (name, _) = self.expect_ident("struct name")?;
        let type_params = self.parse_type_params()?;
        let fields = self.with_type_params(&type_params, |p| {
            p.expect(Tok::LBrace, "`{` after struct name")?;
            let mut fields = Vec::new();
            while !p.at(&Tok::RBrace) && !p.at(&Tok::Eof) {
                let (fname, fspan) = p.expect_ident("field name")?;
                p.expect(Tok::Colon, "`:` after field name")?;
                let ty = p.parse_type()?;
                if fields.iter().any(|(n, _, _)| *n == fname) {
                    return Err(Diag::new("E0112", format!("duplicate field `{fname}`"), fspan));
                }
                fields.push((fname, ty, fspan));
                if p.at(&Tok::Comma) {
                    p.bump();
                } else {
                    break;
                }
            }
            p.expect(Tok::RBrace, "`}` after struct fields")?;
            Ok(fields)
        })?;
        Ok(StructDef { name, type_params, fields, span: kw.span })
    }

    fn enum_decl(&mut self) -> Result<EnumDef, Diag> {
        let kw = self.expect(Tok::Enum, "`enum`")?;
        let (name, _) = self.expect_ident("enum name")?;
        let type_params = self.parse_type_params()?;
        let variants = self.with_type_params(&type_params, |p| {
            p.expect(Tok::LBrace, "`{` after enum name")?;
            let mut variants: Vec<VariantDef> = Vec::new();
            while !p.at(&Tok::RBrace) && !p.at(&Tok::Eof) {
                let (vname, vspan) = p.expect_ident("variant name")?;
                let mut fields = Vec::new();
                if p.at(&Tok::LParen) {
                    p.bump();
                    while !p.at(&Tok::RParen) && !p.at(&Tok::Eof) {
                        fields.push(p.parse_type()?);
                        if p.at(&Tok::Comma) {
                            p.bump();
                        } else {
                            break;
                        }
                    }
                    p.expect(Tok::RParen, "`)` after variant fields")?;
                }
                if variants.iter().any(|v| v.name == vname) {
                    return Err(Diag::new(
                        "E0113",
                        format!("duplicate variant `{vname}`"),
                        vspan,
                    ));
                }
                variants.push(VariantDef { name: vname, fields, span: vspan });
                if p.at(&Tok::Comma) {
                    p.bump();
                } else {
                    break;
                }
            }
            p.expect(Tok::RBrace, "`}` after enum variants")?;
            Ok(variants)
        })?;
        Ok(EnumDef { name, type_params, variants, span: kw.span })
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
            if is_item_start(&self.peek().tok) || self.at(&Tok::Pub) {
                let d = self.err("expected `}` before top-level item");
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
                        Sync::Eof | Sync::Item => break,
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
                Tok::Fn | Tok::Struct | Tok::Enum | Tok::Use | Tok::Trait | Tok::Impl => {
                    return Sync::Item
                }
                Tok::Eof => return Sync::Eof,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn sync_top(&mut self) {
        while !self.at(&Tok::Eof) && !is_item_start(&self.peek().tok) && !self.at(&Tok::Pub) {
            self.bump();
        }
    }

    fn stmt(&mut self) -> Result<Stmt, Diag> {
        match &self.peek().tok {
            Tok::Let | Tok::Var => {
                let mutable = matches!(self.peek().tok, Tok::Var);
                self.bump();
                let (name, name_span) = self.expect_ident("variable name")?;
                let ty_ann = if self.at(&Tok::Colon) {
                    self.bump();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(Tok::Assign, "`=` after variable name")?;
                let init = self.expr()?;
                self.expect(Tok::Semi, "`;` after statement")?;
                Ok(Stmt::Let { name, mutable, ty_ann, init, span: name_span })
            }
            Tok::If => {
                let kw = self.bump();
                self.expect(Tok::LParen, "`(` after `if`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)` after condition")?;
                let then = self.parse_block()?;
                let els = self.else_branch()?;
                Ok(Stmt::If { cond, then, els, span: kw.span })
            }
            Tok::While => {
                let kw = self.bump();
                self.expect(Tok::LParen, "`(` after `while`")?;
                let cond = self.expr()?;
                self.expect(Tok::RParen, "`)` after condition")?;
                let body = self.parse_block()?;
                Ok(Stmt::While { cond, body, span: kw.span })
            }
            Tok::Match => {
                let kw = self.bump();
                self.expect(Tok::LParen, "`(` after `match`")?;
                let scrutinee = self.expr()?;
                self.expect(Tok::RParen, "`)` after match scrutinee")?;
                self.expect(Tok::LBrace, "`{` after match scrutinee")?;
                let mut arms = Vec::new();
                while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
                    if self.diags.len() >= MAX_DIAGS {
                        break;
                    }
                    let start = self.pos;
                    let arm = (|| -> Result<MatchArm, Diag> {
                        let pattern = self.pattern()?;
                        let arm_span = pattern.span();
                        self.expect(Tok::FatArrow, "`=>` after pattern")?;
                        let body = self.parse_block()?;
                        Ok(MatchArm { pattern, body, span: arm_span })
                    })();
                    match arm {
                        Ok(a) => arms.push(a),
                        Err(d) => {
                            self.push(d);
                            match self.sync_stmt(start) {
                                Sync::Eof | Sync::Item => break,
                                _ => {}
                            }
                        }
                    }
                }
                self.expect(Tok::RBrace, "`}` after match arms")?;
                Ok(Stmt::Match { scrutinee, arms, span: kw.span })
            }
            Tok::Return => {
                let kw = self.bump();
                let value = if self.at(&Tok::Semi) { None } else { Some(self.expr()?) };
                self.expect(Tok::Semi, "`;` after `return`")?;
                Ok(Stmt::Return { value, span: kw.span })
            }
            _ => {
                let target = self.expr()?;
                if self.at(&Tok::Assign) {
                    let eq = self.bump();
                    let value = self.expr()?;
                    self.expect(Tok::Semi, "`;` after assignment")?;
                    Ok(Stmt::Assign { target, value, span: eq.span })
                } else {
                    self.expect(Tok::Semi, "`;` after expression")?;
                    Ok(Stmt::Expr(target))
                }
            }
        }
    }

    fn pattern(&mut self) -> Result<Pattern, Diag> {
        let t = self.peek().clone();
        match t.tok {
            Tok::Int(v) => {
                self.bump();
                Ok(Pattern::Int(v, t.span))
            }
            Tok::Float(v) => {
                self.bump();
                Ok(Pattern::Float(v, t.span))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Pattern::Str(s, t.span))
            }
            Tok::True => {
                self.bump();
                Ok(Pattern::Bool(true, t.span))
            }
            Tok::False => {
                self.bump();
                Ok(Pattern::Bool(false, t.span))
            }
            Tok::Ident(name) => {
                self.bump();
                if name == "_" {
                    return Ok(Pattern::Wild(t.span));
                }
                if self.at(&Tok::ColonColon) {
                    let mut path = vec![name];
                    while self.at(&Tok::ColonColon) {
                        self.bump();
                        let (seg, _) = self.expect_ident("variant path segment")?;
                        path.push(seg);
                    }
                    let variant = path.pop().unwrap();
                    let mut subs = Vec::new();
                    if self.at(&Tok::LParen) {
                        self.bump();
                        while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                            subs.push(self.pattern()?);
                            if self.at(&Tok::Comma) {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        self.expect(Tok::RParen, "`)` after pattern fields")?;
                    }
                    Ok(Pattern::Enum { enum_path: path, variant, subs, span: t.span })
                } else {
                    Ok(Pattern::Binding(name, t.span))
                }
            }
            other => Err(self.err(format!("expected pattern, found {}", other.describe()))),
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
            lhs = Expr::new(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), t.span);
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, Diag> {
        match self.peek().tok {
            Tok::Minus => {
                let t = self.bump();
                let inner = self.unary()?;
                let span = Span::new(t.span.start, inner.span.end);
                Ok(Expr::new(ExprKind::Unary(UnOp::Neg, Box::new(inner)), span))
            }
            Tok::Bang => {
                let t = self.bump();
                let inner = self.unary()?;
                let span = Span::new(t.span.start, inner.span.end);
                Ok(Expr::new(ExprKind::Unary(UnOp::Not, Box::new(inner)), span))
            }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Result<Expr, Diag> {
        let mut e = self.primary()?;
        loop {
            match self.peek().tok {
                Tok::Question => {
                    let t = self.bump();
                    let span = Span::new(e.span.start, t.span.end);
                    e = Expr::new(ExprKind::Try(Box::new(e)), span);
                }
                Tok::Dot => {
                    self.bump();
                    let (field, fspan) = self.expect_ident("field name")?;
                    let span = Span::new(e.span.start, fspan.end);
                    e = Expr::new(ExprKind::Field { base: Box::new(e), field }, span);
                }
                Tok::LBracket => {
                    self.bump();
                    let index = self.expr()?;
                    let close = self.expect(Tok::RBracket, "`]` after index")?;
                    let span = Span::new(e.span.start, close.span.end);
                    e = Expr::new(ExprKind::Index { base: Box::new(e), index: Box::new(index) }, span);
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, Diag> {
        let t = self.peek().clone();
        let span = t.span;
        match t.tok {
            Tok::Int(v) => {
                self.bump();
                Ok(Expr::new(ExprKind::Int(v), span))
            }
            Tok::Float(v) => {
                self.bump();
                Ok(Expr::new(ExprKind::Float(v), span))
            }
            Tok::True => {
                self.bump();
                Ok(Expr::new(ExprKind::Bool(true), span))
            }
            Tok::False => {
                self.bump();
                Ok(Expr::new(ExprKind::Bool(false), span))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Expr::new(ExprKind::Str(s), span))
            }
            Tok::Fn => {
                self.bump();
                let params = self.parse_params()?;
                let ret = if self.at(&Tok::Arrow) {
                    self.bump();
                    self.parse_type()?
                } else {
                    Ty::Unit
                };
                let body = self.parse_block()?;
                Ok(Expr::new(
                    ExprKind::Closure { params, ret, body, captures: Vec::new() },
                    span,
                ))
            }
            Tok::Ident(_) => {
                let (path, pspan) = self.parse_path("identifier")?;
                if path.len() == 1 && self.at(&Tok::LBrace) {
                    self.bump();
                    let mut fields = Vec::new();
                    while !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
                        let (fname, fspan) = self.expect_ident("field name")?;
                        self.expect(Tok::Colon, "`:` after field name")?;
                        let value = self.expr()?;
                        fields.push((fname, value, fspan));
                        if self.at(&Tok::Comma) {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let close = self.expect(Tok::RBrace, "`}` after struct literal")?;
                    let end = Span::new(pspan.start, close.span.end);
                    return Ok(Expr::new(
                        ExprKind::StructLit { name: path.into_iter().next().unwrap(), fields },
                        end,
                    ));
                }
                if self.at(&Tok::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                        args.push(self.expr()?);
                        if self.at(&Tok::Comma) {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let close = self.expect(Tok::RParen, "`)` after arguments")?;
                    return Ok(Expr::new(
                        ExprKind::Call { path, args },
                        Span::new(pspan.start, close.span.end),
                    ));
                }
                if path.len() == 1 {
                    Ok(Expr::new(ExprKind::Var(path.into_iter().next().unwrap()), pspan))
                } else {
                    Ok(Expr::new(ExprKind::Path(path), pspan))
                }
            }
            Tok::LParen => {
                self.bump();
                let inner = self.expr()?;
                self.expect(Tok::RParen, "`)`")?;
                Ok(inner)
            }
            Tok::LBracket => {
                self.bump();
                if self.at(&Tok::RBracket) {
                    let close = self.bump();
                    return Ok(Expr::new(
                        ExprKind::ArrayLit(Vec::new()),
                        Span::new(span.start, close.span.end),
                    ));
                }
                let first = self.expr()?;
                if self.at(&Tok::Semi) {
                    self.bump();
                    let n_tok = self.bump();
                    let Tok::Int(n) = n_tok.tok else {
                        return Err(Diag::new(
                            "E0010",
                            "array repeat count must be an integer literal",
                            n_tok.span,
                        ));
                    };
                    if n < 0 {
                        return Err(Diag::new("E0010", "array repeat count must be non-negative", n_tok.span));
                    }
                    let close = self.expect(Tok::RBracket, "`]` after array repeat")?;
                    return Ok(Expr::new(
                        ExprKind::ArrayRepeat(Box::new(first), n as usize),
                        Span::new(span.start, close.span.end),
                    ));
                }
                let mut elems = vec![first];
                while self.at(&Tok::Comma) {
                    self.bump();
                    if self.at(&Tok::RBracket) {
                        break;
                    }
                    elems.push(self.expr()?);
                }
                let close = self.expect(Tok::RBracket, "`]` after array literal")?;
                Ok(Expr::new(
                    ExprKind::ArrayLit(elems),
                    Span::new(span.start, close.span.end),
                ))
            }
            other => Err(self.err(format!("expected expression, found {}", other.describe()))),
        }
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
