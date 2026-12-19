use std::collections::HashMap;

use crate::ast::*;
use crate::Diag;

struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

struct Var {
    ty: Ty,
    mutable: bool,
}

pub fn check(prog: &Program) -> Result<(), Diag> {
    let mut sigs: HashMap<String, Sig> = HashMap::new();
    let mut main_loc: Option<(u32, u32)> = None;

    for f in &prog.funcs {
        if f.name == "print" {
            return Err(Diag::new("E0101", "`print` is a builtin and cannot be redefined", f.line, f.col));
        }
        if sigs.contains_key(&f.name) {
            return Err(Diag::new("E0101", format!("duplicate function `{}`", f.name), f.line, f.col));
        }
        if f.name == "main" {
            main_loc = Some((f.line, f.col));
        }
        sigs.insert(
            f.name.clone(),
            Sig { params: f.params.iter().map(|(_, t)| *t).collect(), ret: f.ret },
        );
    }

    let (ml, mc) = main_loc.ok_or_else(|| Diag::new("E0102", "no `main` function found", 1, 1))?;
    let main_sig = &sigs["main"];
    if !main_sig.params.is_empty() || main_sig.ret != Ty::Unit {
        return Err(Diag::new("E0103", "`main` must take no parameters and return no value", ml, mc));
    }

    for f in &prog.funcs {
        let mut params = HashMap::new();
        for (name, ty) in &f.params {
            params.insert(name.clone(), Var { ty: *ty, mutable: false });
        }
        let mut ck = Checker { sigs: &sigs, scopes: vec![params], ret: f.ret };
        ck.block(&f.body)?;
        if f.ret != Ty::Unit && !always_returns(&f.body) {
            return Err(Diag::new(
                "E0104",
                format!("function `{}` may finish without returning `{}`", f.name, f.ret.name()),
                f.line,
                f.col,
            ));
        }
    }
    Ok(())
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
}

impl<'a> Checker<'a> {
    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn block(&mut self, b: &Block) -> Result<(), Diag> {
        self.scopes.push(HashMap::new());
        for s in &b.stmts {
            self.stmt(s)?;
        }
        self.scopes.pop();
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Result<(), Diag> {
        match s {
            Stmt::Let { name, mutable, init, line, col } => {
                let ty = self.expr(init)?;
                let scope = self.scopes.last_mut().unwrap();
                if scope.contains_key(name) {
                    return Err(Diag::new(
                        "E0301",
                        format!("`{name}` is already declared in this scope"),
                        *line,
                        *col,
                    ));
                }
                scope.insert(name.clone(), Var { ty, mutable: *mutable });
                Ok(())
            }
            Stmt::Assign { name, value, line, col } => {
                let vty = self.expr(value)?;
                let Some(var) = self.lookup(name) else {
                    return Err(Diag::new("E0301", format!("undefined variable `{name}`"), *line, *col));
                };
                let (ty, mutable) = (var.ty, var.mutable);
                if !mutable {
                    return Err(Diag::new(
                        "E0302",
                        format!("cannot assign to immutable `{name}` (declared with `let`)"),
                        *line,
                        *col,
                    ));
                }
                if ty != vty {
                    return Err(Diag::new(
                        "E0303",
                        format!("cannot assign `{}` to `{name}` of type `{}`", vty.name(), ty.name()),
                        *line,
                        *col,
                    ));
                }
                Ok(())
            }
            Stmt::If { cond, then, els, line, col } => {
                let cty = self.expr(cond)?;
                if cty != Ty::Bool {
                    return Err(Diag::new(
                        "E0304",
                        format!("`if` condition must be `bool`, found `{}`", cty.name()),
                        *line,
                        *col,
                    ));
                }
                self.block(then)?;
                if let Some(e) = els {
                    self.block(e)?;
                }
                Ok(())
            }
            Stmt::While { cond, body, line, col } => {
                let cty = self.expr(cond)?;
                if cty != Ty::Bool {
                    return Err(Diag::new(
                        "E0305",
                        format!("`while` condition must be `bool`, found `{}`", cty.name()),
                        *line,
                        *col,
                    ));
                }
                self.block(body)
            }
            Stmt::Return { value, line, col } => {
                let ty = match value {
                    Some(e) => self.expr(e)?,
                    None => Ty::Unit,
                };
                if ty != self.ret {
                    return Err(Diag::new(
                        "E0306",
                        format!("return type mismatch: expected `{}`, found `{}`", self.ret.name(), ty.name()),
                        *line,
                        *col,
                    ));
                }
                Ok(())
            }
            Stmt::Expr(e) => {
                self.expr(e)?;
                Ok(())
            }
        }
    }

    fn expr(&mut self, e: &Expr) -> Result<Ty, Diag> {
        match &e.kind {
            ExprKind::Int(_) => Ok(Ty::I64),
            ExprKind::Float(_) => Ok(Ty::F64),
            ExprKind::Bool(_) => Ok(Ty::Bool),
            ExprKind::Str(_) => Ok(Ty::String),
            ExprKind::Var(name) => match self.lookup(name) {
                Some(v) => Ok(v.ty),
                None => Err(Diag::new("E0201", format!("undefined variable `{name}`"), e.line, e.col)),
            },
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner)?;
                match op {
                    UnOp::Neg => {
                        if matches!(t, Ty::I64 | Ty::F64) {
                            Ok(t)
                        } else {
                            Err(Diag::new("E0402", format!("cannot negate `{}`", t.name()), e.line, e.col))
                        }
                    }
                    UnOp::Not => {
                        if t == Ty::Bool {
                            Ok(Ty::Bool)
                        } else {
                            Err(Diag::new("E0402", format!("cannot apply `!` to `{}`", t.name()), e.line, e.col))
                        }
                    }
                }
            }
            ExprKind::Binary(op, l, r) => {
                let lt = self.expr(l)?;
                let rt = self.expr(r)?;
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
                res.ok_or_else(|| {
                    Diag::new(
                        "E0401",
                        format!(
                            "operator `{}` cannot apply to `{}` and `{}`",
                            op.sym(),
                            lt.name(),
                            rt.name()
                        ),
                        e.line,
                        e.col,
                    )
                })
            }
            ExprKind::Call(name, args) => {
                let arg_tys = args.iter().map(|a| self.expr(a)).collect::<Result<Vec<_>, _>>()?;
                if name == "print" {
                    if arg_tys.len() != 1 {
                        return Err(Diag::new(
                            "E0203",
                            format!("`print` expects 1 argument, found {}", arg_tys.len()),
                            e.line,
                            e.col,
                        ));
                    }
                    if arg_tys[0] == Ty::Unit {
                        return Err(Diag::new("E0204", "`print` cannot print a value of type `()`", e.line, e.col));
                    }
                    return Ok(Ty::Unit);
                }
                let Some(sig) = self.sigs.get(name) else {
                    return Err(Diag::new("E0202", format!("undefined function `{name}`"), e.line, e.col));
                };
                if sig.params.len() != arg_tys.len() {
                    return Err(Diag::new(
                        "E0203",
                        format!(
                            "function `{name}` expects {} argument(s), found {}",
                            sig.params.len(),
                            arg_tys.len()
                        ),
                        e.line,
                        e.col,
                    ));
                }
                for (i, (p, a)) in sig.params.iter().zip(&arg_tys).enumerate() {
                    if p != a {
                        return Err(Diag::new(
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
                Ok(sig.ret)
            }
        }
    }
}
