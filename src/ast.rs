use crate::Span;

/// Resolved or syntactic type. Parser produces `Named` for user structs/enums;
/// the checker resolves those to `Struct`/`Enum` in all annotation positions.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ty {
    I64,
    F64,
    Bool,
    String,
    Unit,
    /// Internal checker sentinel for an expression whose type is already erroneous.
    Error,
    /// Parser-level user type reference (resolved by the checker).
    Named(String, Vec<Ty>),
    Struct(String, Vec<Ty>),
    /// Enums include builtin `Option`/`Result` (with type args) and user enums.
    Enum(String, Vec<Ty>),
    Array(Box<Ty>, usize),
    Vec(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
    /// Parser-level generic type parameter (substituted before checking/lowering).
    Var(String),
    /// Function / closure type.
    Fn(Vec<Ty>, Box<Ty>),
}

impl Ty {
    pub fn name(&self) -> String {
        match self {
            Ty::I64 => "i64".into(),
            Ty::F64 => "f64".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "String".into(),
            Ty::Unit => "()".into(),
            Ty::Error => "<error>".into(),
            Ty::Named(n, args) => fmt_named(n, args),
            Ty::Struct(n, args) => fmt_named(n, args),
            Ty::Enum(n, args) => fmt_named(n, args),
            Ty::Array(t, n) => format!("[{}; {}]", t.name(), n),
            Ty::Vec(t) => format!("Vec<{}>", t.name()),
            Ty::Map(k, v) => format!("Map<{}, {}>", k.name(), v.name()),
            Ty::Var(n) => n.clone(),
            Ty::Fn(args, ret) => {
                let ps: Vec<String> = args.iter().map(|t| t.name()).collect();
                format!("fn({}) -> {}", ps.join(", "), ret.name())
            }
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Ty::Error)
    }
}

fn fmt_named(name: &str, args: &[Ty]) -> String {
    if args.is_empty() {
        name.to_string()
    } else {
        let parts: Vec<String> = args.iter().map(|t| t.name()).collect();
        format!("{name}<{}>", parts.join(", "))
    }
}

pub fn option_ty(t: Ty) -> Ty {
    Ty::Enum("Option".into(), vec![t])
}

pub fn result_ty(t: Ty, e: Ty) -> Ty {
    Ty::Enum("Result".into(), vec![t, e])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    RemPos,
    RemPosFold,
    AddNonWrap,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn sym(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::RemPos => "%",
            BinOp::RemPosFold => "%",
            BinOp::AddNonWrap => "+",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub items: Vec<Item>,
    pub uses: Vec<UseDecl>,
}

#[derive(Clone, Debug, Default)]
pub struct UseDecl {
    pub module: String,
    pub names: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TypeParam {
    pub name: String,
    pub bounds: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Item {
    Func(Func),
    Struct(StructDef),
    Enum(EnumDef),
    Trait(TraitDef),
    Impl(ImplDef),
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Func(f) => &f.name,
            Item::Struct(s) => &s.name,
            Item::Enum(e) => &e.name,
            Item::Trait(t) => &t.name,
            Item::Impl(_) => "",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Func {
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<(String, Ty, Span)>,
    pub ret: Ty,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub fields: Vec<(String, Ty, Span)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<Ty>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct EnumDef {
    pub name: String,
    pub type_params: Vec<TypeParam>,
    pub variants: Vec<VariantDef>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitMethod {
    pub name: String,
    pub params: Vec<(String, Ty, Span)>,
    pub ret: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct TraitDef {
    pub name: String,
    pub methods: Vec<TraitMethod>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct ImplDef {
    pub trait_name: String,
    pub target_ty: Ty,
    pub methods: Vec<Func>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Let {
        name: String,
        mutable: bool,
        ty_ann: Option<Ty>,
        init: Expr,
        span: Span,
    },
    Assign {
        target: Expr,
        value: Expr,
        span: Span,
    },
    If {
        cond: Expr,
        then: Block,
        els: Option<Block>,
        span: Span,
    },
    While {
        cond: Expr,
        body: Block,
        span: Span,
    },
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Pattern {
    Wild(Span),
    Binding(String, Span),
    Int(i64, Span),
    Float(f64, Span),
    Bool(bool, Span),
    Str(String, Span),
    Enum {
        enum_path: Vec<String>,
        variant: String,
        subs: Vec<Pattern>,
        span: Span,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Wild(s)
            | Pattern::Binding(_, s)
            | Pattern::Int(_, s)
            | Pattern::Float(_, s)
            | Pattern::Bool(_, s)
            | Pattern::Str(_, s)
            | Pattern::Enum { span: s, .. } => *s,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
    pub ty: Ty,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span, ty: Ty::Unit }
    }
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Var(String),
    /// Qualified path without call parens, e.g. `Enum::Variant`.
    Path(Vec<String>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call { path: Vec<String>, args: Vec<Expr> },
    Field { base: Box<Expr>, field: String },
    Index { base: Box<Expr>, index: Box<Expr> },
    Try(Box<Expr>),
    StructLit { name: String, fields: Vec<(String, Expr, Span)> },
    ArrayLit(Vec<Expr>),
    ArrayRepeat(Box<Expr>, usize),
    Closure {
        params: Vec<(String, Ty, Span)>,
        ret: Ty,
        body: Block,
        captures: Vec<(String, Ty)>,
    },
}
