use std::collections::HashMap;
use std::io::Write;

use crate::ast::*;
use crate::Diag;

#[derive(Clone, Debug)]
enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Unit,
}

enum Flow {
    Next,
    Return(Value),
}

pub fn run(prog: &Program, out: &mut dyn Write) -> Result<(), Diag> {
    let mut funcs: HashMap<&str, &Func> = HashMap::new();
    for f in &prog.funcs {
        funcs.insert(f.name.as_str(), f);
    }
    let main = funcs
        .get("main")
        .copied()
        .ok_or_else(|| Diag::new("E0102", "no `main` function found", 1, 1))?;
    let mut it = Interp { funcs, scopes: Vec::new(), out };
    it.call(main, Vec::new())?;
    Ok(())
}

struct Interp<'a, 'o> {
    funcs: HashMap<&'a str, &'a Func>,
    scopes: Vec<HashMap<String, Value>>,
    out: &'o mut dyn Write,
}

impl<'a, 'o> Interp<'a, 'o> {
    fn call(&mut self, f: &'a Func, args: Vec<Value>) -> Result<Value, Diag> {
        self.scopes.push(HashMap::new());
        for ((name, _), v) in f.params.iter().zip(args) {
            self.scopes.last_mut().unwrap().insert(name.clone(), v);
        }
        let flow = self.exec_block(&f.body)?;
        self.scopes.pop();
        Ok(match flow {
            Flow::Return(v) => v,
            Flow::Next => Value::Unit,
        })
    }

    fn exec_block(&mut self, b: &Block) -> Result<Flow, Diag> {
        self.scopes.push(HashMap::new());
        let mut flow = Flow::Next;
        for s in &b.stmts {
            match self.exec_stmt(s)? {
                Flow::Next => {}
                f => {
                    flow = f;
                    break;
                }
            }
        }
        self.scopes.pop();
        Ok(flow)
    }

    fn exec_stmt(&mut self, s: &Stmt) -> Result<Flow, Diag> {
        match s {
            Stmt::Let { name, init, .. } => {
                let v = self.eval(init)?;
                self.scopes.last_mut().unwrap().insert(name.clone(), v);
                Ok(Flow::Next)
            }
            Stmt::Assign { name, value, line, col } => {
                let v = self.eval(value)?;
                for scope in self.scopes.iter_mut().rev() {
                    if let Some(slot) = scope.get_mut(name) {
                        *slot = v;
                        return Ok(Flow::Next);
                    }
                }
                Err(Diag::new("E0501", format!("undefined variable `{name}`"), *line, *col))
            }
            Stmt::If { cond, then, els, .. } => {
                if self.eval_bool(cond)? {
                    self.exec_block(then)
                } else if let Some(e) = els {
                    self.exec_block(e)
                } else {
                    Ok(Flow::Next)
                }
            }
            Stmt::While { cond, body, .. } => {
                while self.eval_bool(cond)? {
                    match self.exec_block(body)? {
                        Flow::Next => {}
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                    }
                }
                Ok(Flow::Next)
            }
            Stmt::Return { value, .. } => {
                let v = match value {
                    Some(e) => self.eval(e)?,
                    None => Value::Unit,
                };
                Ok(Flow::Return(v))
            }
            Stmt::Expr(e) => {
                self.eval(e)?;
                Ok(Flow::Next)
            }
        }
    }

    fn eval_bool(&mut self, e: &Expr) -> Result<bool, Diag> {
        match self.eval(e)? {
            Value::Bool(b) => Ok(b),
            _ => Err(Diag::new("E0502", "condition did not evaluate to `bool`", e.line, e.col)),
        }
    }

    fn eval(&mut self, e: &Expr) -> Result<Value, Diag> {
        match &e.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::Str(v) => Ok(Value::Str(v.clone())),
            ExprKind::Var(name) => {
                for scope in self.scopes.iter().rev() {
                    if let Some(v) = scope.get(name) {
                        return Ok(v.clone());
                    }
                }
                Err(Diag::new("E0501", format!("undefined variable `{name}`"), e.line, e.col))
            }
            ExprKind::Unary(op, inner) => {
                let v = self.eval(inner)?;
                match (op, v) {
                    (UnOp::Neg, Value::Int(i)) => Ok(Value::Int(i.wrapping_neg())),
                    (UnOp::Neg, Value::Float(f)) => Ok(Value::Float(-f)),
                    (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    _ => Err(Diag::new("E0503", "invalid unary operand", e.line, e.col)),
                }
            }
            ExprKind::Binary(op, l, r) => {
                let a = self.eval(l)?;
                let b = self.eval(r)?;
                self.binary(op, a, b, e)
            }
            ExprKind::Call(name, args) => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.eval(a)?);
                }
                if name == "print" {
                    self.print(&vals[0], e)?;
                    return Ok(Value::Unit);
                }
                let f = self
                    .funcs
                    .get(name.as_str())
                    .copied()
                    .ok_or_else(|| Diag::new("E0504", format!("undefined function `{name}`"), e.line, e.col))?;
                self.call(f, vals)
            }
        }
    }

    fn binary(&mut self, op: &BinOp, a: Value, b: Value, e: &Expr) -> Result<Value, Diag> {
        use BinOp::*;
        let err = || Diag::new("E0505", format!("invalid operands for `{}`", op.sym()), e.line, e.col);
        match (a, b) {
            (Value::Int(x), Value::Int(y)) => Ok(match op {
                // shortcut: +, -, * wrap like C; add checked errors once the spec defines overflow.
                Add => Value::Int(x.wrapping_add(y)),
                Sub => Value::Int(x.wrapping_sub(y)),
                Mul => Value::Int(x.wrapping_mul(y)),
                Div => Value::Int(x.checked_div(y).ok_or_else(|| {
                    Diag::new("E0601", "integer division by zero or overflow", e.line, e.col)
                })?),
                Rem => Value::Int(x.checked_rem(y).ok_or_else(|| {
                    Diag::new("E0601", "integer division by zero or overflow", e.line, e.col)
                })?),
                Eq => Value::Bool(x == y),
                Ne => Value::Bool(x != y),
                Lt => Value::Bool(x < y),
                Le => Value::Bool(x <= y),
                Gt => Value::Bool(x > y),
                Ge => Value::Bool(x >= y),
                And | Or => return Err(err()),
            }),
            (Value::Float(x), Value::Float(y)) => Ok(match op {
                Add => Value::Float(x + y),
                Sub => Value::Float(x - y),
                Mul => Value::Float(x * y),
                Div => Value::Float(x / y),
                Eq => Value::Bool(x == y),
                Ne => Value::Bool(x != y),
                Lt => Value::Bool(x < y),
                Le => Value::Bool(x <= y),
                Gt => Value::Bool(x > y),
                Ge => Value::Bool(x >= y),
                _ => return Err(err()),
            }),
            (Value::Bool(x), Value::Bool(y)) => Ok(match op {
                And => Value::Bool(x && y),
                Or => Value::Bool(x || y),
                Eq => Value::Bool(x == y),
                Ne => Value::Bool(x != y),
                _ => return Err(err()),
            }),
            (Value::Str(x), Value::Str(y)) => Ok(match op {
                Eq => Value::Bool(x == y),
                Ne => Value::Bool(x != y),
                _ => return Err(err()),
            }),
            _ => Err(err()),
        }
    }

    fn print(&mut self, v: &Value, e: &Expr) -> Result<(), Diag> {
        let text = match v {
            Value::Int(i) => i.to_string(),
            Value::Float(f) => format!("{f}"),
            Value::Bool(b) => b.to_string(),
            Value::Str(s) => s.clone(),
            Value::Unit => return Err(Diag::new("E0506", "cannot print unit value", e.line, e.col)),
        };
        writeln!(self.out, "{text}")
            .map_err(|err| Diag::new("E0602", format!("failed to write output: {err}"), e.line, e.col))
    }
}
