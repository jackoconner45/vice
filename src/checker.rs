use std::collections::HashMap;

use crate::ast::*;
use crate::{Diag, MAX_DIAGS};

struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

struct Var {
    ty: Ty,
    mutable: bool,
}

fn push_diag(diags: &mut Vec<Diag>, d: Diag) {
    if diags.len() < MAX_DIAGS {
        diags.push(d);
    }
}

pub fn check(prog: &Program) -> Result<(), Vec<Diag>> {
    let mut sigs: HashMap<String, Sig> = HashMap::new();
    let mut main_loc: Option<(u32, u32)> = None;
    let mut diags: Vec<Diag> = Vec::new();

    for f in &prog.funcs {
        if f.name == "print" {
            push_diag(
                &mut diags,
                Diag::new("E0101", "`print` is a builtin and cannot be redefined", f.line, f.col),
            );
            continue;
        }
        if sigs.contains_key(&f.name) {
            push_diag(
                &mut diags,
                Diag::new("E0101", format!("duplicate function `{}`", f.name), f.line, f.col),
            );
            continue;
        }
        if f.name == "main" {
            main_loc = Some((f.line, f.col));
        }
        sigs.insert(
            f.name.clone(),
            Sig { params: f.params.iter().map(|(_, t)| *t).collect(), ret: f.ret },
        );
    }

    match main_loc {
        None => push_diag(&mut diags, Diag::new("E0102", "no `main` function found", 1, 1)),
        Some((ml, mc)) => {
            let main_sig = &sigs["main"];
            if !main_sig.params.is_empty() || main_sig.ret != Ty::Unit {
                push_diag(
                    &mut diags,
                    Diag::new("E0103", "`main` must take no parameters and return no value", ml, mc),
                );
            }
        }
    }

    for f in &prog.funcs {
        if f.name == "print" {
            continue;
        }
        let before = diags.len();
        let had_body_errors;
        {
            let mut params = HashMap::new();
            for (name, ty) in &f.params {
                params.insert(name.clone(), Var { ty: *ty, mutable: false });
            }
            let mut ck = Checker { sigs: &sigs, scopes: vec![params], ret: f.ret, diags: &mut diags };
            ck.block(&f.body);
            had_body_errors = ck.diags.len() > before;
        }
        if f.ret != Ty::Unit && !always_returns(&f.body) && !had_body_errors {
            push_diag(
                &mut diags,
                Diag::new(
                    "E0104",
                    format!("function `{}` may finish without returning `{}`", f.name, f.ret.name()),
                    f.line,
                    f.col,
                ),
            );
        }
    }
    if diags.is_empty() {
        Ok(())
    } else {
        Err(diags)
    }
}

fn always_returns(b: &Block) -> bool {
    match b.stmts.last() {
        Some(Stmt::Return { .. }) => true,
        Some(Stmt::If { then, els: Some(els), .. }) => always_returns(then) && always_returns(els),
        _ => false,
    }
}

struct Checker<'a> {
    sigs: &'a HashMap<String, Sig>,
    scopes: Vec<HashMap<String, Var>>,
    ret: Ty,
    diags: &'a mut Vec<Diag>,
}

impl<'a> Checker<'a> {
    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn push(&mut self, d: Diag) {
        if self.diags.len() < MAX_DIAGS {
            self.diags.push(d);
        }
    }

    fn block(&mut self, b: &Block) {
        self.scopes.push(HashMap::new());
        for s in &b.stmts {
            if self.diags.len() >= MAX_DIAGS {
                break;
            }
            self.stmt(s);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, mutable, init, line, col } => {
                let ty = self.expr(init);
                let duplicate = self.scopes.last().unwrap().contains_key(name);
                if duplicate {
                    self.push(Diag::new(
                        "E0301",
                        format!("`{name}` is already declared in this scope"),
                        *line,
                        *col,
                    ));
                } else {
                    self.scopes.last_mut().unwrap().insert(name.clone(), Var { ty, mutable: *mutable });
                }
            }
            Stmt::Assign { name, value, line, col } => {
                let vty = self.expr(value);
                let Some(var) = self.lookup(name) else {
                    self.push(Diag::new("E0301", format!("undefined variable `{name}`"), *line, *col));
                    return;
                };
                let (ty, mutable) = (var.ty, var.mutable);
                if !mutable {
                    self.push(Diag::new(
                        "E0302",
                        format!("cannot assign to immutable `{name}` (declared with `let`)"),
                        *line,
                        *col,
                    ));
                } else if ty != Ty::Error && vty != Ty::Error && ty != vty {
                    self.push(Diag::new(
                        "E0303",
                        format!("cannot assign `{}` to `{name}` of type `{}`", vty.name(), ty.name()),
                        *line,
                        *col,
                    ));
                }
            }
            Stmt::If { cond, then, els, line, col } => {
                let cty = self.expr(cond);
                if cty != Ty::Bool && cty != Ty::Error {
                    self.push(Diag::new(
                        "E0304",
                        format!("`if` condition must be `bool`, found `{}`", cty.name()),
                        *line,
                        *col,
                    ));
                }
                self.block(then);
                if let Some(e) = els {
                    self.block(e);
                }
            }
            Stmt::While { cond, body, line, col } => {
                let cty = self.expr(cond);
                if cty != Ty::Bool && cty != Ty::Error {
                    self.push(Diag::new(
                        "E0305",
                        format!("`while` condition must be `bool`, found `{}`", cty.name()),
                        *line,
                        *col,
                    ));
                }
                self.block(body);
            }
            Stmt::Return { value, line, col } => {
                let ty = match value {
                    Some(e) => self.expr(e),
                    None => Ty::Unit,
                };
                if ty != Ty::Error && ty != self.ret {
                    self.push(Diag::new(
                        "E0306",
                        format!("return type mismatch: expected `{}`, found `{}`", self.ret.name(), ty.name()),
                        *line,
                        *col,
                    ));
                }
            }
            Stmt::Expr(e) => {
                self.expr(e);
            }
        }
    }

    fn expr(&mut self, e: &Expr) -> Ty {
        if self.diags.len() >= MAX_DIAGS {
            return Ty::Error;
        }
        match &e.kind {
            ExprKind::Int(_) => Ty::I64,
            ExprKind::Float(_) => Ty::F64,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Str(_) => Ty::String,
            ExprKind::Var(name) => match self.lookup(name) {
                Some(v) => v.ty,
                None => {
                    self.push(Diag::new("E0201", format!("undefined variable `{name}`"), e.line, e.col));
                    Ty::Error
                }
            },
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner);
                if t == Ty::Error {
                    return Ty::Error;
                }
                match op {
                    UnOp::Neg => {
                        if matches!(t, Ty::I64 | Ty::F64) {
                            t
                        } else {
                            self.push(Diag::new("E0402", format!("cannot negate `{}`", t.name()), e.line, e.col));
                            Ty::Error
                        }
                    }
                    UnOp::Not => {
                        if t == Ty::Bool {
                            Ty::Bool
                        } else {
                            self.push(Diag::new(
                                "E0402",
                                format!("cannot apply `!` to `{}`", t.name()),
                                e.line,
                                e.col,
                            ));
                            Ty::Error
                        }
                    }
                }
            }
            ExprKind::Binary(op, l, r) => {
                let lt = self.expr(l);
                let rt = self.expr(r);
                if lt == Ty::Error || rt == Ty::Error {
                    return Ty::Error;
                }
                use BinOp::*;
                let res = match op {
                    Add | Sub | Mul | Div => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64) {
                            Some(lt)
                        } else {
                            None
                        }
                    }
                    Rem => {
                        if lt == Ty::I64 && rt == Ty::I64 {
                            Some(Ty::I64)
                        } else {
                            None
                        }
                    }
                    Lt | Le | Gt | Ge => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64) {
                            Some(Ty::Bool)
                        } else {
                            None
                        }
                    }
                    Eq | Ne => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64 | Ty::Bool | Ty::String) {
                            Some(Ty::Bool)
                        } else {
                            None
                        }
                    }
                    And | Or => {
                        if lt == Ty::Bool && rt == Ty::Bool {
                            Some(Ty::Bool)
                        } else {
                            None
                        }
                    }
                };
                match res {
                    Some(t) => t,
                    None => {
                        self.push(Diag::new(
                            "E0401",
                            format!(
                                "operator `{}` cannot apply to `{}` and `{}`",
                                op.sym(),
                                lt.name(),
                                rt.name()
                            ),
                            e.line,
                            e.col,
                        ));
                        Ty::Error
                    }
                }
            }
            ExprKind::Call(name, args) => {
                let arg_tys: Vec<Ty> = args.iter().map(|a| self.expr(a)).collect();
                let any_err = arg_tys.iter().any(|t| *t == Ty::Error);
                if name == "print" {
                    if arg_tys.len() != 1 {
                        self.push(Diag::new(
                            "E0203",
                            format!("`print` expects 1 argument, found {}", arg_tys.len()),
                            e.line,
                            e.col,
                        ));
                        return Ty::Error;
                    }
                    if any_err {
                        return Ty::Error;
                    }
                    if arg_tys[0] == Ty::Unit {
                        self.push(Diag::new("E0204", "`print` cannot print a value of type `()`", e.line, e.col));
                        return Ty::Error;
                    }
                    return Ty::Unit;
                }
                let Some((params, ret)) = self.sigs.get(name).map(|s| (s.params.clone(), s.ret)) else {
                    self.push(Diag::new("E0202", format!("undefined function `{name}`"), e.line, e.col));
                    return Ty::Error;
                };
                if params.len() != arg_tys.len() {
                    self.push(Diag::new(
                        "E0203",
                        format!(
                            "function `{name}` expects {} argument(s), found {}",
                            params.len(),
                            arg_tys.len()
                        ),
                        e.line,
                        e.col,
                    ));
                    return Ty::Error;
                }
                let mut bad = any_err;
                for (i, (p, a)) in params.iter().zip(&arg_tys).enumerate() {
                    if *a == Ty::Error {
                        continue;
                    }
                    if p != a {
                        bad = true;
                        self.push(Diag::new(
                            "E0204",
                            format!(
                                "argument {} of `{name}`: expected `{}`, found `{}`",
                                i + 1,
                                p.name(),
                                a.name()
                            ),
                            args[i].line,
                            args[i].col,
                        ));
                    }
                }
                if bad {
                    Ty::Error
                } else {
                    ret
                }
            }
        }
    }
}
