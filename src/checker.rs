use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::*;
use crate::{Diag, Label, Span, MAX_DIAGS};

pub const MONO_TOTAL_LIMIT: usize = 4096;
pub const MONO_PER_DEF_LIMIT: usize = 256;

#[derive(Clone)]
struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

#[derive(Clone)]
struct Var {
    ty: Ty,
    mutable: bool,
}

#[derive(Clone)]
struct StructInfo {
    fields: Vec<(String, Ty)>,
}

#[derive(Clone)]
struct EnumInfo {
    variants: Vec<(String, Vec<Ty>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MonoKind {
    Func,
    Struct,
    Enum,
}

#[derive(Clone)]
struct ImplMethod {
    concrete_name: String,
}

#[derive(Clone)]
struct ImplEntry {
    methods: HashMap<String, ImplMethod>,
}

pub fn reserved_names() -> &'static [&'static str] {
    &[
        "print", "eprint", "len", "byte_at", "slice", "to_i64", "to_f64", "from_byte", "join",
        "to_string", "push", "pop", "get", "set", "is_empty", "clear", "insert",
        "contains_key", "remove", "read_file", "write_file", "remove_file", "args", "get_env",
        "exit", "run_process", "assert", "assert_eq", "Vec", "Map", "Option", "Result",
        "RunResult", "main", "Self",
    ]
}

pub fn is_builtin_fn(name: &str) -> bool {
    matches!(
        name,
        "print"
            | "eprint"
            | "len"
            | "byte_at"
            | "slice"
            | "to_i64"
            | "to_f64"
            | "from_byte"
            | "join"
            | "to_string"
            | "push"
            | "pop"
            | "get"
            | "set"
            | "is_empty"
            | "clear"
            | "insert"
            | "contains_key"
            | "remove"
            | "read_file"
            | "write_file"
            | "remove_file"
            | "args"
            | "get_env"
            | "exit"
            | "run_process"
            | "assert"
            | "assert_eq"
    )
}

pub fn is_mutating_builtin(name: &str) -> bool {
    matches!(name, "push" | "pop" | "set" | "clear" | "insert" | "remove")
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn ty_key(ty: &Ty) -> String {
    match ty {
        Ty::I64 => "i64".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::String => "String".into(),
        Ty::Unit => "u".into(),
        Ty::Error => "err".into(),
        Ty::Var(n) => format!("v_{n}"),
        Ty::Named(n, a) => format!("N_{n}<{}>", a.iter().map(ty_key).collect::<Vec<_>>().join(",")),
        Ty::Struct(n, a) => format!("S_{n}<{}>", a.iter().map(ty_key).collect::<Vec<_>>().join(",")),
        Ty::Enum(n, a) => format!("E_{n}<{}>", a.iter().map(ty_key).collect::<Vec<_>>().join(",")),
        Ty::Array(t, n) => format!("A{}_{}", n, ty_key(t)),
        Ty::Vec(t) => format!("V_{}", ty_key(t)),
        Ty::Map(k, v) => format!("M_{}_{}", ty_key(k), ty_key(v)),
        Ty::Fn(a, r) => format!(
            "F_{}_{}",
            a.iter().map(ty_key).collect::<Vec<_>>().join("_"),
            ty_key(r)
        ),
    }
}

fn type_list_key(args: &[Ty]) -> String {
    let enc: Vec<String> = args.iter().map(ty_key).collect();
    format!("[{}]", enc.join(","))
}

fn subst_ty_vars(ty: &Ty, subst: &HashMap<String, Ty>) -> Ty {
    match ty {
        Ty::Var(n) => subst.get(n).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Vec(t) => Ty::Vec(Box::new(subst_ty_vars(t, subst))),
        Ty::Map(k, v) => Ty::Map(
            Box::new(subst_ty_vars(k, subst)),
            Box::new(subst_ty_vars(v, subst)),
        ),
        Ty::Array(t, n) => Ty::Array(Box::new(subst_ty_vars(t, subst)), *n),
        Ty::Named(n, args) => {
            Ty::Named(n.clone(), args.iter().map(|a| subst_ty_vars(a, subst)).collect())
        }
        Ty::Struct(n, args) => {
            Ty::Struct(n.clone(), args.iter().map(|a| subst_ty_vars(a, subst)).collect())
        }
        Ty::Enum(n, args) => {
            Ty::Enum(n.clone(), args.iter().map(|a| subst_ty_vars(a, subst)).collect())
        }
        Ty::Fn(args, ret) => Ty::Fn(
            args.iter().map(|a| subst_ty_vars(a, subst)).collect(),
            Box::new(subst_ty_vars(ret, subst)),
        ),
        _ => ty.clone(),
    }
}

fn subst_stmt_types(s: &mut Stmt, subst: &HashMap<String, Ty>) {
    match s {
        Stmt::Let { ty_ann, init, .. } => {
            if let Some(t) = ty_ann {
                *t = subst_ty_vars(t, subst);
            }
            subst_expr_types(init, subst);
        }
        Stmt::Assign { target, value, .. } => {
            subst_expr_types(target, subst);
            subst_expr_types(value, subst);
        }
        Stmt::If { cond, then, els, .. } => {
            subst_expr_types(cond, subst);
            subst_block_types(then, subst);
            if let Some(e) = els {
                subst_block_types(e, subst);
            }
        }
        Stmt::While { cond, body, .. } => {
            subst_expr_types(cond, subst);
            subst_block_types(body, subst);
        }
        Stmt::Match { scrutinee, arms, .. } => {
            subst_expr_types(scrutinee, subst);
            for a in arms {
                subst_block_types(&mut a.body, subst);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                subst_expr_types(v, subst);
            }
        }
        Stmt::Expr(e) => subst_expr_types(e, subst),
    }
}

fn subst_block_types(b: &mut Block, subst: &HashMap<String, Ty>) {
    for s in &mut b.stmts {
        subst_stmt_types(s, subst);
    }
}

fn subst_expr_types(e: &mut Expr, subst: &HashMap<String, Ty>) {
    match &mut e.kind {
        ExprKind::Unary(_, a) | ExprKind::Try(a) | ExprKind::ArrayRepeat(a, _) => {
            subst_expr_types(a, subst)
        }
        ExprKind::Binary(_, a, b) => {
            subst_expr_types(a, subst);
            subst_expr_types(b, subst);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                subst_expr_types(a, subst);
            }
        }
        ExprKind::Field { base, .. } => subst_expr_types(base, subst),
        ExprKind::Index { base, index } => {
            subst_expr_types(base, subst);
            subst_expr_types(index, subst);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, v, _) in fields {
                subst_expr_types(v, subst);
            }
        }
        ExprKind::ArrayLit(elems) => {
            for a in elems {
                subst_expr_types(a, subst);
            }
        }
        ExprKind::Closure { params, ret, body, captures } => {
            for (_, ty, _) in params {
                *ty = subst_ty_vars(ty, subst);
            }
            *ret = subst_ty_vars(ret, subst);
            for (_, ty) in captures {
                *ty = subst_ty_vars(ty, subst);
            }
            subst_block_types(body, subst);
        }
        _ => {}
    }
}

fn subst_func_types(f: &mut Func, subst: &HashMap<String, Ty>) {
    for (_, ty, _) in &mut f.params {
        *ty = subst_ty_vars(ty, subst);
    }
    f.ret = subst_ty_vars(&f.ret, subst);
    subst_block_types(&mut f.body, subst);
}

fn stmt_span(s: &Stmt) -> Span {
    match s {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Match { span, .. }
        | Stmt::Return { span, .. } => *span,
        Stmt::Expr(e) => e.span,
    }
}

pub fn block_diverges(b: &Block) -> bool {
    b.stmts.iter().any(stmt_diverges)
}

pub fn stmt_diverges(s: &Stmt) -> bool {
    match s {
        Stmt::Return { .. } => true,
        Stmt::Expr(e) => expr_diverges(e),
        Stmt::If { then, els: Some(els), .. } => block_diverges(then) && block_diverges(els),
        Stmt::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| block_diverges(&a.body)),
        _ => false,
    }
}

pub fn expr_diverges(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Call { path, .. } if path.len() == 1 && path[0] == "exit")
}

fn pattern_bindings(pat: &Pattern, out: &mut Vec<String>) {
    match pat {
        Pattern::Binding(n, _) => out.push(n.clone()),
        Pattern::Enum { subs, .. } => {
            for s in subs {
                pattern_bindings(s, out);
            }
        }
        _ => {}
    }
}

fn free_expr(e: &Expr, bound: &HashSet<String>, out: &mut Vec<(String, Span)>) {
    match &e.kind {
        ExprKind::Var(n) => {
            if !bound.contains(n) {
                out.push((n.clone(), e.span));
            }
        }
        ExprKind::Unary(_, a) | ExprKind::Try(a) | ExprKind::ArrayRepeat(a, _) => {
            free_expr(a, bound, out)
        }
        ExprKind::Binary(_, a, b) => {
            free_expr(a, bound, out);
            free_expr(b, bound, out);
        }
        ExprKind::Call { path, args } => {
            if path.len() == 1 && !bound.contains(&path[0]) && !is_builtin_fn(&path[0]) {
                out.push((path[0].clone(), e.span));
            }
            for a in args {
                free_expr(a, bound, out);
            }
        }
        ExprKind::Field { base, .. } => free_expr(base, bound, out),
        ExprKind::Index { base, index } => {
            free_expr(base, bound, out);
            free_expr(index, bound, out);
        }
        ExprKind::StructLit { fields, .. } => {
            for (_, v, _) in fields {
                free_expr(v, bound, out);
            }
        }
        ExprKind::ArrayLit(elems) => {
            for a in elems {
                free_expr(a, bound, out);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            let mut b2 = bound.clone();
            for (n, _, _) in params {
                b2.insert(n.clone());
            }
            free_block(body, &mut b2, out);
        }
        _ => {}
    }
}

fn free_block(b: &Block, bound: &mut HashSet<String>, out: &mut Vec<(String, Span)>) {
    for s in &b.stmts {
        match s {
            Stmt::Let { name, init, .. } => {
                free_expr(init, bound, out);
                bound.insert(name.clone());
            }
            Stmt::Assign { target, value, .. } => {
                free_expr(target, bound, out);
                free_expr(value, bound, out);
            }
            Stmt::If { cond, then, els, .. } => {
                free_expr(cond, bound, out);
                let mut b2 = bound.clone();
                free_block(then, &mut b2, out);
                if let Some(e) = els {
                    let mut b3 = bound.clone();
                    free_block(e, &mut b3, out);
                }
            }
            Stmt::While { cond, body, .. } => {
                free_expr(cond, bound, out);
                let mut b2 = bound.clone();
                free_block(body, &mut b2, out);
            }
            Stmt::Match { scrutinee, arms, .. } => {
                free_expr(scrutinee, bound, out);
                for arm in arms {
                    let mut b2 = bound.clone();
                    let mut names = Vec::new();
                    pattern_bindings(&arm.pattern, &mut names);
                    for n in names {
                        b2.insert(n);
                    }
                    free_block(&arm.body, &mut b2, out);
                }
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    free_expr(v, bound, out);
                }
            }
            Stmt::Expr(e) => free_expr(e, bound, out),
        }
    }
}

struct Checker {
    require_main: bool,
    diags: Vec<Diag>,
    sigs: HashMap<String, Sig>,
    structs: HashMap<String, StructInfo>,
    enums: HashMap<String, EnumInfo>,
    generic_funcs: HashMap<String, Func>,
    generic_structs: HashMap<String, StructDef>,
    generic_enums: HashMap<String, EnumDef>,
    trait_defs: HashMap<String, TraitDef>,
    impls: HashMap<(String, Ty), ImplEntry>,
    pending_bounds: Vec<(Vec<TypeParam>, Vec<Ty>, Span)>,
    mono_cache: HashMap<(MonoKind, String, Vec<Ty>), String>,
    mono_rev: HashMap<String, (MonoKind, String, Vec<Ty>)>,
    mono_total: usize,
    mono_per_def: HashMap<String, usize>,
    used_names: HashSet<String>,
    concrete_raw: HashMap<String, Func>,
    concrete_order: Vec<String>,
    queued_funcs: HashSet<String>,
    pending_funcs: VecDeque<Func>,
    out_structs: Vec<StructDef>,
    out_enums: Vec<EnumDef>,
    out_funcs: Vec<Func>,
    // function-body context
    ret: Ty,
    scopes: Vec<HashMap<String, Var>>,
}

pub fn check(prog: &mut Program) -> Result<(), Vec<Diag>> {
    check_with(prog, true)
}

pub fn check_with(prog: &mut Program, require_main: bool) -> Result<(), Vec<Diag>> {
    check_full(prog, require_main).map(|_| ())
}

pub fn check_full(prog: &mut Program, require_main: bool) -> Result<Vec<Diag>, Vec<Diag>> {
    let raw_items = std::mem::take(&mut prog.items);
    let mut ck = Checker {
        require_main,
        diags: Vec::new(),
        sigs: HashMap::new(),
        structs: HashMap::new(),
        enums: HashMap::new(),
        generic_funcs: HashMap::new(),
        generic_structs: HashMap::new(),
        generic_enums: HashMap::new(),
        trait_defs: HashMap::new(),
        impls: HashMap::new(),
        pending_bounds: Vec::new(),
        mono_cache: HashMap::new(),
        mono_rev: HashMap::new(),
        mono_total: 0,
        mono_per_def: HashMap::new(),
        used_names: HashSet::new(),
        concrete_raw: HashMap::new(),
        concrete_order: Vec::new(),
        queued_funcs: HashSet::new(),
        pending_funcs: VecDeque::new(),
        out_structs: Vec::new(),
        out_enums: Vec::new(),
        out_funcs: Vec::new(),
        ret: Ty::Unit,
        scopes: Vec::new(),
    };
    ck.run(raw_items);
    if ck.diags.iter().any(|d| d.severity == crate::Severity::Error) {
        Err(ck.diags)
    } else {
        prog.items = Vec::new();
        for s in ck.out_structs {
            prog.items.push(Item::Struct(s));
        }
        for e in ck.out_enums {
            prog.items.push(Item::Enum(e));
        }
        for f in ck.out_funcs {
            prog.items.push(Item::Func(f));
        }
        Ok(ck.diags)
    }
}

impl Checker {
    fn push(&mut self, d: Diag) {
        if self.diags.len() < MAX_DIAGS {
            self.diags.push(d);
        }
    }

    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn struct_fields(&self, name: &str) -> Option<Vec<(String, Ty)>> {
        if name == "RunResult" {
            return Some(vec![
                ("code".into(), Ty::I64),
                ("stdout".into(), Ty::String),
                ("stderr".into(), Ty::String),
            ]);
        }
        self.structs.get(name).map(|s| s.fields.clone())
    }

    fn enum_variants(&self, name: &str, args: &[Ty]) -> Option<Vec<(String, Vec<Ty>)>> {
        if name == "Option" {
            let t = args.first()?.clone();
            return Some(vec![("Some".into(), vec![t]), ("None".into(), Vec::new())]);
        }
        if name == "Result" {
            let t = args.first()?.clone();
            let e = args.get(1)?.clone();
            return Some(vec![("Ok".into(), vec![t]), ("Err".into(), vec![e])]);
        }
        self.enums.get(name).map(|e| e.variants.clone())
    }

    fn run(&mut self, raw_items: Vec<Item>) {
        let mut concrete_structs: Vec<StructDef> = Vec::new();
        let mut concrete_enums: Vec<EnumDef> = Vec::new();
        let mut concrete_funcs: Vec<Func> = Vec::new();
        let mut impls: Vec<ImplDef> = Vec::new();
        let mut seen: HashMap<String, Span> = HashMap::new();

        for item in raw_items {
            match item {
                Item::Func(f) => {
                    if f.name != "main" && reserved_names().contains(&f.name.as_str()) {
                        self.push(Diag::new(
                            "E0101",
                            format!("`{}` is a builtin and cannot be redefined", f.name),
                            f.span,
                        ));
                        continue;
                    }
                    if let Some(prev) = seen.get(&f.name).copied() {
                        self.push(
                            Diag::new(
                                "E0101",
                                format!("duplicate top-level item `{}`", f.name),
                                f.span,
                            )
                            .with_label(Label::new(prev, "first declared here", false)),
                        );
                        continue;
                    }
                    seen.insert(f.name.clone(), f.span);
                    self.used_names.insert(f.name.clone());
                    if f.type_params.is_empty() {
                        concrete_funcs.push(f);
                    } else {
                        self.generic_funcs.insert(f.name.clone(), f);
                    }
                }
                Item::Struct(s) => {
                    if reserved_names().contains(&s.name.as_str()) {
                        self.push(Diag::new(
                            "E0101",
                            format!("`{}` is a builtin and cannot be redefined", s.name),
                            s.span,
                        ));
                        continue;
                    }
                    if let Some(prev) = seen.get(&s.name).copied() {
                        self.push(
                            Diag::new(
                                "E0101",
                                format!("duplicate top-level item `{}`", s.name),
                                s.span,
                            )
                            .with_label(Label::new(prev, "first declared here", false)),
                        );
                        continue;
                    }
                    seen.insert(s.name.clone(), s.span);
                    self.used_names.insert(s.name.clone());
                    if s.type_params.is_empty() {
                        concrete_structs.push(s);
                    } else {
                        self.generic_structs.insert(s.name.clone(), s);
                    }
                }
                Item::Enum(e) => {
                    if reserved_names().contains(&e.name.as_str()) {
                        self.push(Diag::new(
                            "E0101",
                            format!("`{}` is a builtin and cannot be redefined", e.name),
                            e.span,
                        ));
                        continue;
                    }
                    if let Some(prev) = seen.get(&e.name).copied() {
                        self.push(
                            Diag::new(
                                "E0101",
                                format!("duplicate top-level item `{}`", e.name),
                                e.span,
                            )
                            .with_label(Label::new(prev, "first declared here", false)),
                        );
                        continue;
                    }
                    seen.insert(e.name.clone(), e.span);
                    self.used_names.insert(e.name.clone());
                    if e.type_params.is_empty() {
                        concrete_enums.push(e);
                    } else {
                        self.generic_enums.insert(e.name.clone(), e);
                    }
                }
                Item::Trait(t) => {
                    if reserved_names().contains(&t.name.as_str()) {
                        self.push(Diag::new(
                            "E0101",
                            format!("`{}` is a builtin and cannot be redefined", t.name),
                            t.span,
                        ));
                        continue;
                    }
                    if let Some(prev) = seen.get(&t.name).copied() {
                        self.push(
                            Diag::new(
                                "E0101",
                                format!("duplicate top-level item `{}`", t.name),
                                t.span,
                            )
                            .with_label(Label::new(prev, "first declared here", false)),
                        );
                        continue;
                    }
                    seen.insert(t.name.clone(), t.span);
                    self.used_names.insert(t.name.clone());
                    let mut ms = HashSet::new();
                    for m in &t.methods {
                        if !ms.insert(m.name.clone()) {
                            self.push(Diag::new(
                                "E0903",
                                format!("duplicate trait method `{}`", m.name),
                                m.span,
                            ));
                        }
                        if m.params.is_empty()
                            || !matches!(m.params.first().map(|p| &p.1), Some(Ty::Var(n)) if n == "Self")
                        {
                            self.push(Diag::new(
                                "E0904",
                                format!(
                                    "trait method `{}` must take `Self` as its first parameter",
                                    m.name
                                ),
                                m.span,
                            ));
                        }
                    }
                    self.trait_defs.insert(t.name.clone(), t);
                }
                Item::Impl(im) => impls.push(im),
            }
        }

        // Register concrete type names before resolving fields (forward references).
        for s in &concrete_structs {
            self.structs.insert(s.name.clone(), StructInfo { fields: Vec::new() });
        }
        for e in &concrete_enums {
            self.enums.insert(e.name.clone(), EnumInfo { variants: Vec::new() });
        }

        // Resolve concrete structs/enums.
        let empty = HashMap::new();
        for s in concrete_structs {
            let mut fields = Vec::new();
            for (fname, fty, fspan) in s.fields.clone() {
                let ty = self.resolve_ty(&fty, &empty, fspan);
                fields.push((fname, ty, fspan));
            }
            let info_fields = fields.iter().map(|(n, t, _)| (n.clone(), t.clone())).collect();
            self.structs.insert(s.name.clone(), StructInfo { fields: info_fields });
            self.out_structs.push(StructDef {
                name: s.name,
                type_params: Vec::new(),
                fields,
                span: s.span,
            });
        }
        for e in concrete_enums {
            let mut variants = Vec::new();
            for v in e.variants.clone() {
                let mut fields = Vec::new();
                for fty in v.fields {
                    fields.push(self.resolve_ty(&fty, &empty, v.span));
                }
                variants.push(VariantDef { name: v.name, fields, span: v.span });
            }
            let info = variants
                .iter()
                .map(|v| (v.name.clone(), v.fields.clone()))
                .collect();
            self.enums.insert(e.name.clone(), EnumInfo { variants: info });
            self.out_enums.push(EnumDef {
                name: e.name,
                type_params: Vec::new(),
                variants,
                span: e.span,
            });
        }

        // Build trait impl registry and concrete impl method functions.
        for im in impls {
            if !self.trait_defs.contains_key(&im.trait_name) {
                self.push(Diag::new(
                    "E0901",
                    format!("unknown trait `{}`", im.trait_name),
                    im.span,
                ));
                continue;
            }
            let target = self.resolve_ty(&im.target_ty, &empty, im.span);
            if target.is_error() {
                continue;
            }
            let key = (im.trait_name.clone(), target.clone());
            if self.impls.contains_key(&key) {
                self.push(Diag::new(
                    "E0903",
                    format!(
                        "duplicate impl of trait `{}` for `{}`",
                        im.trait_name,
                        target.name()
                    ),
                    im.span,
                ));
                continue;
            }
            let trait_def = self.trait_defs.get(&im.trait_name).cloned().unwrap();
            let mut self_subst = HashMap::new();
            self_subst.insert("Self".to_string(), target.clone());
            let mut expected: HashMap<String, (Vec<Ty>, Ty, Span)> = HashMap::new();
            for m in &trait_def.methods {
                let pts: Vec<Ty> = m
                    .params
                    .iter()
                    .map(|(_, t, sp)| {
                        let st = subst_ty_vars(t, &self_subst);
                        self.resolve_ty(&st, &empty, *sp)
                    })
                    .collect();
                let rt = {
                    let st = subst_ty_vars(&m.ret, &self_subst);
                    self.resolve_ty(&st, &empty, m.span)
                };
                expected.insert(m.name.clone(), (pts, rt, m.span));
            }
            let mut entry = ImplEntry { methods: HashMap::new() };
            let mut seen_methods = HashSet::new();
            for mut mf in im.methods.clone() {
                if !mf.type_params.is_empty() {
                    self.push(Diag::new(
                        "E0904",
                        "impl methods cannot have type parameters",
                        mf.span,
                    ));
                    continue;
                }
                if !seen_methods.insert(mf.name.clone()) {
                    self.push(Diag::new(
                        "E0903",
                        format!("duplicate impl method `{}`", mf.name),
                        mf.span,
                    ));
                    continue;
                }
                let Some((eparams, eret, _)) = expected.get(&mf.name).cloned() else {
                    self.push(Diag::new(
                        "E0904",
                        format!(
                            "method `{}` is not declared by trait `{}`",
                            mf.name, im.trait_name
                        ),
                        mf.span,
                    ));
                    continue;
                };
                subst_func_types(&mut mf, &self_subst);
                let mut params = Vec::new();
                for (pname, pty, pspan) in mf.params.clone() {
                    let t = self.resolve_ty(&pty, &empty, pspan);
                    params.push((pname, t, pspan));
                }
                mf.params = params;
                mf.ret = self.resolve_ty(&mf.ret, &empty, mf.span);
                let ps: Vec<Ty> = mf.params.iter().map(|(_, t, _)| t.clone()).collect();
                if ps.len() != eparams.len()
                    || ps.iter().zip(eparams.iter()).any(|(a, b)| a != b)
                    || mf.ret != eret
                {
                    self.push(Diag::new(
                        "E0906",
                        format!(
                            "impl method `{}` does not match trait `{}` signature",
                            mf.name, im.trait_name
                        ),
                        mf.span,
                    ));
                }
                let orig_name = mf.name.clone();
                let h = fnv1a(format!("{}|{}|{}", im.trait_name, ty_key(&target), orig_name).as_bytes());
                let mut cname = format!("__impl_{:016x}_{}", h, orig_name);
                let mut extra = 0;
                while self.used_names.contains(&cname) {
                    extra += 1;
                    cname = format!("__impl_{:016x}_{}_{}", h, orig_name, extra);
                }
                self.used_names.insert(cname.clone());
                mf.name = cname.clone();
                mf.type_params.clear();
                entry.methods.insert(orig_name, ImplMethod { concrete_name: cname.clone() });
                self.concrete_raw.insert(cname, mf);
            }
            for m in &trait_def.methods {
                if !seen_methods.contains(&m.name) {
                    self.push(Diag::new(
                        "E0905",
                        format!(
                            "impl of trait `{}` for `{}` is missing method `{}`",
                            im.trait_name,
                            target.name(),
                            m.name
                        ),
                        im.span,
                    ));
                }
            }
            self.impls.insert(key, entry);
        }

        // Concrete functions are stored raw; only roots and their reachable callees
        // are resolved, checked, and emitted.
        for f in concrete_funcs {
            self.concrete_order.push(f.name.clone());
            self.concrete_raw.insert(f.name.clone(), f);
        }
        if self.require_main {
            if let Some(span) = self.concrete_raw.get("main").map(|f| f.span) {
                if let Some(sig) = self.reach_concrete("main", span) {
                    if !sig.params.is_empty() || sig.ret != Ty::Unit {
                        self.push(Diag::new(
                            "E0103",
                            "`main` must take no parameters and return no value",
                            span,
                        ));
                    }
                }
            } else {
                self.push(Diag::new(
                    "E0102",
                    "no `main` function found",
                    Span::new(0, 0),
                ));
            }
        } else {
            let roots: Vec<(String, Span)> = self
                .concrete_order
                .iter()
                .filter_map(|n| {
                    let local = n.rsplit('$').next().unwrap_or(n);
                    if local.starts_with("test_") {
                        self.concrete_raw.get(n).map(|f| (n.clone(), f.span))
                    } else {
                        None
                    }
                })
                .collect();
            for (name, span) in roots {
                self.reach_concrete(&name, span);
            }
        }

        while let Some(mut f) = self.pending_funcs.pop_front() {
            if self.diags.len() >= MAX_DIAGS {
                break;
            }
            let before = self.diags.len();
            self.check_func_body(&mut f);
            let had_errors = self.diags.len() > before
                && self.diags[before..].iter().any(|d| d.severity == crate::Severity::Error);
            if f.ret != Ty::Unit && !block_diverges(&f.body) && !had_errors {
                self.push(Diag::new(
                    "E0104",
                    format!("function `{}` may finish without returning `{}`", f.name, f.ret.name()),
                    f.span,
                ));
            }
            self.out_funcs.push(f);
        }

        // Validate deferred generic type bounds now that all impls exist.
        let pending = std::mem::take(&mut self.pending_bounds);
        for (tps, args, span) in pending {
            self.check_bounds_now(&tps, &args, span);
        }
    }

    fn reach_concrete(&mut self, name: &str, _span: Span) -> Option<Sig> {
        if !self.queued_funcs.contains(name) {
            let mut f = self.concrete_raw.get(name)?.clone();
            let empty = HashMap::new();
            let mut params = Vec::new();
            for (pname, pty, pspan) in f.params.clone() {
                let t = self.resolve_ty(&pty, &empty, pspan);
                params.push((pname, t, pspan));
            }
            f.params = params;
            f.ret = self.resolve_ty(&f.ret, &empty, f.span);
            let ps: Vec<Ty> = f.params.iter().map(|(_, t, _)| t.clone()).collect();
            let sig = Sig { params: ps, ret: f.ret.clone() };
            self.sigs.insert(name.to_string(), sig.clone());
            self.queued_funcs.insert(name.to_string());
            self.pending_funcs.push_back(f);
            return Some(sig);
        }
        self.sigs.get(name).cloned()
    }

    fn check_func_body(&mut self, f: &mut Func) {
        let mut params = HashMap::new();
        for (name, ty, _) in &f.params {
            params.insert(name.clone(), Var { ty: ty.clone(), mutable: false });
        }
        let saved_ret = std::mem::replace(&mut self.ret, f.ret.clone());
        let saved_scopes = std::mem::take(&mut self.scopes);
        self.scopes.push(params);
        self.block(&mut f.body);
        self.scopes = saved_scopes;
        self.ret = saved_ret;
    }

    fn resolve_ty(&mut self, raw: &Ty, subst: &HashMap<String, Ty>, span: Span) -> Ty {
        match raw {
            Ty::I64 => Ty::I64,
            Ty::F64 => Ty::F64,
            Ty::Bool => Ty::Bool,
            Ty::String => Ty::String,
            Ty::Unit => Ty::Unit,
            Ty::Error => Ty::Error,
            Ty::Var(n) => match subst.get(n) {
                Some(t) => t.clone(),
                None => {
                    self.push(Diag::new(
                        "E0111",
                        format!("unknown type parameter `{n}`"),
                        span,
                    ));
                    Ty::Error
                }
            },
            Ty::Vec(t) => Ty::Vec(Box::new(self.resolve_ty(t, subst, span))),
            Ty::Map(k, v) => {
                let kr = self.resolve_ty(k, subst, span);
                let vr = self.resolve_ty(v, subst, span);
                if kr != Ty::I64 && kr != Ty::String && !kr.is_error() {
                    self.push(Diag::new(
                        "E0111",
                        format!("Map keys must be `String` or `i64`, found `{}`", kr.name()),
                        span,
                    ));
                }
                Ty::Map(Box::new(kr), Box::new(vr))
            }
            Ty::Array(t, n) => Ty::Array(Box::new(self.resolve_ty(t, subst, span)), *n),
            Ty::Fn(args, ret) => {
                let as_: Vec<Ty> = args.iter().map(|a| self.resolve_ty(a, subst, span)).collect();
                let r = self.resolve_ty(ret, subst, span);
                Ty::Fn(as_, Box::new(r))
            }
            Ty::Named(name, args) => {
                let resolved_args: Vec<Ty> = args
                    .iter()
                    .map(|a| self.resolve_ty(a, subst, span))
                    .collect();
                if name == "RunResult" && resolved_args.is_empty() {
                    Ty::Struct("RunResult".into(), Vec::new())
                } else if self.generic_structs.contains_key(name) {
                    let cname = self.instantiate_struct(name, &resolved_args, span);
                    if cname == "$error" { Ty::Error } else { Ty::Struct(cname, Vec::new()) }
                } else if self.generic_enums.contains_key(name) {
                    let cname = self.instantiate_enum(name, &resolved_args, span);
                    if cname == "$error" { Ty::Error } else { Ty::Enum(cname, Vec::new()) }
                } else if self.structs.contains_key(name) {
                    if resolved_args.is_empty() {
                        Ty::Struct(name.clone(), Vec::new())
                    } else {
                        self.push(Diag::new(
                            "E0111",
                            format!("type `{name}` does not take type arguments"),
                            span,
                        ));
                        Ty::Error
                    }
                } else if self.enums.contains_key(name) {
                    if resolved_args.is_empty() {
                        Ty::Enum(name.clone(), Vec::new())
                    } else {
                        self.push(Diag::new(
                            "E0111",
                            format!("type `{name}` does not take type arguments"),
                            span,
                        ));
                        Ty::Error
                    }
                } else if name == "Option" && resolved_args.len() == 1 {
                    Ty::Enum("Option".into(), resolved_args)
                } else if name == "Result" && resolved_args.len() == 2 {
                    Ty::Enum("Result".into(), resolved_args)
                } else {
                    self.push(Diag::new("E0111", format!("unknown type `{name}`"), span));
                    Ty::Error
                }
            }
            Ty::Struct(name, args) => {
                if args.is_empty() {
                    Ty::Struct(name.clone(), Vec::new())
                } else {
                    let r: Vec<Ty> = args.iter().map(|a| self.resolve_ty(a, subst, span)).collect();
                    Ty::Struct(name.clone(), r)
                }
            }
            Ty::Enum(name, args) => {
                let r: Vec<Ty> = args.iter().map(|a| self.resolve_ty(a, subst, span)).collect();
                if name == "Option" || name == "Result" {
                    Ty::Enum(name.clone(), r)
                } else if self.enums.contains_key(name) {
                    Ty::Enum(name.clone(), Vec::new())
                } else {
                    self.push(Diag::new("E0111", format!("unknown type `{name}`"), span));
                    Ty::Error
                }
            }
        }
    }

    fn fresh_mono_name(&mut self, kind: MonoKind, base: &str, args: &[Ty]) -> String {
        let enc = format!("{:?}|{}|{}", kind, base, type_list_key(args));
        let h = fnv1a(enc.as_bytes());
        let mut name = format!("{}__g{:016x}", base, h);
        let mut suffix = 0usize;
        while self.used_names.contains(&name) {
            suffix += 1;
            name = format!("{}__g{:016x}_{}", base, h, suffix);
        }
        self.used_names.insert(name.clone());
        self.mono_rev.insert(name.clone(), (kind, base.to_string(), args.to_vec()));
        name
    }

    fn check_limits(&mut self, base: &str, args: &[Ty], span: Span) -> bool {
        if self.mono_total >= MONO_TOTAL_LIMIT {
            self.push(Diag::new(
                "E0801",
                format!(
                    "monomorphization limit exceeded: {} total instantiations (limit {}); at `{base}` with {}",
                    self.mono_total,
                    MONO_TOTAL_LIMIT,
                    type_list_key(args)
                ),
                span,
            ));
            return false;
        }
        let per = self.mono_per_def.get(base).copied().unwrap_or(0);
        if per >= MONO_PER_DEF_LIMIT {
            self.push(Diag::new(
                "E0802",
                format!(
                    "monomorphization limit exceeded for `{base}`: {} instantiations (limit {}); at {}",
                    per,
                    MONO_PER_DEF_LIMIT,
                    type_list_key(args)
                ),
                span,
            ));
            return false;
        }
        self.mono_total += 1;
        self.mono_per_def.insert(base.to_string(), per + 1);
        true
    }

    fn check_bounds_now(&mut self, tps: &[TypeParam], args: &[Ty], span: Span) {
        for (i, tp) in tps.iter().enumerate() {
            let Some(arg) = args.get(i) else { continue };
            for bound in &tp.bounds {
                if !self.trait_defs.contains_key(bound) {
                    self.push(Diag::new(
                        "E0901",
                        format!("unknown trait `{bound}` in bound"),
                        span,
                    ));
                } else if !self.impls.contains_key(&(bound.clone(), arg.clone())) {
                    self.push(Diag::new(
                        "E0902",
                        format!(
                            "trait bound not satisfied: `{}` does not implement `{bound}`",
                            arg.name()
                        ),
                        span,
                    ));
                }
            }
        }
    }

    fn instantiate_struct(&mut self, base: &str, args: &[Ty], span: Span) -> String {
        let key = (MonoKind::Struct, base.to_string(), args.to_vec());
        if let Some(n) = self.mono_cache.get(&key) {
            return n.clone();
        }
        let Some(tmpl) = self.generic_structs.get(base).cloned() else {
            return "$error".into();
        };
        if tmpl.type_params.len() != args.len() {
            self.push(Diag::new(
                "E0111",
                format!(
                    "generic struct `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                span,
            ));
            self.mono_cache.insert(key, "$error".into());
            return "$error".into();
        }
        if !self.check_limits(base, args, span) {
            self.mono_cache.insert(key, "$error".into());
            return "$error".into();
        }
        let cname = self.fresh_mono_name(MonoKind::Struct, base, args);
        self.mono_cache.insert(key, cname.clone());
        self.pending_bounds.push((tmpl.type_params.clone(), args.to_vec(), span));
        let subst: HashMap<String, Ty> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        self.structs.insert(cname.clone(), StructInfo { fields: Vec::new() });
        let empty = HashMap::new();
        let mut fields = Vec::new();
        for (fname, fty, fspan) in tmpl.fields.clone() {
            let st = subst_ty_vars(&fty, &subst);
            let ty = self.resolve_ty(&st, &empty, fspan);
            fields.push((fname, ty, fspan));
        }
        let info_fields = fields.iter().map(|(n, t, _)| (n.clone(), t.clone())).collect();
        self.structs.insert(cname.clone(), StructInfo { fields: info_fields });
        self.out_structs.push(StructDef {
            name: cname.clone(),
            type_params: Vec::new(),
            fields,
            span: tmpl.span,
        });
        cname
    }

    fn instantiate_enum(&mut self, base: &str, args: &[Ty], span: Span) -> String {
        let key = (MonoKind::Enum, base.to_string(), args.to_vec());
        if let Some(n) = self.mono_cache.get(&key) {
            return n.clone();
        }
        let Some(tmpl) = self.generic_enums.get(base).cloned() else {
            return "$error".into();
        };
        if tmpl.type_params.len() != args.len() {
            self.push(Diag::new(
                "E0111",
                format!(
                    "generic enum `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                span,
            ));
            self.mono_cache.insert(key, "$error".into());
            return "$error".into();
        }
        if !self.check_limits(base, args, span) {
            self.mono_cache.insert(key, "$error".into());
            return "$error".into();
        }
        let cname = self.fresh_mono_name(MonoKind::Enum, base, args);
        self.mono_cache.insert(key, cname.clone());
        self.pending_bounds.push((tmpl.type_params.clone(), args.to_vec(), span));
        let subst: HashMap<String, Ty> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        self.enums.insert(cname.clone(), EnumInfo { variants: Vec::new() });
        let empty = HashMap::new();
        let mut variants = Vec::new();
        for v in tmpl.variants.clone() {
            let mut fields = Vec::new();
            for fty in v.fields {
                let st = subst_ty_vars(&fty, &subst);
                fields.push(self.resolve_ty(&st, &empty, v.span));
            }
            variants.push(VariantDef { name: v.name, fields, span: v.span });
        }
        let info = variants.iter().map(|v| (v.name.clone(), v.fields.clone())).collect();
        self.enums.insert(cname.clone(), EnumInfo { variants: info });
        self.out_enums.push(EnumDef {
            name: cname.clone(),
            type_params: Vec::new(),
            variants,
            span: tmpl.span,
        });
        cname
    }

    fn instantiate_func(&mut self, base: &str, args: &[Ty], span: Span) -> String {
        let key = (MonoKind::Func, base.to_string(), args.to_vec());
        if let Some(n) = self.mono_cache.get(&key) {
            return n.clone();
        }
        let Some(tmpl) = self.generic_funcs.get(base).cloned() else {
            return "$error".into();
        };
        if tmpl.type_params.len() != args.len() {
            self.push(Diag::new(
                "E0203",
                format!(
                    "generic function `{base}` expects {} type argument(s), found {}",
                    tmpl.type_params.len(),
                    args.len()
                ),
                span,
            ));
            return "$error".into();
        }
        self.check_bounds_now(&tmpl.type_params, args, span);
        if !self.check_limits(base, args, span) {
            self.mono_cache.insert(key, "$error".into());
            return "$error".into();
        }
        let cname = self.fresh_mono_name(MonoKind::Func, base, args);
        self.mono_cache.insert(key, cname.clone());
        let subst: HashMap<String, Ty> = tmpl
            .type_params
            .iter()
            .zip(args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut f = tmpl;
        f.name = cname.clone();
        f.type_params.clear();
        subst_func_types(&mut f, &subst);
        self.concrete_raw.insert(cname.clone(), f);
        self.reach_concrete(&cname, span);
        cname
    }

    fn unify_pattern(&mut self, pat: &Ty, actual: &Ty, subst: &mut HashMap<String, Ty>) {
        if actual.is_error() {
            return;
        }
        match pat {
            Ty::Var(n) => {
                subst.entry(n.clone()).or_insert_with(|| actual.clone());
            }
            Ty::Vec(a) => {
                if let Ty::Vec(b) = actual {
                    self.unify_pattern(a, b, subst);
                }
            }
            Ty::Map(ak, av) => {
                if let Ty::Map(bk, bv) = actual {
                    self.unify_pattern(ak, bk, subst);
                    self.unify_pattern(av, bv, subst);
                }
            }
            Ty::Array(a, _) => {
                if let Ty::Array(b, _) = actual {
                    self.unify_pattern(a, b, subst);
                }
            }
            Ty::Enum(n, pa) => {
                if let Ty::Enum(an, aa) = actual {
                    if n == an && pa.len() == aa.len() {
                        for (p, a) in pa.iter().zip(aa.iter()) {
                            self.unify_pattern(p, a, subst);
                        }
                    }
                }
            }
            Ty::Named(n, pa) => {
                let rev = match actual {
                    Ty::Struct(cn, _) | Ty::Enum(cn, _) => self.mono_rev.get(cn).cloned(),
                    _ => None,
                };
                if let Some((_, abase, aargs)) = rev {
                    if abase == *n && pa.len() == aargs.len() {
                        for (p, a) in pa.iter().zip(aargs.iter()) {
                            self.unify_pattern(p, a, subst);
                        }
                    }
                }
            }
            Ty::Fn(pa, pr) => {
                if let Ty::Fn(aa, ar) = actual {
                    if pa.len() == aa.len() {
                        for (p, a) in pa.iter().zip(aa.iter()) {
                            self.unify_pattern(p, a, subst);
                        }
                        self.unify_pattern(pr, ar, subst);
                    }
                }
            }
            _ => {}
        }
    }

    fn subst_partial(&self, pat: &Ty, subst: &HashMap<String, Ty>) -> Option<Ty> {
        match pat {
            Ty::Var(n) => subst.get(n).cloned(),
            Ty::Vec(t) => Some(Ty::Vec(Box::new(self.subst_partial(t, subst)?))),
            Ty::Map(k, v) => Some(Ty::Map(
                Box::new(self.subst_partial(k, subst)?),
                Box::new(self.subst_partial(v, subst)?),
            )),
            Ty::Array(t, n) => Some(Ty::Array(Box::new(self.subst_partial(t, subst)?), *n)),
            Ty::Named(n, args) => {
                let a: Option<Vec<Ty>> = args.iter().map(|x| self.subst_partial(x, subst)).collect();
                Some(Ty::Named(n.clone(), a?))
            }
            Ty::Enum(n, args) => {
                let a: Option<Vec<Ty>> = args.iter().map(|x| self.subst_partial(x, subst)).collect();
                Some(Ty::Enum(n.clone(), a?))
            }
            Ty::Fn(args, ret) => {
                let a: Option<Vec<Ty>> = args.iter().map(|x| self.subst_partial(x, subst)).collect();
                Some(Ty::Fn(a?, Box::new(self.subst_partial(ret, subst)?)))
            }
            _ => Some(pat.clone()),
        }
    }

    fn solve_all(
        &self,
        params: &[TypeParam],
        subst: &HashMap<String, Ty>,
    ) -> Option<Vec<Ty>> {
        let mut out = Vec::new();
        for p in params {
            out.push(subst.get(&p.name)?.clone());
        }
        Some(out)
    }

    fn block(&mut self, b: &mut Block) {
        self.scopes.push(HashMap::new());
        let mut diverged = false;
        for s in &mut b.stmts {
            if self.diags.len() >= MAX_DIAGS {
                break;
            }
            if diverged {
                self.push(Diag::warning(
                    "E0313",
                    "unreachable statement after a diverging statement",
                    stmt_span(s),
                ));
                continue;
            }
            self.stmt(s);
            if stmt_diverges(s) {
                diverged = true;
            }
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { name, mutable, ty_ann, init, span } => {
                let empty = HashMap::new();
                let ann = ty_ann
                    .as_ref()
                    .map(|t| self.resolve_ty(t, &empty, *span));
                let init_ty = self.expr(init, ann.as_ref());
                let ty = if let Some(a) = ann {
                    if !init_ty.is_error() && !a.is_error() && a != init_ty {
                        self.push(Diag::new(
                            "E0303",
                            format!(
                                "cannot initialize `{name}` of type `{}` with value of type `{}`",
                                a.name(),
                                init_ty.name()
                            ),
                            *span,
                        ));
                    }
                    a
                } else {
                    init_ty
                };
                let duplicate = self.scopes.last().unwrap().contains_key(name.as_str());
                if duplicate {
                    self.push(Diag::new(
                        "E0301",
                        format!("`{name}` is already declared in this scope"),
                        *span,
                    ));
                } else {
                    self.scopes
                        .last_mut()
                        .unwrap()
                        .insert(name.clone(), Var { ty, mutable: *mutable });
                }
            }
            Stmt::Assign { target, value, span } => {
                let target_ty = self.check_place(target);
                let vty = self.expr(value, if target_ty.is_error() { None } else { Some(&target_ty) });
                if !target_ty.is_error() && !vty.is_error() && target_ty != vty {
                    self.push(Diag::new(
                        "E0303",
                        format!(
                            "cannot assign `{}` to target of type `{}`",
                            vty.name(),
                            target_ty.name()
                        ),
                        *span,
                    ));
                }
            }
            Stmt::If { cond, then, els, span } => {
                let cty = self.expr(cond, None);
                if cty != Ty::Bool && !cty.is_error() {
                    self.push(Diag::new(
                        "E0304",
                        format!("`if` condition must be `bool`, found `{}`", cty.name()),
                        *span,
                    ));
                }
                self.block(then);
                if let Some(e) = els {
                    self.block(e);
                }
            }
            Stmt::While { cond, body, span } => {
                let cty = self.expr(cond, None);
                if cty != Ty::Bool && !cty.is_error() {
                    self.push(Diag::new(
                        "E0305",
                        format!("`while` condition must be `bool`, found `{}`", cty.name()),
                        *span,
                    ));
                }
                self.block(body);
            }
            Stmt::Match { scrutinee, arms, span } => {
                let sty = self.expr(scrutinee, None);
                for arm in arms.iter_mut() {
                    let mut bindings: Vec<(String, Ty)> = Vec::new();
                    let mut seen_bindings = HashSet::new();
                    self.check_pattern(&mut arm.pattern, &sty, &mut bindings, &mut seen_bindings);
                    self.scopes.push(HashMap::new());
                    for (name, ty) in bindings {
                        self.scopes
                            .last_mut()
                            .unwrap()
                            .insert(name, Var { ty, mutable: false });
                    }
                    self.block(&mut arm.body);
                    self.scopes.pop();
                }
                let pats: Vec<&Pattern> = arms.iter().map(|a| &a.pattern).collect();
                if !sty.is_error() && !self.is_exhaustive(&sty, &pats) {
                    self.push(Diag::new(
                        "E0307",
                        format!("non-exhaustive match on type `{}`", sty.name()),
                        *span,
                    ));
                }
            }
            Stmt::Return { value, span } => {
                let expected = self.ret.clone();
                let ty = match value {
                    Some(e) => self.expr(e, Some(&expected)),
                    None => Ty::Unit,
                };
                if !ty.is_error() && ty != self.ret {
                    self.push(Diag::new(
                        "E0306",
                        format!("return type mismatch: expected `{}`, found `{}`", self.ret.name(), ty.name()),
                        *span,
                    ));
                }
            }
            Stmt::Expr(e) => {
                self.expr(e, None);
            }
        }
    }

    fn check_place(&mut self, target: &mut Expr) -> Ty {
        let span = target.span;
        let ty = match &mut target.kind {
            ExprKind::Var(name) => {
                let info = match self.lookup(name.as_str()) {
                    Some(v) => Some(v.clone()),
                    None => {
                        self.push(Diag::new("E0201", format!("undefined variable `{name}`"), span));
                        None
                    }
                };
                match info {
                    Some(info) => {
                        if !info.mutable {
                            self.push(Diag::new(
                                "E0302",
                                format!("cannot mutate immutable `{name}` (declared with `let`)"),
                                span,
                            ));
                        }
                        info.ty
                    }
                    None => Ty::Error,
                }
            }
            ExprKind::Field { base, field } => {
                let bty = self.check_place(base);
                if let Ty::Struct(name, _) = &bty {
                    if let Some(fields) = self.struct_fields(name) {
                        if let Some((_, fty)) = fields.iter().find(|(n, _)| n == field) {
                            fty.clone()
                        } else {
                            self.push(Diag::new(
                                "E0404",
                                format!("struct `{name}` has no field `{field}`"),
                                span,
                            ));
                            Ty::Error
                        }
                    } else {
                        Ty::Error
                    }
                } else if !bty.is_error() {
                    self.push(Diag::new(
                        "E0404",
                        format!("cannot access field `{field}` on `{}`", bty.name()),
                        span,
                    ));
                    Ty::Error
                } else {
                    Ty::Error
                }
            }
            ExprKind::Index { base, index } => {
                let bty = self.check_place(base);
                let ity = self.expr(index, Some(&Ty::I64));
                if ity != Ty::I64 && !ity.is_error() {
                    self.push(Diag::new(
                        "E0405",
                        format!("index must be `i64`, found `{}`", ity.name()),
                        index.span,
                    ));
                }
                match bty {
                    Ty::Array(elem, _) => *elem,
                    Ty::Vec(elem) => *elem,
                    Ty::Error => Ty::Error,
                    other => {
                        self.push(Diag::new(
                            "E0405",
                            format!("type `{}` cannot be indexed", other.name()),
                            span,
                        ));
                        Ty::Error
                    }
                }
            }
            _ => {
                self.push(Diag::new("E0310", "invalid assignment target", span));
                Ty::Error
            }
        };
        target.ty = ty.clone();
        ty
    }

    fn check_pattern(
        &mut self,
        pat: &mut Pattern,
        ty: &Ty,
        bindings: &mut Vec<(String, Ty)>,
        seen: &mut HashSet<String>,
    ) {
        if ty.is_error() {
            return;
        }
        match pat {
            Pattern::Wild(_) => {}
            Pattern::Binding(name, span) => {
                if !seen.insert(name.clone()) {
                    self.push(Diag::new(
                        "E0311",
                        format!("duplicate pattern binding `{name}`"),
                        *span,
                    ));
                } else {
                    bindings.push((name.clone(), ty.clone()));
                }
            }
            Pattern::Int(_, span) => {
                if *ty != Ty::I64 {
                    self.push(Diag::new(
                        "E0308",
                        format!("integer pattern cannot match `{}`", ty.name()),
                        *span,
                    ));
                }
            }
            Pattern::Float(_, span) => {
                if *ty != Ty::F64 {
                    self.push(Diag::new(
                        "E0308",
                        format!("float pattern cannot match `{}`", ty.name()),
                        *span,
                    ));
                }
            }
            Pattern::Bool(_, span) => {
                if *ty != Ty::Bool {
                    self.push(Diag::new(
                        "E0308",
                        format!("bool pattern cannot match `{}`", ty.name()),
                        *span,
                    ));
                }
            }
            Pattern::Str(_, span) => {
                if *ty != Ty::String {
                    self.push(Diag::new(
                        "E0308",
                        format!("string pattern cannot match `{}`", ty.name()),
                        *span,
                    ));
                }
            }
            Pattern::Enum { enum_path, variant, subs, span } => {
                match ty {
                    Ty::Enum(ename, args) => {
                        let mut pat_enum = enum_path.join("::");
                        if pat_enum != *ename {
                            if let Some((MonoKind::Enum, base, _)) = self.mono_rev.get(ename).cloned() {
                                if pat_enum == base {
                                    enum_path.clear();
                                    enum_path.push(ename.clone());
                                    pat_enum = ename.clone();
                                }
                            }
                        }
                        if pat_enum != *ename {
                            self.push(Diag::new(
                                "E0308",
                                format!("pattern expects enum `{pat_enum}` but scrutinee is `{ename}`"),
                                *span,
                            ));
                            return;
                        }
                        let Some(variants) = self.enum_variants(ename, args) else {
                            return;
                        };
                        let Some((_, fields)) = variants.iter().find(|(n, _)| n == variant) else {
                            self.push(Diag::new(
                                "E0407",
                                format!("unknown variant `{variant}` for enum `{ename}`"),
                                *span,
                            ));
                            return;
                        };
                        let fields = fields.clone();
                        if fields.len() != subs.len() {
                            self.push(Diag::new(
                                "E0408",
                                format!(
                                    "variant `{variant}` expects {} field(s), pattern has {}",
                                    fields.len(),
                                    subs.len()
                                ),
                                *span,
                            ));
                            return;
                        }
                        for (sub, fty) in subs.iter_mut().zip(fields.iter()) {
                            self.check_pattern(sub, fty, bindings, seen);
                        }
                    }
                    other => {
                        self.push(Diag::new(
                            "E0308",
                            format!("enum pattern cannot match `{}`", other.name()),
                            *span,
                        ));
                    }
                }
            }
        }
    }

    fn is_exhaustive(&self, ty: &Ty, pats: &[&Pattern]) -> bool {
        if pats.iter().any(|p| matches!(p, Pattern::Wild(_) | Pattern::Binding(_, _))) {
            return true;
        }
        match ty {
            Ty::Bool => {
                let mut seen_t = false;
                let mut seen_f = false;
                for p in pats {
                    if let Pattern::Bool(true, _) = p {
                        seen_t = true;
                    }
                    if let Pattern::Bool(false, _) = p {
                        seen_f = true;
                    }
                }
                seen_t && seen_f
            }
            Ty::Enum(ename, args) => {
                let Some(variants) = self.enum_variants(ename, args) else {
                    return false;
                };
                for (vname, fields) in variants {
                    let arms: Vec<&Pattern> = pats
                        .iter()
                        .copied()
                        .filter(|p| {
                            matches!(p, Pattern::Enum { variant, enum_path, .. }
                                if *variant == vname
                                    && (enum_path.join("::") == *ename
                                        || self
                                            .mono_rev
                                            .get(ename)
                                            .map(|(_, b, _)| *b == enum_path.join("::"))
                                            .unwrap_or(false)))
                        })
                        .collect();
                    if arms.is_empty() {
                        return false;
                    }
                    if fields.is_empty() {
                        continue;
                    }
                    for (i, fty) in fields.iter().enumerate() {
                        let subpats: Vec<&Pattern> = arms
                            .iter()
                            .filter_map(|p| match p {
                                Pattern::Enum { subs, .. } => subs.get(i),
                                _ => None,
                            })
                            .collect();
                        if !self.is_exhaustive(fty, &subpats) {
                            return false;
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn expr(&mut self, e: &mut Expr, expected: Option<&Ty>) -> Ty {
        let ty = self.expr_inner(e, expected);
        e.ty = ty.clone();
        ty
    }

    fn expr_inner(&mut self, e: &mut Expr, expected: Option<&Ty>) -> Ty {
        if self.diags.len() >= MAX_DIAGS {
            return Ty::Error;
        }
        let span = e.span;
        match &mut e.kind {
            ExprKind::Int(_) => Ty::I64,
            ExprKind::Float(_) => Ty::F64,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Str(_) => Ty::String,
            ExprKind::Var(name) => match self.lookup(name.as_str()) {
                Some(v) => v.ty.clone(),
                None => {
                    self.push(Diag::new("E0201", format!("undefined variable `{name}`"), span));
                    Ty::Error
                }
            },
            ExprKind::Path(path) => self.check_enum_unit_path(path, expected, span),
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner, None);
                if t.is_error() {
                    return Ty::Error;
                }
                match *op {
                    UnOp::Neg => {
                        if matches!(t, Ty::I64 | Ty::F64) {
                            t
                        } else {
                            self.push(Diag::new(
                                "E0402",
                                format!("cannot negate `{}`", t.name()),
                                span,
                            ));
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
                                span,
                            ));
                            Ty::Error
                        }
                    }
                }
            }
            ExprKind::Binary(op, l, r) => {
                let lt = self.expr(l, None);
                let rt = self.expr(r, if lt.is_error() { None } else { Some(&lt) });
                if lt.is_error() || rt.is_error() {
                    return Ty::Error;
                }
                use BinOp::*;
                let res = match *op {
                    Add => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64 | Ty::String) {
                            Some(lt.clone())
                        } else {
                            None
                        }
                    }
                    Sub | Mul | Div => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64) {
                            Some(lt.clone())
                        } else {
                            None
                        }
                    }
                    Rem | RemPos | RemPosFold | AddNonWrap => {
                        if lt == Ty::I64 && rt == Ty::I64 {
                            Some(Ty::I64)
                        } else {
                            None
                        }
                    }
                    Lt | Le | Gt | Ge => {
                        if lt == rt && matches!(lt, Ty::I64 | Ty::F64 | Ty::String) {
                            Some(Ty::Bool)
                        } else {
                            None
                        }
                    }
                    Eq | Ne => {
                        if lt == rt && self.eq_supported(&lt, &mut HashSet::new()) {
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
                        if matches!(op, Eq | Ne)
                            && lt == rt
                            && !self.eq_supported(&lt, &mut HashSet::new())
                        {
                            self.push(Diag::new(
                                "E0409",
                                format!("type `{}` does not support equality", lt.name()),
                                span,
                            ));
                        } else {
                            self.push(Diag::new(
                                "E0401",
                                format!(
                                    "operator `{}` cannot apply to `{}` and `{}`",
                                    op.sym(),
                                    lt.name(),
                                    rt.name()
                                ),
                                span,
                            ));
                        }
                        Ty::Error
                    }
                }
            }
            ExprKind::Call { path, args } => self.check_call(path, args, expected, span),
            ExprKind::Field { base, field } => {
                let bty = self.expr(base, None);
                if bty.is_error() {
                    return Ty::Error;
                }
                if let Ty::Struct(name, _) = &bty {
                    if let Some(fields) = self.struct_fields(name) {
                        if let Some((_, fty)) = fields.iter().find(|(n, _)| n == field) {
                            return fty.clone();
                        }
                    }
                    self.push(Diag::new(
                        "E0404",
                        format!("struct `{name}` has no field `{field}`"),
                        span,
                    ));
                    Ty::Error
                } else {
                    self.push(Diag::new(
                        "E0404",
                        format!("cannot access field `{field}` on `{}`", bty.name()),
                        span,
                    ));
                    Ty::Error
                }
            }
            ExprKind::Index { base, index } => {
                let bty = self.expr(base, None);
                let ity = self.expr(index, Some(&Ty::I64));
                if !ity.is_error() && ity != Ty::I64 {
                    self.push(Diag::new(
                        "E0405",
                        format!("index must be `i64`, found `{}`", ity.name()),
                        index.span,
                    ));
                }
                match bty {
                    Ty::Array(elem, _) => *elem,
                    Ty::Vec(elem) => *elem,
                    Ty::Error => Ty::Error,
                    other => {
                        self.push(Diag::new(
                            "E0405",
                            format!("type `{}` cannot be indexed", other.name()),
                            span,
                        ));
                        Ty::Error
                    }
                }
            }
            ExprKind::Try(inner) => {
                let ity = self.expr(inner, None);
                if ity.is_error() {
                    return Ty::Error;
                }
                let Ty::Enum(name, args) = &ity else {
                    self.push(Diag::new(
                        "E0410",
                        format!("`?` requires a `Result`, found `{}`", ity.name()),
                        span,
                    ));
                    return Ty::Error;
                };
                if name != "Result" || args.len() != 2 {
                    self.push(Diag::new(
                        "E0410",
                        format!("`?` requires a `Result`, found `{}`", ity.name()),
                        span,
                    ));
                    return Ty::Error;
                }
                let inner_err = args[1].clone();
                let ok_ty = args[0].clone();
                match &self.ret {
                    Ty::Enum(rname, rargs) if rname == "Result" && rargs.len() == 2 => {
                        if rargs[1] != inner_err {
                            self.push(Diag::new(
                                "E0410",
                                format!(
                                    "`?` error type `{}` does not match function error type `{}`",
                                    inner_err.name(),
                                    rargs[1].name()
                                ),
                                span,
                            ));
                            Ty::Error
                        } else {
                            ok_ty
                        }
                    }
                    _ => {
                        self.push(Diag::new(
                            "E0410",
                            "`?` is only valid in a function returning `Result`",
                            span,
                        ));
                        Ty::Error
                    }
                }
            }
            ExprKind::StructLit { name, fields } => self.check_struct_lit(name, fields, expected, span),
            ExprKind::ArrayLit(elems) => {
                let expected_elem = match expected {
                    Some(Ty::Array(t, _)) => Some((**t).clone()),
                    Some(Ty::Vec(t)) => Some((**t).clone()),
                    _ => None,
                };
                let mut elem_ty: Option<Ty> = None;
                for el in elems.iter_mut() {
                    let exp = elem_ty.as_ref().or(expected_elem.as_ref());
                    let t = self.expr(el, exp);
                    if let Some(prev) = &elem_ty {
                        if !t.is_error() && !prev.is_error() && *prev != t {
                            self.push(Diag::new(
                                "E0401",
                                format!(
                                    "array elements must have the same type, found `{}` and `{}`",
                                    prev.name(),
                                    t.name()
                                ),
                                el.span,
                            ));
                        }
                    } else {
                        elem_ty = Some(t);
                    }
                }
                let t = elem_ty.or(expected_elem).unwrap_or(Ty::Error);
                if t.is_error() && elems.is_empty() {
                    self.push(Diag::new(
                        "E0403",
                        "cannot infer element type of empty array; add a type annotation",
                        span,
                    ));
                }
                Ty::Array(Box::new(t), elems.len())
            }
            ExprKind::ArrayRepeat(elem, n) => {
                let expected_elem = match expected {
                    Some(Ty::Array(t, _)) => Some((**t).clone()),
                    _ => None,
                };
                let t = self.expr(elem, expected_elem.as_ref());
                Ty::Array(Box::new(t), *n)
            }
            ExprKind::Closure { params, ret, body, captures } => {
                self.check_closure(params, ret, body, captures, span)
            }
        }
    }

    fn check_closure(
        &mut self,
        params: &mut [(String, Ty, Span)],
        ret: &mut Ty,
        body: &mut Block,
        captures: &mut Vec<(String, Ty)>,
        span: Span,
    ) -> Ty {
        let empty = HashMap::new();
        let mut ptypes = Vec::new();
        let mut pnames = HashSet::new();
        for (pname, pty, pspan) in params.iter_mut() {
            if !pnames.insert(pname.clone()) {
                self.push(Diag::new(
                    "E0110",
                    format!("duplicate parameter `{pname}`"),
                    *pspan,
                ));
            }
            let t = self.resolve_ty(pty, &empty, *pspan);
            *pty = t.clone();
            ptypes.push(t);
        }
        let ret_ty = self.resolve_ty(ret, &empty, span);
        *ret = ret_ty.clone();
        let mut bound: HashSet<String> = pnames.clone();
        let mut free = Vec::new();
        free_block(body, &mut bound, &mut free);
        let mut seen = HashSet::new();
        let mut caps = Vec::new();
        for (name, _) in free {
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(v) = self.lookup(&name) {
                caps.push((name, v.ty.clone()));
            }
        }
        *captures = caps.clone();
        let mut scope = HashMap::new();
        for (n, t) in &caps {
            scope.insert(n.clone(), Var { ty: t.clone(), mutable: false });
        }
        for (pname, pty, _) in params.iter() {
            scope.insert(pname.clone(), Var { ty: pty.clone(), mutable: false });
        }
        let saved_ret = std::mem::replace(&mut self.ret, ret_ty.clone());
        self.scopes.push(scope);
        let before = self.diags.len();
        self.block(body);
        self.scopes.pop();
        self.ret = saved_ret;
        let had_errors = self.diags.len() > before
            && self.diags[before..].iter().any(|d| d.severity == crate::Severity::Error);
        if ret_ty != Ty::Unit && !block_diverges(body) && !had_errors {
            self.push(Diag::new(
                "E0104",
                "closure may finish without returning a value",
                span,
            ));
        }
        Ty::Fn(ptypes, Box::new(ret_ty))
    }

    fn check_struct_lit(
        &mut self,
        name: &mut String,
        fields: &mut [(String, Expr, Span)],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        let mut concrete = name.clone();
        if self.generic_structs.contains_key(name.as_str()) {
            let tmpl = self.generic_structs.get(name.as_str()).cloned().unwrap();
            if let Some(Ty::Struct(en, _)) = expected {
                if self
                    .mono_rev
                    .get(en)
                    .map(|(k, b, _)| *k == MonoKind::Struct && b == name.as_str())
                    .unwrap_or(false)
                {
                    concrete = en.clone();
                } else {
                    self.push(Diag::new(
                        "E0204",
                        format!("expected `{}` does not match struct `{name}`", expected.unwrap().name()),
                        span,
                    ));
                    return Ty::Error;
                }
            } else {
                // Infer type arguments from field value types.
                let mut seen = HashSet::new();
                let mut provided = HashSet::new();
                let mut actuals: Vec<(String, Ty, Span)> = Vec::new();
                for (fname, fexpr, fspan) in fields.iter_mut() {
                    if !seen.insert(fname.clone()) {
                        self.push(Diag::new(
                            "E0412",
                            format!("duplicate field `{fname}` in struct literal"),
                            *fspan,
                        ));
                    }
                    let actual = self.expr(fexpr, None);
                    actuals.push((fname.clone(), actual, *fspan));
                    provided.insert(fname.clone());
                }
                let mut subst = HashMap::new();
                for (fname, fty, _) in &tmpl.fields {
                    if let Some((_, actual, _)) = actuals.iter().find(|(n, _, _)| n == fname) {
                        self.unify_pattern(fty, actual, &mut subst);
                    }
                }
                let type_args = if let Some(a) = self.solve_all(&tmpl.type_params, &subst) {
                    a
                } else {
                    self.push(Diag::new(
                        "E0403",
                        format!("cannot infer type arguments of `{name}`; add a type annotation"),
                        span,
                    ));
                    return Ty::Error;
                };
                let cname = self.instantiate_struct(name.as_str(), &type_args, span);
                if cname == "$error" {
                    return Ty::Error;
                }
                concrete = cname;
                let concrete_fields = self.struct_fields(&concrete).unwrap_or_default();
                for (fname, actual, fspan) in &actuals {
                    if let Some((_, exp)) = concrete_fields.iter().find(|(n, _)| n == fname) {
                        if !actual.is_error() && *actual != *exp {
                            self.push(Diag::new(
                                "E0204",
                                format!(
                                    "field `{fname}` expects `{}`, found `{}`",
                                    exp.name(),
                                    actual.name()
                                ),
                                *fspan,
                            ));
                        }
                    }
                }
                *name = concrete.clone();
                return Ty::Struct(concrete, Vec::new());
            }
        }
        let Some(def_fields) = self.struct_fields(&concrete) else {
            self.push(Diag::new("E0406", format!("unknown struct `{name}`"), span));
            return Ty::Error;
        };
        let mut seen = HashSet::new();
        let mut provided = HashSet::new();
        for (fname, fexpr, fspan) in fields.iter_mut() {
            if !seen.insert(fname.clone()) {
                self.push(Diag::new(
                    "E0412",
                    format!("duplicate field `{fname}` in struct literal"),
                    *fspan,
                ));
            }
            let expected_ty = def_fields.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone());
            if expected_ty.is_none() {
                self.push(Diag::new(
                    "E0412",
                    format!("struct `{name}` has no field `{fname}`"),
                    *fspan,
                ));
            }
            let actual = self.expr(fexpr, expected_ty.as_ref());
            if let Some(exp) = expected_ty {
                if !actual.is_error() && actual != exp {
                    self.push(Diag::new(
                        "E0204",
                        format!(
                            "field `{fname}` of `{name}` expects `{}`, found `{}`",
                            exp.name(),
                            actual.name()
                        ),
                        *fspan,
                    ));
                }
            }
            provided.insert(fname.clone());
        }
        for (fname, _) in &def_fields {
            if !provided.contains(fname) {
                self.push(Diag::new(
                    "E0412",
                    format!("missing field `{fname}` in struct literal `{name}`"),
                    span,
                ));
            }
        }
        *name = concrete.clone();
        Ty::Struct(concrete, Vec::new())
    }

    fn check_enum_unit_path(
        &mut self,
        path: &mut [String],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        if path.len() < 2 {
            self.push(Diag::new("E0202", format!("undefined name `{}`", path.join("::")), span));
            return Ty::Error;
        }
        let base = path[0].clone();
        let variant = path[path.len() - 1].clone();
        if base == "Option" || base == "Result" {
            let args = match expected {
                Some(Ty::Enum(n, a)) if n == &base => a.clone(),
                _ => {
                    self.push(Diag::new(
                        "E0403",
                        format!("cannot infer type of `{base}`; add a type annotation"),
                        span,
                    ));
                    return Ty::Error;
                }
            };
            let Some(vars) = self.enum_variants(&base, &args) else { return Ty::Error };
            let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{base}`"),
                    span,
                ));
                return Ty::Error;
            };
            if !fields.is_empty() {
                self.push(Diag::new(
                    "E0408",
                    format!("variant `{variant}` expects {} argument(s), found 0", fields.len()),
                    span,
                ));
                return Ty::Error;
            }
            return Ty::Enum(base, args);
        }
        if let Some(tmpl) = self.generic_enums.get(&base).cloned() {
            let Some(Ty::Enum(en, _)) = expected else {
                self.push(Diag::new(
                    "E0403",
                    format!("cannot infer type arguments of `{base}`; add a type annotation"),
                    span,
                ));
                return Ty::Error;
            };
            if !self
                .mono_rev
                .get(en)
                .map(|(k, b, _)| *k == MonoKind::Enum && *b == base)
                .unwrap_or(false)
            {
                self.push(Diag::new(
                    "E0308",
                    format!("expected `{}` does not match enum `{base}`", en),
                    span,
                ));
                return Ty::Error;
            }
            let concrete = en.clone();
            let Some(vars) = self.enum_variants(&concrete, &[]) else { return Ty::Error };
            let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{}`", tmpl.name),
                    span,
                ));
                return Ty::Error;
            };
            if !fields.is_empty() {
                self.push(Diag::new(
                    "E0408",
                    format!("variant `{variant}` expects {} argument(s), found 0", fields.len()),
                    span,
                ));
                return Ty::Error;
            }
            path[0] = concrete.clone();
            return Ty::Enum(concrete, Vec::new());
        }
        if self.enums.contains_key(&base) {
            let Some(vars) = self.enum_variants(&base, &[]) else { return Ty::Error };
            let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{base}`"),
                    span,
                ));
                return Ty::Error;
            };
            if !fields.is_empty() {
                self.push(Diag::new(
                    "E0408",
                    format!("variant `{variant}` expects {} argument(s), found 0", fields.len()),
                    span,
                ));
                return Ty::Error;
            }
            return Ty::Enum(base, Vec::new());
        }
        self.push(Diag::new("E0202", format!("undefined enum `{base}`"), span));
        Ty::Error
    }

    fn check_trait_call(
        &mut self,
        trait_name: &str,
        method: &str,
        path: &mut Vec<String>,
        args: &mut [Expr],
        span: Span,
    ) -> Ty {
        let Some(tdef) = self.trait_defs.get(trait_name).cloned() else {
            return Ty::Error;
        };
        let Some(tm) = tdef.methods.iter().find(|m| m.name == method).cloned() else {
            self.push(Diag::new(
                "E0904",
                format!("trait `{trait_name}` has no method `{method}`"),
                span,
            ));
            return Ty::Error;
        };
        if args.len() != tm.params.len() {
            self.push(Diag::new(
                "E0203",
                format!(
                    "trait method `{trait_name}::{method}` expects {} argument(s), found {}",
                    tm.params.len(),
                    args.len()
                ),
                span,
            ));
            for a in args.iter_mut() {
                self.expr(a, None);
            }
            return Ty::Error;
        }
        if args.is_empty() {
            return Ty::Error;
        }
        let self_ty = self.expr(&mut args[0], None);
        if self_ty.is_error() {
            for a in args.iter_mut().skip(1) {
                self.expr(a, None);
            }
            return Ty::Error;
        }
        let mut subst = HashMap::new();
        subst.insert("Self".to_string(), self_ty.clone());
        let mut params = Vec::new();
        for (_, pty, pspan) in &tm.params {
            let st = subst_ty_vars(pty, &subst);
            params.push(self.resolve_ty(&st, &HashMap::new(), *pspan));
        }
        let ret = {
            let st = subst_ty_vars(&tm.ret, &subst);
            self.resolve_ty(&st, &HashMap::new(), tm.span)
        };
        let mut bad = false;
        for (i, a) in args.iter_mut().enumerate().skip(1) {
            let exp = &params[i];
            let at = self.expr(a, Some(exp));
            if !at.is_error() && at != *exp {
                bad = true;
                self.push(Diag::new(
                    "E0204",
                    format!(
                        "argument {} of `{trait_name}::{method}`: expected `{}`, found `{}`",
                        i + 1,
                        exp.name(),
                        at.name()
                    ),
                    a.span,
                ));
            } else if at.is_error() {
                bad = true;
            }
        }
        if bad {
            return Ty::Error;
        }
        let Some(entry) = self.impls.get(&(trait_name.to_string(), self_ty.clone())) else {
            self.push(Diag::new(
                "E0907",
                format!(
                    "no impl of trait `{trait_name}` for type `{}`",
                    self_ty.name()
                ),
                span,
            ));
            return Ty::Error;
        };
        let Some(im) = entry.methods.get(method) else {
            self.push(Diag::new(
                "E0907",
                format!(
                    "no impl of trait `{trait_name}` for type `{}`",
                    self_ty.name()
                ),
                span,
            ));
            return Ty::Error;
        };
        let cname = im.concrete_name.clone();
        let _ = self.reach_concrete(&cname, span);
        path.clear();
        path.push(cname);
        ret
    }

    fn check_enum_constructor(
        &mut self,
        path: &mut Vec<String>,
        args: &mut [Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        let base = path[0].clone();
        let variant = path[1].clone();
        if base == "Option" || base == "Result" {
            let mut enum_args: Vec<Ty> = match expected {
                Some(Ty::Enum(n, a)) if n == &base => a.clone(),
                _ => Vec::new(),
            };
            if enum_args.is_empty() {
                if base == "Option" {
                    if variant != "Some" {
                        self.push(Diag::new(
                            "E0403",
                            "cannot infer type of `Option`; add a type annotation",
                            span,
                        ));
                        return Ty::Error;
                    }
                    if args.len() != 1 {
                        self.push(Diag::new(
                            "E0203",
                            format!("`Option::Some` expects 1 argument, found {}", args.len()),
                            span,
                        ));
                        return Ty::Error;
                    }
                    let t = self.expr(&mut args[0], None);
                    if t.is_error() {
                        return Ty::Error;
                    }
                    enum_args = vec![t];
                } else {
                    if args.len() != 1 {
                        self.push(Diag::new(
                            "E0203",
                            format!("`Result::{variant}` expects 1 argument, found {}", args.len()),
                            span,
                        ));
                        return Ty::Error;
                    }
                    let t = self.expr(&mut args[0], None);
                    if t.is_error() {
                        return Ty::Error;
                    }
                    self.push(Diag::new(
                        "E0403",
                        "cannot infer type argument of `Result`; add a type annotation",
                        span,
                    ));
                    return Ty::Error;
                }
            }
            let Some(vars) = self.enum_variants(&base, &enum_args) else { return Ty::Error };
            let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{base}`"),
                    span,
                ));
                return Ty::Error;
            };
            let fields = fields.clone();
            if fields.len() != args.len() {
                self.push(Diag::new(
                    "E0203",
                    format!(
                        "variant `{variant}` expects {} argument(s), found {}",
                        fields.len(),
                        args.len()
                    ),
                    span,
                ));
                return Ty::Error;
            }
            let mut bad = false;
            for (i, (arg, fty)) in args.iter_mut().zip(fields.iter()).enumerate() {
                let at = self.expr(arg, Some(fty));
                if at.is_error() {
                    bad = true;
                } else if at != *fty {
                    bad = true;
                    self.push(Diag::new(
                        "E0204",
                        format!(
                            "argument {} of `{base}::{variant}`: expected `{}`, found `{}`",
                            i + 1,
                            fty.name(),
                            at.name()
                        ),
                        arg.span,
                    ));
                }
            }
            if bad {
                return Ty::Error;
            }
            return Ty::Enum(base, enum_args);
        }

        if let Some(tmpl) = self.generic_enums.get(&base).cloned() {
            if let Some(Ty::Enum(en, _)) = expected {
                if self
                    .mono_rev
                    .get(en)
                    .map(|(k, b, _)| *k == MonoKind::Enum && *b == base)
                    .unwrap_or(false)
                {
                    let concrete = en.clone();
                    let Some(vars) = self.enum_variants(&concrete, &[]) else { return Ty::Error };
                    let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                        self.push(Diag::new(
                            "E0407",
                            format!("unknown variant `{variant}` for enum `{base}`"),
                            span,
                        ));
                        return Ty::Error;
                    };
                    let fields = fields.clone();
                    if fields.len() != args.len() {
                        self.push(Diag::new(
                            "E0203",
                            format!(
                                "variant `{variant}` expects {} argument(s), found {}",
                                fields.len(),
                                args.len()
                            ),
                            span,
                        ));
                        return Ty::Error;
                    }
                    let mut bad = false;
                    for (i, (arg, fty)) in args.iter_mut().zip(fields.iter()).enumerate() {
                        let at = self.expr(arg, Some(fty));
                        if at.is_error() {
                            bad = true;
                        } else if at != *fty {
                            bad = true;
                            self.push(Diag::new(
                                "E0204",
                                format!(
                                    "argument {} of `{base}::{variant}`: expected `{}`, found `{}`",
                                    i + 1,
                                    fty.name(),
                                    at.name()
                                ),
                                arg.span,
                            ));
                        }
                    }
                    if bad {
                        return Ty::Error;
                    }
                    path[0] = concrete.clone();
                    return Ty::Enum(concrete, Vec::new());
                } else {
                    self.push(Diag::new(
                        "E0204",
                        format!("expected `{}` does not match enum `{base}`", expected.unwrap().name()),
                        span,
                    ));
                    return Ty::Error;
                }
            }
            let Some(tv) = tmpl.variants.iter().find(|v| v.name == variant).cloned() else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{base}`"),
                    span,
                ));
                return Ty::Error;
            };
            if tv.fields.len() != args.len() {
                self.push(Diag::new(
                    "E0203",
                    format!(
                        "variant `{variant}` expects {} argument(s), found {}",
                        tv.fields.len(),
                        args.len()
                    ),
                    span,
                ));
                return Ty::Error;
            }
            let mut actuals = Vec::new();
            for a in args.iter_mut() {
                actuals.push(self.expr(a, None));
            }
            let mut subst = HashMap::new();
            for (p, a) in tv.fields.iter().zip(actuals.iter()) {
                self.unify_pattern(p, a, &mut subst);
            }
            let type_args = if let Some(a) = self.solve_all(&tmpl.type_params, &subst) {
                a
            } else {
                self.push(Diag::new(
                    "E0403",
                    format!("cannot infer type arguments of `{base}`; add a type annotation"),
                    span,
                ));
                return Ty::Error;
            };
            let cname = self.instantiate_enum(&base, &type_args, span);
            if cname == "$error" {
                return Ty::Error;
            }
            let concrete_fields = self
                .enum_variants(&cname, &[])
                .and_then(|vs| vs.into_iter().find(|(n, _)| n == &variant).map(|(_, f)| f))
                .unwrap_or_default();
            for (i, (actual, exp)) in actuals.iter().zip(concrete_fields.iter()).enumerate() {
                if !actual.is_error() && actual != exp {
                    self.push(Diag::new(
                        "E0204",
                        format!(
                            "argument {} of `{base}::{variant}`: expected `{}`, found `{}`",
                            i + 1,
                            exp.name(),
                            actual.name()
                        ),
                        args[i].span,
                    ));
                }
            }
            path[0] = cname.clone();
            return Ty::Enum(cname, Vec::new());
        }

        if self.enums.contains_key(&base) {
            let Some(vars) = self.enum_variants(&base, &[]) else { return Ty::Error };
            let Some((_, fields)) = vars.iter().find(|(n, _)| n == &variant) else {
                self.push(Diag::new(
                    "E0407",
                    format!("unknown variant `{variant}` for enum `{base}`"),
                    span,
                ));
                return Ty::Error;
            };
            let fields = fields.clone();
            if fields.len() != args.len() {
                self.push(Diag::new(
                    "E0203",
                    format!(
                        "variant `{variant}` expects {} argument(s), found {}",
                        fields.len(),
                        args.len()
                    ),
                    span,
                ));
                return Ty::Error;
            }
            let mut bad = false;
            for (i, (arg, fty)) in args.iter_mut().zip(fields.iter()).enumerate() {
                let at = self.expr(arg, Some(fty));
                if at.is_error() {
                    bad = true;
                } else if at != *fty {
                    bad = true;
                    self.push(Diag::new(
                        "E0204",
                        format!(
                            "argument {} of `{base}::{variant}`: expected `{}`, found `{}`",
                            i + 1,
                            fty.name(),
                            at.name()
                        ),
                        arg.span,
                    ));
                }
            }
            if bad {
                return Ty::Error;
            }
            return Ty::Enum(base, Vec::new());
        }
        self.push(Diag::new(
            "E0202",
            format!("undefined constructor `{base}::{variant}`"),
            span,
        ));
        Ty::Error
    }

    fn check_generic_call(
        &mut self,
        name: &str,
        path: &mut Vec<String>,
        args: &mut [Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        let Some(tmpl) = self.generic_funcs.get(name).cloned() else {
            return Ty::Error;
        };
        if args.len() != tmpl.params.len() {
            self.push(Diag::new(
                "E0203",
                format!(
                    "function `{name}` expects {} argument(s), found {}",
                    tmpl.params.len(),
                    args.len()
                ),
                span,
            ));
            for a in args.iter_mut() {
                self.expr(a, None);
            }
            return Ty::Error;
        }
        let mut subst = HashMap::new();
        if let Some(exp) = expected {
            self.unify_pattern(&tmpl.ret, exp, &mut subst);
        }
        let mut actuals = Vec::new();
        for (i, a) in args.iter_mut().enumerate() {
            let pat = &tmpl.params[i].1;
            let exp_res = self
                .subst_partial(pat, &subst)
                .map(|p| self.resolve_ty(&p, &HashMap::new(), a.span));
            let at = self.expr(a, exp_res.as_ref());
            self.unify_pattern(pat, &at, &mut subst);
            actuals.push(at);
        }
        let Some(type_args) = self.solve_all(&tmpl.type_params, &subst) else {
            self.push(Diag::new(
                "E0403",
                format!("cannot infer type arguments of generic function `{name}`; add an annotation"),
                span,
            ));
            return Ty::Error;
        };
        let subst_map: HashMap<String, Ty> = tmpl
            .type_params
            .iter()
            .zip(type_args.iter())
            .map(|(p, a)| (p.name.clone(), a.clone()))
            .collect();
        let mut bad = false;
        for (i, (p, at)) in tmpl.params.iter().zip(actuals.iter()).enumerate() {
            let raw = subst_ty_vars(&p.1, &subst_map);
            let pt = self.resolve_ty(&raw, &HashMap::new(), args[i].span);
            if pt.is_error() || at.is_error() {
                bad = true;
            } else if *at != pt {
                bad = true;
                self.push(Diag::new(
                    "E0204",
                    format!(
                        "argument {} of `{name}`: expected `{}`, found `{}`",
                        i + 1,
                        pt.name(),
                        at.name()
                    ),
                    args[i].span,
                ));
            }
        }
        if bad {
            return Ty::Error;
        }
        let concrete = self.instantiate_func(name, &type_args, span);
        if concrete == "$error" {
            return Ty::Error;
        }
        path[0] = concrete;
        let ret_raw = subst_ty_vars(&tmpl.ret, &subst_map);
        self.resolve_ty(&ret_raw, &HashMap::new(), span)
    }

    fn check_call(
        &mut self,
        path: &mut Vec<String>,
        args: &mut [Expr],
        expected: Option<&Ty>,
        span: Span,
    ) -> Ty {
        if path.len() == 2 {
            let first = path[0].clone();
            let second = path[1].clone();
            if self.trait_defs.contains_key(&first) {
                return self.check_trait_call(&first, &second, path, args, span);
            }
            if first == "Vec" {
                let expected_elem = match expected {
                    Some(Ty::Vec(t)) => Some((**t).clone()),
                    _ => None,
                };
                let Some(elem) = expected_elem else {
                    self.push(Diag::new(
                        "E0403",
                        "cannot infer element type of `Vec`; add a type annotation",
                        span,
                    ));
                    for a in args.iter_mut() {
                        self.expr(a, None);
                    }
                    return Ty::Error;
                };
                match second.as_str() {
                    "new" => {
                        if !args.is_empty() {
                            self.push(Diag::new(
                                "E0203",
                                format!("`Vec::new` expects 0 arguments, found {}", args.len()),
                                span,
                            ));
                        }
                        return Ty::Vec(Box::new(elem));
                    }
                    "with_capacity" => {
                        if args.len() != 1 {
                            self.push(Diag::new(
                                "E0203",
                                format!(
                                    "`Vec::with_capacity` expects 1 argument, found {}",
                                    args.len()
                                ),
                                span,
                            ));
                            for a in args.iter_mut() {
                                self.expr(a, None);
                            }
                            return Ty::Error;
                        }
                        let t = self.expr(&mut args[0], Some(&Ty::I64));
                        if !t.is_error() && t != Ty::I64 {
                            self.push(Diag::new(
                                "E0204",
                                format!("capacity must be `i64`, found `{}`", t.name()),
                                args[0].span,
                            ));
                        }
                        return Ty::Vec(Box::new(elem));
                    }
                    _ => {
                        self.push(Diag::new(
                            "E0202",
                            format!("undefined constructor `Vec::{second}`"),
                            span,
                        ));
                        return Ty::Error;
                    }
                }
            }
            if first == "Map" {
                let expected_pair = match expected {
                    Some(Ty::Map(k, v)) => Some(((**k).clone(), (**v).clone())),
                    _ => None,
                };
                let Some((k, v)) = expected_pair else {
                    self.push(Diag::new(
                        "E0403",
                        "cannot infer key/value types of `Map`; add a type annotation",
                        span,
                    ));
                    return Ty::Error;
                };
                if second != "new" {
                    self.push(Diag::new(
                        "E0202",
                        format!("undefined constructor `Map::{second}`"),
                        span,
                    ));
                    return Ty::Error;
                }
                if !args.is_empty() {
                    self.push(Diag::new(
                        "E0203",
                        format!("`Map::new` expects 0 arguments, found {}", args.len()),
                        span,
                    ));
                }
                return Ty::Map(Box::new(k), Box::new(v));
            }
            return self.check_enum_constructor(path, args, expected, span);
        }
        if path.len() != 1 {
            self.push(Diag::new(
                "E0202",
                format!("undefined function `{}`", path.join("::")),
                span,
            ));
            for a in args.iter_mut() {
                self.expr(a, None);
            }
            return Ty::Error;
        }
        let name = path[0].clone();
        if is_builtin_fn(&name) {
            return self.check_builtin(&name, args, span);
        }
        if let Some(var) = self.lookup(&name).cloned() {
            if let Ty::Fn(params, ret) = var.ty {
                if params.len() != args.len() {
                    self.push(Diag::new(
                        "E0203",
                        format!(
                            "closure `{name}` expects {} argument(s), found {}",
                            params.len(),
                            args.len()
                        ),
                        span,
                    ));
                    for a in args.iter_mut() {
                        self.expr(a, None);
                    }
                    return Ty::Error;
                }
                let mut bad = false;
                for (p, a) in params.iter().zip(args.iter_mut()) {
                    let at = self.expr(a, Some(p));
                    if at.is_error() {
                        bad = true;
                    } else if at != *p {
                        bad = true;
                        self.push(Diag::new(
                            "E0204",
                            format!(
                                "argument of closure `{name}`: expected `{}`, found `{}`",
                                p.name(),
                                at.name()
                            ),
                            a.span,
                        ));
                    }
                }
                return if bad { Ty::Error } else { *ret };
            }
        }
        let sig_opt = if self.sigs.contains_key(&name) || self.concrete_raw.contains_key(&name) {
            self.reach_concrete(&name, span)
        } else {
            None
        };
        if let Some(sig) = sig_opt {
            if sig.params.len() != args.len() {
                self.push(Diag::new(
                    "E0203",
                    format!(
                        "function `{name}` expects {} argument(s), found {}",
                        sig.params.len(),
                        args.len()
                    ),
                    span,
                ));
                for a in args.iter_mut() {
                    self.expr(a, None);
                }
                return Ty::Error;
            }
            let mut bad = false;
            for (i, (p, a)) in sig.params.iter().zip(args.iter_mut()).enumerate() {
                let at = self.expr(a, Some(p));
                if at.is_error() {
                    bad = true;
                } else if at != *p {
                    bad = true;
                    self.push(Diag::new(
                        "E0204",
                        format!(
                            "argument {} of `{name}`: expected `{}`, found `{}`",
                            i + 1,
                            p.name(),
                            at.name()
                        ),
                        a.span,
                    ));
                }
            }
            return if bad { Ty::Error } else { sig.ret };
        }
        if self.generic_funcs.contains_key(&name) {
            return self.check_generic_call(&name, path, args, expected, span);
        }
        self.push(Diag::new("E0202", format!("undefined function `{name}`"), span));
        for a in args.iter_mut() {
            self.expr(a, None);
        }
        Ty::Error
    }

    fn check_mut_receiver(&mut self, expr: &Expr, fname: &str) -> Option<Ty> {
        let ExprKind::Var(name) = &expr.kind else {
            self.push(Diag::new(
                "E0309",
                format!("mutating function `{fname}` requires a mutable variable receiver"),
                expr.span,
            ));
            return None;
        };
        let info = match self.lookup(name.as_str()) {
            Some(v) => v.clone(),
            None => return None,
        };
        if !info.mutable {
            self.push(Diag::new(
                "E0302",
                format!("cannot mutate immutable `{name}` (declared with `let`)"),
                expr.span,
            ));
        }
        Some(info.ty.clone())
    }

    fn check_builtin(&mut self, name: &str, args: &mut [Expr], span: Span) -> Ty {
        let mut arity = |this: &mut Self, n: usize| -> bool {
            if args.len() != n {
                this.push(Diag::new(
                    "E0203",
                    format!("`{name}` expects {n} argument(s), found {}", args.len()),
                    span,
                ));
                for a in args.iter_mut() {
                    this.expr(a, None);
                }
                false
            } else {
                true
            }
        };
        match name {
            "print" | "eprint" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let t = self.expr(&mut args[0], None);
                if t.is_error() {
                    return Ty::Error;
                }
                if matches!(t, Ty::I64 | Ty::F64 | Ty::Bool | Ty::String) {
                    Ty::Unit
                } else {
                    self.push(Diag::new(
                        "E0204",
                        format!("`{name}` cannot print a value of type `{}`", t.name()),
                        args[0].span,
                    ));
                    Ty::Error
                }
            }
            "len" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let t = self.expr(&mut args[0], None);
                match t {
                    Ty::String | Ty::Vec(_) | Ty::Array(_, _) | Ty::Map(_, _) => Ty::I64,
                    Ty::Error => Ty::Error,
                    other => {
                        self.push(Diag::new(
                            "E0204",
                            format!("`len` cannot apply to `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "is_empty" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let t = self.expr(&mut args[0], None);
                match t {
                    Ty::String | Ty::Vec(_) | Ty::Array(_, _) | Ty::Map(_, _) => Ty::Bool,
                    Ty::Error => Ty::Error,
                    other => {
                        self.push(Diag::new(
                            "E0204",
                            format!("`is_empty` cannot apply to `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "byte_at" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let s = self.expr(&mut args[0], None);
                let i = self.expr(&mut args[1], Some(&Ty::I64));
                self.expect_ty("byte_at", "string", &s, &Ty::String, args[0].span);
                self.expect_ty("byte_at", "index", &i, &Ty::I64, args[1].span);
                if s.is_error() || i.is_error() { Ty::Error } else { Ty::I64 }
            }
            "slice" => {
                if !arity(self, 3) {
                    return Ty::Error;
                }
                let s = self.expr(&mut args[0], None);
                let a = self.expr(&mut args[1], Some(&Ty::I64));
                let b = self.expr(&mut args[2], Some(&Ty::I64));
                let mut ok = true;
                ok &= self.expect_ty("slice", "string", &s, &Ty::String, args[0].span);
                ok &= self.expect_ty("slice", "start", &a, &Ty::I64, args[1].span);
                ok &= self.expect_ty("slice", "end", &b, &Ty::I64, args[2].span);
                if ok { Ty::String } else { Ty::Error }
            }
            "to_i64" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let s = self.expr(&mut args[0], None);
                if !self.expect_ty("to_i64", "argument", &s, &Ty::String, args[0].span) {
                    return Ty::Error;
                }
                option_ty(Ty::I64)
            }
            "to_f64" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let s = self.expr(&mut args[0], None);
                if !self.expect_ty("to_f64", "argument", &s, &Ty::String, args[0].span) {
                    return Ty::Error;
                }
                option_ty(Ty::F64)
            }
            "from_byte" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let c = self.expr(&mut args[0], Some(&Ty::I64));
                if !self.expect_ty("from_byte", "argument", &c, &Ty::I64, args[0].span) {
                    return Ty::Error;
                }
                Ty::String
            }
            "join" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let v_expected = Ty::Vec(Box::new(Ty::String));
                let v = self.expr(&mut args[0], Some(&v_expected));
                let sep = self.expr(&mut args[1], Some(&Ty::String));
                let mut ok = true;
                match v {
                    Ty::Vec(t) if *t == Ty::String => {}
                    Ty::Error => ok = false,
                    other => {
                        ok = false;
                        self.push(Diag::new(
                            "E0204",
                            format!("`join` expects `Vec<String>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                    }
                }
                ok &= self.expect_ty("join", "separator", &sep, &Ty::String, args[1].span);
                if ok { Ty::String } else { Ty::Error }
            }
            "to_string" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let t = self.expr(&mut args[0], None);
                if t.is_error() {
                    return Ty::Error;
                }
                if matches!(t, Ty::I64 | Ty::F64 | Ty::Bool | Ty::String) {
                    Ty::String
                } else {
                    self.push(Diag::new(
                        "E0204",
                        format!("`to_string` cannot convert `{}`", t.name()),
                        args[0].span,
                    ));
                    Ty::Error
                }
            }
            "get" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Vec(elem) => {
                        let i = self.expr(&mut args[1], Some(&Ty::I64));
                        let ok = self.expect_ty("get", "index", &i, &Ty::I64, args[1].span);
                        if ok { option_ty(*elem) } else { Ty::Error }
                    }
                    Ty::Map(k, v) => {
                        let key = self.expr(&mut args[1], Some(&k));
                        let ok = self.expect_ty("get", "key", &key, &k, args[1].span);
                        if ok { option_ty(*v) } else { Ty::Error }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`get` cannot apply to `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "push" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let recv = self.check_mut_receiver(&args[0], "push");
                let first = self.expr(&mut args[0], None);
                let _ = recv;
                match first {
                    Ty::Vec(elem) => {
                        let x = self.expr(&mut args[1], Some(&elem));
                        if !x.is_error() && x != *elem {
                            self.push(Diag::new(
                                "E0204",
                                format!("`push` expects `{}`, found `{}`", elem.name(), x.name()),
                                args[1].span,
                            ));
                            Ty::Error
                        } else if x.is_error() {
                            Ty::Error
                        } else {
                            Ty::Unit
                        }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`push` expects `Vec<T>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "pop" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                self.check_mut_receiver(&args[0], "pop");
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Vec(elem) => option_ty(*elem),
                    Ty::Error => Ty::Error,
                    other => {
                        self.push(Diag::new(
                            "E0204",
                            format!("`pop` expects `Vec<T>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "set" => {
                if !arity(self, 3) {
                    return Ty::Error;
                }
                self.check_mut_receiver(&args[0], "set");
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Vec(elem) => {
                        let i = self.expr(&mut args[1], Some(&Ty::I64));
                        let x = self.expr(&mut args[2], Some(&elem));
                        let iok = self.expect_ty("set", "index", &i, &Ty::I64, args[1].span);
                        let xok = self.expect_ty("set", "value", &x, &elem, args[2].span);
                        if iok && xok { Ty::Unit } else { Ty::Error }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        self.expr(&mut args[2], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.expr(&mut args[2], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`set` expects `Vec<T>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "clear" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                self.check_mut_receiver(&args[0], "clear");
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Vec(_) | Ty::Map(_, _) | Ty::Error => Ty::Unit,
                    other => {
                        self.push(Diag::new(
                            "E0204",
                            format!("`clear` expects `Vec<T>` or `Map<K, V>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "insert" => {
                if !arity(self, 3) {
                    return Ty::Error;
                }
                self.check_mut_receiver(&args[0], "insert");
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Map(k, v) => {
                        let key = self.expr(&mut args[1], Some(&k));
                        let val = self.expr(&mut args[2], Some(&v));
                        let kok = self.expect_ty("insert", "key", &key, &k, args[1].span);
                        let vok = self.expect_ty("insert", "value", &val, &v, args[2].span);
                        if kok && vok { Ty::Unit } else { Ty::Error }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        self.expr(&mut args[2], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.expr(&mut args[2], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`insert` expects `Map<K, V>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "contains_key" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Map(k, _) => {
                        let key = self.expr(&mut args[1], Some(&k));
                        let ok = self.expect_ty("contains_key", "key", &key, &k, args[1].span);
                        if ok { Ty::Bool } else { Ty::Error }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`contains_key` expects `Map<K, V>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "remove" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                self.check_mut_receiver(&args[0], "remove");
                let first = self.expr(&mut args[0], None);
                match first {
                    Ty::Map(k, v) => {
                        let key = self.expr(&mut args[1], Some(&k));
                        let ok = self.expect_ty("remove", "key", &key, &k, args[1].span);
                        if ok { option_ty(*v) } else { Ty::Error }
                    }
                    Ty::Error => {
                        self.expr(&mut args[1], None);
                        Ty::Error
                    }
                    other => {
                        self.expr(&mut args[1], None);
                        self.push(Diag::new(
                            "E0204",
                            format!("`remove` expects `Map<K, V>`, found `{}`", other.name()),
                            args[0].span,
                        ));
                        Ty::Error
                    }
                }
            }
            "read_file" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let p = self.expr(&mut args[0], Some(&Ty::String));
                if self.expect_ty("read_file", "path", &p, &Ty::String, args[0].span) {
                    result_ty(Ty::String, Ty::String)
                } else {
                    Ty::Error
                }
            }
            "write_file" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let p = self.expr(&mut args[0], Some(&Ty::String));
                let c = self.expr(&mut args[1], Some(&Ty::String));
                let a = self.expect_ty("write_file", "path", &p, &Ty::String, args[0].span);
                let b = self.expect_ty("write_file", "contents", &c, &Ty::String, args[1].span);
                if a && b { result_ty(Ty::Unit, Ty::String) } else { Ty::Error }
            }
            "remove_file" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let p = self.expr(&mut args[0], Some(&Ty::String));
                if self.expect_ty("remove_file", "path", &p, &Ty::String, args[0].span) {
                    result_ty(Ty::Unit, Ty::String)
                } else {
                    Ty::Error
                }
            }
            "assert" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let c = self.expr(&mut args[0], Some(&Ty::Bool));
                let m = self.expr(&mut args[1], Some(&Ty::String));
                let a = self.expect_ty("assert", "condition", &c, &Ty::Bool, args[0].span);
                let b = self.expect_ty("assert", "message", &m, &Ty::String, args[1].span);
                if a && b { Ty::Unit } else { Ty::Error }
            }
            "assert_eq" => {
                if !arity(self, 3) {
                    return Ty::Error;
                }
                let a = self.expr(&mut args[0], None);
                let b = self.expr(&mut args[1], Some(&a));
                let m = self.expr(&mut args[2], Some(&Ty::String));
                let mut ok = true;
                if !a.is_error() && !b.is_error() && a != b {
                    ok = false;
                    self.push(Diag::new(
                        "E0204",
                        format!("`assert_eq` operands have different types `{}` and `{}`", a.name(), b.name()),
                        args[1].span,
                    ));
                }
                if !a.is_error() && !self.eq_supported(&a, &mut HashSet::new()) {
                    ok = false;
                    self.push(Diag::new(
                        "E0409",
                        format!("type `{}` does not support equality", a.name()),
                        args[0].span,
                    ));
                }
                ok &= self.expect_ty("assert_eq", "message", &m, &Ty::String, args[2].span);
                if ok { Ty::Unit } else { Ty::Error }
            }
            "args" => {
                if !arity(self, 0) {
                    return Ty::Error;
                }
                Ty::Vec(Box::new(Ty::String))
            }
            "get_env" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let n = self.expr(&mut args[0], Some(&Ty::String));
                if self.expect_ty("get_env", "name", &n, &Ty::String, args[0].span) {
                    option_ty(Ty::String)
                } else {
                    Ty::Error
                }
            }
            "exit" => {
                if !arity(self, 1) {
                    return Ty::Error;
                }
                let c = self.expr(&mut args[0], Some(&Ty::I64));
                if self.expect_ty("exit", "code", &c, &Ty::I64, args[0].span) {
                    Ty::Unit
                } else {
                    Ty::Error
                }
            }
            "run_process" => {
                if !arity(self, 2) {
                    return Ty::Error;
                }
                let p = self.expr(&mut args[0], Some(&Ty::String));
                let a_expected = Ty::Vec(Box::new(Ty::String));
                let a = self.expr(&mut args[1], Some(&a_expected));
                let pok = self.expect_ty("run_process", "program", &p, &Ty::String, args[0].span);
                let aok = match &a {
                    Ty::Vec(t) if **t == Ty::String => true,
                    Ty::Error => false,
                    other => {
                        self.push(Diag::new(
                            "E0204",
                            format!("`run_process` expects `Vec<String>`, found `{}`", other.name()),
                            args[1].span,
                        ));
                        false
                    }
                };
                if pok && aok {
                    result_ty(Ty::Struct("RunResult".into(), Vec::new()), Ty::String)
                } else {
                    Ty::Error
                }
            }
            _ => Ty::Error,
        }
    }

    fn expect_ty(&mut self, func: &str, what: &str, actual: &Ty, expected: &Ty, span: Span) -> bool {
        if actual.is_error() {
            return false;
        }
        if actual != expected {
            self.push(Diag::new(
                "E0204",
                format!(
                    "`{func}` {what}: expected `{}`, found `{}`",
                    expected.name(),
                    actual.name()
                ),
                span,
            ));
            false
        } else {
            true
        }
    }

    fn eq_supported(&self, ty: &Ty, seen: &mut HashSet<String>) -> bool {
        match ty {
            Ty::I64 | Ty::F64 | Ty::Bool | Ty::String | Ty::Unit | Ty::Error => true,
            Ty::Fn(_, _) | Ty::Var(_) | Ty::Named(_, _) => false,
            Ty::Array(t, _) | Ty::Vec(t) => self.eq_supported(t, seen),
            Ty::Map(k, v) => self.eq_supported(k, seen) && self.eq_supported(v, seen),
            Ty::Struct(name, _) => {
                if name == "RunResult" {
                    return true;
                }
                if !seen.insert(name.clone()) {
                    return true;
                }
                let ok = self
                    .struct_fields(name)
                    .map(|fs| fs.iter().all(|(_, t)| self.eq_supported(t, seen)))
                    .unwrap_or(false);
                seen.remove(name);
                ok
            }
            Ty::Enum(name, args) => {
                if name == "Option" || name == "Result" {
                    return args.iter().all(|t| self.eq_supported(t, seen));
                }
                let key = name.clone();
                if !seen.insert(key.clone()) {
                    return true;
                }
                let ok = self
                    .enums
                    .get(name)
                    .map(|e| {
                        e.variants
                            .iter()
                            .all(|(_, fs)| fs.iter().all(|t| self.eq_supported(t, seen)))
                    })
                    .unwrap_or(false);
                seen.remove(&key);
                ok
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_checker() -> Checker {
        Checker {
            require_main: false,
            diags: Vec::new(),
            sigs: HashMap::new(),
            structs: HashMap::new(),
            enums: HashMap::new(),
            generic_funcs: HashMap::new(),
            generic_structs: HashMap::new(),
            generic_enums: HashMap::new(),
            trait_defs: HashMap::new(),
            impls: HashMap::new(),
            pending_bounds: Vec::new(),
            mono_cache: HashMap::new(),
            mono_rev: HashMap::new(),
            mono_total: 0,
            mono_per_def: HashMap::new(),
            used_names: HashSet::new(),
            concrete_raw: HashMap::new(),
            concrete_order: Vec::new(),
            queued_funcs: HashSet::new(),
            pending_funcs: VecDeque::new(),
            out_structs: Vec::new(),
            out_enums: Vec::new(),
            out_funcs: Vec::new(),
            ret: Ty::Unit,
            scopes: Vec::new(),
        }
    }

    #[test]
    fn per_generic_limit_is_256() {
        let mut ck = empty_checker();
        for _ in 0..MONO_PER_DEF_LIMIT {
            assert!(ck.check_limits("g", &[Ty::I64], Span::new(0, 0)));
        }
        assert!(!ck.check_limits("g", &[Ty::String], Span::new(0, 0)));
        assert!(ck.diags.iter().any(|d| d.code == "E0802"));
    }

    #[test]
    fn total_limit_is_4096_and_counts_instantiations() {
        let mut ck = empty_checker();
        let mut ok = 0usize;
        'outer: for g in 0..41 {
            let name = format!("g{g}");
            for _ in 0..100 {
                if !ck.check_limits(&name, &[Ty::I64], Span::new(0, 0)) {
                    break 'outer;
                }
                ok += 1;
            }
        }
        assert_eq!(ok, MONO_TOTAL_LIMIT);
        assert!(ck.diags.iter().any(|d| d.code == "E0801"));
    }
}
