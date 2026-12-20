use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::lexer;
use crate::parser;
use crate::{Diag, LineIndex, Span, MAX_DIAGS};

pub struct FileSrc {
    pub path: PathBuf,
    pub src: String,
    pub base: usize,
    pub end: usize,
    pub index: LineIndex,
}

pub struct SourceMap {
    pub files: Vec<FileSrc>,
}

impl SourceMap {
    pub fn combined_source(&self) -> String {
        let mut out = String::new();
        for f in &self.files {
            let pad = f.base.saturating_sub(out.len());
            for _ in 0..pad {
                out.push('\n');
            }
            out.push_str(&f.src);
            if out.len() < f.end {
                while out.len() < f.end {
                    out.push('\n');
                }
            }
        }
        out
    }

    pub fn resolve(&self, diags: Vec<Diag>) -> Vec<Diag> {
        let multi = self.files.len() > 1;
        diags
            .into_iter()
            .map(|mut d| {
                let mut fi = 0usize;
                for (i, f) in self.files.iter().enumerate() {
                    if d.span.start >= f.base && d.span.start < f.end {
                        fi = i;
                        break;
                    }
                    if d.span.start >= f.base && d.span.start <= f.end && i + 1 == self.files.len() {
                        fi = i;
                    }
                }
                let f = &self.files[fi];
                let s = d.span.start.saturating_sub(f.base).min(f.src.len());
                let e = d.span.end.saturating_sub(f.base).min(f.src.len());
                let (line, col) = f.index.line_col(&f.src, s);
                let (end_line, end_col) = f.index.line_col(&f.src, e);
                d.line = line;
                d.col = col;
                d.end_line = end_line;
                d.end_col = end_col;
                for l in &mut d.labels {
                    let ls = l.span.start.saturating_sub(f.base).min(f.src.len());
                    let le = l.span.end.saturating_sub(f.base).min(f.src.len());
                    let (ll, lc) = f.index.line_col(&f.src, ls);
                    let (lel, lec) = f.index.line_col(&f.src, le);
                    l.line = ll;
                    l.col = lc;
                    l.end_line = lel;
                    l.end_col = lec;
                }
                for fx in &mut d.fixits {
                    let fs = fx.span.start.saturating_sub(f.base).min(f.src.len());
                    let fe = fx.span.end.saturating_sub(f.base).min(f.src.len());
                    let (fl, fc) = f.index.line_col(&f.src, fs);
                    let (fel, fec) = f.index.line_col(&f.src, fe);
                    fx.line = fl;
                    fx.col = fc;
                    fx.end_line = fel;
                    fx.end_col = fec;
                }
                if multi && fi > 0 {
                    let name = f
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| f.path.display().to_string());
                    d.notes.push(format!("in module `{name}`"));
                }
                d
            })
            .collect()
    }
}

pub struct Project {
    pub program: Program,
    pub sources: SourceMap,
}

struct Module {
    name: String,
    path: PathBuf,
    src: String,
    prog: Program,
    prefix: String,
    state: u8, // 0 = loading, 1 = loaded
    base: usize,
    end: usize,
}

struct Loader {
    dir: PathBuf,
    entry_name: String,
    modules: Vec<Module>,
    by_name: HashMap<String, usize>,
    diags: Vec<Diag>,
    failed: bool,
}

fn parse_src(src: &str) -> Result<Program, Vec<Diag>> {
    let toks = lexer::lex(src)?;
    parser::parse(&toks)
}

pub fn load_project(entry: &Path) -> Result<Project, Vec<Diag>> {
    let entry_src = match std::fs::read_to_string(entry) {
        Ok(s) => s,
        Err(e) => {
            return Err(vec![Diag::new(
                "E0000",
                format!("cannot read `{}`: {e}", entry.display()),
                Span::new(0, 0),
            )])
        }
    };
    let dir = entry.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let entry_name = entry
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "main".into());
    let mut l = Loader {
        dir,
        entry_name: entry_name.clone(),
        modules: Vec::new(),
        by_name: HashMap::new(),
        diags: Vec::new(),
        failed: false,
    };
    l.load_entry(entry.to_path_buf(), entry_src);
    if l.failed || !l.diags.is_empty() {
        return Err(l.diags);
    }

    // Assign base offsets in module order (entry first, imports in load order).
    let mut base = 0usize;
    for m in &mut l.modules {
        m.base = base;
        base += m.src.len() + 1;
        m.end = base;
    }
    let sources = l.build_sources();

    // Build bindings and rewrite modules in load order.
    let mut all_bindings = Vec::with_capacity(l.modules.len());
    for mi in 0..l.modules.len() {
        all_bindings.push(l.build_bindings(mi));
    }
    if !l.diags.is_empty() {
        return Err(l.diags);
    }
    let mut all_items: Vec<Item> = Vec::new();
    for mi in 0..l.modules.len() {
        let bindings = all_bindings[mi].clone();
        let prefix = l.modules[mi].prefix.clone();
        let base = l.modules[mi].base;
        let mut prog = std::mem::replace(
            &mut l.modules[mi].prog,
            Program { items: Vec::new(), uses: Vec::new() },
        );
        rewrite_program(&mut prog, &bindings, &prefix, base);
        all_items.extend(prog.items);
    }

    let program = Program { items: all_items, uses: Vec::new() };
    Ok(Project { program, sources })
}

impl Loader {
    fn build_sources(&self) -> SourceMap {
        let files = self
            .modules
            .iter()
            .map(|m| FileSrc {
                path: m.path.clone(),
                src: m.src.clone(),
                base: m.base,
                end: m.end,
                index: LineIndex::new(&m.src),
            })
            .collect();
        SourceMap { files }
    }

    fn resolve_local(&self, mi: usize, d: Diag) -> Diag {
        let m = &self.modules[mi];
        let mut d = d;
        let (line, col) = m.index_line_col(d.span.start);
        let (el, ec) = m.index_line_col(d.span.end);
        d.line = line;
        d.col = col;
        d.end_line = el;
        d.end_col = ec;
        if mi > 0 {
            if let Some(name) = m.path.file_name() {
                d.notes.push(format!("in module `{}`", name.to_string_lossy()));
            }
        }
        d
    }

    fn push_local(&mut self, mi: usize, d: Diag) {
        if self.diags.len() < MAX_DIAGS {
            let d = self.resolve_local(mi, d);
            self.diags.push(d);
        }
    }

    fn load_entry(&mut self, path: PathBuf, src: String) {
        let prog = match parse_src(&src) {
            Ok(p) => p,
            Err(ds) => {
                let idx = LineIndex::new(&src);
                for mut d in ds {
                    let (l, c) = idx.line_col(&src, d.span.start);
                    let (el, ec) = idx.line_col(&src, d.span.end);
                    d.line = l;
                    d.col = c;
                    d.end_line = el;
                    d.end_col = ec;
                    for lab in &mut d.labels {
                        let (ll, lc) = idx.line_col(&src, lab.span.start);
                        let (lel, lec) = idx.line_col(&src, lab.span.end);
                        lab.line = ll; lab.col = lc; lab.end_line = lel; lab.end_col = lec;
                    }
                    for fx in &mut d.fixits {
                        let (fl, fc) = idx.line_col(&src, fx.span.start);
                        let (fel, fec) = idx.line_col(&src, fx.span.end);
                        fx.line = fl; fx.col = fc; fx.end_line = fel; fx.end_col = fec;
                    }
                    if self.diags.len() < MAX_DIAGS {
                        self.diags.push(d);
                    }
                }
                self.failed = true;
                let name = self.entry_name.clone();
                self.modules.push(Module {
                    name: name.clone(),
                    path,
                    src,
                    prog: Program { items: Vec::new(), uses: Vec::new() },
                    prefix: String::new(),
                    state: 1,
                    base: 0,
                    end: 0,
                });
                self.by_name.insert(name, 0);
                return;
            }
        };
        let name = self.entry_name.clone();
        let idx = self.modules.len();
        self.modules.push(Module {
            name: name.clone(),
            path: path.clone(),
            src,
            prog,
            prefix: String::new(),
            state: 0,
            base: 0,
            end: 0,
        });
        self.by_name.insert(name.clone(), idx);
        self.load_imports(idx);
        self.modules[idx].state = 1;
    }

    fn load_imports(&mut self, mi: usize) {
        let uses = self.modules[mi].prog.uses.clone();
        for u in uses {
            if u.module == self.modules[mi].name {
                self.push_local(
                    mi,
                    Diag::new(
                        "E0121",
                        format!("import cycle: module `{}` imports itself", u.module),
                        u.span,
                    ),
                );
                self.failed = true;
                continue;
            }
            if let Some(&ti) = self.by_name.get(&u.module) {
                if self.modules[ti].state == 0 {
                    self.push_local(
                        mi,
                        Diag::new(
                            "E0121",
                            format!("import cycle involving module `{}`", u.module),
                            u.span,
                        ),
                    );
                    self.failed = true;
                }
                continue;
            }
            let path = self.dir.join(format!("{}.vc", u.module));
            let src = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(_) => {
                    self.push_local(
                        mi,
                        Diag::new(
                            "E0120",
                            format!("cannot find module `{}` (looked for {})", u.module, path.display()),
                            u.span,
                        ),
                    );
                    self.failed = true;
                    continue;
                }
            };
            let prog = match parse_src(&src) {
                Ok(p) => p,
                Err(ds) => {
                    let idx = LineIndex::new(&src);
                    for mut d in ds {
                        let (l, c) = idx.line_col(&src, d.span.start);
                        let (el, ec) = idx.line_col(&src, d.span.end);
                        d.line = l;
                        d.col = c;
                        d.end_line = el;
                        d.end_col = ec;
                        for lab in &mut d.labels {
                            let (ll, lc) = idx.line_col(&src, lab.span.start);
                            let (lel, lec) = idx.line_col(&src, lab.span.end);
                            lab.line = ll; lab.col = lc; lab.end_line = lel; lab.end_col = lec;
                        }
                        for fx in &mut d.fixits {
                            let (fl, fc) = idx.line_col(&src, fx.span.start);
                            let (fel, fec) = idx.line_col(&src, fx.span.end);
                            fx.line = fl; fx.col = fc; fx.end_line = fel; fx.end_col = fec;
                        }
                        d.notes.push(format!("in module `{}`", u.module));
                        if self.diags.len() < MAX_DIAGS {
                            self.diags.push(d);
                        }
                    }
                    self.failed = true;
                    continue;
                }
            };
            let idx = self.modules.len();
            let prefix = format!("{}${}", u.module, "");
            self.modules.push(Module {
                name: u.module.clone(),
                path,
                src,
                prog,
                prefix,
                state: 0,
                base: 0,
                end: 0,
            });
            self.by_name.insert(u.module.clone(), idx);
            self.load_imports(idx);
            self.modules[idx].state = 1;
        }
    }

    fn build_bindings(&mut self, mi: usize) -> HashMap<String, String> {
        let mut bindings: HashMap<String, String> = HashMap::new();
        let prefix = self.modules[mi].prefix.clone();
        let local_items: Vec<(String, Span)> = self.modules[mi]
            .prog
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Impl(_) => None,
                Item::Func(f) => Some((f.name.clone(), f.span)),
                Item::Struct(s) => Some((s.name.clone(), s.span)),
                Item::Enum(e) => Some((e.name.clone(), e.span)),
                Item::Trait(t) => Some((t.name.clone(), t.span)),
            })
            .collect();
        for (name, _) in &local_items {
            bindings.insert(name.clone(), format!("{prefix}{name}"));
        }
        let uses = self.modules[mi].prog.uses.clone();
        for u in uses {
            let Some(&ti) = self.by_name.get(&u.module) else { continue };
            if ti == mi {
                continue;
            }
            let target_exports: HashMap<String, ()> = self.modules[ti]
                .prog
                .items
                .iter()
                .filter(|it| !matches!(it, Item::Impl(_)))
                .map(|it| (it.name().to_string(), ()))
                .collect();
            let target_prefix = self.modules[ti].prefix.clone();
            for name in &u.names {
                if !target_exports.contains_key(name) {
                    self.push_local(
                        mi,
                        Diag::new(
                            "E0123",
                            format!("module `{}` has no item `{name}`", u.module),
                            u.span,
                        ),
                    );
                    continue;
                }
                if bindings.contains_key(name) {
                    self.push_local(
                        mi,
                        Diag::new(
                            "E0122",
                            format!("import `{name}` collides with an existing name"),
                            u.span,
                        ),
                    );
                    continue;
                }
                bindings.insert(name.clone(), format!("{target_prefix}{name}"));
            }
        }
        bindings
    }
}

impl Module {
    fn index_line_col(&self, offset: usize) -> (u32, u32) {
        let idx = LineIndex::new(&self.src);
        idx.line_col(&self.src, offset)
    }
}

fn shift_span(s: &mut Span, base: usize) {
    s.start += base;
    s.end += base;
}

fn rewrite_ty(ty: &mut Ty, bindings: &HashMap<String, String>) {
    match ty {
        Ty::Named(name, args) => {
            if let Some(c) = bindings.get(name.as_str()) {
                *name = c.clone();
            }
            for a in args {
                rewrite_ty(a, bindings);
            }
        }
        Ty::Vec(t) | Ty::Array(t, _) => rewrite_ty(t, bindings),
        Ty::Map(k, v) => {
            rewrite_ty(k, bindings);
            rewrite_ty(v, bindings);
        }
        Ty::Enum(_, args) | Ty::Struct(_, args) => {
            for a in args {
                rewrite_ty(a, bindings);
            }
        }
        Ty::Fn(args, ret) => {
            for a in args {
                rewrite_ty(a, bindings);
            }
            rewrite_ty(ret, bindings);
        }
        Ty::Var(_) => {}
        _ => {}
    }
}

fn shift_ty(ty: &mut Ty) {
    // Types currently have no spans; kept for symmetry.
    let _ = ty;
}

fn rewrite_path(path: &mut Vec<String>, bindings: &HashMap<String, String>, kind: &str) {
    if path.is_empty() {
        return;
    }
    let first = path[0].clone();
    if kind == "call" && (first == "Vec" || first == "Map") {
        return;
    }
    if kind == "path" && (first == "Option" || first == "Result") {
        return;
    }
    if let Some(c) = bindings.get(first.as_str()) {
        path[0] = c.clone();
    }
}

fn rewrite_expr(e: &mut Expr, bindings: &HashMap<String, String>, prefix: &str, base: usize) {
    shift_span(&mut e.span, base);
    match &mut e.kind {
        ExprKind::Unary(_, a) => rewrite_expr(a, bindings, prefix, base),
        ExprKind::Binary(_, a, b) => {
            rewrite_expr(a, bindings, prefix, base);
            rewrite_expr(b, bindings, prefix, base);
        }
        ExprKind::Call { path, args } => {
            if path.len() == 1 {
                if let Some(c) = bindings.get(path[0].as_str()) {
                    path[0] = c.clone();
                }
            } else if path.len() >= 2 {
                rewrite_path(path, bindings, "call");
            }
            for a in args {
                rewrite_expr(a, bindings, prefix, base);
            }
        }
        ExprKind::Field { base: b, .. } => rewrite_expr(b, bindings, prefix, base),
        ExprKind::Index { base: b, index } => {
            rewrite_expr(b, bindings, prefix, base);
            rewrite_expr(index, bindings, prefix, base);
        }
        ExprKind::Try(a) => rewrite_expr(a, bindings, prefix, base),
        ExprKind::StructLit { name, fields } => {
            if let Some(c) = bindings.get(name.as_str()) {
                *name = c.clone();
            } else if !prefix.is_empty() {
                *name = format!("{prefix}{name}");
            }
            for (_, v, sp) in fields {
                shift_span(sp, base);
                rewrite_expr(v, bindings, prefix, base);
            }
        }
        ExprKind::ArrayLit(elems) => {
            for a in elems {
                rewrite_expr(a, bindings, prefix, base);
            }
        }
        ExprKind::ArrayRepeat(a, _) => rewrite_expr(a, bindings, prefix, base),
        ExprKind::Closure { params, ret, body, captures } => {
            for (_, ty, sp) in params.iter_mut() {
                rewrite_ty(ty, bindings);
                shift_span(sp, base);
            }
            rewrite_ty(ret, bindings);
            for (_, ty) in captures.iter_mut() {
                rewrite_ty(ty, bindings);
            }
            rewrite_block(body, bindings, prefix, base);
        }
        ExprKind::Path(path) => rewrite_path(path, bindings, "path"),
        &mut ExprKind::Var(_) | ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_) => {}
    }
}

fn rewrite_pattern(p: &mut Pattern, bindings: &HashMap<String, String>, base: usize) {
    match p {
        Pattern::Wild(s)
        | Pattern::Binding(_, s)
        | Pattern::Int(_, s)
        | Pattern::Float(_, s)
        | Pattern::Bool(_, s)
        | Pattern::Str(_, s)
        | Pattern::Enum { span: s, .. } => shift_span(s, base),
    }
    if let Pattern::Enum { enum_path, subs, .. } = p {
        if let Some(first) = enum_path.first().cloned() {
            if let Some(c) = bindings.get(first.as_str()) {
                enum_path[0] = c.clone();
            }
        }
        for s in subs {
            rewrite_pattern(s, bindings, base);
        }
    }
}

fn rewrite_block(b: &mut Block, bindings: &HashMap<String, String>, prefix: &str, base: usize) {
    for s in &mut b.stmts {
        rewrite_stmt(s, bindings, prefix, base);
    }
}

fn rewrite_stmt(s: &mut Stmt, bindings: &HashMap<String, String>, prefix: &str, base: usize) {
    match s {
        Stmt::Let { ty_ann, init, span, .. } => {
            shift_span(span, base);
            if let Some(t) = ty_ann {
                rewrite_ty(t, bindings);
                shift_ty(t);
            }
            rewrite_expr(init, bindings, prefix, base);
        }
        Stmt::Assign { target, value, span } => {
            shift_span(span, base);
            rewrite_expr(target, bindings, prefix, base);
            rewrite_expr(value, bindings, prefix, base);
        }
        Stmt::If { cond, then, els, span } => {
            shift_span(span, base);
            rewrite_expr(cond, bindings, prefix, base);
            rewrite_block(then, bindings, prefix, base);
            if let Some(e) = els {
                rewrite_block(e, bindings, prefix, base);
            }
        }
        Stmt::While { cond, body, span } => {
            shift_span(span, base);
            rewrite_expr(cond, bindings, prefix, base);
            rewrite_block(body, bindings, prefix, base);
        }
        Stmt::Match { scrutinee, arms, span } => {
            shift_span(span, base);
            rewrite_expr(scrutinee, bindings, prefix, base);
            for arm in arms {
                shift_span(&mut arm.span, base);
                rewrite_pattern(&mut arm.pattern, bindings, base);
                rewrite_block(&mut arm.body, bindings, prefix, base);
            }
        }
        Stmt::Return { value, span } => {
            shift_span(span, base);
            if let Some(v) = value {
                rewrite_expr(v, bindings, prefix, base);
            }
        }
        Stmt::Expr(e) => rewrite_expr(e, bindings, prefix, base),
    }
}

fn rewrite_program(prog: &mut Program, bindings: &HashMap<String, String>, prefix: &str, base: usize) {
    for u in &mut prog.uses {
        shift_span(&mut u.span, base);
    }
    for item in &mut prog.items {
        match item {
            Item::Func(f) => {
                f.name = format!("{prefix}{}", f.name);
                shift_span(&mut f.span, base);
                for tp in &mut f.type_params {
                    shift_span(&mut tp.span, base);
                    for b in &mut tp.bounds {
                        if let Some(c) = bindings.get(b.as_str()) {
                            *b = c.clone();
                        }
                    }
                }
                for (_, ty, sp) in &mut f.params {
                    rewrite_ty(ty, bindings);
                    shift_ty(ty);
                    shift_span(sp, base);
                }
                rewrite_ty(&mut f.ret, bindings);
                shift_ty(&mut f.ret);
                rewrite_block(&mut f.body, bindings, prefix, base);
            }
            Item::Struct(s) => {
                s.name = format!("{prefix}{}", s.name);
                shift_span(&mut s.span, base);
                for tp in &mut s.type_params {
                    shift_span(&mut tp.span, base);
                    for b in &mut tp.bounds {
                        if let Some(c) = bindings.get(b.as_str()) {
                            *b = c.clone();
                        }
                    }
                }
                for (_, ty, sp) in &mut s.fields {
                    rewrite_ty(ty, bindings);
                    shift_ty(ty);
                    shift_span(sp, base);
                }
            }
            Item::Enum(e) => {
                e.name = format!("{prefix}{}", e.name);
                shift_span(&mut e.span, base);
                for tp in &mut e.type_params {
                    shift_span(&mut tp.span, base);
                    for b in &mut tp.bounds {
                        if let Some(c) = bindings.get(b.as_str()) {
                            *b = c.clone();
                        }
                    }
                }
                for v in &mut e.variants {
                    shift_span(&mut v.span, base);
                    for ty in &mut v.fields {
                        rewrite_ty(ty, bindings);
                        shift_ty(ty);
                    }
                }
            }
            Item::Trait(t) => {
                t.name = format!("{prefix}{}", t.name);
                shift_span(&mut t.span, base);
                for m in &mut t.methods {
                    shift_span(&mut m.span, base);
                    for (_, ty, sp) in &mut m.params {
                        rewrite_ty(ty, bindings);
                        shift_span(sp, base);
                    }
                    rewrite_ty(&mut m.ret, bindings);
                }
            }
            Item::Impl(im) => {
                shift_span(&mut im.span, base);
                if let Some(c) = bindings.get(im.trait_name.as_str()) {
                    im.trait_name = c.clone();
                }
                rewrite_ty(&mut im.target_ty, bindings);
                for f in &mut im.methods {
                    shift_span(&mut f.span, base);
                    for (_, ty, sp) in &mut f.params {
                        rewrite_ty(ty, bindings);
                        shift_span(sp, base);
                    }
                    rewrite_ty(&mut f.ret, bindings);
                    rewrite_block(&mut f.body, bindings, prefix, base);
                }
            }
        }
    }
}
