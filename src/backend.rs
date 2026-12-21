use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ast::{BinOp, Ty, UnOp};
use crate::checker::is_builtin_fn;
use crate::ir::*;
use crate::LineIndex;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_path(ext: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("vice-{}-{}.{}", std::process::id(), n, ext))
}

/// Compile typed IR to x86-64 assembly, assemble with `as`, and link a native
/// executable with `cc` (used only as the system linker).
pub fn build(prog: &IrProgram, src: &str, output: &Path) -> Result<(), String> {
    let asm = emit_asm(prog, src);
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base = format!("vice-{}-{}", std::process::id(), n);
    let dir = std::env::temp_dir();
    let asm_path = dir.join(format!("{base}.s"));
    let obj_path = dir.join(format!("{base}.o"));

    std::fs::write(&asm_path, asm).map_err(|e| format!("write assembly: {e}"))?;

    let as_out = Command::new("as")
        .args(["--64", "-o"])
        .arg(&obj_path)
        .arg(&asm_path)
        .output()
        .map_err(|e| {
            let _ = std::fs::remove_file(&asm_path);
            format!("run assembler `as`: {e}")
        })?;
    let _ = std::fs::remove_file(&asm_path);
    if !as_out.status.success() {
        let _ = std::fs::remove_file(&obj_path);
        return Err(format!("assembler failed:\n{}", String::from_utf8_lossy(&as_out.stderr)));
    }

    let cc_out = Command::new("cc")
        .arg("-o")
        .arg(output)
        .arg(&obj_path)
        .output()
        .map_err(|e| {
            let _ = std::fs::remove_file(&obj_path);
            format!("run linker `cc`: {e}")
        })?;
    let _ = std::fs::remove_file(&obj_path);
    if !cc_out.status.success() {
        return Err(format!("linker failed:\n{}", String::from_utf8_lossy(&cc_out.stderr)));
    }
    Ok(())
}

fn mangle_fn(name: &str) -> String {
    let mut out = String::from("vfn_");
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' {
            out.push(b as char);
        } else {
            let _ = write!(out, "_{:02x}_", b);
        }
    }
    out
}

pub fn emit_asm(prog: &IrProgram, src: &str) -> String {
    let mut e = Emitter::new(prog, src);
    e.emit_program();
    e.finish()
}

struct Emitter<'a> {
    prog: &'a IrProgram,
    src: &'a str,
    index: LineIndex,
    text: String,
    stubs: String,
    rodata: String,
    strings: HashMap<String, String>,
    label_counter: usize,
    types: Vec<Ty>,
    ty_ids: HashMap<Ty, usize>,
    closures: HashMap<u32, (String, Vec<Ty>)>,
}

impl<'a> Emitter<'a> {
    fn new(prog: &'a IrProgram, src: &'a str) -> Self {
        let mut e = Emitter {
            prog,
            src,
            index: LineIndex::new(src),
            text: String::new(),
            stubs: String::new(),
            rodata: String::new(),
            strings: HashMap::new(),
            label_counter: 0,
            types: Vec::new(),
            ty_ids: HashMap::new(),
            closures: HashMap::new(),
        };
        // String is always type id 0; runtime helpers reference its ops/type functions.
        e.register_ty(&Ty::String);
        e
    }

    fn next_label(&mut self, kind: &str) -> String {
        let n = self.label_counter;
        self.label_counter += 1;
        format!(".L{kind}_{n}")
    }

    fn intern(&mut self, s: &str) -> String {
        if let Some(label) = self.strings.get(s) {
            return label.clone();
        }
        let label = self.next_label("str");
        self.rodata.push_str(&format!("{label}:\n    .byte "));
        for b in s.bytes() {
            let _ = write!(self.rodata, "{b},");
        }
        self.rodata.push_str("0\n");
        self.strings.insert(s.to_string(), label.clone());
        label
    }

    fn register_ty(&mut self, ty: &Ty) -> usize {
        if let Some(&id) = self.ty_ids.get(ty) {
            return id;
        }
        let id = self.types.len();
        self.types.push(ty.clone());
        self.ty_ids.insert(ty.clone(), id);
        match ty {
            Ty::Vec(t) | Ty::Array(t, _) => {
                self.register_ty(t);
            }
            Ty::Map(k, v) => {
                self.register_ty(k);
                self.register_ty(v);
            }
            Ty::Fn(args, ret) => {
                for a in args {
                    self.register_ty(a);
                }
                self.register_ty(ret);
            }
            Ty::Struct(name, _) => {
                if let Some(fields) = self.prog.layouts.struct_fields(name) {
                    for f in fields {
                        self.register_ty(&f);
                    }
                }
            }
            Ty::Enum(name, args) => {
                for a in args {
                    self.register_ty(a);
                }
                if let Some(variants) = self.prog.layouts.enum_variants(name, args) {
                    for (_, fields) in variants {
                        for f in fields {
                            self.register_ty(&f);
                        }
                    }
                }
            }
            _ => {}
        }
        id
    }

    fn tid(&mut self, ty: &Ty) -> usize {
        self.register_ty(ty)
    }

    fn ops_label(&mut self, ty: &Ty) -> String {
        let id = self.tid(ty);
        format!("vops_t{id}")
    }

    fn finish(self) -> String {
        let mut out = String::new();
        out.push_str(".text\n");
        out.push_str(&self.text);
        out.push_str(&self.stubs);
        out.push_str("\n.section .rodata\n");
        out.push_str(&self.rodata);
        out.push_str("\n.data\n.align 8\nvice_argc:\n    .quad 0\nvice_argv:\n    .quad 0\nvice_free_lists:\n    .skip 264\nvice_pool_cur:\n    .quad 0\nvice_pool_end:\n    .quad 0\nvice_drop_head:\n    .quad 0\nvice_drop_active:\n    .quad 0\n");
        out.push_str("\n.section .note.GNU-stack,\"\",@progbits\n");
        out
    }

    fn emit_program(&mut self) {
        // Pre-register every type used in the program so helper emission is a fixed pass.
        let funcs = self.prog.funcs.clone();
        for f in &funcs {
            for s in &f.slots {
                self.register_ty(s);
            }
            for b in &f.blocks {
                for inst in &b.instructions {
                    if let Inst::MakeClosure { lambda_id, lambda_name, capture_tys, .. } = inst {
                        self.closures
                            .insert(*lambda_id, (lambda_name.clone(), capture_tys.clone()));
                        for t in capture_tys {
                            self.register_ty(t);
                        }
                    }
                }
            }
        }
        // Emit ops tables for every interned type (types can grow while registering nested types).
        let mut id = 0;
        while id < self.types.len() {
            let ty = self.types[id].clone();
            self.register_ty(&ty);
            self.emit_ops_table(id, &ty);
            id += 1;
        }

        self.text.push_str(
            ".globl main\nmain:\n    pushq %rbp\n    movq %rsp, %rbp\n    movq %rdi, vice_argc(%rip)\n    movq %rsi, vice_argv(%rip)\n    call vfn_main\n    xorl %eax, %eax\n    leave\n    ret\n\n",
        );
        for f in &funcs {
            self.emit_func(f);
        }
        self.emit_runtime();
        let mut id = 0;
        while id < self.types.len() {
            let ty = self.types[id].clone();
            self.register_ty(&ty);
            self.emit_type_funcs(id, &ty);
            id += 1;
        }
        self.emit_closure_helpers();
    }

    fn emit_ops_table(&mut self, id: usize, ty: &Ty) {
        let scalar = !is_owned(ty);
        let dup = if scalar { "vice_scalar_dup".to_string() } else { "vice_dup".to_string() };
        let drop = if scalar { "0".to_string() } else { "vice_drop".to_string() };
        let clone = if scalar {
            "vice_scalar_dup".to_string()
        } else {
            format!("vtype_t{id}_clone")
        };
        let eq = if matches!(ty, Ty::String) {
            "vice_str_eq".to_string()
        } else {
            format!("vtype_t{id}_eq")
        };
        let payload_drop = if scalar { "vice_scalar_drop".to_string() } else { format!("vtype_t{id}_drop") };
        let singleton = match ty {
            Ty::Enum(n, a) if self.prog.layouts.enum_tagless_info(n, a).is_some() => {
                format!("vsingle_t{id}")
            }
            _ => "0".to_string(),
        };
        let _ = writeln!(
            self.rodata,
            ".section .data\n.align 8\nvops_t{id}:\n    .quad {dup}\n    .quad {drop}\n    .quad {clone}\n    .quad {eq}\n    .quad {payload_drop}\n    .quad {singleton}\n.section .rodata"
        );
    }

    fn slot_off(slot: Slot) -> i64 {
        -8 * (slot.idx() as i64 + 1)
    }

    fn emit_func(&mut self, f: &IrFunc) {
        let frame = (f.slots.len() * 8 + 15) / 16 * 16;
        let label = mangle_fn(&f.name);
        let mut code = String::new();
        let _ = writeln!(code, "{label}:");
        code.push_str("    pushq %rbp\n    movq %rsp, %rbp\n");
        if frame > 0 {
            let _ = writeln!(code, "    subq ${frame}, %rsp");
        }
        let n = f.params.len();
        for i in 0..n {
            let slot = f.params[i];
            let src_off = 16 + 8 * (n - 1 - i);
            let dst_off = Self::slot_off(slot);
            let _ = writeln!(code, "    movq {src_off}(%rbp), %rax\n    movq %rax, {dst_off}(%rbp)");
        }
        self.text.push_str(&code);

        for (bi, b) in f.blocks.iter().enumerate() {
            let _ = writeln!(self.text, ".Lfn_{}_b{bi}:", sanitize_label(&label));
            for inst in &b.instructions {
                self.emit_inst(f, inst);
            }
            self.emit_term(&label, f, b.terminator.as_ref().unwrap());
        }
        let _ = writeln!(self.text, ".Lfn_{}_ret:", sanitize_label(&label));
        self.text.push_str("    leave\n    ret\n\n");
    }

    fn load_slot(&mut self, ty: &Ty, slot: Slot, reg: &str) {
        let off = Self::slot_off(slot);
        match (ty, reg) {
            (Ty::F64, "xmm0") => {
                let _ = writeln!(self.text, "    movsd {off}(%rbp), %xmm0");
            }
            (Ty::F64, "xmm1") => {
                let _ = writeln!(self.text, "    movsd {off}(%rbp), %xmm1");
            }
            _ => {
                let _ = writeln!(self.text, "    movq {off}(%rbp), %{reg}");
            }
        }
    }

    fn store_slot(&mut self, f: &IrFunc, dst: Slot) {
        let off = Self::slot_off(dst);
        if f.slots[dst.idx()] == Ty::F64 {
            let _ = writeln!(self.text, "    movsd %xmm0, {off}(%rbp)");
        } else {
            let _ = writeln!(self.text, "    movq %rax, {off}(%rbp)");
        }
    }

    fn store_rax(&mut self, slot: Slot) {
        let off = Self::slot_off(slot);
        let _ = writeln!(self.text, "    movq %rax, {off}(%rbp)");
    }

    fn emit_inst(&mut self, f: &IrFunc, inst: &Inst) {
        match inst {
            Inst::ConstInt { dst, val } => {
                let _ = writeln!(self.text, "    movabsq ${val}, %rax");
                self.store_rax(*dst);
            }
            Inst::ConstFloat { dst, val } => {
                let _ = writeln!(self.text, "    movabsq $0x{:x}, %rax", val.to_bits());
                self.store_rax(*dst);
            }
            Inst::ConstBool { dst, val } => {
                let _ = writeln!(self.text, "    movq ${}, %rax", if *val { 1 } else { 0 });
                self.store_rax(*dst);
            }
            Inst::ConstUnit { dst } => {
                let _ = writeln!(self.text, "    xorl %eax, %eax");
                self.store_rax(*dst);
            }
            Inst::ConstStr { dst, bytes } => {
                let label = self.intern(bytes);
                let _ = writeln!(
                    self.text,
                    "    leaq {label}(%rip), %rdi\n    movq ${}, %rsi\n    call vice_str_new",
                    bytes.len()
                );
                self.store_rax(*dst);
            }
            Inst::Mov { dst, src } => {
                let so = Self::slot_off(*src);
                let doff = Self::slot_off(*dst);
                let _ = writeln!(self.text, "    movq {so}(%rbp), %rax\n    movq %rax, {doff}(%rbp)");
            }
            Inst::Dup { dst, src } => {
                let so = Self::slot_off(*src);
                let _ = writeln!(self.text, "    movq {so}(%rbp), %rdi\n    call vice_dup");
                self.store_rax(*dst);
            }
            Inst::Drop { slot } => {
                let so = Self::slot_off(*slot);
                let _ = writeln!(self.text, "    movq {so}(%rbp), %rdi\n    call vice_drop");
            }
            Inst::Unary { dst, op, src, operand_ty } => {
                self.load_slot(operand_ty, *src, if *operand_ty == Ty::F64 { "xmm0" } else { "rax" });
                match op {
                    UnOp::Neg if *operand_ty == Ty::F64 => {
                        self.text.push_str(
                            "    movabsq $0x8000000000000000, %rdx\n    movq %rdx, %xmm1\n    xorpd %xmm1, %xmm0\n",
                        );
                    }
                    UnOp::Neg => self.text.push_str("    negq %rax\n"),
                    UnOp::Not => self.text.push_str("    xorq $1, %rax\n"),
                }
                self.store_slot(f, *dst);
            }
            Inst::Binary { dst, op, lhs, rhs, operand_ty, span } => {
                self.emit_binary(f, *dst, *op, *lhs, *rhs, operand_ty, *span);
            }
            Inst::Call { dst, callee, args, ret_ty, span } => {
                if is_builtin_fn(callee) {
                    self.emit_builtin_call(f, *dst, callee, args, ret_ty, *span);
                } else {
                    self.emit_user_call(f, *dst, callee, args, ret_ty);
                }
            }
            Inst::MutCall { dst, recv_in, recv_out, op, args, recv_ty, ret_ty, span } => {
                self.emit_mut_call(f, *dst, *recv_in, *recv_out, op, args, recv_ty, ret_ty, *span);
            }
            Inst::Print { arg, ty, stderr } => self.emit_print(*arg, ty, *stderr),
            Inst::MakeClosure { dst, lambda_name, lambda_id, capture_tys, captures } => {
                let size = 24 + 8 * captures.len();
                let ops = format!("vops_lambda_{lambda_id}");
                let fn_label = mangle_fn(lambda_name);
                let _ = writeln!(
                    self.text,
                    "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                );
                self.store_rax(*dst);
                let doff = Self::slot_off(*dst);
                let _ = writeln!(
                    self.text,
                    "    leaq {fn_label}(%rip), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, 16(%rcx)"
                );
                let _ = capture_tys;
                for (i, c) in captures.iter().enumerate() {
                    let co = Self::slot_off(*c);
                    let _ = writeln!(
                        self.text,
                        "    movq {co}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                        24 + 8 * i
                    );
                }
            }
            Inst::CallClosure { dst, closure, args, ret_ty, span } => {
                let _ = span;
                let co = Self::slot_off(*closure);
                let words = 1 + args.len();
                let bytes_used = words * 8;
                let pad = bytes_used % 16 != 0;
                let _ = writeln!(
                    self.text,
                    "    movq {co}(%rbp), %r11\n    movq 16(%r11), %r10"
                );
                if pad {
                    self.text.push_str("    subq $8, %rsp\n");
                }
                self.text.push_str("    pushq %r11\n");
                for a in args {
                    let ao = Self::slot_off(*a);
                    let _ = writeln!(self.text, "    movq {ao}(%rbp), %rax\n    pushq %rax");
                }
                self.text.push_str("    call *%r10\n");
                let total = bytes_used + if pad { 8 } else { 0 };
                if total > 0 {
                    let _ = writeln!(self.text, "    addq ${total}, %rsp");
                }
                if *ret_ty == Ty::F64 {
                    let doff = Self::slot_off(*dst);
                    let _ = writeln!(self.text, "    movsd %xmm0, {doff}(%rbp)");
                } else {
                    self.store_rax(*dst);
                }
            }
            Inst::MakeStruct { dst, name, args } => {
                let sty = Ty::Struct(name.clone(), Vec::new());
                let ops = self.ops_label(&sty);
                let size = 16 + 8 * args.len();
                let _ = writeln!(
                    self.text,
                    "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                );
                self.store_rax(*dst);
                for (i, a) in args.iter().enumerate() {
                    let ao = Self::slot_off(*a);
                    let doff = Self::slot_off(*dst);
                    let _ = writeln!(
                        self.text,
                        "    movq {ao}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                        16 + 8 * i
                    );
                }
            }
            Inst::MakeEnum { dst, enum_name, type_args, variant_idx, args } => {
                let ety = Ty::Enum(enum_name.clone(), type_args.clone());
                let id = self.tid(&ety);
                let variants = self.prog.layouts.enum_variants(enum_name, type_args).unwrap_or_default();
                let tagless = self.prog.layouts.enum_tagless_info(enum_name, type_args);
                if args.is_empty() {
                    let label = if tagless.is_some() {
                        format!("vsingle_t{id}")
                    } else {
                        format!("vsingle_t{id}_v{variant_idx}")
                    };
                    let _ = writeln!(self.text, "    leaq {label}(%rip), %rax");
                    self.store_rax(*dst);
                } else {
                    let ops = format!("vops_t{id}");
                    if let Some((_, payload_idx, _)) = tagless {
                        let size = 16 + 8 * args.len();
                        let _ = writeln!(
                            self.text,
                            "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                        );
                        self.store_rax(*dst);
                        let doff = Self::slot_off(*dst);
                        let _ = payload_idx;
                        for (i, a) in args.iter().enumerate() {
                            let ao = Self::slot_off(*a);
                            let _ = writeln!(
                                self.text,
                                "    movq {ao}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                                16 + 8 * i
                            );
                        }
                    } else {
                        let max_fields = variants.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0);
                        let size = 24 + 8 * max_fields;
                        let _ = writeln!(
                            self.text,
                            "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                        );
                        self.store_rax(*dst);
                        let doff = Self::slot_off(*dst);
                        let _ = writeln!(
                            self.text,
                            "    movq {doff}(%rbp), %rcx\n    movq ${variant_idx}, 16(%rcx)"
                        );
                        for (i, a) in args.iter().enumerate() {
                            let ao = Self::slot_off(*a);
                            let _ = writeln!(
                                self.text,
                                "    movq {ao}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                                24 + 8 * i
                            );
                        }
                    }
                }
            }
            Inst::MakeArray { dst, elem_ty, elems } => {
                let aty = Ty::Array(Box::new(elem_ty.clone()), elems.len());
                let ops = self.ops_label(&aty);
                let size = 24 + 8 * elems.len();
                let _ = writeln!(
                    self.text,
                    "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                );
                self.store_rax(*dst);
                let doff = Self::slot_off(*dst);
                let _ = writeln!(
                    self.text,
                    "    movq {doff}(%rbp), %rcx\n    movq ${}, 16(%rcx)",
                    elems.len()
                );
                for (i, e) in elems.iter().enumerate() {
                    let eo = Self::slot_off(*e);
                    let _ = writeln!(
                        self.text,
                        "    movq {eo}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                        24 + 8 * i
                    );
                }
            }
            Inst::ArrayRepeat { dst, elem_ty, count, elem } => {
                let aty = Ty::Array(Box::new(elem_ty.clone()), *count);
                let ops = self.ops_label(&aty);
                let size = 24 + 8 * count;
                let _ = writeln!(
                    self.text,
                    "    movq ${size}, %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_obj_new"
                );
                self.store_rax(*dst);
                let doff = Self::slot_off(*dst);
                let eo = Self::slot_off(*elem);
                if *count == 0 {
                    if is_owned(elem_ty) {
                        let _ = writeln!(self.text, "    movq {eo}(%rbp), %rdi\n    call vice_drop");
                    }
                } else {
                    let _ = writeln!(
                        self.text,
                        "    movq {doff}(%rbp), %rcx\n    movq ${count}, 16(%rcx)\n    movq {eo}(%rbp), %rax\n    movq %rax, 24(%rcx)"
                    );
                    for i in 1..*count {
                        if is_owned(elem_ty) {
                            let _ = writeln!(
                                self.text,
                                "    movq {eo}(%rbp), %rdi\n    call vice_dup\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                                24 + 8 * i
                            );
                        } else {
                            let _ = writeln!(
                                self.text,
                                "    movq {eo}(%rbp), %rax\n    movq {doff}(%rbp), %rcx\n    movq %rax, {}(%rcx)",
                                24 + 8 * i
                            );
                        }
                    }
                }
            }
            Inst::VecNew { dst, elem_ty } => {
                let vty = Ty::Vec(Box::new(elem_ty.clone()));
                let vops = self.ops_label(&vty);
                let eops = self.ops_label(elem_ty);
                let _ = writeln!(
                    self.text,
                    "    xorl %edi, %edi\n    leaq {eops}(%rip), %rsi\n    leaq {vops}(%rip), %rdx\n    call vice_vec_new"
                );
                self.store_rax(*dst);
            }
            Inst::VecWithCapacity { dst, elem_ty, cap, span } => {
                let vty = Ty::Vec(Box::new(elem_ty.clone()));
                let vops = self.ops_label(&vty);
                let eops = self.ops_label(elem_ty);
                let stub = self.make_error_stub("E0704", "negative vector capacity", "negative vector capacity", *span);
                let co = Self::slot_off(*cap);
                let _ = writeln!(
                    self.text,
                    "    movq {co}(%rbp), %rdi\n    leaq {eops}(%rip), %rsi\n    leaq {vops}(%rip), %rdx\n    leaq {stub}(%rip), %rcx\n    call vice_vec_with_capacity"
                );
                self.store_rax(*dst);
            }
            Inst::MapNew { dst, key_ty, val_ty } => {
                let mty = Ty::Map(Box::new(key_ty.clone()), Box::new(val_ty.clone()));
                let mops = self.ops_label(&mty);
                let kops = self.ops_label(key_ty);
                let vops = self.ops_label(val_ty);
                let _ = writeln!(
                    self.text,
                    "    leaq {kops}(%rip), %rdi\n    leaq {vops}(%rip), %rsi\n    leaq {mops}(%rip), %rdx\n    call vice_map_new"
                );
                self.store_rax(*dst);
            }
            Inst::LoadField { dst, obj, offset, ty } => {
                let oo = Self::slot_off(*obj);
                let doff = Self::slot_off(*dst);
                let _ = writeln!(
                    self.text,
                    "    movq {oo}(%rbp), %rax\n    movq {offset}(%rax), %rcx"
                );
                if is_owned(ty) {
                    let _ = writeln!(
                        self.text,
                        "    movq %rcx, %rdi\n    call vice_dup\n    movq %rax, {doff}(%rbp)"
                    );
                } else {
                    let _ = writeln!(self.text, "    movq %rcx, {doff}(%rbp)");
                }
            }
            Inst::LoadTag { dst, obj } => {
                let oo = Self::slot_off(*obj);
                let doff = Self::slot_off(*dst);
                let ety = f.slots[obj.idx()].clone();
                let tagless = match &ety {
                    Ty::Enum(n, a) => self.prog.layouts.enum_tagless_info(n, a),
                    _ => None,
                };
                if let Some((unit_idx, payload_idx, _)) = tagless {
                    let id = self.tid(&ety);
                    let _ = writeln!(
                        self.text,
                        "    movq {oo}(%rbp), %rax\n    leaq vsingle_t{id}(%rip), %rcx\n    cmpq %rcx, %rax\n    movq ${payload_idx}, %rdx\n    movq ${unit_idx}, %r8\n    cmove %r8, %rdx\n    movq %rdx, {doff}(%rbp)"
                    );
                } else {
                    let _ = writeln!(
                        self.text,
                        "    movq {oo}(%rbp), %rax\n    movq 16(%rax), %rax\n    movq %rax, {doff}(%rbp)"
                    );
                }
            }
            Inst::StoreField { dst, obj, offset, field_ty, value } => {
                let oo = Self::slot_off(*obj);
                let vo = Self::slot_off(*value);
                let fops = self.ops_label(field_ty);
                let _ = writeln!(
                    self.text,
                    "    movq {oo}(%rbp), %rdi\n    movq ${offset}, %rsi\n    movq {vo}(%rbp), %rdx\n    leaq {fops}(%rip), %rcx\n    call vice_struct_store"
                );
                self.store_rax(*dst);
            }
            Inst::LoadIndex { dst, obj, index, elem_ty, is_vec, span } => {
                let oo = Self::slot_off(*obj);
                let io = Self::slot_off(*index);
                let doff = Self::slot_off(*dst);
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", *span);
                let err = self.next_label("idx_err");
                let done = self.next_label("idx_done");
                let _ = writeln!(
                    self.text,
                    "    movq {oo}(%rbp), %rax\n    movq {io}(%rbp), %rcx\n    testq %rcx, %rcx\n    js {err}\n    cmpq 16(%rax), %rcx\n    jge {err}"
                );
                if *is_vec {
                    let _ = writeln!(self.text, "    movq 32(%rax), %rdx\n    movq (%rdx,%rcx,8), %rcx");
                } else {
                    let _ = writeln!(self.text, "    movq 24(%rax,%rcx,8), %rcx");
                }
                if is_owned(elem_ty) {
                    let _ = writeln!(
                        self.text,
                        "    movq %rcx, %rdi\n    call vice_dup\n    movq %rax, {doff}(%rbp)"
                    );
                } else {
                    let _ = writeln!(self.text, "    movq %rcx, {doff}(%rbp)");
                }
                let _ = writeln!(self.text, "    jmp {done}\n{err}:\n    call {stub}\n{done}:");
            }
            Inst::StoreIndex { dst, obj, index, elem_ty, is_vec, value, span } => {
                let oo = Self::slot_off(*obj);
                let io = Self::slot_off(*index);
                let vo = Self::slot_off(*value);
                let eops = self.ops_label(elem_ty);
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", *span);
                let helper = if *is_vec { "vice_vec_set" } else { "vice_array_set" };
                let _ = writeln!(
                    self.text,
                    "    movq {oo}(%rbp), %rdi\n    movq {io}(%rbp), %rsi\n    movq {vo}(%rbp), %rdx\n    leaq {eops}(%rip), %rcx\n    leaq {stub}(%rip), %r8\n    call {helper}"
                );
                self.store_rax(*dst);
            }
        }
    }

    fn emit_user_call(&mut self, f: &IrFunc, dst: Slot, callee: &str, args: &[Slot], ret_ty: &Ty) {
        let args_bytes = args.len() * 8;
        let pad = args_bytes % 16 != 0;
        if pad {
            self.text.push_str("    subq $8, %rsp\n");
        }
        for a in args {
            let off = Self::slot_off(*a);
            let _ = writeln!(self.text, "    movq {off}(%rbp), %rax\n    pushq %rax");
        }
        let label = mangle_fn(callee);
        let _ = writeln!(self.text, "    call {label}");
        let bytes = args_bytes + if pad { 8 } else { 0 };
        if bytes > 0 {
            let _ = writeln!(self.text, "    addq ${bytes}, %rsp");
        }
        if *ret_ty == Ty::F64 {
            let doff = Self::slot_off(dst);
            let _ = writeln!(self.text, "    movsd %xmm0, {doff}(%rbp)");
        } else {
            self.store_rax(dst);
        }
        let _ = f;
    }

    fn emit_binary(
        &mut self,
        f: &IrFunc,
        dst: Slot,
        op: BinOp,
        lhs: Slot,
        rhs: Slot,
        operand_ty: &Ty,
        span: crate::Span,
    ) {
        use BinOp::*;
        if *operand_ty == Ty::F64 {
            let lo = Self::slot_off(lhs);
            let ro = Self::slot_off(rhs);
            let _ = writeln!(
                self.text,
                "    movsd {lo}(%rbp), %xmm0\n    movsd {ro}(%rbp), %xmm1"
            );
            match op {
                Add => self.text.push_str("    addsd %xmm1, %xmm0\n"),
                Sub => self.text.push_str("    subsd %xmm1, %xmm0\n"),
                Mul => self.text.push_str("    mulsd %xmm1, %xmm0\n"),
                Div => self.text.push_str("    divsd %xmm1, %xmm0\n"),
                Lt => self.text.push_str(
                    "    ucomisd %xmm0, %xmm1\n    seta %al\n    movzbl %al, %eax\n",
                ),
                Le => self.text.push_str(
                    "    ucomisd %xmm0, %xmm1\n    setae %al\n    movzbl %al, %eax\n",
                ),
                Gt => self.text.push_str(
                    "    ucomisd %xmm1, %xmm0\n    seta %al\n    movzbl %al, %eax\n",
                ),
                Ge => self.text.push_str(
                    "    ucomisd %xmm1, %xmm0\n    setae %al\n    movzbl %al, %eax\n",
                ),
                Eq => self.text.push_str(
                    "    ucomisd %xmm1, %xmm0\n    sete %al\n    setnp %dl\n    andb %dl, %al\n    movzbl %al, %eax\n",
                ),
                Ne => self.text.push_str(
                    "    ucomisd %xmm1, %xmm0\n    setne %al\n    setp %dl\n    orb %dl, %al\n    movzbl %al, %eax\n",
                ),
                Rem | And | Or => {}
            }
            if matches!(op, Add | Sub | Mul | Div) {
                let doff = Self::slot_off(dst);
                let _ = writeln!(self.text, "    movsd %xmm0, {doff}(%rbp)");
            } else {
                self.store_rax(dst);
            }
            return;
        }
        if *operand_ty == Ty::String {
            let lo = Self::slot_off(lhs);
            let ro = Self::slot_off(rhs);
            if op == Add {
                let _ = writeln!(
                    self.text,
                    "    movq {lo}(%rbp), %rdi\n    movq {ro}(%rbp), %rsi\n    call vice_str_concat"
                );
                self.store_rax(dst);
            } else if matches!(op, Eq | Ne) {
                let _ = writeln!(
                    self.text,
                    "    movq {lo}(%rbp), %rdi\n    movq {ro}(%rbp), %rsi\n    call vice_str_eq"
                );
                if op == Ne {
                    self.text.push_str("    xorl $1, %eax\n");
                }
                self.store_rax(dst);
            } else {
                let _ = writeln!(
                    self.text,
                    "    movq {lo}(%rbp), %rdi\n    movq {ro}(%rbp), %rsi\n    call vice_str_cmp\n    cmpl $0, %eax"
                );
                let set = match op {
                    Lt => "setl",
                    Le => "setle",
                    Gt => "setg",
                    Ge => "setge",
                    _ => "sete",
                };
                let _ = writeln!(self.text, "    {set} %al\n    movzbl %al, %eax");
                self.store_rax(dst);
            }
            return;
        }
        if is_owned(operand_ty) {
            // Structural equality on aggregates.
            let id = self.tid(operand_ty);
            let lo = Self::slot_off(lhs);
            let ro = Self::slot_off(rhs);
            let _ = writeln!(
                self.text,
                "    movq {lo}(%rbp), %rdi\n    movq {ro}(%rbp), %rsi\n    call vtype_t{id}_eq"
            );
            if op == Ne {
                self.text.push_str("    xorl $1, %eax\n");
            }
            self.store_rax(dst);
            return;
        }
        let lo = Self::slot_off(lhs);
        let ro = Self::slot_off(rhs);
        let _ = writeln!(self.text, "    movq {lo}(%rbp), %rax\n    movq {ro}(%rbp), %rdx");
        match op {
            Add => self.text.push_str("    addq %rdx, %rax\n"),
            Sub => self.text.push_str("    subq %rdx, %rax\n"),
            Mul => self.text.push_str("    imulq %rdx, %rax\n"),
            Div | Rem => {
                let stub = self.make_error_stub(
                    "E0601",
                    "integer division by zero or overflow",
                    "integer division by zero or overflow",
                    span,
                );
                let err_lbl = self.next_label("div_err");
                let ok_lbl = self.next_label("div_ok");
                let done_lbl = self.next_label("div_done");
                let _ = writeln!(
                    self.text,
                    "    testq %rdx, %rdx\n    je {err_lbl}\n    movabsq $0x8000000000000000, %rcx\n    cmpq %rcx, %rax\n    jne {ok_lbl}\n    cmpq $-1, %rdx\n    je {err_lbl}\n{ok_lbl}:\n    movq %rdx, %rcx\n    cqto\n    idivq %rcx"
                );
                if op == Rem {
                    self.text.push_str("    movq %rdx, %rax\n");
                }
                let _ = writeln!(self.text, "    jmp {done_lbl}\n{err_lbl}:\n    call {stub}\n{done_lbl}:");
            }
            Lt | Le | Gt | Ge | Eq | Ne => {
                self.text.push_str("    cmpq %rdx, %rax\n");
                let set = match op {
                    Lt => "setl",
                    Le => "setle",
                    Gt => "setg",
                    Ge => "setge",
                    Eq => "sete",
                    Ne => "setne",
                    _ => unreachable!(),
                };
                let _ = writeln!(self.text, "    {set} %al\n    movzbl %al, %eax");
            }
            And => self.text.push_str("    andq %rdx, %rax\n"),
            Or => self.text.push_str("    orq %rdx, %rax\n"),
        }
        self.store_rax(dst);
        let _ = f;
    }

    fn emit_print(&mut self, arg: Slot, ty: &Ty, stderr: bool) {
        let off = Self::slot_off(arg);
        let flag = if stderr { 1 } else { 0 };
        match ty {
            Ty::I64 => {
                let _ = writeln!(
                    self.text,
                    "    movq {off}(%rbp), %rdi\n    movq ${flag}, %rsi\n    call vice_print_i64"
                );
            }
            Ty::F64 => {
                let _ = writeln!(
                    self.text,
                    "    movsd {off}(%rbp), %xmm0\n    movq ${flag}, %rdi\n    call vice_print_f64"
                );
            }
            Ty::Bool => {
                let _ = writeln!(
                    self.text,
                    "    movq {off}(%rbp), %rdi\n    movq ${flag}, %rsi\n    call vice_print_bool"
                );
            }
            Ty::String => {
                let _ = writeln!(
                    self.text,
                    "    movq {off}(%rbp), %rdi\n    movq ${flag}, %rsi\n    call vice_print_str"
                );
            }
            _ => {}
        }
    }

    fn emit_term(&mut self, label: &str, f: &IrFunc, term: &Terminator) {
        let lab = sanitize_label(label);
        match term {
            Terminator::Jmp(t) => {
                let _ = writeln!(self.text, "    jmp .Lfn_{lab}_b{t}");
            }
            Terminator::Br { cond, then_block, else_block } => {
                let off = Self::slot_off(*cond);
                let _ = writeln!(
                    self.text,
                    "    movq {off}(%rbp), %rax\n    testq %rax, %rax\n    jne .Lfn_{lab}_b{then_block}\n    jmp .Lfn_{lab}_b{else_block}"
                );
            }
            Terminator::Ret { value, ty } => {
                if let Some(slot) = value {
                    let off = Self::slot_off(*slot);
                    match ty {
                        Ty::F64 => {
                            let _ = writeln!(self.text, "    movsd {off}(%rbp), %xmm0");
                        }
                        Ty::Unit => self.text.push_str("    xorl %eax, %eax\n"),
                        _ => {
                            let _ = writeln!(self.text, "    movq {off}(%rbp), %rax");
                        }
                    }
                } else if *ty == Ty::F64 {
                    self.text.push_str("    xorpd %xmm0, %xmm0\n");
                } else {
                    self.text.push_str("    xorl %eax, %eax\n");
                }
                let _ = writeln!(self.text, "    jmp .Lfn_{lab}_ret");
            }
            Terminator::Unreachable => {
                self.text.push_str("    ud2\n");
            }
        }
        let _ = f;
    }

    fn make_error_stub(&mut self, code: &str, message: &str, json_message: &str, span: crate::Span) -> String {
        let (line, col) = self.index.line_col(self.src, span.start);
        let (end_line, end_col) = self.index.line_col(self.src, span.end);
        let human = format!("error[{code}]: {message} (at line {line}, col {col})\n");
        let json = format!(
            "{{\"severity\":\"error\",\"code\":\"{code}\",\"message\":\"{json_message}\",\"line\":{line},\"col\":{col},\"end_line\":{end_line},\"end_col\":{end_col},\"notes\":[]}}\n"
        );
        let human_lbl = self.intern(&human);
        let json_lbl = self.intern(&json);
        let env_lbl = self.intern("VICE_JSON");
        let stub = self.next_label("rt_err");
        let human_path = self.next_label("rt_human");
        let exit_path = self.next_label("rt_exit");
        let _ = writeln!(
            self.stubs,
            "{stub}:\n    pushq %rbp\n    movq %rsp, %rbp\n    leaq {env_lbl}(%rip), %rdi\n    call getenv@PLT\n    testq %rax, %rax\n    je {human_path}\n    movl $2, %edi\n    leaq {json_lbl}(%rip), %rsi\n    xorl %eax, %eax\n    call dprintf@PLT\n    jmp {exit_path}\n{human_path}:\n    movl $2, %edi\n    leaq {human_lbl}(%rip), %rsi\n    xorl %eax, %eax\n    call dprintf@PLT\n{exit_path}:\n    movl $1, %edi\n    call exit@PLT\n"
        );
        stub
    }
}

fn sanitize_label(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    out
}

impl<'a> Emitter<'a> {
    // Placeholder; implemented in emitter_runtime.rs content below in this file.
    fn emit_runtime(&mut self) {
        self.emit_runtime_impl();
    }
}

impl<'a> Emitter<'a> {
    fn emit_len_rax(&mut self, f: &IrFunc, slot: Slot, ty: &Ty) {
        match ty {
            Ty::String => {
                let o = Self::slot_off(slot);
                let _ = writeln!(self.text, "    movq {o}(%rbp), %rdi\n    call vice_str_len");
            }
            Ty::Vec(_) => {
                let o = Self::slot_off(slot);
                let _ = writeln!(self.text, "    movq {o}(%rbp), %rdi\n    call vice_vec_len");
            }
            Ty::Map(_, _) => {
                let o = Self::slot_off(slot);
                let _ = writeln!(self.text, "    movq {o}(%rbp), %rdi\n    call vice_map_len");
            }
            Ty::Array(_, n) => {
                let _ = slot;
                let _ = writeln!(self.text, "    movq ${n}, %rax");
            }
            _ => {
                let _ = f;
            }
        }
    }

    fn emit_builtin_call(
        &mut self,
        f: &IrFunc,
        dst: Slot,
        callee: &str,
        args: &[Slot],
        ret_ty: &Ty,
        span: crate::Span,
    ) {
        let slot_ty = |i: usize| f.slots[args[i].idx()].clone();
        match callee {
            "len" => {
                let t = slot_ty(0);
                self.emit_len_rax(f, args[0], &t);
                self.store_rax(dst);
            }
            "is_empty" => {
                let t = slot_ty(0);
                self.emit_len_rax(f, args[0], &t);
                self.text.push_str("    testq %rax, %rax\n    sete %al\n    movzbl %al, %eax\n");
                self.store_rax(dst);
            }
            "byte_at" => {
                let stub = self.make_error_stub("E0701", "string index out of bounds", "string index out of bounds", span);
                let so = Self::slot_off(args[0]);
                let io = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {so}(%rbp), %rdi\n    movq {io}(%rbp), %rsi\n    leaq {stub}(%rip), %rdx\n    call vice_str_byte_at"
                );
                self.store_rax(dst);
            }
            "slice" => {
                let stub = self.make_error_stub("E0702", "invalid string slice", "invalid string slice", span);
                let so = Self::slot_off(args[0]);
                let ao = Self::slot_off(args[1]);
                let bo = Self::slot_off(args[2]);
                let _ = writeln!(
                    self.text,
                    "    movq {so}(%rbp), %rdi\n    movq {ao}(%rbp), %rsi\n    movq {bo}(%rbp), %rdx\n    leaq {stub}(%rip), %rcx\n    call vice_str_slice"
                );
                self.store_rax(dst);
            }
            "to_i64" => {
                let ops = self.ops_label(ret_ty);
                let so = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {so}(%rbp), %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_str_to_i64"
                );
                self.store_rax(dst);
            }
            "to_f64" => {
                let ops = self.ops_label(ret_ty);
                let so = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {so}(%rbp), %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_str_to_f64"
                );
                self.store_rax(dst);
            }
            "from_byte" => {
                let stub = self.make_error_stub("E0704", "byte value out of range", "byte value out of range", span);
                let co = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {co}(%rbp), %rdi\n    leaq {stub}(%rip), %rsi\n    call vice_str_from_byte"
                );
                self.store_rax(dst);
            }
            "join" => {
                let vo = Self::slot_off(args[0]);
                let so = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {vo}(%rbp), %rdi\n    movq {so}(%rbp), %rsi\n    call vice_str_join"
                );
                self.store_rax(dst);
            }
            "to_string" => {
                let t = slot_ty(0);
                let ao = Self::slot_off(args[0]);
                match t {
                    Ty::I64 => {
                        let _ = writeln!(self.text, "    movq {ao}(%rbp), %rdi\n    call vice_i64_to_string");
                        self.store_rax(dst);
                    }
                    Ty::F64 => {
                        let _ = writeln!(
                            self.text,
                            "    movsd {ao}(%rbp), %xmm0\n    call vice_f64_to_string"
                        );
                        self.store_rax(dst);
                    }
                    Ty::Bool => {
                        let _ = writeln!(self.text, "    movq {ao}(%rbp), %rdi\n    call vice_bool_to_string");
                        self.store_rax(dst);
                    }
                    Ty::String => {
                        let doff = Self::slot_off(dst);
                        let _ = writeln!(
                            self.text,
                            "    movq {ao}(%rbp), %rdi\n    call vice_dup\n    movq %rax, {doff}(%rbp)"
                        );
                    }
                    _ => {}
                }
            }
            "get" => {
                let t = slot_ty(0);
                let opt_ops = self.ops_label(ret_ty);
                let co = Self::slot_off(args[0]);
                let ko = Self::slot_off(args[1]);
                match t {
                    Ty::Vec(_) => {
                        let _ = writeln!(
                            self.text,
                            "    movq {co}(%rbp), %rdi\n    movq {ko}(%rbp), %rsi\n    leaq {opt_ops}(%rip), %rdx\n    call vice_vec_get"
                        );
                    }
                    Ty::Map(_, _) => {
                        let _ = writeln!(
                            self.text,
                            "    movq {co}(%rbp), %rdi\n    movq {ko}(%rbp), %rsi\n    leaq {opt_ops}(%rip), %rdx\n    call vice_map_get"
                        );
                    }
                    _ => {}
                }
                self.store_rax(dst);
            }
            "contains_key" => {
                let mo = Self::slot_off(args[0]);
                let ko = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {mo}(%rbp), %rdi\n    movq {ko}(%rbp), %rsi\n    call vice_map_contains_key"
                );
                self.store_rax(dst);
            }
            "read_file" => {
                let ops = self.ops_label(ret_ty);
                let po = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {po}(%rbp), %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_read_file"
                );
                self.store_rax(dst);
            }
            "write_file" => {
                let ops = self.ops_label(ret_ty);
                let po = Self::slot_off(args[0]);
                let co = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {po}(%rbp), %rdi\n    movq {co}(%rbp), %rsi\n    leaq {ops}(%rip), %rdx\n    call vice_write_file"
                );
                self.store_rax(dst);
            }
            "remove_file" => {
                let ops = self.ops_label(ret_ty);
                let po = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {po}(%rbp), %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_remove_file"
                );
                self.store_rax(dst);
            }
            "assert" => {
                let stub = self.make_error_stub("E0703", "assertion failed", "assertion failed", span);
                let co = Self::slot_off(args[0]);
                let _mo = Self::slot_off(args[1]);
                let ok = self.next_label("assert_ok");
                let _ = writeln!(
                    self.text,
                    "    movq {co}(%rbp), %rax\n    testq %rax, %rax\n    jne {ok}\n    call {stub}\n{ok}:"
                );
                let _ = writeln!(self.text, "    xorl %eax, %eax");
                self.store_rax(dst);
            }
            "assert_eq" => {
                let stub = self.make_error_stub("E0703", "assertion failed", "assertion failed", span);
                let t = slot_ty(0);
                let eq_id = self.tid(&t);
                let ao = Self::slot_off(args[0]);
                let bo = Self::slot_off(args[1]);
                let _mo = Self::slot_off(args[2]);
                let ok = self.next_label("assert_eq_ok");
                let _ = writeln!(
                    self.text,
                    "    movq {ao}(%rbp), %rdi\n    movq {bo}(%rbp), %rsi\n    call vtype_t{eq_id}_eq\n    testq %rax, %rax\n    jne {ok}\n    call {stub}\n{ok}:"
                );
                let _ = t;
                let _ = (ao, bo, _mo);
                let _ = writeln!(self.text, "    xorl %eax, %eax");
                self.store_rax(dst);
            }
            "args" => {
                let vty = Ty::Vec(Box::new(Ty::String));
                let eops = self.ops_label(&Ty::String);
                let vops = self.ops_label(&vty);
                let _ = writeln!(
                    self.text,
                    "    leaq {eops}(%rip), %rdi\n    leaq {vops}(%rip), %rsi\n    call vice_args"
                );
                self.store_rax(dst);
            }
            "get_env" => {
                let ops = self.ops_label(ret_ty);
                let no = Self::slot_off(args[0]);
                let _ = writeln!(
                    self.text,
                    "    movq {no}(%rbp), %rdi\n    leaq {ops}(%rip), %rsi\n    call vice_get_env"
                );
                self.store_rax(dst);
            }
            "exit" => {
                let co = Self::slot_off(args[0]);
                let _ = writeln!(self.text, "    xorl %eax, %eax");
                self.store_rax(dst);
                let _ = writeln!(self.text, "    movq {co}(%rbp), %rdi\n    call exit@PLT");
            }
            "run_process" => {
                let ops = self.ops_label(ret_ty);
                let rrops = self.ops_label(&Ty::Struct("RunResult".into(), Vec::new()));
                let po = Self::slot_off(args[0]);
                let ao = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {po}(%rbp), %rdi\n    movq {ao}(%rbp), %rsi\n    leaq {ops}(%rip), %rdx\n    leaq {rrops}(%rip), %rcx\n    call vice_run_process"
                );
                self.store_rax(dst);
            }
            _ => {}
        }
    }

    fn emit_mut_call(
        &mut self,
        f: &IrFunc,
        dst: Slot,
        recv_in: Slot,
        recv_out: Slot,
        op: &str,
        args: &[Slot],
        recv_ty: &Ty,
        ret_ty: &Ty,
        span: crate::Span,
    ) {
        let assign_recv = |this: &mut Self| {
            this.store_rax(recv_out);
        };
        let store_unit = |this: &mut Self| {
            this.text.push_str("    xorl %eax, %eax\n");
            this.store_rax(dst);
        };
        match (op, recv_ty) {
            ("push", Ty::Vec(elem)) => {
                let ro = Self::slot_off(recv_in);
                let xo = Self::slot_off(args[0]);
                let eops = self.ops_label(elem);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    movq {xo}(%rbp), %rsi\n    leaq {eops}(%rip), %rdx\n    call vice_vec_push"
                );
                assign_recv(self);
                store_unit(self);
            }
            ("pop", Ty::Vec(_)) => {
                let ro = Self::slot_off(recv_in);
                let opt_ops = self.ops_label(ret_ty);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    leaq {opt_ops}(%rip), %rsi\n    call vice_vec_pop"
                );
                let roff = Self::slot_off(recv_out);
                let doff = Self::slot_off(dst);
                let _ = writeln!(self.text, "    movq %rax, {roff}(%rbp)\n    movq %rdx, {doff}(%rbp)");
            }
            ("set", Ty::Vec(elem)) => {
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", span);
                let ro = Self::slot_off(recv_in);
                let io = Self::slot_off(args[0]);
                let xo = Self::slot_off(args[1]);
                let eops = self.ops_label(elem);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    movq {io}(%rbp), %rsi\n    movq {xo}(%rbp), %rdx\n    leaq {eops}(%rip), %rcx\n    leaq {stub}(%rip), %r8\n    call vice_vec_set"
                );
                assign_recv(self);
                store_unit(self);
            }
            ("clear", Ty::Vec(elem)) => {
                let ro = Self::slot_off(recv_in);
                let eops = self.ops_label(elem);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    leaq {eops}(%rip), %rsi\n    call vice_vec_clear"
                );
                assign_recv(self);
                store_unit(self);
            }
            ("clear", Ty::Map(_, _)) => {
                let ro = Self::slot_off(recv_in);
                let _ = writeln!(self.text, "    movq {ro}(%rbp), %rdi\n    call vice_map_clear");
                assign_recv(self);
                store_unit(self);
            }
            ("insert", Ty::Map(_, _)) => {
                let ro = Self::slot_off(recv_in);
                let ko = Self::slot_off(args[0]);
                let vo = Self::slot_off(args[1]);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    movq {ko}(%rbp), %rsi\n    movq {vo}(%rbp), %rdx\n    call vice_map_insert"
                );
                assign_recv(self);
                store_unit(self);
            }
            ("remove", Ty::Map(_, _)) => {
                let ro = Self::slot_off(recv_in);
                let ko = Self::slot_off(args[0]);
                let opt_ops = self.ops_label(ret_ty);
                let _ = writeln!(
                    self.text,
                    "    movq {ro}(%rbp), %rdi\n    movq {ko}(%rbp), %rsi\n    leaq {opt_ops}(%rip), %rdx\n    call vice_map_remove"
                );
                let roff = Self::slot_off(recv_out);
                let doff = Self::slot_off(dst);
                let _ = writeln!(self.text, "    movq %rax, {roff}(%rbp)\n    movq %rdx, {doff}(%rbp)");
            }
            _ => {
                let _ = f;
            }
        }
    }
}

impl<'a> Emitter<'a> {
    fn emit_runtime_impl(&mut self) {
        let nl = self.intern("\n");
        let fmt_i64_print = self.intern("%ld\n");
        let fmt_f64_print = self.intern("%.15g\n");
        let fmt_s_print = self.intern("%s\n");
        let true_str = self.intern("true");
        let false_str = self.intern("false");
        let fmt_i64_dec = self.intern("%ld");
        let fmt_f64_dec = self.intern("%.15g");
        let mode_rb = self.intern("rb");
        let mode_wb = self.intern("wb");
        let errmsg = self.intern("I/O error");
        let errproc = self.intern("process failed");

        // Save argc/argv in the C main wrapper.
        // (Handled by rewriting the main stub in finish via a marker; see below.)

        let runtime = format!(
            r#"
vice_scalar_dup:
    movq %rdi, %rax
    ret

vice_scalar_drop:
    ret

vice_dup:
    addq $1, (%rdi)
    movq %rdi, %rax
    ret

vice_drop:
    subq $1, (%rdi)
    jne .Ldrop_ret
    leaq vice_drop_head(%rip), %rax
    movq (%rax), %rcx
    movq %rcx, (%rdi)
    movq %rdi, (%rax)
    cmpq $0, vice_drop_active(%rip)
    jne .Ldrop_ret
    movq $1, vice_drop_active(%rip)
.Ldrop_loop:
    movq vice_drop_head(%rip), %rdi
    testq %rdi, %rdi
    je .Ldrop_done
    movq (%rdi), %rcx
    movq %rcx, vice_drop_head(%rip)
    movq 8(%rdi), %rax
    movq 32(%rax), %rax
    subq $8, %rsp
    call *%rax
    addq $8, %rsp
    jmp .Ldrop_loop
.Ldrop_done:
    movq $0, vice_drop_active(%rip)
.Ldrop_ret:
    ret

vice_is_unique:
    cmpq $1, (%rdi)
    sete %al
    movzbl %al, %eax
    ret

vice_cow:
    cmpq $1, (%rdi)
    je .Lcow_unique
    pushq %rbp
    movq %rsp, %rbp
    subq $16, %rsp
    movq %rdi, -8(%rbp)
    movq 8(%rdi), %rax
    movq 16(%rax), %rax
    call *%rax
    movq -8(%rbp), %rcx
    subq $1, (%rcx)
    leave
    ret
.Lcow_unique:
    movq %rdi, %rax
    ret

vice_obj_new:
    addq $7, %rdi
    andq $-8, %rdi
    cmpq $256, %rdi
    ja .Lobj_big
    movq %rdi, %rcx
    shrq $3, %rcx
    leaq vice_free_lists(%rip), %r8
    movq (%r8,%rcx,8), %rax
    testq %rax, %rax
    je .Lobj_bump
    movq (%rax), %rdx
    movq %rdx, (%r8,%rcx,8)
    movq $1, (%rax)
    movq %rsi, 8(%rax)
    ret
.Lobj_bump:
    movq vice_pool_cur(%rip), %rax
    leaq (%rax,%rdi), %rdx
    cmpq vice_pool_end(%rip), %rdx
    jbe .Lobj_bump_ok
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movl $1048576, %edi
    call malloc@PLT
    testq %rax, %rax
    jne .Lobj_chunk_ok
    call abort@PLT
.Lobj_chunk_ok:
    movq %rax, vice_pool_cur(%rip)
    leaq 1048576(%rax), %rdx
    movq %rdx, vice_pool_end(%rip)
    movq -8(%rbp), %rdi
    movq -16(%rbp), %rsi
    leave
    movq vice_pool_cur(%rip), %rax
    leaq (%rax,%rdi), %rdx
.Lobj_bump_ok:
    movq %rdx, vice_pool_cur(%rip)
    movq $1, (%rax)
    movq %rsi, 8(%rax)
    ret
.Lobj_big:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    call malloc@PLT
    testq %rax, %rax
    jne .Lobj_big_ok
    call abort@PLT
.Lobj_big_ok:
    movq $1, (%rax)
    movq -16(%rbp), %rcx
    movq %rcx, 8(%rax)
    leave
    ret

vice_obj_free:
    addq $7, %rsi
    andq $-8, %rsi
    cmpq $256, %rsi
    ja .Lof_big
    movq %rsi, %rcx
    shrq $3, %rcx
    leaq vice_free_lists(%rip), %r8
    movq (%r8,%rcx,8), %rdx
    movq %rdx, (%rdi)
    movq %rdi, (%r8,%rcx,8)
    ret
.Lof_big:
    jmp free@PLT

vice_str_new:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    addq $25, %rsi
    movq %rsi, %rdi
    leaq vops_t0(%rip), %rsi
    call vice_obj_new
    movq %rax, -24(%rbp)
    movq -16(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq -8(%rbp), %rsi
    leaq 24(%rax), %rdi
    movq -16(%rbp), %rdx
    call memcpy@PLT
    movq -24(%rbp), %rax
    movq -16(%rbp), %rcx
    movb $0, 24(%rax,%rcx)
    leave
    ret

vice_str_len:
    movq 16(%rdi), %rax
    ret

vice_str_eq:
    movq 16(%rdi), %rdx
    cmpq 16(%rsi), %rdx
    jne .Lseq_false
    xorl %ecx, %ecx
    cmpq $16, %rdx
    ja .Lseq_memcmp
.Lseq_loop:
    cmpq %rdx, %rcx
    jae .Lseq_true
    movzbl 24(%rdi,%rcx,1), %eax
    cmpb 24(%rsi,%rcx,1), %al
    jne .Lseq_false
    incq %rcx
    jmp .Lseq_loop
.Lseq_true:
    movl $1, %eax
    ret
.Lseq_false:
    xorl %eax, %eax
    ret
.Lseq_memcmp:
    pushq %rbp
    movq %rsp, %rbp
    addq $24, %rdi
    addq $24, %rsi
    call memcmp@PLT
    testl %eax, %eax
    sete %al
    movzbl %al, %eax
    leave
    ret

vice_str_cmp:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -24(%rbp)
    movq 16(%rsi), %rax
    movq %rax, -32(%rbp)
    movq -24(%rbp), %rdx
    cmpq -32(%rbp), %rdx
    jle .Lscmp_min_ok
    movq -32(%rbp), %rdx
.Lscmp_min_ok:
    movq -8(%rbp), %rdi
    addq $24, %rdi
    movq -16(%rbp), %rsi
    addq $24, %rsi
    call memcmp@PLT
    testl %eax, %eax
    jne .Lscmp_done
    movq -24(%rbp), %rax
    cmpq -32(%rbp), %rax
    jl .Lscmp_less
    jg .Lscmp_greater
    xorl %eax, %eax
    leave
    ret
.Lscmp_less:
    movl $-1, %eax
    leave
    ret
.Lscmp_greater:
    movl $1, %eax
    leave
    ret
.Lscmp_done:
    leave
    ret

vice_str_concat:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -24(%rbp)
    movq 16(%rsi), %rax
    movq %rax, -32(%rbp)
    addq -24(%rbp), %rax
    movq %rax, -40(%rbp)
    addq $25, %rax
    movq %rax, %rdi
    leaq vops_t0(%rip), %rsi
    call vice_obj_new
    movq %rax, -48(%rbp)
    movq -40(%rbp), %rcx
    movq %rcx, 16(%rax)
    leaq 24(%rax), %rdi
    movq -8(%rbp), %rsi
    addq $24, %rsi
    movq -24(%rbp), %rdx
    call memcpy@PLT
    movq -48(%rbp), %rax
    leaq 24(%rax), %rdi
    addq -24(%rbp), %rdi
    movq -16(%rbp), %rsi
    addq $24, %rsi
    movq -32(%rbp), %rdx
    call memcpy@PLT
    movq -48(%rbp), %rax
    movq -40(%rbp), %rcx
    movb $0, 24(%rax,%rcx)
    leave
    ret

vice_str_clone:
    pushq %rbp
    movq %rsp, %rbp
    subq $16, %rsp
    movq %rdi, -8(%rbp)
    movq 16(%rdi), %rsi
    leaq 24(%rdi), %rdi
    call vice_str_new
    leave
    ret

vice_print_str:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    cmpq $0, -16(%rbp)
    je .Lpstr_out
    movq stderr@GOTPCREL(%rip), %rax
    movq (%rax), %rax
    jmp .Lpstr_have
.Lpstr_out:
    movq stdout@GOTPCREL(%rip), %rax
    movq (%rax), %rax
.Lpstr_have:
    movq %rax, -24(%rbp)
    movq -8(%rbp), %rdi
    addq $24, %rdi
    movl $1, %esi
    movq -8(%rbp), %rax
    movq 16(%rax), %rdx
    movq -24(%rbp), %rcx
    call fwrite@PLT
    leaq {nl}(%rip), %rdi
    movl $1, %esi
    movl $1, %edx
    movq -24(%rbp), %rcx
    call fwrite@PLT
    leave
    ret

vice_print_i64:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    cmpq $0, -16(%rbp)
    je .Lpi_out
    movq stderr@GOTPCREL(%rip), %rax
    movq (%rax), %rax
    jmp .Lpi_have
.Lpi_out:
    movq stdout@GOTPCREL(%rip), %rax
    movq (%rax), %rax
.Lpi_have:
    movq %rax, %rdi
    leaq {fmt_i64_print}(%rip), %rsi
    movq -8(%rbp), %rdx
    xorl %eax, %eax
    call fprintf@PLT
    leave
    ret

vice_print_f64:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %xmm0, -8(%rbp)
    movq %rdi, -16(%rbp)
    cmpq $0, -16(%rbp)
    je .Lpf_out
    movq stderr@GOTPCREL(%rip), %rax
    movq (%rax), %rax
    jmp .Lpf_have
.Lpf_out:
    movq stdout@GOTPCREL(%rip), %rax
    movq (%rax), %rax
.Lpf_have:
    movq %rax, %rdi
    leaq {fmt_f64_print}(%rip), %rsi
    movsd -8(%rbp), %xmm0
    movl $1, %eax
    call fprintf@PLT
    leave
    ret

vice_print_bool:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    cmpq $0, -16(%rbp)
    je .Lpb_out
    movq stderr@GOTPCREL(%rip), %rax
    movq (%rax), %rax
    jmp .Lpb_have
.Lpb_out:
    movq stdout@GOTPCREL(%rip), %rax
    movq (%rax), %rax
.Lpb_have:
    leaq {false_str}(%rip), %rdx
    cmpq $0, -8(%rbp)
    je .Lpb_printed
    leaq {true_str}(%rip), %rdx
.Lpb_printed:
    movq %rax, %rdi
    leaq {fmt_s_print}(%rip), %rsi
    xorl %eax, %eax
    call fprintf@PLT
    leave
    ret

vice_str_byte_at:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    testq %rsi, %rsi
    js .Lba_fail
    movq 16(%rdi), %rcx
    cmpq %rcx, %rsi
    jge .Lba_fail
    movq -8(%rbp), %rax
    movq -16(%rbp), %rcx
    movzbl 24(%rax,%rcx,1), %eax
    movq %rax, -32(%rbp)
    movq -32(%rbp), %rax
    leave
    ret
.Lba_fail:
    movq -24(%rbp), %rax
    call *%rax
    ud2

vice_str_slice:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    testq %rsi, %rsi
    js .Lsl_fail
    cmpq %rsi, %rdx
    jl .Lsl_fail
    movq 16(%rdi), %rcx
    cmpq %rcx, %rdx
    jg .Lsl_fail
    movq -16(%rbp), %rax
    cmpq 16(%rdi), %rax
    jge .Lsl_start_ok
    movq -8(%rbp), %rcx
    movzbl 24(%rcx,%rax,1), %ecx
    andl $0xC0, %ecx
    cmpl $0x80, %ecx
    je .Lsl_fail
.Lsl_start_ok:
    movq -24(%rbp), %rax
    movq -8(%rbp), %rcx
    cmpq 16(%rcx), %rax
    jge .Lsl_end_ok
    movq -8(%rbp), %rcx
    movzbl 24(%rcx,%rax,1), %ecx
    andl $0xC0, %ecx
    cmpl $0x80, %ecx
    je .Lsl_fail
.Lsl_end_ok:
    movq -8(%rbp), %rdi
    addq $24, %rdi
    addq -16(%rbp), %rdi
    movq -24(%rbp), %rsi
    subq -16(%rbp), %rsi
    call vice_str_new
    movq %rax, -40(%rbp)
    movq -40(%rbp), %rax
    leave
    ret
.Lsl_fail:
    movq -32(%rbp), %rax
    call *%rax
    ud2

vice_str_to_i64:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -32(%rbp)
    testq %rax, %rax
    je .Lti64_none
    leaq 24(%rdi), %rax
    movq %rax, -24(%rbp)
    movzbl (%rax), %edx
    cmpl $45, %edx
    je .Lti64_first_ok
    cmpl $43, %edx
    je .Lti64_first_ok
    cmpl $48, %edx
    jl .Lti64_none
    cmpl $57, %edx
    jg .Lti64_none
.Lti64_first_ok:
    call __errno_location@PLT
    movl $0, (%rax)
    movq $0, -40(%rbp)
    movq -24(%rbp), %rdi
    leaq -40(%rbp), %rsi
    movl $10, %edx
    call strtoll@PLT
    movq %rax, -48(%rbp)
    call __errno_location@PLT
    movl (%rax), %eax
    testl %eax, %eax
    jne .Lti64_none
    movq -24(%rbp), %rax
    addq -32(%rbp), %rax
    cmpq -40(%rbp), %rax
    jne .Lti64_none
    movl $24, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq -48(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -56(%rbp)
    jmp .Lti64_cleanup
.Lti64_none:
    movq -16(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -56(%rbp)
.Lti64_cleanup:
    movq -56(%rbp), %rax
    leave
    ret

vice_str_to_f64:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -32(%rbp)
    testq %rax, %rax
    je .Ltf64_none
    leaq 24(%rdi), %rax
    movq %rax, -24(%rbp)
    movzbl (%rax), %edx
    cmpl $45, %edx
    je .Ltf64_first_ok
    cmpl $43, %edx
    je .Ltf64_first_ok
    cmpl $46, %edx
    je .Ltf64_first_ok
    cmpl $48, %edx
    jl .Ltf64_none
    cmpl $57, %edx
    jg .Ltf64_none
.Ltf64_first_ok:
    call __errno_location@PLT
    movl $0, (%rax)
    movq $0, -40(%rbp)
    movq -24(%rbp), %rdi
    leaq -40(%rbp), %rsi
    call strtod@PLT
    movq %xmm0, -48(%rbp)
    call __errno_location@PLT
    movl (%rax), %eax
    testl %eax, %eax
    jne .Ltf64_none
    movq -24(%rbp), %rax
    addq -32(%rbp), %rax
    cmpq -40(%rbp), %rax
    jne .Ltf64_none
    movl $24, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq -48(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -56(%rbp)
    jmp .Ltf64_cleanup
.Ltf64_none:
    movq -16(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -56(%rbp)
.Ltf64_cleanup:
    movq -56(%rbp), %rax
    leave
    ret

vice_str_from_byte:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    cmpq $0, %rdi
    jl .Lfb_fail
    cmpq $255, %rdi
    jg .Lfb_fail
    movb %dil, -24(%rbp)
    leaq -24(%rbp), %rdi
    movl $1, %esi
    call vice_str_new
    leave
    ret
.Lfb_fail:
    movq -16(%rbp), %rax
    call *%rax
    ud2

vice_str_join:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -24(%rbp)
    movq $0, -32(%rbp)
    cmpq $0, -24(%rbp)
    jle .Ljoin_total_done
    movq -16(%rbp), %rax
    movq 16(%rax), %rax
    movq -24(%rbp), %rcx
    decq %rcx
    imulq %rcx, %rax
    movq %rax, -32(%rbp)
.Ljoin_total_done:
    movq $0, -40(%rbp)
.Ljoin_sum:
    movq -40(%rbp), %rax
    cmpq -24(%rbp), %rax
    jge .Ljoin_alloc
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq (%rdx,%rax,8), %rdx
    movq 16(%rdx), %rdx
    addq %rdx, -32(%rbp)
    incq -40(%rbp)
    jmp .Ljoin_sum
.Ljoin_alloc:
    movq -32(%rbp), %rdi
    addq $25, %rdi
    leaq vops_t0(%rip), %rsi
    call vice_obj_new
    movq %rax, -48(%rbp)
    movq -32(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq $0, -40(%rbp)
    movq $0, -56(%rbp)
.Ljoin_copy:
    movq -40(%rbp), %rax
    cmpq -24(%rbp), %rax
    jge .Ljoin_finish
    cmpq $0, -40(%rbp)
    je .Ljoin_copy_elem
    movq -16(%rbp), %rax
    movq 16(%rax), %rdx
    testq %rdx, %rdx
    je .Ljoin_copy_elem
    movq -48(%rbp), %rdi
    addq $24, %rdi
    addq -56(%rbp), %rdi
    movq -16(%rbp), %rsi
    addq $24, %rsi
    call memcpy@PLT
    movq -16(%rbp), %rax
    movq 16(%rax), %rax
    addq %rax, -56(%rbp)
.Ljoin_copy_elem:
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq -40(%rbp), %rax
    movq (%rdx,%rax,8), %rax
    movq %rax, -64(%rbp)
    movq -48(%rbp), %rdi
    addq $24, %rdi
    addq -56(%rbp), %rdi
    movq -64(%rbp), %rsi
    addq $24, %rsi
    movq -64(%rbp), %rax
    movq 16(%rax), %rdx
    call memcpy@PLT
    movq -64(%rbp), %rax
    movq 16(%rax), %rax
    addq %rax, -56(%rbp)
    incq -40(%rbp)
    jmp .Ljoin_copy
.Ljoin_finish:
    movq -48(%rbp), %rax
    movq -32(%rbp), %rcx
    movb $0, 24(%rax,%rcx)
    movq -48(%rbp), %rax
    leave
    ret

vice_i64_to_string:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    leaq -64(%rbp), %rdi
    movl $32, %esi
    leaq {fmt_i64_dec}(%rip), %rdx
    movq -8(%rbp), %rcx
    xorl %eax, %eax
    call snprintf@PLT
    movl %eax, -16(%rbp)
    leaq -64(%rbp), %rdi
    movl -16(%rbp), %esi
    call vice_str_new
    leave
    ret

vice_f64_to_string:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %xmm0, -8(%rbp)
    leaq -80(%rbp), %rdi
    movl $64, %esi
    leaq {fmt_f64_dec}(%rip), %rdx
    movsd -8(%rbp), %xmm0
    movl $1, %eax
    call snprintf@PLT
    movl %eax, -16(%rbp)
    leaq -80(%rbp), %rdi
    movl -16(%rbp), %esi
    call vice_str_new
    leave
    ret

vice_bool_to_string:
    pushq %rbp
    movq %rsp, %rbp
    subq $16, %rsp
    testq %rdi, %rdi
    je .Lbts_false
    leaq {true_str}(%rip), %rdi
    movl $4, %esi
    call vice_str_new
    leave
    ret
.Lbts_false:
    leaq {false_str}(%rip), %rdi
    movl $5, %esi
    call vice_str_new
    leave
    ret

vice_vec_new:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    cmpq $0, -8(%rbp)
    jge .Lvn_cap_ok
    movq $0, -8(%rbp)
.Lvn_cap_ok:
    movl $48, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq %rax, -32(%rbp)
    movq $0, 16(%rax)
    movq -8(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq -16(%rbp), %rcx
    movq %rcx, 40(%rax)
    movq $0, 32(%rax)
    cmpq $0, -8(%rbp)
    jle .Lvn_done
    movq -8(%rbp), %rdi
    shlq $3, %rdi
    call malloc@PLT
    movq -32(%rbp), %rcx
    movq %rax, 32(%rcx)
.Lvn_done:
    movq -32(%rbp), %rax
    leave
    ret

vice_vec_with_capacity:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    cmpq $0, -8(%rbp)
    jge .Lvwc_ok
    movq -32(%rbp), %rax
    call *%rax
    ud2
.Lvwc_ok:
    movq -8(%rbp), %rdi
    movq -16(%rbp), %rsi
    movq -24(%rbp), %rdx
    call vice_vec_new
    leave
    ret

vice_vec_push:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    call vice_cow
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    cmpq 24(%rax), %rcx
    jl .Lvp_store
    movq 24(%rax), %rcx
    testq %rcx, %rcx
    jne .Lvp_double
    movq $4, %rcx
    jmp .Lvp_have
.Lvp_double:
    shlq $1, %rcx
.Lvp_have:
    movq %rcx, -32(%rbp)
    movq 32(%rax), %rdi
    movq %rcx, %rsi
    shlq $3, %rsi
    call realloc@PLT
    movq -8(%rbp), %rcx
    movq %rax, 32(%rcx)
    movq -32(%rbp), %rdx
    movq %rdx, 24(%rcx)
.Lvp_store:
    movq -8(%rbp), %rax
    movq 16(%rax), %rcx
    movq 32(%rax), %rdx
    movq -16(%rbp), %r8
    movq %r8, (%rdx,%rcx,8)
    incq %rcx
    movq %rcx, 16(%rax)
    leave
    ret

vice_vec_pop:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    call vice_cow
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    testq %rcx, %rcx
    je .Lvpop_empty
    decq %rcx
    movq %rcx, 16(%rax)
    movq 32(%rax), %rdx
    movq (%rdx,%rcx,8), %r8
    movq %r8, -24(%rbp)
    movl $24, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq -24(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -32(%rbp)
    jmp .Lvpop_done
.Lvpop_empty:
    movq -16(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -32(%rbp)
.Lvpop_done:
    movq -8(%rbp), %rax
    movq -32(%rbp), %rdx
    leave
    ret

vice_vec_get:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    testq %rsi, %rsi
    js .Lvg_none
    movq 16(%rdi), %rcx
    cmpq %rcx, %rsi
    jge .Lvg_none
    movq 32(%rdi), %rdx
    movq (%rdx,%rsi,8), %rcx
    movq %rcx, -32(%rbp)
    movq 40(%rdi), %r9
    movq 0(%r9), %r9
    movq -32(%rbp), %rdi
    call *%r9
    movq %rax, -32(%rbp)
    movl $24, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq -32(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -40(%rbp)
    jmp .Lvg_drop
.Lvg_none:
    movq -24(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -40(%rbp)
.Lvg_drop:
    movq -40(%rbp), %rax
    leave
    ret

vice_vec_len:
    movq 16(%rdi), %rax
    ret

vice_vec_set:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    movq %r8, -40(%rbp)
    cmpq $1, (%rdi)
    je .Lvs_unique
    call vice_cow
    jmp .Lvs_cow_done
.Lvs_unique:
    movq %rdi, %rax
.Lvs_cow_done:
    movq %rax, -8(%rbp)
    movq -16(%rbp), %rcx
    testq %rcx, %rcx
    js .Lvs_fail
    cmpq 16(%rax), %rcx
    jge .Lvs_fail
    movq 32(%rax), %rdx
    movq (%rdx,%rcx,8), %rdi
    movq %rdi, -48(%rbp)
    movq -32(%rbp), %rax
    movq 8(%rax), %rax
    testq %rax, %rax
    je .Lvs_nodrop
    movq -48(%rbp), %rdi
    call *%rax
.Lvs_nodrop:
    movq -8(%rbp), %rax
    movq 32(%rax), %rdx
    movq -16(%rbp), %rcx
    movq -24(%rbp), %r8
    movq %r8, (%rdx,%rcx,8)
    movq -8(%rbp), %rax
    leave
    ret
.Lvs_fail:
    movq -40(%rbp), %rax
    call *%rax
    ud2

vice_array_set:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    movq %r8, -40(%rbp)
    cmpq $1, (%rdi)
    je .Las_unique
    call vice_cow
    jmp .Las_cow_done
.Las_unique:
    movq %rdi, %rax
.Las_cow_done:
    movq %rax, -8(%rbp)
    movq -16(%rbp), %rcx
    testq %rcx, %rcx
    js .Las_fail
    cmpq 16(%rax), %rcx
    jge .Las_fail
    movq 24(%rax,%rcx,8), %rdi
    movq %rdi, -48(%rbp)
    movq -32(%rbp), %rax
    movq 8(%rax), %rax
    testq %rax, %rax
    je .Las_nodrop
    movq -48(%rbp), %rdi
    call *%rax
.Las_nodrop:
    movq -8(%rbp), %rax
    movq -16(%rbp), %rcx
    movq -24(%rbp), %r8
    movq %r8, 24(%rax,%rcx,8)
    movq -8(%rbp), %rax
    leave
    ret
.Las_fail:
    movq -40(%rbp), %rax
    call *%rax
    ud2

vice_vec_clear:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    cmpq $1, (%rdi)
    je .Lvc_unique
    call vice_cow
    jmp .Lvc_cow_done
.Lvc_unique:
    movq %rdi, %rax
.Lvc_cow_done:
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    movq %rcx, -32(%rbp)
    movq $0, -24(%rbp)
.Lvc_loop:
    movq -24(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lvc_done
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq (%rdx,%rax,8), %rdi
    movq -16(%rbp), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lvc_nodrop
    call *%r9
.Lvc_nodrop:
    incq -24(%rbp)
    jmp .Lvc_loop
.Lvc_done:
    movq -8(%rbp), %rax
    movq $0, 16(%rax)
    leave
    ret

vice_map_new:
    pushq %rbp
    movq %rsp, %rbp
    subq $32, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movl $56, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq $0, 16(%rax)
    movq $0, 24(%rax)
    movq $0, 32(%rax)
    movq -8(%rbp), %rcx
    movq %rcx, 40(%rax)
    movq -16(%rbp), %rcx
    movq %rcx, 48(%rax)
    leave
    ret

vice_map_insert:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    cmpq $1, (%rdi)
    je .Lmi_unique
    call vice_cow
    jmp .Lmi_cow_done
.Lmi_unique:
    movq %rdi, %rax
.Lmi_cow_done:
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    movq %rcx, -32(%rbp)
    movq $0, -40(%rbp)
.Lmi_search:
    movq -40(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lmi_not_found
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq %rax, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq %rdx, -56(%rbp)
    movq 40(%rcx), %r9
    movq 24(%r9), %r9
    movq (%rdx), %rdi
    movq -16(%rbp), %rsi
    call *%r9
    testq %rax, %rax
    jne .Lmi_found
    incq -40(%rbp)
    jmp .Lmi_search
.Lmi_found:
    movq -56(%rbp), %rax
    movq 8(%rax), %rdi
    movq -8(%rbp), %rcx
    movq 48(%rcx), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmi_skipval
    call *%r9
.Lmi_skipval:
    movq -16(%rbp), %rdi
    movq -8(%rbp), %rcx
    movq 40(%rcx), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmi_skipkey
    call *%r9
.Lmi_skipkey:
    movq -56(%rbp), %rax
    movq -24(%rbp), %rcx
    movq %rcx, 8(%rax)
    jmp .Lmi_done
.Lmi_not_found:
    movq -8(%rbp), %rax
    movq 16(%rax), %rcx
    movq 24(%rax), %rdx
    cmpq %rdx, %rcx
    jl .Lmi_no_grow
    testq %rdx, %rdx
    jne .Lmi_double
    movq $4, %rdx
    jmp .Lmi_have
.Lmi_double:
    shlq $1, %rdx
.Lmi_have:
    movq %rdx, -64(%rbp)
    movq 32(%rax), %rdi
    movq %rdx, %rsi
    shlq $4, %rsi
    call realloc@PLT
    movq -8(%rbp), %rcx
    movq %rax, 32(%rcx)
    movq -64(%rbp), %rdx
    movq %rdx, 24(%rcx)
.Lmi_no_grow:
    movq -8(%rbp), %rax
    movq 16(%rax), %rcx
    movq 32(%rax), %rdx
    movq %rcx, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq -16(%rbp), %r8
    movq %r8, (%rdx)
    movq -24(%rbp), %r8
    movq %r8, 8(%rdx)
    incq %rcx
    movq %rcx, 16(%rax)
.Lmi_done:
    movq -8(%rbp), %rax
    leave
    ret

vice_map_get:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -32(%rbp)
    movq $0, -40(%rbp)
.Lmg_search:
    movq -40(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lmg_none
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq %rax, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq %rdx, -48(%rbp)
    movq 40(%rcx), %r9
    movq 24(%r9), %r9
    movq (%rdx), %rdi
    movq -16(%rbp), %rsi
    call *%r9
    testq %rax, %rax
    jne .Lmg_found
    incq -40(%rbp)
    jmp .Lmg_search
.Lmg_found:
    movq -48(%rbp), %rax
    movq 8(%rax), %rcx
    movq %rcx, -56(%rbp)
    movq -8(%rbp), %rax
    movq 48(%rax), %r9
    movq 0(%r9), %r9
    movq -56(%rbp), %rdi
    call *%r9
    movq %rax, -56(%rbp)
    movl $24, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq -56(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -64(%rbp)
    jmp .Lmg_cleanup
.Lmg_none:
    movq -24(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -64(%rbp)
.Lmg_cleanup:
    movq -64(%rbp), %rax
    leave
    ret

vice_map_contains_key:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq $0, -24(%rbp)
    movq 16(%rdi), %rax
    movq %rax, -32(%rbp)
    movq $0, -40(%rbp)
.Lmc_search:
    movq -40(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lmc_cleanup
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq %rax, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq 40(%rcx), %r9
    movq 24(%r9), %r9
    movq (%rdx), %rdi
    movq -16(%rbp), %rsi
    call *%r9
    testq %rax, %rax
    je .Lmc_next
    movq $1, -24(%rbp)
    jmp .Lmc_cleanup
.Lmc_next:
    incq -40(%rbp)
    jmp .Lmc_search
.Lmc_cleanup:
    movq -24(%rbp), %rax
    leave
    ret

vice_map_len:
    movq 16(%rdi), %rax
    ret

vice_map_clear:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    cmpq $1, (%rdi)
    je .Lmcl_unique
    call vice_cow
    jmp .Lmcl_cow_done
.Lmcl_unique:
    movq %rdi, %rax
.Lmcl_cow_done:
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    movq %rcx, -32(%rbp)
    movq $0, -24(%rbp)
.Lmcl_loop:
    movq -24(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lmcl_done
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq %rax, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq %rdx, -40(%rbp)
    movq (%rdx), %rdi
    movq 40(%rcx), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmcl_skipkey
    call *%r9
.Lmcl_skipkey:
    movq -40(%rbp), %rax
    movq 8(%rax), %rdi
    movq -8(%rbp), %rcx
    movq 48(%rcx), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmcl_skipval
    call *%r9
.Lmcl_skipval:
    incq -24(%rbp)
    jmp .Lmcl_loop
.Lmcl_done:
    movq -8(%rbp), %rax
    movq $0, 16(%rax)
    leave
    ret

vice_map_remove:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    cmpq $1, (%rdi)
    je .Lmr_unique
    call vice_cow
    jmp .Lmr_cow_done
.Lmr_unique:
    movq %rdi, %rax
.Lmr_cow_done:
    movq %rax, -8(%rbp)
    movq 16(%rax), %rcx
    movq %rcx, -32(%rbp)
    movq $0, -40(%rbp)
.Lmr_search:
    movq -40(%rbp), %rax
    cmpq -32(%rbp), %rax
    jge .Lmr_none
    movq -8(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq %rax, %r8
    shlq $4, %r8
    addq %r8, %rdx
    movq %rdx, -48(%rbp)
    movq 40(%rcx), %r9
    movq 24(%r9), %r9
    movq (%rdx), %rdi
    movq -16(%rbp), %rsi
    call *%r9
    testq %rax, %rax
    jne .Lmr_found
    incq -40(%rbp)
    jmp .Lmr_search
.Lmr_found:
    movq -48(%rbp), %rax
    movq 8(%rax), %rcx
    movq %rcx, -56(%rbp)
    movq (%rax), %rdi
    movq -8(%rbp), %rcx
    movq 40(%rcx), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmr_skipstored
    call *%r9
.Lmr_skipstored:
    movq -32(%rbp), %rdx
    subq -40(%rbp), %rdx
    decq %rdx
    testq %rdx, %rdx
    jle .Lmr_noshift
    shlq $4, %rdx
    movq -48(%rbp), %rdi
    leaq 16(%rdi), %rsi
    call memmove@PLT
.Lmr_noshift:
    movq -8(%rbp), %rax
    movq 16(%rax), %rcx
    decq %rcx
    movq %rcx, 16(%rax)
    movl $24, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq -56(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -64(%rbp)
    jmp .Lmr_cleanup
.Lmr_none:
    movq -24(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -64(%rbp)
.Lmr_cleanup:
    movq -16(%rbp), %rdi
    movq -8(%rbp), %rax
    movq 40(%rax), %r9
    movq 8(%r9), %r9
    testq %r9, %r9
    je .Lmr_skipkey
    call *%r9
.Lmr_skipkey:
    movq -8(%rbp), %rax
    movq -64(%rbp), %rdx
    leave
    ret

vice_struct_store:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    cmpq $1, (%rdi)
    je .Lss_unique
    call vice_cow
    jmp .Lss_cow_done
.Lss_unique:
    movq %rdi, %rax
.Lss_cow_done:
    movq %rax, -8(%rbp)
    movq -16(%rbp), %rcx
    movq (%rax,%rcx,1), %rdi
    movq %rdi, -40(%rbp)
    movq -32(%rbp), %rax
    movq 8(%rax), %rax
    testq %rax, %rax
    je .Lss_skipdrop
    movq -40(%rbp), %rdi
    call *%rax
.Lss_skipdrop:
    movq -8(%rbp), %rax
    movq -16(%rbp), %rcx
    movq -24(%rbp), %rdx
    movq %rdx, (%rax,%rcx,1)
    movq -8(%rbp), %rax
    leave
    ret

vice_read_file:
    pushq %rbp
    movq %rsp, %rbp
    subq $96, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    leaq 24(%rdi), %rdi
    leaq {mode_rb}(%rip), %rsi
    call fopen@PLT
    movq %rax, -24(%rbp)
    testq %rax, %rax
    je .Lrf_err
    movq -24(%rbp), %rdi
    xorl %esi, %esi
    movl $2, %edx
    call fseek@PLT
    movq -24(%rbp), %rdi
    call ftell@PLT
    movq %rax, -32(%rbp)
    cmpq $0, -32(%rbp)
    jl .Lrf_err_close
    movq -24(%rbp), %rdi
    xorl %esi, %esi
    xorl %edx, %edx
    call fseek@PLT
    movq -32(%rbp), %rdi
    incq %rdi
    call malloc@PLT
    movq %rax, -40(%rbp)
    movq -40(%rbp), %rdi
    movl $1, %esi
    movq -32(%rbp), %rdx
    movq -24(%rbp), %rcx
    call fread@PLT
    movq -24(%rbp), %rdi
    call fclose@PLT
    movq -40(%rbp), %rdi
    movq -32(%rbp), %rsi
    call vice_str_new
    movq %rax, -48(%rbp)
    movq -40(%rbp), %rdi
    call free@PLT
    movl $32, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq $0, 16(%rax)
    movq -48(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -56(%rbp)
    jmp .Lrf_cleanup
.Lrf_err_close:
    movq -24(%rbp), %rdi
    call fclose@PLT
.Lrf_err:
    leaq {errmsg}(%rip), %rdi
    movl $9, %esi
    call vice_str_new
    movq %rax, -48(%rbp)
    movl $32, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq $1, 16(%rax)
    movq -48(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -56(%rbp)
.Lrf_cleanup:
    movq -56(%rbp), %rax
    leave
    ret

vice_write_file:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    leaq 24(%rdi), %rdi
    leaq {mode_wb}(%rip), %rsi
    call fopen@PLT
    movq %rax, -32(%rbp)
    testq %rax, %rax
    je .Lwf_err
    movq -16(%rbp), %rax
    leaq 24(%rax), %rdi
    movl $1, %esi
    movq 16(%rax), %rdx
    movq -32(%rbp), %rcx
    call fwrite@PLT
    movq -32(%rbp), %rdi
    call fclose@PLT
    movl $32, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq $0, 16(%rax)
    movq $0, 24(%rax)
    movq %rax, -40(%rbp)
    jmp .Lwf_cleanup
.Lwf_err:
    leaq {errmsg}(%rip), %rdi
    movl $9, %esi
    call vice_str_new
    movq %rax, -48(%rbp)
    movl $32, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq $1, 16(%rax)
    movq -48(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -40(%rbp)
.Lwf_cleanup:
    movq -40(%rbp), %rax
    leave
    ret

vice_remove_file:
    pushq %rbp
    movq %rsp, %rbp
    subq $48, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    leaq 24(%rdi), %rdi
    call remove@PLT
    testl %eax, %eax
    jne .Lrmf_err
    movl $32, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq $0, 16(%rax)
    movq $0, 24(%rax)
    movq %rax, -24(%rbp)
    jmp .Lrmf_cleanup
.Lrmf_err:
    leaq {errmsg}(%rip), %rdi
    movl $9, %esi
    call vice_str_new
    movq %rax, -32(%rbp)
    movl $32, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq $1, 16(%rax)
    movq -32(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -24(%rbp)
.Lrmf_cleanup:
    movq -24(%rbp), %rax
    leave
    ret

vice_args:
    pushq %rbp
    movq %rsp, %rbp
    subq $80, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq vice_argc(%rip), %rdi
    movq -8(%rbp), %rsi
    movq -16(%rbp), %rdx
    call vice_vec_new
    movq %rax, -24(%rbp)
    movq $0, -32(%rbp)
.Largs_loop:
    movq -32(%rbp), %rax
    cmpq vice_argc(%rip), %rax
    jge .Largs_done
    movq vice_argv(%rip), %rcx
    movq (%rcx,%rax,8), %rdi
    movq %rdi, -40(%rbp)
    call strlen@PLT
    movq %rax, -48(%rbp)
    movq -40(%rbp), %rdi
    movq -48(%rbp), %rsi
    call vice_str_new
    movq -24(%rbp), %rdi
    movq %rax, %rsi
    movq -8(%rbp), %rdx
    call vice_vec_push
    movq %rax, -24(%rbp)
    incq -32(%rbp)
    jmp .Largs_loop
.Largs_done:
    movq -24(%rbp), %rax
    leave
    ret

vice_get_env:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    leaq 24(%rdi), %rdi
    call getenv@PLT
    movq %rax, -24(%rbp)
    testq %rax, %rax
    je .Lge_none
    movq %rax, %rdi
    call strlen@PLT
    movq %rax, -32(%rbp)
    movq -24(%rbp), %rdi
    movq -32(%rbp), %rsi
    call vice_str_new
    movq %rax, -40(%rbp)
    movl $24, %edi
    movq -16(%rbp), %rsi
    call vice_obj_new
    movq -40(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq %rax, -48(%rbp)
    jmp .Lge_cleanup
.Lge_none:
    movq -16(%rbp), %rax
    movq 40(%rax), %rax
    movq %rax, -48(%rbp)
.Lge_cleanup:
    movq -48(%rbp), %rax
    leave
    ret

vice_buf_append:
    pushq %rbp
    movq %rsp, %rbp
    subq $64, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    movq %r8, -40(%rbp)
    movq -16(%rbp), %rax
    movq (%rax), %rcx
    movq %rcx, -48(%rbp)
    addq %r8, %rcx
    movq %rcx, -56(%rbp)
    movq -24(%rbp), %rax
    movq (%rax), %rdx
    cmpq %rdx, %rcx
    jle .Lba_copy
    testq %rdx, %rdx
    jne .Lba_dbl
    movq $4, %rdx
    jmp .Lba_grow
.Lba_dbl:
    shlq $1, %rdx
.Lba_grow:
    cmpq %rcx, %rdx
    jge .Lba_have_cap
    shlq $1, %rdx
    jmp .Lba_grow
.Lba_have_cap:
    movq %rdx, -64(%rbp)
    movq -8(%rbp), %rax
    movq (%rax), %rdi
    movq %rdx, %rsi
    call realloc@PLT
    movq -8(%rbp), %rcx
    movq %rax, (%rcx)
    movq -24(%rbp), %rcx
    movq -64(%rbp), %rdx
    movq %rdx, (%rcx)
.Lba_copy:
    movq -8(%rbp), %rax
    movq (%rax), %rdi
    addq -48(%rbp), %rdi
    movq -32(%rbp), %rsi
    movq -40(%rbp), %rdx
    call memcpy@PLT
    movq -16(%rbp), %rax
    movq -56(%rbp), %rcx
    movq %rcx, (%rax)
    leave
    ret

vice_run_process:
    pushq %rbp
    movq %rsp, %rbp
    subq $224, %rsp
    movq %rdi, -8(%rbp)
    movq %rsi, -16(%rbp)
    movq %rdx, -24(%rbp)
    movq %rcx, -32(%rbp)
    movq $0, -40(%rbp)
    movq 16(%rsi), %rax
    movq %rax, -48(%rbp)
    movq %rax, %rdi
    addq $2, %rdi
    shlq $3, %rdi
    call malloc@PLT
    movq %rax, -40(%rbp)
    movq -8(%rbp), %rcx
    leaq 24(%rcx), %rdx
    movq %rdx, (%rax)
    movq $0, -184(%rbp)
.Lrp_argv:
    movq -184(%rbp), %rax
    cmpq -48(%rbp), %rax
    jge .Lrp_argv_done
    movq -16(%rbp), %rcx
    movq 32(%rcx), %rdx
    movq (%rdx,%rax,8), %rdx
    addq $24, %rdx
    movq -40(%rbp), %rcx
    movq %rdx, 8(%rcx,%rax,8)
    incq -184(%rbp)
    jmp .Lrp_argv
.Lrp_argv_done:
    movq -40(%rbp), %rax
    movq -48(%rbp), %rcx
    incq %rcx
    movq $0, (%rax,%rcx,8)
    leaq -208(%rbp), %rdi
    call pipe@PLT
    testl %eax, %eax
    jne .Lrp_err
    leaq -200(%rbp), %rdi
    call pipe@PLT
    testl %eax, %eax
    jne .Lrp_err
    leaq -216(%rbp), %rdi
    call pipe@PLT
    testl %eax, %eax
    jne .Lrp_err
    movl -212(%rbp), %edi
    movl $2, %esi
    movl $1, %edx
    call fcntl@PLT
    call fork@PLT
    testq %rax, %rax
    js .Lrp_err
    jne .Lrp_parent
    movl -204(%rbp), %edi
    movl $1, %esi
    call dup2@PLT
    movl -196(%rbp), %edi
    movl $2, %esi
    call dup2@PLT
    movl -208(%rbp), %edi
    call close@PLT
    movl -200(%rbp), %edi
    call close@PLT
    movl -204(%rbp), %edi
    call close@PLT
    movl -196(%rbp), %edi
    call close@PLT
    movl -216(%rbp), %edi
    call close@PLT
    movq -40(%rbp), %rax
    movq (%rax), %rdi
    movq -40(%rbp), %rsi
    call execvp@PLT
    movb $69, -220(%rbp)
    movl -212(%rbp), %edi
    leaq -220(%rbp), %rsi
    movl $1, %edx
    call write@PLT
    movl -212(%rbp), %edi
    call close@PLT
    movl $127, %edi
    call _exit@PLT
    ud2
.Lrp_parent:
    movq %rax, -56(%rbp)
    movl -204(%rbp), %edi
    call close@PLT
    movl -196(%rbp), %edi
    call close@PLT
    movl -212(%rbp), %edi
    call close@PLT
    movq $0, -88(%rbp)
    movq $0, -96(%rbp)
    movq $0, -104(%rbp)
    movq $0, -112(%rbp)
    movq $0, -120(%rbp)
    movq $0, -128(%rbp)
    movl $4096, %edi
    call malloc@PLT
    movq %rax, -136(%rbp)
.Lrp_poll:
    movl -208(%rbp), %eax
    testl %eax, %eax
    jns .Lrp_poll_continue
    cmpl $0, -200(%rbp)
    js .Lrp_done_io
.Lrp_poll_continue:
    movl -208(%rbp), %eax
    movl %eax, -176(%rbp)
    movw $1, -172(%rbp)
    movw $0, -170(%rbp)
    movl -200(%rbp), %eax
    movl %eax, -168(%rbp)
    movw $1, -164(%rbp)
    movw $0, -162(%rbp)
    leaq -176(%rbp), %rdi
    movl $2, %esi
    movl $-1, %edx
    call poll@PLT
    testl %eax, %eax
    js .Lrp_poll_retry
    cmpl $0, -176(%rbp)
    js .Lrp_check_err
    movzwl -170(%rbp), %eax
    testl $0x1b, %eax
    je .Lrp_check_err
    movl -176(%rbp), %edi
    movq -136(%rbp), %rsi
    movl $4096, %edx
    call read@PLT
    testq %rax, %rax
    jle .Lrp_out_eof
    movq %rax, -192(%rbp)
    leaq -88(%rbp), %rdi
    leaq -96(%rbp), %rsi
    leaq -104(%rbp), %rdx
    movq -136(%rbp), %rcx
    movq -192(%rbp), %r8
    call vice_buf_append
    jmp .Lrp_check_err
.Lrp_out_eof:
    movl -176(%rbp), %edi
    call close@PLT
    movl $-1, -208(%rbp)
.Lrp_check_err:
    cmpl $0, -168(%rbp)
    js .Lrp_poll
    movzwl -162(%rbp), %eax
    testl $0x1b, %eax
    je .Lrp_poll
    movl -168(%rbp), %edi
    movq -136(%rbp), %rsi
    movl $4096, %edx
    call read@PLT
    testq %rax, %rax
    jle .Lrp_err_eof
    movq %rax, -192(%rbp)
    leaq -112(%rbp), %rdi
    leaq -120(%rbp), %rsi
    leaq -128(%rbp), %rdx
    movq -136(%rbp), %rcx
    movq -192(%rbp), %r8
    call vice_buf_append
    jmp .Lrp_poll
.Lrp_err_eof:
    movl -168(%rbp), %edi
    call close@PLT
    movl $-1, -200(%rbp)
    jmp .Lrp_poll
.Lrp_poll_retry:
    call __errno_location@PLT
    cmpl $4, (%rax)
    je .Lrp_poll
.Lrp_done_io:
    movq -136(%rbp), %rdi
    call free@PLT
    movq -56(%rbp), %rdi
    leaq -64(%rbp), %rsi
    xorl %edx, %edx
    call waitpid@PLT
    movl -216(%rbp), %edi
    leaq -220(%rbp), %rsi
    movl $1, %edx
    call read@PLT
    movq %rax, -192(%rbp)
    movl -216(%rbp), %edi
    call close@PLT
    cmpq $0, -192(%rbp)
    jg .Lrp_exec_failed
    movq -64(%rbp), %rax
    movl %eax, %ecx
    andl $0x7f, %ecx
    testl %ecx, %ecx
    jne .Lrp_signaled
    shrl $8, %eax
    andl $0xff, %eax
    movq %rax, -184(%rbp)
    jmp .Lrp_build
.Lrp_signaled:
    movl -64(%rbp), %eax
    andl $0x7f, %eax
    addl $128, %eax
    movq %rax, -184(%rbp)
.Lrp_exec_failed:
    movq -88(%rbp), %rdi
    call free@PLT
    movq -112(%rbp), %rdi
    call free@PLT
    jmp .Lrp_err
.Lrp_build:
    movq -88(%rbp), %rdi
    movq -96(%rbp), %rsi
    call vice_str_new
    movq %rax, -136(%rbp)
    movq -112(%rbp), %rdi
    movq -120(%rbp), %rsi
    call vice_str_new
    movq %rax, -144(%rbp)
    movq -88(%rbp), %rdi
    call free@PLT
    movq -112(%rbp), %rdi
    call free@PLT
    movl $40, %edi
    movq -32(%rbp), %rsi
    call vice_obj_new
    movq %rax, -152(%rbp)
    movq -184(%rbp), %rcx
    movq %rcx, 16(%rax)
    movq -136(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq -144(%rbp), %rcx
    movq %rcx, 32(%rax)
    movl $32, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq $0, 16(%rax)
    movq -152(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -160(%rbp)
    jmp .Lrp_cleanup
.Lrp_err:
    leaq {errproc}(%rip), %rdi
    movl $14, %esi
    call vice_str_new
    movq %rax, -136(%rbp)
    movl $32, %edi
    movq -24(%rbp), %rsi
    call vice_obj_new
    movq $1, 16(%rax)
    movq -136(%rbp), %rcx
    movq %rcx, 24(%rax)
    movq %rax, -160(%rbp)
.Lrp_cleanup:
    movq -40(%rbp), %rdi
    testq %rdi, %rdi
    je .Lrp_no_argv_free
    call free@PLT
.Lrp_no_argv_free:
    movq -160(%rbp), %rax
    leave
    ret
"#
        );
        self.text.push_str(&runtime);

        // argc/argv globals are emitted in .data by finish().
    }
}

impl<'a> Emitter<'a> {
    fn emit_type_funcs(&mut self, id: usize, ty: &Ty) {
        match ty {
            Ty::I64 | Ty::Bool | Ty::Unit | Ty::Error => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    cmpq %rsi, %rdi\n    sete %al\n    movzbl %al, %eax\n    ret\n\n"
                ));
            }
            Ty::F64 => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    movq %rdi, %xmm0\n    movq %rsi, %xmm1\n    ucomisd %xmm1, %xmm0\n    sete %al\n    setnp %dl\n    andb %dl, %al\n    movzbl %al, %eax\n    ret\n\n"
                ));
            }
            Ty::String => {
                self.text.push_str(&format!(
                    "vtype_t{id}_drop:\n    movq 16(%rdi), %rsi\n    addq $25, %rsi\n    jmp vice_obj_free\n\nvtype_t{id}_clone:\n    jmp vice_str_clone\n\nvtype_t{id}_eq:\n    jmp vice_str_eq\n\n"
                ));
            }
            Ty::Struct(name, _) => {
                let fields = self.prog.layouts.struct_fields(name).unwrap_or_default();
                self.emit_struct_drop(id, &fields);
                self.emit_struct_clone(id, &fields);
                self.emit_struct_eq(id, &fields);
            }
            Ty::Enum(name, args) => {
                let variants = self.prog.layouts.enum_variants(name, args).unwrap_or_default();
                let tagless = self.prog.layouts.enum_tagless_info(name, args);
                if tagless.is_some() {
                    let _ = writeln!(
                        self.rodata,
                        ".section .data\n.align 8\nvsingle_t{id}:\n    .quad 0x4000000000000000\n    .quad vops_t{id}\n.section .rodata"
                    );
                } else {
                    for (i, (_, fields)) in variants.iter().enumerate() {
                        if fields.is_empty() {
                            let _ = writeln!(
                                self.rodata,
                                ".section .data\n.align 8\nvsingle_t{id}_v{i}:\n    .quad 0x4000000000000000\n    .quad vops_t{id}\n    .quad {i}\n.section .rodata"
                            );
                        }
                    }
                }
                self.emit_enum_drop(id, &variants, tagless.is_some());
                self.emit_enum_clone(id, &variants, tagless.as_ref());
                self.emit_enum_eq(id, &variants, tagless.is_some());
            }
            Ty::Array(elem, n) => {
                self.emit_array_drop(id, elem, *n);
                self.emit_array_clone(id, elem, *n);
                self.emit_array_eq(id, elem, *n);
            }
            Ty::Vec(elem) => {
                self.emit_vec_drop(id, elem);
                self.emit_vec_clone(id, elem);
                self.emit_vec_eq(id, elem);
            }
            Ty::Map(k, v) => {
                self.emit_map_drop(id, k, v);
                self.emit_map_clone(id, k, v);
                self.emit_map_eq(id, k, v);
            }
            Ty::Fn(_, _) => {
                self.text.push_str(&format!(
                    "vtype_t{id}_drop:\n    jmp free@PLT\n\nvtype_t{id}_clone:\n    movq %rdi, %rax\n    ret\n\nvtype_t{id}_eq:\n    xorl %eax, %eax\n    ret\n\n"
                ));
            }
            Ty::Var(_) | Ty::Named(_, _) => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    xorl %eax, %eax\n    ret\n\n"
                ));
            }
        }
    }

    fn emit_struct_drop(&mut self, id: usize, fields: &[Ty]) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $16, %rsp\n    movq %rdi, -8(%rbp)");
        for (i, f) in fields.iter().enumerate() {
            if is_owned(f) {
                let _ = writeln!(
                    s,
                    "    movq -8(%rbp), %rax\n    movq {}(%rax), %rdi\n    call vice_drop",
                    16 + 8 * i
                );
            }
        }
        let size = 16 + 8 * fields.len();
        let _ = writeln!(s, "    movq -8(%rbp), %rdi\n    movq ${size}, %rsi\n    call vice_obj_free\n    leave\n    ret\n\n");
        self.text.push_str(&s);
    }

    fn emit_enum_drop(&mut self, id: usize, variants: &[(String, Vec<Ty>)], tagless: bool) {
        let mut s = String::new();
        if tagless {
            let payload_fields = variants
                .iter()
                .find(|(_, fs)| !fs.is_empty())
                .map(|(_, fs)| fs.clone())
                .unwrap_or_default();
            let _ = writeln!(
                s,
                "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $16, %rsp\n    movq %rdi, -8(%rbp)"
            );
            for (j, f) in payload_fields.iter().enumerate() {
                if is_owned(f) {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {}(%rax), %rdi\n    call vice_drop",
                        16 + 8 * j
                    );
                }
            }
            let size = 16 + 8 * payload_fields.len();
            let _ = writeln!(
                s,
                "    movq -8(%rbp), %rdi\n    movq ${size}, %rsi\n    call vice_obj_free\n    leave\n    ret\n"
            );
        } else {
            let _ = writeln!(
                s,
                "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $16, %rsp\n    movq %rdi, -8(%rbp)\n    movq 16(%rdi), %rcx"
            );
            for i in 0..variants.len() {
                let _ = writeln!(s, "    cmpq ${i}, %rcx\n    je .Ltdrop_{id}_v{i}");
            }
            let _ = writeln!(s, "    jmp .Ltdrop_{id}_free");
            for (i, (_, fields)) in variants.iter().enumerate() {
                let _ = writeln!(s, ".Ltdrop_{id}_v{i}:");
                for (j, f) in fields.iter().enumerate() {
                    if is_owned(f) {
                        let _ = writeln!(
                            s,
                            "    movq -8(%rbp), %rax\n    movq {}(%rax), %rdi\n    call vice_drop",
                            24 + 8 * j
                        );
                    }
                }
                let _ = writeln!(s, "    jmp .Ltdrop_{id}_free");
            }
            let max_fields = variants.iter().map(|(_, f)| f.len()).max().unwrap_or(0);
            let size = 24 + 8 * max_fields;
            let _ = writeln!(
                s,
                ".Ltdrop_{id}_free:\n    movq -8(%rbp), %rdi\n    movq ${size}, %rsi\n    call vice_obj_free\n    leave\n    ret\n"
            );
        }
        self.text.push_str(&s);
    }

    fn emit_struct_clone(&mut self, id: usize, fields: &[Ty]) {
        let size = 16 + 8 * fields.len();
        let mut s = String::new();
        let _ = writeln!(
            s,
            "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq ${size}, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)"
        );
        for (i, f) in fields.iter().enumerate() {
            let off = 16 + 8 * i;
            if is_owned(f) {
                let _ = writeln!(
                    s,
                    "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    call vice_dup\n    movq -16(%rbp), %rcx\n    movq %rax, {off}(%rcx)"
                );
            } else {
                let _ = writeln!(
                    s,
                    "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, {off}(%rax)"
                );
            }
        }
        s.push_str("    movq -16(%rbp), %rax\n    leave\n    ret\n\n");
        self.text.push_str(&s);
    }

    fn emit_enum_clone(
        &mut self,
        id: usize,
        variants: &[(String, Vec<Ty>)],
        tagless: Option<&(usize, usize, Vec<Ty>)>,
    ) {
        let mut s = String::new();
        if let Some((_, payload_idx, pfields)) = tagless {
            let size = 16 + 8 * pfields.len();
            let _ = writeln!(
                s,
                "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    leaq vsingle_t{id}(%rip), %rax\n    cmpq %rax, %rdi\n    jne .Ltclone_{id}_alloc\n    movq %rdi, %rax\n    leave\n    ret\n.Ltclone_{id}_alloc:\n    movq ${size}, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)"
            );
            let fields = variants.get(*payload_idx).map(|(_, f)| f.clone()).unwrap_or_default();
            for (j, f) in fields.iter().enumerate() {
                let off = 16 + 8 * j;
                if is_owned(f) {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    call vice_dup\n    movq -16(%rbp), %rcx\n    movq %rax, {off}(%rcx)"
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, {off}(%rax)"
                    );
                }
            }
            s.push_str("    movq -16(%rbp), %rax\n    leave\n    ret\n\n");
        } else {
            let max_fields = variants.iter().map(|(_, f)| f.len()).max().unwrap_or(0);
            let size = 24 + 8 * max_fields;
            let _ = writeln!(
                s,
                "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq ${size}, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq -8(%rbp), %rcx\n    movq 16(%rcx), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, 16(%rax)"
            );
            let _ = writeln!(s, "    cmpq $0, %rdx\n    je .Ltclone_{id}_v0");
            for i in 1..variants.len() {
                let _ = writeln!(s, "    cmpq ${i}, %rdx\n    je .Ltclone_{id}_v{i}");
            }
            let _ = writeln!(s, "    jmp .Ltclone_{id}_done");
            for (i, (_, fields)) in variants.iter().enumerate() {
                let _ = writeln!(s, ".Ltclone_{id}_v{i}:");
                for (j, f) in fields.iter().enumerate() {
                    let off = 24 + 8 * j;
                    if is_owned(f) {
                        let _ = writeln!(
                            s,
                            "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    call vice_dup\n    movq -16(%rbp), %rcx\n    movq %rax, {off}(%rcx)"
                        );
                    } else {
                        let _ = writeln!(
                            s,
                            "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, {off}(%rax)"
                        );
                    }
                }
                let _ = writeln!(s, "    jmp .Ltclone_{id}_done");
            }
            let _ = writeln!(s, ".Ltclone_{id}_done:\n    movq -16(%rbp), %rax\n    leave\n    ret\n");
        }
        self.text.push_str(&s);
    }

    fn emit_array_drop(&mut self, id: usize, elem: &Ty, n: usize) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)");
        if is_owned(elem) && n > 0 {
            let _ = writeln!(s, "    movq $0, -16(%rbp)\n.Ltdrop_{id}_loop:\n    cmpq ${n}, -16(%rbp)\n    jge .Ltdrop_{id}_free\n    movq -8(%rbp), %rax\n    movq -16(%rbp), %rcx\n    movq 24(%rax,%rcx,8), %rdi\n    call vice_drop\n    incq -16(%rbp)\n    jmp .Ltdrop_{id}_loop");
        }
        let size = 24 + 8 * n;
        let _ = writeln!(s, ".Ltdrop_{id}_free:\n    movq -8(%rbp), %rdi\n    movq ${size}, %rsi\n    call vice_obj_free\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_array_clone(&mut self, id: usize, elem: &Ty, n: usize) {
        let size = 24 + 8 * n;
        let mut s = String::new();
        let _ = writeln!(
            s,
            "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $48, %rsp\n    movq %rdi, -8(%rbp)\n    movq ${size}, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq ${n}, 16(%rax)"
        );
        if n > 0 {
            let _ = writeln!(s, "    movq $0, -24(%rbp)\n.Ltclone_{id}_loop:\n    cmpq ${n}, -24(%rbp)\n    jge .Ltclone_{id}_done\n    movq -24(%rbp), %rcx");
            if is_owned(elem) {
                let _ = writeln!(s, "    movq -8(%rbp), %rax\n    movq 24(%rax,%rcx,8), %rdi\n    call vice_dup\n    movq -24(%rbp), %rcx\n    movq -16(%rbp), %rdx\n    movq %rax, 24(%rdx,%rcx,8)");
            } else {
                let _ = writeln!(s, "    movq -8(%rbp), %rax\n    movq 24(%rax,%rcx,8), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, 24(%rax,%rcx,8)");
            }
            let _ = writeln!(s, "    incq -24(%rbp)\n    jmp .Ltclone_{id}_loop");
        }
        let _ = writeln!(s, ".Ltclone_{id}_done:\n    movq -16(%rbp), %rax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_vec_drop(&mut self, id: usize, elem: &Ty) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $48, %rsp\n    movq %rdi, -8(%rbp)\n    movq 32(%rdi), %rax\n    movq %rax, -32(%rbp)");
        if is_owned(elem) {
            let _ = writeln!(s, "    movq $0, -16(%rbp)\n    movq 16(%rdi), %rax\n    movq %rax, -24(%rbp)\n.Ltdrop_{id}_loop:\n    movq -16(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Ltdrop_{id}_free_data\n    movq -32(%rbp), %rdx\n    movq (%rdx,%rax,8), %rdi\n    call vice_drop\n    incq -16(%rbp)\n    jmp .Ltdrop_{id}_loop");
        }
        let _ = writeln!(s, ".Ltdrop_{id}_free_data:\n    movq -32(%rbp), %rdi\n    call free@PLT\n    movq -8(%rbp), %rdi\n    movq $48, %rsi\n    call vice_obj_free\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_vec_clone(&mut self, id: usize, elem: &Ty) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $64, %rsp\n    movq %rdi, -8(%rbp)\n    movq $48, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq -8(%rbp), %rcx\n    movq 16(%rcx), %rax\n    movq %rax, -24(%rbp)\n    movq %rax, 16(%rax)");
        // Fix: store len in new object, not via rax after overwriting. Rewritten below.
        s.clear();
        let _ = writeln!(s, "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $64, %rsp\n    movq %rdi, -8(%rbp)\n    movq $48, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq -8(%rbp), %rcx\n    movq 16(%rcx), %rdx\n    movq %rdx, -24(%rbp)\n    movq %rdx, 16(%rax)\n    movq %rdx, 24(%rax)\n    movq 40(%rcx), %rdx\n    movq %rdx, 40(%rax)\n    movq $0, 32(%rax)\n    cmpq $0, -24(%rbp)\n    jle .Ltclone_{id}_done\n    movq -24(%rbp), %rdi\n    shlq $3, %rdi\n    call malloc@PLT\n    movq %rax, -48(%rbp)\n    movq -16(%rbp), %rcx\n    movq %rax, 32(%rcx)\n    movq $0, -32(%rbp)\n.Ltclone_{id}_loop:\n    movq -32(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Ltclone_{id}_done\n    movq -8(%rbp), %rcx\n    movq 32(%rcx), %rdx\n    movq -32(%rbp), %rax\n    movq (%rdx,%rax,8), %rdi");
        if is_owned(elem) {
            let _ = writeln!(s, "    call vice_dup");
        } else {
            let _ = writeln!(s, "    movq %rdi, %rax");
        }
        let _ = writeln!(s, "    movq -48(%rbp), %rdx\n    movq -32(%rbp), %rcx\n    movq %rax, (%rdx,%rcx,8)\n    incq -32(%rbp)\n    jmp .Ltclone_{id}_loop\n.Ltclone_{id}_done:\n    movq -16(%rbp), %rax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_map_drop(&mut self, id: usize, k: &Ty, v: &Ty) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_drop:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $48, %rsp\n    movq %rdi, -8(%rbp)\n    movq 32(%rdi), %rax\n    movq %rax, -32(%rbp)");
        if is_owned(k) || is_owned(v) {
            let _ = writeln!(s, "    movq $0, -16(%rbp)\n    movq 16(%rdi), %rax\n    movq %rax, -24(%rbp)\n.Ltdrop_{id}_loop:\n    movq -16(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Ltdrop_{id}_free_data\n    movq -32(%rbp), %rdx\n    movq %rax, %rcx\n    shlq $4, %rcx\n    addq %rcx, %rdx");
            if is_owned(k) {
                let _ = writeln!(s, "    movq (%rdx), %rdi\n    call vice_drop\n    movq -32(%rbp), %rdx\n    movq -16(%rbp), %rcx\n    shlq $4, %rcx\n    addq %rcx, %rdx");
            }
            if is_owned(v) {
                let _ = writeln!(s, "    movq 8(%rdx), %rdi\n    call vice_drop");
            }
            let _ = writeln!(s, "    incq -16(%rbp)\n    jmp .Ltdrop_{id}_loop");
        }
        let _ = writeln!(s, ".Ltdrop_{id}_free_data:\n    movq -32(%rbp), %rdi\n    call free@PLT\n    movq -8(%rbp), %rdi\n    movq $56, %rsi\n    call vice_obj_free\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_map_clone(&mut self, id: usize, k: &Ty, v: &Ty) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_clone:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $64, %rsp\n    movq %rdi, -8(%rbp)\n    movq $56, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq -8(%rbp), %rcx\n    movq 16(%rcx), %rdx\n    movq %rdx, -24(%rbp)\n    movq %rdx, 16(%rax)\n    movq %rdx, 24(%rax)\n    movq 40(%rcx), %rdx\n    movq %rdx, 40(%rax)\n    movq 48(%rcx), %rdx\n    movq %rdx, 48(%rax)\n    movq $0, 32(%rax)\n    cmpq $0, -24(%rbp)\n    jle .Ltclone_{id}_done\n    movq -24(%rbp), %rdi\n    shlq $4, %rdi\n    call malloc@PLT\n    movq %rax, -48(%rbp)\n    movq -16(%rbp), %rcx\n    movq %rax, 32(%rcx)\n    movq $0, -32(%rbp)\n.Ltclone_{id}_loop:\n    movq -32(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Ltclone_{id}_done\n    movq -8(%rbp), %rcx\n    movq 32(%rcx), %rdx\n    movq -32(%rbp), %rax\n    shlq $4, %rax\n    addq %rax, %rdx\n    movq %rdx, -56(%rbp)\n    movq -48(%rbp), %rdx\n    movq -32(%rbp), %rax\n    shlq $4, %rax\n    addq %rax, %rdx\n    movq %rdx, -64(%rbp)");
        // copy key
        let _ = writeln!(s, "    movq -56(%rbp), %rax\n    movq (%rax), %rcx");
        if is_owned(k) {
            let _ = writeln!(s, "    movq %rcx, %rdi\n    call vice_dup");
        } else {
            let _ = writeln!(s, "    movq %rcx, %rax");
        }
        let _ = writeln!(s, "    movq -64(%rbp), %rdx\n    movq %rax, (%rdx)");
        // copy value
        let _ = writeln!(s, "    movq -56(%rbp), %rax\n    movq 8(%rax), %rcx");
        if is_owned(v) {
            let _ = writeln!(s, "    movq %rcx, %rdi\n    call vice_dup");
        } else {
            let _ = writeln!(s, "    movq %rcx, %rax");
        }
        let _ = writeln!(s, "    movq -64(%rbp), %rdx\n    movq %rax, 8(%rdx)\n    incq -32(%rbp)\n    jmp .Ltclone_{id}_loop\n.Ltclone_{id}_done:\n    movq -16(%rbp), %rax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_struct_eq(&mut self, id: usize, fields: &[Ty]) {
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)");
        for (i, f) in fields.iter().enumerate() {
            let fid = self.tid(f);
            let off = 16 + 8 * i;
            let _ = writeln!(
                s,
                "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    movq -16(%rbp), %rax\n    movq {off}(%rax), %rsi\n    call vtype_t{fid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false"
            );
        }
        let _ = writeln!(s, "    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_enum_eq(&mut self, id: usize, variants: &[(String, Vec<Ty>)], tagless: bool) {
        let mut s = String::new();
        if tagless {
            let pfields = variants
                .iter()
                .find(|(_, fs)| !fs.is_empty())
                .map(|(_, fs)| fs.clone())
                .unwrap_or_default();
            let _ = writeln!(
                s,
                "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)\n    cmpq %rsi, %rdi\n    je .Lteq_{id}_true\n    leaq vsingle_t{id}(%rip), %rcx\n    cmpq %rcx, %rdi\n    je .Lteq_{id}_false\n    cmpq %rcx, %rsi\n    je .Lteq_{id}_false"
            );
            for (j, f) in pfields.iter().enumerate() {
                let fid = self.tid(f);
                let off = 16 + 8 * j;
                let _ = writeln!(
                    s,
                    "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    movq -16(%rbp), %rax\n    movq {off}(%rax), %rsi\n    call vtype_t{fid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false"
                );
            }
            let _ = writeln!(
                s,
                "    jmp .Lteq_{id}_true\n.Lteq_{id}_true:\n    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n"
            );
        } else {
            let _ = writeln!(
                s,
                "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)\n    movq 16(%rdi), %rax\n    cmpq 16(%rsi), %rax\n    jne .Lteq_{id}_false\n    cmpq $0, %rax\n    je .Lteq_{id}_v0"
            );
            for i in 1..variants.len() {
                let _ = writeln!(s, "    cmpq ${i}, %rax\n    je .Lteq_{id}_v{i}");
            }
            let _ = writeln!(s, "    jmp .Lteq_{id}_false");
            for (i, (_, fields)) in variants.iter().enumerate() {
                let _ = writeln!(s, ".Lteq_{id}_v{i}:");
                for (j, f) in fields.iter().enumerate() {
                    let fid = self.tid(f);
                    let off = 24 + 8 * j;
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    movq -16(%rbp), %rax\n    movq {off}(%rax), %rsi\n    call vtype_t{fid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false"
                    );
                }
                let _ = writeln!(s, "    jmp .Lteq_{id}_true");
            }
            let _ = writeln!(s, ".Lteq_{id}_true:\n    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n");
        }
        self.text.push_str(&s);
    }

    fn emit_array_eq(&mut self, id: usize, elem: &Ty, n: usize) {
        let eid = self.tid(elem);
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $48, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)");
        if n > 0 {
            let _ = writeln!(s, "    movq $0, -24(%rbp)\n.Lteq_{id}_loop:\n    cmpq ${n}, -24(%rbp)\n    jge .Lteq_{id}_true\n    movq -8(%rbp), %rax\n    movq -24(%rbp), %rcx\n    movq 24(%rax,%rcx,8), %rdi\n    movq -16(%rbp), %rax\n    movq 24(%rax,%rcx,8), %rsi\n    call vtype_t{eid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false\n    incq -24(%rbp)\n    jmp .Lteq_{id}_loop");
        }
        let _ = writeln!(s, ".Lteq_{id}_true:\n    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_vec_eq(&mut self, id: usize, elem: &Ty) {
        let eid = self.tid(elem);
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $48, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)\n    movq 16(%rdi), %rax\n    cmpq 16(%rsi), %rax\n    jne .Lteq_{id}_false\n    movq %rax, -24(%rbp)\n    movq $0, -32(%rbp)\n.Lteq_{id}_loop:\n    movq -32(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Lteq_{id}_true\n    movq -8(%rbp), %rcx\n    movq 32(%rcx), %rdx\n    movq (%rdx,%rax,8), %rdi\n    movq -16(%rbp), %rcx\n    movq 32(%rcx), %rdx\n    movq (%rdx,%rax,8), %rsi\n    call vtype_t{eid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false\n    incq -32(%rbp)\n    jmp .Lteq_{id}_loop\n.Lteq_{id}_true:\n    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_map_eq(&mut self, id: usize, k: &Ty, v: &Ty) {
        let kid = self.tid(k);
        let vid = self.tid(v);
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_eq:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $64, %rsp\n    movq %rdi, -8(%rbp)\n    movq %rsi, -16(%rbp)\n    movq 16(%rdi), %rax\n    cmpq 16(%rsi), %rax\n    jne .Lteq_{id}_false\n    movq %rax, -24(%rbp)\n    movq $0, -32(%rbp)\n.Lteq_{id}_loop:\n    movq -32(%rbp), %rax\n    cmpq -24(%rbp), %rax\n    jge .Lteq_{id}_true\n    movq %rax, %rcx\n    shlq $4, %rcx\n    movq -8(%rbp), %rdx\n    movq 32(%rdx), %r8\n    addq %rcx, %r8\n    movq %r8, -40(%rbp)\n    movq -16(%rbp), %rdx\n    movq 32(%rdx), %r9\n    addq %rcx, %r9\n    movq %r9, -48(%rbp)\n    movq -40(%rbp), %rax\n    movq (%rax), %rdi\n    movq -48(%rbp), %rax\n    movq (%rax), %rsi\n    call vtype_t{kid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false\n    movq -40(%rbp), %rax\n    movq 8(%rax), %rdi\n    movq -48(%rbp), %rax\n    movq 8(%rax), %rsi\n    call vtype_t{vid}_eq\n    testq %rax, %rax\n    je .Lteq_{id}_false\n    incq -32(%rbp)\n    jmp .Lteq_{id}_loop\n.Lteq_{id}_true:\n    movl $1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xorl %eax, %eax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }
}

impl<'a> Emitter<'a> {
    fn emit_closure_helpers(&mut self) {
        let mut ids: Vec<u32> = self.closures.keys().copied().collect();
        ids.sort_unstable();
        for lid in ids {
            let (_lname, caps) = self.closures.get(&lid).cloned().unwrap();
            let size = 24 + 8 * caps.len();
            // Ops table for objects created by MakeClosure.
            let _ = writeln!(
                self.rodata,
                ".section .data\n.align 8\nvops_lambda_{lid}:\n    .quad vice_dup\n    .quad vice_drop\n    .quad lambda_clone_{lid}\n    .quad lambda_eq_{lid}\n    .quad lambda_drop_{lid}\n.section .rodata"
            );
            // Drop/capture payload.
            let mut s = String::new();
            let _ = writeln!(
                s,
                "lambda_drop_{lid}:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $16, %rsp\n    movq %rdi, -8(%rbp)"
            );
            for (i, t) in caps.iter().enumerate() {
                if is_owned(t) {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {}(%rax), %rdi\n    call vice_drop",
                        24 + 8 * i
                    );
                }
            }
            let _ = writeln!(
                s,
                "    movq -8(%rbp), %rdi\n    movq ${size}, %rsi\n    call vice_obj_free\n    leave\n    ret\n\n"
            );
            // Clone: new object, copy fn ptr and dup captures.
            let _ = writeln!(
                s,
                "lambda_clone_{lid}:\n    pushq %rbp\n    movq %rsp, %rbp\n    subq $32, %rsp\n    movq %rdi, -8(%rbp)\n    movq ${size}, %rdi\n    leaq vops_lambda_{lid}(%rip), %rsi\n    call vice_obj_new\n    movq %rax, -16(%rbp)\n    movq -8(%rbp), %rcx\n    movq 16(%rcx), %rdx\n    movq %rdx, 16(%rax)"
            );
            for (i, t) in caps.iter().enumerate() {
                let off = 24 + 8 * i;
                if is_owned(t) {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdi\n    call vice_dup\n    movq -16(%rbp), %rcx\n    movq %rax, {off}(%rcx)"
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "    movq -8(%rbp), %rax\n    movq {off}(%rax), %rdx\n    movq -16(%rbp), %rax\n    movq %rdx, {off}(%rax)"
                    );
                }
            }
            s.push_str("    movq -16(%rbp), %rax\n    leave\n    ret\n\n");
            let _ = writeln!(s, "lambda_eq_{lid}:\n    xorl %eax, %eax\n    ret\n\n");
            self.text.push_str(&s);
        }
    }
}
