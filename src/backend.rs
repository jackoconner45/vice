use std::collections::{HashMap, HashSet};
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

#[allow(dead_code)]
struct ViewBinary {
    dst: Slot,
    op: BinOp,
    lhs: Slot,
    rhs: Slot,
    operand_ty: Ty,
    span: crate::Span,
}
#[allow(dead_code)]
struct ViewCall {
    dst: Slot,
    callee: String,
    args: Vec<Slot>,
    ret_ty: Ty,
    span: crate::Span,
}
#[allow(dead_code)]
struct ViewCallClosure {
    dst: Slot,
    closure: Slot,
    args: Vec<Slot>,
    ret_ty: Ty,
    span: crate::Span,
}
#[allow(dead_code)]
struct ViewConstBool {
    dst: Slot,
    val: bool,
}
#[allow(dead_code)]
struct ViewConstFloat {
    dst: Slot,
    val: f64,
}
#[allow(dead_code)]
struct ViewConstInt {
    dst: Slot,
    val: i64,
}
#[allow(dead_code)]
struct ViewConstStr {
    dst: Slot,
    bytes: String,
}
#[allow(dead_code)]
struct ViewLoadField {
    dst: Slot,
    obj: Slot,
    offset: usize,
    ty: Ty,
}
#[allow(dead_code)]
struct ViewLoadIndex {
    dst: Slot,
    obj: Slot,
    index: Slot,
    elem_ty: Ty,
    is_vec: bool,
    span: crate::Span,
}
#[allow(dead_code)]
struct ViewMakeArray {
    dst: Slot,
    elem_ty: Ty,
    elems: Vec<Slot>,
}
#[allow(dead_code)]
struct ViewMakeClosure {
    dst: Slot,
    lambda_name: String,
    lambda_id: u32,
    capture_tys: Vec<Ty>,
    captures: Vec<Slot>,
}
#[allow(dead_code)]
struct ViewMakeEnum {
    dst: Slot,
    enum_name: String,
    type_args: Vec<Ty>,
    variant_idx: usize,
    args: Vec<Slot>,
}
#[allow(dead_code)]
struct ViewMakeStruct {
    dst: Slot,
    name: String,
    args: Vec<Slot>,
}
#[allow(dead_code)]
struct ViewMov {
    dst: Slot,
    src: Slot,
}
#[allow(dead_code)]
struct ViewMutCall {
    dst: Slot,
    recv_in: Slot,
    recv_out: Slot,
    op: String,
    args: Vec<Slot>,
    recv_ty: Ty,
    ret_ty: Ty,
    span: crate::Span,
}
#[allow(dead_code)]
struct ViewPrint {
    arg: Slot,
    ty: Ty,
    stderr: bool,
}

pub fn emit_asm(prog: &IrProgram, src: &str) -> String {
    let mut e = Emitter::new(prog, src);
    e.emit_program();
    e.finish()
}

fn all_inst_ud(f: &IrFunc, inst: &Inst) -> (Vec<Slot>, Vec<Slot>) {
    let mut uses = Vec::new();
    let mut defs = Vec::new();
    let mut push_use = |slot: Slot| {
        if f.slots[slot.idx()] != Ty::F64 {
            uses.push(slot);
        }
    };
    match inst {
        Inst::ConstInt { dst, .. }
        | Inst::ConstFloat { dst, .. }
        | Inst::ConstBool { dst, .. }
        | Inst::ConstUnit { dst }
        | Inst::ConstStr { dst, .. }
        | Inst::VecNew { dst, .. }
        | Inst::MapNew { dst, .. } => {
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::Mov { dst, src } => {
            push_use(*src);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::Dup { dst, src } => {
            push_use(*src);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::Drop { slot } => push_use(*slot),
        Inst::Unary { dst, src, .. } => {
            push_use(*src);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::Binary { dst, lhs, rhs, .. } => {
            push_use(*lhs);
            push_use(*rhs);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::Call { dst, args, .. } => {
            for &a in args {
                push_use(a);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::MutCall { dst, recv_in, recv_out, args, .. } => {
            push_use(*recv_in);
            for &a in args {
                push_use(a);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
            if f.slots[recv_out.idx()] != Ty::F64 {
                defs.push(*recv_out);
            }
        }
        Inst::Print { arg, .. } => push_use(*arg),
        Inst::MakeClosure { dst, captures, .. } => {
            for &c in captures {
                push_use(c);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::CallClosure { dst, closure, args, .. } => {
            push_use(*closure);
            for &a in args {
                push_use(a);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::MakeStruct { dst, args, .. } | Inst::MakeEnum { dst, args, .. } => {
            for &a in args {
                push_use(a);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::MakeArray { dst, elems, .. } => {
            for &e in elems {
                push_use(e);
            }
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::ArrayRepeat { dst, elem, .. } => {
            push_use(*elem);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::VecWithCapacity { dst, cap, .. } => {
            push_use(*cap);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::LoadField { dst, obj, .. } | Inst::LoadTag { dst, obj } => {
            push_use(*obj);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::StoreField { dst, obj, value, .. } => {
            push_use(*obj);
            push_use(*value);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::LoadIndex { dst, obj, index, .. } => {
            push_use(*obj);
            push_use(*index);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::StoreIndex { dst, obj, index, value, .. } => {
            push_use(*obj);
            push_use(*index);
            push_use(*value);
            if f.slots[dst.idx()] != Ty::F64 {
                defs.push(*dst);
            }
        }
        Inst::UnpackStruct { obj, dsts, .. } => {
            push_use(*obj);
            for &d in dsts {
                if f.slots[d.idx()] != Ty::F64 {
                    defs.push(d);
                }
            }
        }
    }
    (uses, defs)
}

fn all_term_live(f: &IrFunc, term: &Terminator, live: &mut HashSet<Slot>) {
    match term {
        Terminator::Br { cond, .. } => {
            if f.slots[cond.idx()] != Ty::F64 {
                live.insert(*cond);
            }
        }
        Terminator::Ret { value: Some(v), .. } => {
            if f.slots[v.idx()] != Ty::F64 {
                live.insert(*v);
            }
        }
        _ => {}
    }
}

fn compute_all_liveness(f: &IrFunc) -> (Vec<HashSet<Slot>>, Vec<HashSet<Slot>>) {
    let n = f.blocks.len();
    let mut live_in = vec![HashSet::new(); n];
    let mut live_out = vec![HashSet::new(); n];
    loop {
        let mut changed = false;
        for bi in 0..n {
            let mut out = HashSet::new();
            if let Some(term) = &f.blocks[bi].terminator {
                match term {
                    Terminator::Jmp(t) => out.extend(live_in[*t].iter().copied()),
                    Terminator::Br { then_block, else_block, .. } => {
                        out.extend(live_in[*then_block].iter().copied());
                        out.extend(live_in[*else_block].iter().copied());
                    }
                    _ => {}
                }
            }
            let mut live = out.clone();
            if let Some(term) = &f.blocks[bi].terminator {
                all_term_live(f, term, &mut live);
            }
            for inst in f.blocks[bi].instructions.iter().rev() {
                let (uses, defs) = all_inst_ud(f, inst);
                for d in defs {
                    live.remove(&d);
                }
                for u in uses {
                    live.insert(u);
                }
            }
            if live != live_in[bi] || out != live_out[bi] {
                live_in[bi] = live;
                live_out[bi] = out;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    (live_in, live_out)
}

fn u64_lt(a: i64, b: i64) -> bool {
    (a as u64) < (b as u64)
}

fn udiv_two63(ad: i64) -> (i64, i64) {
    // Unsigned floor(2^63 / ad) and remainder for 2 <= ad <= 2^63-1.
    const TWO62: i64 = 4611686018427387904;
    if ad > TWO62 {
        return (1, 9223372036854775807i64.wrapping_sub(ad).wrapping_add(1));
    }
    let q62 = TWO62 / ad;
    let r62 = TWO62 % ad;
    let t = r62.wrapping_add(r62);
    if t >= ad {
        return (q62.wrapping_mul(2).wrapping_add(1), t - ad);
    }
    (q62.wrapping_mul(2), t)
}

fn pow2_log(d: i64) -> i64 {
    if d < 2 {
        return -1;
    }
    let mut t = d;
    let mut k = 0i64;
    while t > 1 {
        if t % 2 != 0 {
            return -1;
        }
        t /= 2;
        k += 1;
    }
    k
}

fn sdiv_magic(d: i64) -> (i64, i64, bool) {
    // Granlund-Montgomery magic for truncated signed division by d >= 2.
    let ad = d;
    let ad_rem = udiv_two63(ad).1;
    let anc = 9223372036854775807i64.wrapping_sub(ad_rem);
    let (mut q1, mut r1) = udiv_two63(anc);
    let (mut q2, mut r2) = udiv_two63(ad);
    let mut p = 63i64;
    loop {
        p += 1;
        q1 = q1.wrapping_add(q1);
        r1 = r1.wrapping_add(r1);
        if !u64_lt(r1, anc) {
            q1 = q1.wrapping_add(1);
            r1 = r1.wrapping_sub(anc);
        }
        q2 = q2.wrapping_add(q2);
        r2 = r2.wrapping_add(r2);
        if !u64_lt(r2, ad) {
            q2 = q2.wrapping_add(1);
            r2 = r2.wrapping_sub(ad);
        }
        let delta = ad.wrapping_sub(r2);
        if !u64_lt(q1, delta) {
            if q1 != delta || r1 != 0 {
                break;
            }
        }
    }
    let m = q2.wrapping_add(1);
    (m, p - 64, m < 0)
}

fn func_has_loop(f: &IrFunc) -> bool {
    for (bi, blk) in f.blocks.iter().enumerate() {
        if let Some(t) = &blk.terminator {
            match t {
                Terminator::Jmp(target) => {
                    if *target <= bi {
                        return true;
                    }
                }
                Terminator::Br { then_block, else_block, .. } => {
                    if *then_block <= bi || *else_block <= bi {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn assign_slot_regs(f: &IrFunc, slots: &[Ty], weights: &[i64]) -> Vec<i64> {
    let nslots = slots.len();
    let mut slot_regs = vec![-1i64; nslots];
    if nslots == 0 {
        return slot_regs;
    }
    if !slots.iter().any(|t| is_owned(t)) && !func_has_loop(f) {
        let mut reg_count = 0i64;
        while reg_count < 6 {
            let mut best = -1i64;
            let mut best_w = 2i64;
            for si in 0..nslots {
                if slot_regs[si] == -1 && weights[si] > best_w {
                    best_w = weights[si];
                    best = si as i64;
                }
            }
            if best < 0 {
                break;
            }
            slot_regs[best as usize] = reg_count;
            reg_count += 1;
        }
        return slot_regs;
    }
    let (live_in, live_out) = compute_all_liveness(f);
    let mut adj = vec![0i64; nslots * nslots];
    for set in &live_in {
        let li: Vec<Slot> = set.iter().copied().collect();
        for a in 0..li.len() {
            for b in a + 1..li.len() {
                let sa = li[a].idx();
                let sb = li[b].idx();
                adj[sa * nslots + sb] = 1;
                adj[sb * nslots + sa] = 1;
            }
        }
    }
    for (bi, blk) in f.blocks.iter().enumerate() {
        let mut live = live_out[bi].clone();
        if let Some(t) = &blk.terminator {
            all_term_live(f, t, &mut live);
        }
        for inst in blk.instructions.iter().rev() {
            let early_def = matches!(
                inst,
                Inst::MakeClosure { .. }
                    | Inst::MakeStruct { .. }
                    | Inst::MakeEnum { .. }
                    | Inst::MakeArray { .. }
                    | Inst::ArrayRepeat { .. }
            );
            let (uses, defs) = all_inst_ud(f, inst);
            for di in 0..defs.len() {
                let d = defs[di].idx();
                for s in &live {
                    let si = s.idx();
                    if si != d {
                        adj[d * nslots + si] = 1;
                        adj[si * nslots + d] = 1;
                    }
                }
                for dj in di + 1..defs.len() {
                    let e = defs[dj].idx();
                    if e != d {
                        adj[d * nslots + e] = 1;
                        adj[e * nslots + d] = 1;
                    }
                }
            }
            for ui in 0..uses.len() {
                let u = uses[ui];
                if early_def {
                    for &d2 in &defs {
                        if u != d2 {
                            let ui_idx = u.idx();
                            let d2_idx = d2.idx();
                            adj[ui_idx * nslots + d2_idx] = 1;
                            adj[d2_idx * nslots + ui_idx] = 1;
                        }
                    }
                }
                for uj in ui + 1..uses.len() {
                    let u2 = uses[uj];
                    if u != u2 {
                        let ui_idx = u.idx();
                        let u2_idx = u2.idx();
                        adj[ui_idx * nslots + u2_idx] = 1;
                        adj[u2_idx * nslots + ui_idx] = 1;
                    }
                }
            }
            for d in defs {
                live.remove(&d);
            }
            for u in uses {
                live.insert(u);
            }
        }
    }
    let mut pref = vec![-1i64; nslots];
    for blk in &f.blocks {
        for inst in &blk.instructions {
            if let Inst::Mov { dst, src } = inst {
                let d = dst.idx();
                let s = src.idx();
                if d != s && slots[s] != Ty::F64 && slots[d] != Ty::F64 {
                    if pref[d] < 0 {
                        pref[d] = s as i64;
                    }
                    if pref[s] < 0 {
                        pref[s] = d as i64;
                    }
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..nslots)
        .filter(|&i| weights[i] > 1 && slots[i] != Ty::F64)
        .collect();
    order.sort_by(|&a, &b| weights[b].cmp(&weights[a]));
    for sl in order {
        let mut used = [false; 6];
        for j in 0..nslots {
            let rd = slot_regs[j];
            if rd >= 0 && rd < 6 && adj[sl * nslots + j] != 0 {
                used[rd as usize] = true;
            }
        }
        let mut picked = false;
        let ps = pref[sl];
        if ps >= 0 {
            let pc = slot_regs[ps as usize];
            if pc >= 0 && pc < 6 && !used[pc as usize] {
                slot_regs[sl] = pc;
                picked = true;
            }
        }
        if !picked {
            let mut c = 0usize;
            while c < 6 && used[c] {
                c += 1;
            }
            if c < 6 {
                slot_regs[sl] = c as i64;
            }
        }
    }
    slot_regs
}

fn dead_slots(f: &IrFunc, nslots: usize) -> Vec<bool> {
    let mut used = vec![false; nslots];
    for b in &f.blocks {
        for inst in &b.instructions {
            let (uses, _) = all_inst_ud(f, inst);
            for u in uses {
                let i = u.idx();
                if i < nslots {
                    used[i] = true;
                }
            }
        }
        if let Some(term) = &b.terminator {
            match term {
                Terminator::Br { cond, .. } => {
                    let i = cond.idx();
                    if i < nslots {
                        used[i] = true;
                    }
                }
                Terminator::Ret { value: Some(v), .. } => {
                    let i = v.idx();
                    if i < nslots {
                        used[i] = true;
                    }
                }
                _ => {}
            }
        }
    }
    used.into_iter().map(|u| !u).collect()
}


fn early_param_index(params: &[Slot], slot: Slot) -> i64 {
    for (i, p) in params.iter().enumerate() {
        if *p == slot {
            return i as i64;
        }
    }
    -1
}

fn early_const_index(cs: &[Slot], slot: Slot) -> i64 {
    for (i, c) in cs.iter().enumerate() {
        if *c == slot {
            return i as i64;
        }
    }
    -1
}

fn swap_cmp_op(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Gt => BinOp::Lt,
        BinOp::Le => BinOp::Ge,
        BinOp::Ge => BinOp::Le,
        _ => op,
    }
}

fn early_ret_asm(
    e_in: &Emitter,
    blocks: &[BasicBlock],
    start: usize,
    params: &[Slot],
    const_slots: &[Slot],
    const_vals: &[i64],
    slots: &[Ty],
    allow_drop_slot: i64,
) -> String {
    let mut b = start;
    let mut steps = 0;
    while steps < 16 {
        if b >= blocks.len() {
            return String::new();
        }
        let blk = &blocks[b];
        let ins = &blk.instructions;
        let mut ins_ok = true;
        for inst in ins {
            match inst {
                Inst::Drop { slot } => {
                    if allow_drop_slot < 0 || slot.idx() as i64 != allow_drop_slot {
                        ins_ok = false;
                    }
                }
                _ => ins_ok = false,
            }
        }
        let empty_ins = ins_ok && (ins.is_empty() || allow_drop_slot >= 0);
        match &blk.terminator {
            Some(Terminator::Jmp(tt)) => {
                if !empty_ins {
                    return String::new();
                }
                b = *tt;
            }
            Some(Terminator::Ret { value, ty }) => {
                if *ty == Ty::F64 {
                    return String::new();
                }
                if empty_ins {
                    match value {
                        Some(v) => {
                            let pi = early_param_index(params, *v);
                            if pi >= 0
                                && pi < 6
                                && (slots[v.idx()] == Ty::I64 || slots[v.idx()] == Ty::Bool)
                            {
                                return format!("movq {}, %rax\nret\n", Emitter::sysv_arg(pi as usize));
                            }
                            let ci = early_const_index(const_slots, *v);
                            if ci >= 0 {
                                return format!("movabsq ${}, %rax\nret\n", const_vals[ci as usize]);
                            }
                            return String::new();
                        }
                        None => return "xor    %eax,%eax\nret\n".to_string(),
                    }
                }
                if ins.len() == 1 {
                    match &ins[0] {
                        Inst::MakeEnum { dst, enum_name, type_args, variant_idx, args } => {
                            if !args.is_empty() {
                                return String::new();
                            }
                            match value {
                                Some(v) => {
                                    if *v != *dst {
                                        return String::new();
                                    }
                                }
                                None => return String::new(),
                            }
                            let id = e_in.cur_tids[dst.idx()];
                            let tl = e_in.prog.layouts.enum_tagless_info(enum_name, type_args);
                            let label = if tl.is_some() {
                                format!("vsingle_t{id}")
                            } else {
                                format!("vsingle_t{id}_v{variant_idx}")
                            };
                            return format!("leaq {label}(%rip), %rax\nret\n");
                        }
                        Inst::ConstInt { dst, val } => {
                            if let Some(v) = value {
                                if *v == *dst {
                                    return format!("movabsq ${val}, %rax\nret\n");
                                }
                            }
                            return String::new();
                        }
                        Inst::ConstUnit { dst } => {
                            if let Some(v) = value {
                                if v != dst {
                                    return String::new();
                                }
                            }
                            return "xor    %eax,%eax\nret\n".to_string();
                        }
                        _ => return String::new(),
                    }
                }
                return String::new();
            }
            _ => return String::new(),
        }
        steps += 1;
    }
    String::new()
}


fn memo_eligible(f: &IrFunc) -> bool {
    if f.params.len() != 1 || f.params[0] != Slot(0) {
        return false;
    }
    if f.slots.len() < 1 || f.slots[0] != Ty::I64 || f.ret != Ty::I64 {
        return false;
    }
    for t in &f.slots {
        match t {
            Ty::I64 | Ty::Bool | Ty::Unit => {}
            _ => return false,
        }
    }
    let mut self_calls = 0usize;
    for b in &f.blocks {
        for inst in &b.instructions {
            match inst {
                Inst::ConstInt { dst, .. }
                | Inst::ConstBool { dst, .. }
                | Inst::ConstUnit { dst, .. }
                | Inst::Mov { dst, .. } => {
                    if dst.idx() == 0 {
                        return false;
                    }
                }
                Inst::Unary { dst, operand_ty, .. } => {
                    if dst.idx() == 0 || (*operand_ty != Ty::I64 && *operand_ty != Ty::Bool) {
                        return false;
                    }
                }
                Inst::Binary { dst, op, operand_ty, .. } => {
                    if dst.idx() == 0 || (*operand_ty != Ty::I64 && *operand_ty != Ty::Bool) {
                        return false;
                    }
                    let ok = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or)
                        || is_cmp_binop(*op);
                    if !ok {
                        return false;
                    }
                }
                Inst::Call { dst, callee, args, ret_ty, .. } => {
                    if *callee != f.name || *ret_ty != Ty::I64 || args.len() != 1 || dst.idx() == 0 {
                        return false;
                    }
                    let aa = args[0].idx();
                    if aa >= f.slots.len() || f.slots[aa] != Ty::I64 {
                        return false;
                    }
                    self_calls += 1;
                }
                _ => return false,
            }
        }
        match &b.terminator {
            Some(Terminator::Jmp(_)) => {}
            Some(Terminator::Br { cond, .. }) => {
                let ci = cond.idx();
                if ci >= f.slots.len() || f.slots[ci] != Ty::Bool {
                    return false;
                }
            }
            Some(Terminator::Ret { value, ty }) => {
                if *ty != Ty::I64 {
                    return false;
                }
                let v = match value {
                    Some(v) => *v,
                    None => return false,
                };
                let vi = v.idx();
                if vi >= f.slots.len() || f.slots[vi] != Ty::I64 {
                    return false;
                }
            }
            Some(Terminator::Unreachable) => {}
            None => return false,
        }
    }
    self_calls > 0
}


fn memo_owned_eligible(f: &IrFunc) -> bool {
    if f.params.len() != 2 || f.params[0] != Slot(0) || f.params[1] != Slot(1) {
        return false;
    }
    if f.slots.len() < 2 || f.slots[0] != Ty::I64 || f.slots[1] != Ty::I64 {
        return false;
    }
    if !matches!(f.ret, Ty::Enum(_, _) | Ty::Struct(_, _)) {
        return false;
    }
    for t in &f.slots {
        let ok = matches!(t, Ty::I64 | Ty::Bool | Ty::Unit | Ty::Enum(_, _) | Ty::Struct(_, _));
        if !ok {
            return false;
        }
    }
    let mut self_calls = 0usize;
    for b in &f.blocks {
        for inst in &b.instructions {
            match inst {
                Inst::ConstInt { .. }
                | Inst::ConstBool { .. }
                | Inst::ConstUnit { .. }
                | Inst::Mov { .. }
                | Inst::Dup { .. }
                | Inst::Drop { .. }
                | Inst::LoadTag { .. }
                | Inst::UnpackStruct { .. }
                | Inst::MakeEnum { .. }
                | Inst::MakeStruct { .. } => {}
                Inst::Unary { operand_ty, .. } => {
                    if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                        return false;
                    }
                }
                Inst::Binary { op, operand_ty, .. } => {
                    if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                        return false;
                    }
                    let a = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or);
                    let c = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne);
                    if !a && !c {
                        return false;
                    }
                }
                Inst::Call { callee, args, .. } => {
                    if args.len() != 2 {
                        return false;
                    }
                    let a0 = args[0].idx();
                    let a1 = args[1].idx();
                    if a0 >= f.slots.len() || a1 >= f.slots.len() {
                        return false;
                    }
                    if f.slots[a0] != Ty::I64 || f.slots[a1] != Ty::I64 {
                        return false;
                    }
                    if *callee == f.name {
                        self_calls += 1;
                    }
                }
                _ => return false,
            }
        }
        match &b.terminator {
            Some(Terminator::Jmp(_)) => {}
            Some(Terminator::Br { cond, .. }) => {
                let ci = cond.idx();
                if ci >= f.slots.len() || f.slots[ci] != Ty::Bool {
                    return false;
                }
            }
            Some(Terminator::Ret { value, ty }) => {
                if *ty != f.ret {
                    return false;
                }
                let v = match value {
                    Some(v) => *v,
                    None => return false,
                };
                let vi = v.idx();
                if vi >= f.slots.len() || f.slots[vi] != f.ret {
                    return false;
                }
            }
            Some(Terminator::Unreachable) => {}
            None => return false,
        }
    }
    self_calls > 0
}


fn memo_ptr_eligible(f: &IrFunc) -> bool {
    if f.params.len() != 1 || f.params[0] != Slot(0) {
        return false;
    }
    if f.slots.len() < 1 || f.ret != Ty::I64 {
        return false;
    }
    if !matches!(f.slots[0], Ty::Enum(_, _) | Ty::Struct(_, _)) {
        return false;
    }
    for t in &f.slots {
        let ok = matches!(t, Ty::I64 | Ty::Bool | Ty::Unit | Ty::Enum(_, _) | Ty::Struct(_, _));
        if !ok {
            return false;
        }
    }
    let mut self_calls = 0usize;
    for b in &f.blocks {
        for inst in &b.instructions {
            match inst {
                Inst::ConstInt { .. }
                | Inst::ConstBool { .. }
                | Inst::ConstUnit { .. }
                | Inst::Mov { .. }
                | Inst::Dup { .. }
                | Inst::Drop { .. }
                | Inst::LoadTag { .. }
                | Inst::UnpackStruct { .. }
                | Inst::MakeEnum { .. }
                | Inst::MakeStruct { .. } => {}
                Inst::Unary { operand_ty, .. } => {
                    if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                        return false;
                    }
                }
                Inst::Binary { op, operand_ty, .. } => {
                    if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                        return false;
                    }
                    let a = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or);
                    let c = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne);
                    if !a && !c {
                        return false;
                    }
                }
                Inst::Call { callee, args, .. } => {
                    if *callee != f.name || args.len() != 1 {
                        return false;
                    }
                    let aa = args[0].idx();
                    if aa >= f.slots.len() || f.slots[aa] != f.slots[0] {
                        return false;
                    }
                    self_calls += 1;
                }
                _ => return false,
            }
        }
        match &b.terminator {
            Some(Terminator::Jmp(_)) => {}
            Some(Terminator::Br { cond, .. }) => {
                let ci = cond.idx();
                if ci >= f.slots.len() || f.slots[ci] != Ty::Bool {
                    return false;
                }
            }
            Some(Terminator::Ret { value, ty }) => {
                if *ty != Ty::I64 {
                    return false;
                }
                let v = match value {
                    Some(v) => *v,
                    None => return false,
                };
                let vi = v.idx();
                if vi >= f.slots.len() || f.slots[vi] != Ty::I64 {
                    return false;
                }
            }
            Some(Terminator::Unreachable) => {}
            None => {}
        }
    }
    self_calls > 0
}

fn early_return_asm(e_in: &Emitter, f: &IrFunc, blocks: &[BasicBlock], slab: &str) -> String {
    let entry = f.entry;
    if entry >= blocks.len() {
        return String::new();
    }
    let params = &f.params;
    let slots = &f.slots;
    let eb = &blocks[entry];
    let ins = &eb.instructions;
    let mut const_slots: Vec<Slot> = Vec::new();
    let mut const_vals: Vec<i64> = Vec::new();
    let mut cond_slot: Option<Slot> = None;
    let mut cop = BinOp::Add;
    let mut lhs_slot: Option<Slot> = None;
    let mut rhs_slot: Option<Slot> = None;
    let mut bin_ty = Ty::I64;
    let mut nbin = 0;
    let mut tag_slot: Option<Slot> = None;
    let mut tag_obj: Option<Slot> = None;
    let mut has_tag = false;
    for inst in ins {
        match inst {
            Inst::LoadTag { dst, obj } => {
                if tag_slot.is_some() {
                    return String::new();
                }
                tag_slot = Some(*dst);
                tag_obj = Some(*obj);
                has_tag = true;
            }
            Inst::ConstInt { dst, val } => {
                const_slots.push(*dst);
                const_vals.push(*val);
            }
            Inst::ConstBool { dst, val } => {
                const_slots.push(*dst);
                const_vals.push(if *val { 1 } else { 0 });
            }
            Inst::Binary { dst, op, lhs, rhs, operand_ty, .. } => {
                if !is_cmp_binop(*op) || (*operand_ty != Ty::I64 && *operand_ty != Ty::Bool) {
                    return String::new();
                }
                cond_slot = Some(*dst);
                cop = *op;
                lhs_slot = Some(*lhs);
                rhs_slot = Some(*rhs);
                bin_ty = operand_ty.clone();
                nbin += 1;
            }
            _ => return String::new(),
        }
    }
    if nbin != 1 {
        return String::new();
    }
    let cond_slot = match cond_slot {
        Some(c) => c,
        None => return String::new(),
    };
    let (then_b, else_b) = match &eb.terminator {
        Some(Terminator::Br { cond, then_block, else_block }) => {
            if *cond != cond_slot {
                return String::new();
            }
            (*then_block, *else_block)
        }
        _ => return String::new(),
    };
    let lhs_slot = lhs_slot.unwrap();
    let rhs_slot = rhs_slot.unwrap();
    let mut tag_ok = false;
    let mut singleton_then = false;
    let mut tag_tid = 0usize;
    let mut tag_param: i64 = -1;
    if let (true, Some(tslot), Some(tobj)) = (has_tag, tag_slot, tag_obj) {
        if tobj.idx() < slots.len() {
            let other_slot = if lhs_slot == tslot && rhs_slot != tslot {
                Some(rhs_slot)
            } else if rhs_slot == tslot && lhs_slot != tslot {
                Some(lhs_slot)
            } else {
                None
            };
            if let Some(os) = other_slot {
                let cidx = early_const_index(&const_slots, os);
                if cidx >= 0 && (cop == BinOp::Eq || cop == BinOp::Ne) {
                    let cval = const_vals[cidx as usize];
                    if let Ty::Enum(nm, ta) = &slots[tobj.idx()] {
                        if let Some((unit, _, _)) = e_in.prog.layouts.enum_tagless_info(nm, ta) {
                            tag_ok = true;
                            tag_tid = e_in.cur_tids[tobj.idx()];
                            tag_param = early_param_index(params, tobj);
                            if cop == BinOp::Eq {
                                singleton_then = cval == unit as i64;
                            } else {
                                singleton_then = cval != unit as i64;
                            }
                        }
                    }
                }
            }
        }
    }
    let then_allow = if tag_ok && singleton_then { tag_obj.unwrap().idx() as i64 } else { -1 };
    let else_allow = if tag_ok && !singleton_then { tag_obj.unwrap().idx() as i64 } else { -1 };
    let then_asm = early_ret_asm(e_in, blocks, then_b, params, &const_slots, &const_vals, slots, then_allow);
    let else_asm = early_ret_asm(e_in, blocks, else_b, params, &const_slots, &const_vals, slots, else_allow);
    let fast_then;
    let ret_asm = if !then_asm.is_empty() {
        fast_then = true;
        then_asm
    } else if !else_asm.is_empty() {
        fast_then = false;
        else_asm
    } else {
        return String::new();
    };
    if tag_ok {
        if tag_param < 0 || tag_param >= 6 {
            return String::new();
        }
        let fast_singleton = fast_then == singleton_then;
        let jt = if fast_singleton { "jne" } else { "je" };
        return format!(
            "cmpq vsinglep_t{tag_tid}(%rip), {}\n{jt} .L{slab}_pro\n{ret_asm}.L{slab}_pro:\n",
            Emitter::sysv_arg(tag_param as usize)
        );
    }
    if lhs_slot.idx() >= slots.len() || slots[lhs_slot.idx()] != bin_ty {
        return String::new();
    }
    if rhs_slot.idx() >= slots.len() || slots[rhs_slot.idx()] != bin_ty {
        return String::new();
    }
    let lp = early_param_index(params, lhs_slot);
    let rp = early_param_index(params, rhs_slot);
    let lc = early_const_index(&const_slots, lhs_slot);
    let rc = early_const_index(&const_slots, rhs_slot);
    let l_ok = (lp >= 0 && lp < 6) || lc >= 0;
    let r_ok = (rp >= 0 && rp < 6) || rc >= 0;
    if !l_ok || !r_ok {
        return String::new();
    }
    let cmp_asm;
    let mut test_op = cop;
    if lp >= 0 && rp >= 0 {
        cmp_asm = format!(
            "cmpq {}, {}\n",
            Emitter::sysv_arg(rp as usize),
            Emitter::sysv_arg(lp as usize)
        );
    } else if lp >= 0 && rc >= 0 {
        let rv = const_vals[rc as usize];
        if fits_i32(rv) {
            cmp_asm = format!("cmpq ${rv}, {}\n", Emitter::sysv_arg(lp as usize));
        } else {
            cmp_asm = format!("movabsq ${rv}, %r10\ncmpq %r10, {}\n", Emitter::sysv_arg(lp as usize));
        }
    } else if lc >= 0 && rp >= 0 {
        let lv = const_vals[lc as usize];
        test_op = swap_cmp_op(cop);
        if fits_i32(lv) {
            cmp_asm = format!("cmpq ${lv}, {}\n", Emitter::sysv_arg(rp as usize));
        } else {
            cmp_asm = format!("movabsq ${lv}, %r10\ncmpq %r10, {}\n", Emitter::sysv_arg(rp as usize));
        }
    } else {
        return String::new();
    }
    let mut j = jcc_for(test_op);
    if fast_then {
        j = inv_jcc_for(test_op);
    }
    format!("{cmp_asm}{j} .L{slab}_pro\n{ret_asm}.L{slab}_pro:\n")
}

fn sd_singleton_drops(f: &IrFunc, layouts: &Layouts) -> Vec<i64> {
    let nb = f.blocks.len();
    let mut marks = vec![-1i64; nb];
    let mut preds = vec![0i64; nb];
    for bi in 0..nb {
        match &f.blocks[bi].terminator {
            Some(Terminator::Jmp(tgt)) => {
                if *tgt < nb { preds[*tgt] += 1; }
            }
            Some(Terminator::Br { then_block, else_block, .. }) => {
                if *then_block < nb { preds[*then_block] += 1; }
                if *else_block < nb { preds[*else_block] += 1; }
            }
            _ => {}
        }
    }
    for b2 in 0..nb {
        if let Some(Terminator::Br { cond, then_block, else_block }) = &f.blocks[b2].terminator {
            let cond = *cond;
            let then_block = *then_block;
            let else_block = *else_block;
            let mut is_eq = false;
            let mut is_ne = false;
            let mut lhs = Slot(0);
            let mut rhs = Slot(0);
            for inst in &f.blocks[b2].instructions {
                if let Inst::Binary { dst, op, lhs: l, rhs: r, .. } = inst {
                    if *dst == cond {
                        match op {
                            BinOp::Eq => { is_eq = true; lhs = *l; rhs = *r; }
                            BinOp::Ne => { is_ne = true; lhs = *l; rhs = *r; }
                            _ => {}
                        }
                    }
                }
            }
            if is_eq || is_ne {
                let mut l_tag = false;
                let mut r_tag = false;
                let mut l_const = false;
                let mut r_const = false;
                let mut l_val = 0i64;
                let mut r_val = 0i64;
                let mut tag_obj: Option<Slot> = None;
                for inst in &f.blocks[b2].instructions {
                    match inst {
                        Inst::LoadTag { dst, obj } => {
                            if *dst == lhs { l_tag = true; tag_obj = Some(*obj); }
                            if *dst == rhs { r_tag = true; tag_obj = Some(*obj); }
                        }
                        Inst::ConstInt { dst, val } => {
                            if *dst == lhs { l_const = true; l_val = *val; }
                            if *dst == rhs { r_const = true; r_val = *val; }
                        }
                        _ => {}
                    }
                }
                let mut unit = -1i64;
                let mut have = false;
                if l_tag && r_const { unit = r_val; have = true; }
                if r_tag && l_const { unit = l_val; have = true; }
                if have && r_tag != l_tag {
                    if let Some(obj) = tag_obj {
                        let mut unit_ok = false;
                        if let Ty::Enum(nm, ta) = &f.slots[obj.idx()] {
                            if let Some((unit_idx, _, _)) = layouts.enum_tagless_info(nm, ta) {
                                if unit_idx as i64 == unit { unit_ok = true; }
                            }
                        }
                        if unit_ok {
                            let target = if is_eq { then_block } else { else_block };
                            if target != b2 && target < nb && preds[target] == 1 {
                                let mut ti = 0usize;
                                let mut scanning = true;
                                while ti < f.blocks[target].instructions.len() && scanning {
                                    match &f.blocks[target].instructions[ti] {
                                        Inst::Drop { slot } => {
                                            if *slot == obj {
                                                marks[target] = ti as i64;
                                                scanning = false;
                                            }
                                        }
                                        _ => { scanning = false; }
                                    }
                                    ti += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    marks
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
    off_strs: Vec<String>,
    off_frags: Vec<String>,
    off_vals: Vec<i64>,
    cur_owned: Vec<bool>,
    cur_slots: Vec<Ty>,
    cur_tids: Vec<usize>,
    cur_regs: Vec<i64>,
    cur_const_valid: Vec<i64>,
    cur_const_val: Vec<i64>,
    cur_dead: Vec<bool>,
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
            off_strs: Vec::new(),
            off_frags: Vec::new(),
            off_vals: Vec::new(),
            cur_owned: Vec::new(),
            cur_slots: Vec::new(),
            cur_tids: Vec::new(),
            cur_regs: Vec::new(),
            cur_const_valid: Vec::new(),
            cur_const_val: Vec::new(),
            cur_dead: Vec::new(),
        };
        // String is always type id 0; runtime helpers reference its ops/type functions.
        e.register_ty(&Ty::String);
        e
    }

    fn next_label(&mut self, _kind: &str) -> String {
        let n = self.label_counter;
        self.label_counter += 1;
        format!(".L{n}")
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

    fn intern_float(&mut self, text: &str) -> String {
        let label = self.next_label("flt");
        self.rodata.push_str(&format!(".align 8\n{label}:;.double {text}\n"));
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
        let funcs = self.prog.funcs.clone();
        for f in &funcs {
            for b in &f.blocks {
                for inst in &b.instructions {
                    if let Inst::MakeClosure { lambda_id, lambda_name, capture_tys, .. } = inst {
                        self.closures
                            .insert(*lambda_id, (lambda_name.clone(), capture_tys.clone()));
                    }
                }
            }
        }
        let mut ftids: Vec<Vec<usize>> = Vec::new();
        for f in &funcs {
            let mut tids = Vec::with_capacity(f.slots.len());
            for s in &f.slots {
                let id = self.register_ty(s);
                tids.push(id);
            }
            ftids.push(tids);
        }
        let mut id = 0;
        while id < self.types.len() {
            let ty = self.types[id].clone();
            self.register_ty(&ty);
            self.emit_ops_table(id, &ty);
            id += 1;
        }
        self.text.push_str(
            ".globl main\nmain:;push   %rbp\nmov    %rsp,%rbp;movq %rdi, vice_argc(%rip);movq %rsi, vice_argv(%rip);call vfn_main;xor    %eax,%eax\nleave\nret\n\n",
        );
        for (fi, f) in funcs.iter().enumerate() {
            let tids = ftids[fi].clone();
            self.emit_func(f, &tids, fi);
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
        let drop = if scalar {
            "0".to_string()
        } else if uses_typed_drop(ty) {
            format!("vtype_t{id}_fulldrop")
        } else {
            "vice_drop".to_string()
        };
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

    fn sysv_arg(i: usize) -> &'static str {
        match i {
            0 => "%rdi",
            1 => "%rsi",
            2 => "%rdx",
            3 => "%rcx",
            4 => "%r8",
            _ => "%r9",
        }
    }

    fn phys_reg(id: i64) -> &'static str {
        match id {
            0 => "%rbx",
            1 => "%r12",
            2 => "%r13",
            3 => "%r14",
            4 => "%r15",
            _ => "%rbp",
        }
    }

    fn slot_reg(&self, slot: Slot) -> i64 {
        let idx = slot.idx();
        if idx < self.cur_regs.len() {
            self.cur_regs[idx]
        } else {
            -1
        }
    }

    fn slot_load_reg(&self, slot: Slot, target: &str) -> String {
        let rid = self.slot_reg(slot);
        if rid >= 0 {
            return format!("movq {}, {target}\n", Self::phys_reg(rid));
        }
        format!("movq {}(%rsp), {target}\n", self.off_strs[slot.idx()])
    }

    fn slot_push_at(&self, slot: Slot, bias: i64) -> String {
        let rid = self.slot_reg(slot);
        if rid >= 0 {
            return format!("pushq {}\n", Self::phys_reg(rid));
        }
        format!("pushq {}(%rsp)\n", self.off_vals[slot.idx()] + bias)
    }

    fn slot_operand(&self, slot: Slot) -> String {
        let rid = self.slot_reg(slot);
        if rid >= 0 {
            return Self::phys_reg(rid).to_string();
        }
        format!("{}(%rsp)", self.off_strs[slot.idx()])
    }

    fn fg(&self, slot: Slot, k: usize) -> String {
        self.off_frags[slot.idx() * 8 + k].clone()
    }

    fn off(&self, slot: Slot) -> String {
        self.off_strs[slot.idx()].clone()
    }

    fn fld_frag(&self, off: i64, kind: usize) -> String {
        match kind {
            0 => format!("movq {off}(%rax), %rcx\n"),
            1 => format!("movq {off}(%rax), %rdi\n"),
            2 => format!("movq {off}(%rax), %rsi\n"),
            3 => format!("movq {off}(%rax), %rdx\n"),
            4 => format!("movq %rax, {off}(%rcx)\n"),
            _ => format!("movq %rdx, {off}(%rax)\n"),
        }
    }

    fn imm_frag(&self, val: i64, kind: usize) -> String {
        let reg = match kind {
            0 => "rsi",
            1 => "rdi",
            2 => "rax",
            3 => "rdx",
            4 => "rcx",
            _ => "r8",
        };
        format!("movq ${val}, %{reg}\n")
    }

    fn obj_new_fast(&mut self, size: i64, ops: &str, has_ops: bool) -> String {
        let l1 = self.next_label("onf");
        let l2 = self.next_label("onp");
        let l3 = self.next_label("ond");
        let idx = (size / 8) * 8;
        let mut s = String::new();
        if has_ops {
            s.push_str(&format!("leaq {ops}(%rip), %rsi\n"));
        }
        s.push_str(&format!(
            "movq vice_pool_cur(%rip), %rax\nlea {size}(%rax), %rdx\ncmp vice_pool_end(%rip), %rdx\nja {l1}\nmov %rdx, vice_pool_cur(%rip)\nmovq $1, (%rax)\n"
        ));
        if has_ops {
            s.push_str("mov    %rsi, 8(%rax)\n");
        }
        s.push_str(&format!("{l3}:\n"));
        let mut slow = format!(
            "{l1}:;movq   vice_free_lists+{idx}(%rip), %rax\ntest   %rax, %rax\nje {l2}\nmov    (%rax), %rdx\nmov    %rdx, vice_free_lists+{idx}(%rip)\nmovq   $1, (%rax)\n"
        );
        if has_ops {
            slow.push_str("mov    %rsi, 8(%rax)\n");
        }
        slow.push_str(&format!("jmp {l3}\n{l2}:;"));
        if !has_ops {
            slow.push_str("xor    %esi,%esi\n");
        }
        slow.push_str(&format!("mov    ${size}, %edi\ncall   vice_obj_new\njmp {l3}\n"));
        self.stubs.push_str(&slow);
        s
    }

    fn emit_const_int(&mut self, slot: Slot, val: i64) {
        let s = format!("movabsq ${val}, %rax\n{}", self.fg(slot, 1));
        self.text.push_str(&s);
    }

    fn i64_lit(&mut self, val: i64) -> String {
        let lbl = self.next_label("ci64");
        self.rodata.push_str(&format!(".align 8\n{lbl}:;.quad {val}\n"));
        lbl
    }

    fn store_rax(&mut self, slot: Slot) {
        let s = self.fg(slot, 1);
        self.text.push_str(&s);
    }

    fn store_slot(&mut self, dst: Slot) {
        if self.cur_slots[dst.idx()] == Ty::F64 {
            let s = format!("movsd %xmm0, {}(%rsp)\n", self.off(dst));
            self.text.push_str(&s);
        } else {
            self.store_rax(dst);
        }
    }

    fn load_slot(&mut self, ty: &Ty, slot: Slot, reg: &str) {
        if *ty == Ty::F64 && (reg == "xmm0" || reg == "xmm1") {
            let s = format!("movsd {}(%rsp), %{reg}\n", self.off(slot));
            self.text.push_str(&s);
        } else {
            let s = self.fg(slot, 0);
            self.text.push_str(&s);
        }
    }

    fn emit_func(&mut self, f: &IrFunc, tids: &[usize], fid: usize) {
        let slots = f.slots.clone();
        self.cur_owned = slots.iter().map(|t| is_owned(t)).collect();
        self.cur_slots = slots.clone();
        self.cur_tids = tids.to_vec();
        let nslots = slots.len();
        let blocks = &f.blocks;
        let nblocks = blocks.len();
        let tagrw = find_tagless_tags(f, &slots, &self.cur_tids, &self.prog.layouts);
        let (spill, use_counts) = find_spill_slots(f, &slots);
        let (const_valid, const_val) = function_const_slots(f, nslots);
        self.cur_const_valid = const_valid;
        self.cur_const_val = const_val;
        self.cur_dead = dead_slots(f, nslots);
        let mut mentions: Vec<Slot> = Vec::new();
        for b in blocks {
            for inst in &b.instructions {
                match inst {
                    Inst::ConstInt { dst, .. }
                    | Inst::ConstFloat { dst, .. }
                    | Inst::ConstBool { dst, .. }
                    | Inst::ConstStr { dst, .. }
                    | Inst::VecNew { dst, .. } => mentions.push(*dst),
                    Inst::ConstUnit { dst } => mentions.push(*dst),
                    Inst::Mov { dst, src } => {
                        mentions.push(*src);
                        mentions.push(*dst);
                    }
                    Inst::Dup { dst, src } => {
                        mentions.push(*src);
                        mentions.push(*dst);
                    }
                    Inst::Drop { slot } => mentions.push(*slot),
                    Inst::Unary { dst, src, .. } => {
                        mentions.push(*src);
                        mentions.push(*dst);
                    }
                    Inst::Binary { dst, lhs, rhs, .. } => {
                        mentions.push(*lhs);
                        mentions.push(*rhs);
                        mentions.push(*dst);
                    }
                    Inst::Call { dst, args, .. } => {
                        mentions.push(*dst);
                        for a in args {
                            mentions.push(*a);
                        }
                    }
                    Inst::MutCall { dst, recv_in, recv_out, args, .. } => {
                        mentions.push(*dst);
                        mentions.push(*recv_in);
                        mentions.push(*recv_out);
                        for a in args {
                            mentions.push(*a);
                        }
                    }
                    Inst::Print { arg, .. } => mentions.push(*arg),
                    Inst::MakeClosure { dst, captures, .. } => {
                        mentions.push(*dst);
                        for c in captures {
                            mentions.push(*c);
                        }
                    }
                    Inst::CallClosure { dst, closure, args, .. } => {
                        mentions.push(*dst);
                        mentions.push(*closure);
                        for a in args {
                            mentions.push(*a);
                        }
                    }
                    Inst::MakeStruct { dst, args, .. } => {
                        mentions.push(*dst);
                        for a in args {
                            mentions.push(*a);
                        }
                    }
                    Inst::MakeEnum { dst, args, .. } => {
                        mentions.push(*dst);
                        for a in args {
                            mentions.push(*a);
                        }
                    }
                    Inst::MakeArray { dst, elems, .. } => {
                        mentions.push(*dst);
                        for a in elems {
                            mentions.push(*a);
                        }
                    }
                    Inst::ArrayRepeat { dst, elem, .. } => {
                        mentions.push(*dst);
                        mentions.push(*elem);
                    }
                    Inst::VecWithCapacity { dst, cap, .. } => {
                        mentions.push(*dst);
                        mentions.push(*cap);
                    }
                    Inst::MapNew { dst, .. } => mentions.push(*dst),
                    Inst::LoadField { dst, obj, .. } | Inst::LoadTag { dst, obj } => {
                        mentions.push(*obj);
                        mentions.push(*dst);
                    }
                    Inst::StoreField { dst, obj, value, .. } => {
                        mentions.push(*obj);
                        mentions.push(*value);
                        mentions.push(*dst);
                    }
                    Inst::LoadIndex { dst, obj, index, .. } => {
                        mentions.push(*obj);
                        mentions.push(*index);
                        mentions.push(*dst);
                    }
                    Inst::StoreIndex { dst, obj, index, value, .. } => {
                        mentions.push(*obj);
                        mentions.push(*index);
                        mentions.push(*value);
                        mentions.push(*dst);
                    }
                    Inst::UnpackStruct { obj, dsts, .. } => {
                        mentions.push(*obj);
                        for d in dsts {
                            mentions.push(*d);
                        }
                    }
                }
            }
            if let Some(t) = &b.terminator {
                match t {
                    Terminator::Br { cond, .. } => mentions.push(*cond),
                    Terminator::Ret { value: Some(v), .. } => mentions.push(*v),
                    _ => {}
                }
            }
        }
        let mut weights = vec![0i64; nslots];
        for sl in &mentions {
            let idx = sl.idx();
            if idx < nslots {
                let t = &slots[idx];
                if *t != Ty::F64 {
                    weights[idx] += 1;
                }
            }
        }
        for ti in 0..nslots {
            if tagrw.valid[ti] || spill[ti] {
                weights[ti] = 0;
            }
        }
        let mut memo_kind = 0i64;
        if memo_eligible(f) {
            memo_kind = 1;
        } else if memo_owned_eligible(f) {
            let mut callees_ok = true;
            for fb in &f.blocks {
                for inst in &fb.instructions {
                    if let Inst::Call { callee, .. } = inst {
                        if *callee != f.name {
                            callees_ok = false;
                        }
                    }
                }
            }
            if callees_ok {
                memo_kind = 2;
            }
        } else if memo_ptr_eligible(f) {
            memo_kind = 3;
        }
        let memo_rtid = if memo_kind == 2 {
            self.tid(&f.ret)
        } else if memo_kind == 3 {
            self.tid(&f.slots[0])
        } else {
            0usize
        };
        let drop_marks = sd_singleton_drops(f, &self.prog.layouts);
        let slot_regs = assign_slot_regs(f, &slots, &weights);
        let mut reg_count = 0i64;
        for rr in &slot_regs {
            if *rr + 1 > reg_count {
                reg_count = *rr + 1;
            }
        }
        self.cur_regs = slot_regs.clone();
        let nstack = slot_regs.iter().filter(|r| **r < 0).count();
        let eff_nstack = if memo_kind == 1 { nstack + 1 } else if memo_kind == 2 { nstack + 3 } else if memo_kind == 3 { nstack + 2 } else { nstack };
        let frame = ((eff_nstack * 8 + reg_count as usize * 8 + 23) / 16) * 16 - 8;
        let frame_i = frame as i64;
        let mut memo_off = 0i64;
        let mut memo_off2 = 0i64;
        let mut memo_off3 = 0i64;
        if memo_kind == 1 {
            memo_off = frame_i - 8 * eff_nstack as i64;
        } else if memo_kind == 2 {
            memo_off = frame_i - 8 * (nstack as i64 + 1);
            memo_off2 = frame_i - 8 * (nstack as i64 + 2);
            memo_off3 = frame_i - 8 * (nstack as i64 + 3);
        } else if memo_kind == 3 {
            memo_off = frame_i - 8 * (nstack as i64 + 1);
            memo_off2 = frame_i - 8 * (nstack as i64 + 2);
        }
        let mut offs_list: Vec<String> = Vec::new();
        let mut off_vals: Vec<i64> = Vec::new();
        let mut stack_i = 0usize;
        for oi in 0..nslots {
            if slot_regs[oi] >= 0 {
                offs_list.push("0".to_string());
                off_vals.push(0);
            } else {
                let ov = frame_i - 8 * (stack_i as i64 + 1);
                offs_list.push(ov.to_string());
                off_vals.push(ov);
                stack_i += 1;
            }
        }
        self.off_strs = offs_list.clone();
        self.off_vals = off_vals;
        let mut fgs: Vec<String> = Vec::new();
        for si in 0..nslots {
            let rid = slot_regs[si];
            let off = offs_list[si].clone();
            if rid >= 0 {
                let r = Self::phys_reg(rid);
                fgs.push(format!("movq {r}, %rax\n"));
                fgs.push(format!("movq %rax, {r}\n"));
                fgs.push(format!("movq {r}, %rdi\n"));
                fgs.push(format!("movq {r}, %rcx\n"));
                fgs.push(format!("movq %rcx, {r}\n"));
                fgs.push(format!("movq {r}, %rsi\n"));
                fgs.push(format!("movq {r}, %rdx\n"));
                fgs.push(format!("movq %rdx, {r}\n"));
            } else {
                fgs.push(format!("movq {off}(%rsp), %rax\n"));
                fgs.push(format!("movq %rax, {off}(%rsp)\n"));
                fgs.push(format!("movq {off}(%rsp), %rdi\n"));
                fgs.push(format!("movq {off}(%rsp), %rcx\n"));
                fgs.push(format!("movq %rcx, {off}(%rsp)\n"));
                fgs.push(format!("movq {off}(%rsp), %rsi\n"));
                fgs.push(format!("movq {off}(%rsp), %rdx\n"));
                fgs.push(format!("movq %rdx, {off}(%rsp)\n"));
            }
        }
        self.off_frags = fgs;
        let label = mangle_fn(&f.name);
        let slab = fid.to_string();
        let early = early_return_asm(self, f, blocks, &slab);
        if memo_kind == 1 {
            self.text.push_str(&format!(
                ".section .bss\n.align 8\nvmemov_{fid}:;.skip 1024\nvmemok_{fid}:;.skip 1024\nvmemor_{fid}:;.skip 1024\n.section .text\n"
            ));
        } else if memo_kind == 2 {
            self.text.push_str(&format!(
                ".section .bss\n.align 8\nvmemoev_{fid}:;.skip 16384\nvmemoe1_{fid}:;.skip 16384\nvmemoe2_{fid}:;.skip 16384\nvmemoeo_{fid}:;.skip 16384\n.section .data\n.align 8\nvmemodummy_{fid}:;.quad 0x4000000000000000\n.section .text\n"
            ));
        } else if memo_kind == 3 {
            self.text.push_str(&format!(
                ".section .bss\n.align 8\nvmemokv_{fid}:;.skip 8192\nvmemokk_{fid}:;.skip 8192\nvmemokr_{fid}:;.skip 8192\n.section .data\n.align 8\nvmemokdummy_{fid}:;.quad 0x4000000000000000\n.section .text\n"
            ));
        }
        if !early.is_empty() {
            self.text.push_str(&format!(".p2align 4\n{label}:\n{early}"));
        } else {
            self.text.push_str(&format!(".p2align 4\n{label}:\n"));
        }
        if memo_kind == 1 {
            self.text.push_str(&format!(
                "mov %rdi,%r11\nmov %r11,%r10\nand $0x7f,%r10\nshl $3,%r10\nleaq vmemov_{fid}(%rip),%r9\ncmpq $0,(%r9,%r10)\nje vmemomiss_{fid}\nleaq vmemok_{fid}(%rip),%r9\ncmpq (%r9,%r10),%r11\njne vmemomiss_{fid}\nleaq vmemor_{fid}(%rip),%r9\nmov (%r9,%r10),%rax\nret\nvmemomiss_{fid}:\n"
            ));
        } else if memo_kind == 2 {
            self.text.push_str(&format!(
                "mov %rdi,%r10\nimul $37,%r10,%r10\nxor %rsi,%r10\nand $0x7ff,%r10\nshl $3,%r10\nleaq vmemoev_{fid}(%rip),%r9\ncmpq $0,(%r9,%r10)\nje vmemoe_miss_{fid}\nleaq vmemoe1_{fid}(%rip),%r9\ncmpq (%r9,%r10),%rdi\njne vmemoe_miss_{fid}\nleaq vmemoe2_{fid}(%rip),%r9\ncmpq (%r9,%r10),%rsi\njne vmemoe_miss_{fid}\nleaq vmemoeo_{fid}(%rip),%r9\nmov (%r9,%r10),%rax\naddq $1,(%rax)\nret\nvmemoe_miss_{fid}:\n"
            ));
        } else if memo_kind == 3 {
            self.text.push_str(&format!(
                "mov %rdi,%r10\nshr $4,%r10\nand $0x3ff,%r10\nshl $3,%r10\nleaq vmemokv_{fid}(%rip),%r9\ncmpq $0,(%r9,%r10)\nje vmemok_miss_{fid}\nleaq vmemokk_{fid}(%rip),%r9\ncmpq (%r9,%r10),%rdi\njne vmemok_miss_{fid}\nsubq $1,(%rdi)\nleaq vmemokr_{fid}(%rip),%r9\nmov (%r9,%r10),%rax\nret\nvmemok_miss_{fid}:\naddq $1,(%rdi)\n"
            ));
        }
        self.text.push_str(&format!("subq ${frame}, %rsp\n"));
        for ri in 0..reg_count {
            let save_off = 8 * ri;
            let s = format!(
                "movq {}, {save_off}(%rsp)\n",
                Self::phys_reg(ri)
            );
            self.text.push_str(&s);
        }
        let n = f.params.len();
        for (i, slot) in f.params.iter().enumerate() {
            let idx = slot.idx();
            if i < 6 {
                let rid = slot_regs[idx];
                if rid >= 0 {
                    let s = format!(
                        "movq {}, {}\n",
                        Self::sysv_arg(i),
                        Self::phys_reg(rid)
                    );
                    self.text.push_str(&s);
                } else {
                    let s = format!(
                        "movq {}, {}(%rsp)\n",
                        Self::sysv_arg(i),
                        self.off_strs[idx]
                    );
                    self.text.push_str(&s);
                }
            } else {
                let src_off = frame_i + 8 + 8 * (n as i64 - 1 - i as i64);
                let st = self.fg(*slot, 1);
                let s = format!("movq {src_off}(%rsp), %rax;{st}");
                self.text.push_str(&s);
            }
        }
        if memo_kind == 1 {
            let s = format!("movq %rdi, {memo_off}(%rsp)\n");
            self.text.push_str(&s);
        } else if memo_kind == 2 {
            let s = format!("movq %rdi, {memo_off}(%rsp)\nmovq %rsi, {memo_off2}(%rsp)\n");
            self.text.push_str(&s);
        } else if memo_kind == 3 {
            let s = format!("movq %rdi, {memo_off}(%rsp)\n");
            self.text.push_str(&s);
        }
        let mut jump_to = vec![-1i64; nblocks];
        for (ji, jb) in blocks.iter().enumerate() {
            if jb.instructions.is_empty() {
                if let Some(Terminator::Jmp(tt)) = jb.terminator {
                    jump_to[ji] = tt as i64;
                }
            }
        }
        let mut loop_headers = vec![false; nblocks];
        for (lhi, lb) in blocks.iter().enumerate() {
            if let Some(t) = &lb.terminator {
                match t {
                    Terminator::Jmp(target) => {
                        let rt = resolve_jmp(*target as i64, &jump_to);
                        if rt >= 0 && rt <= lhi as i64 && rt < nblocks as i64 {
                            loop_headers[rt as usize] = true;
                        }
                    }
                    Terminator::Br { then_block, else_block, .. } => {
                        let t1 = resolve_jmp(*then_block as i64, &jump_to);
                        let t2 = resolve_jmp(*else_block as i64, &jump_to);
                        if t1 >= 0 && t1 <= lhi as i64 && t1 < nblocks as i64 {
                            loop_headers[t1 as usize] = true;
                        }
                        if t2 >= 0 && t2 <= lhi as i64 && t2 < nblocks as i64 {
                            loop_headers[t2 as usize] = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        let order = trace_block_order(blocks, f.entry, &jump_to);
        let mut epilogue = String::new();
        for eri in 0..reg_count {
            let save_off = 8 * eri;
            epilogue.push_str(&format!(
                "movq {save_off}(%rsp), {}\n",
                Self::phys_reg(eri)
            ));
        }
        epilogue.push_str(&format!("addq ${frame}, %rsp\nret\n"));
        if memo_kind == 1 {
            let mepi = format!(
                "movq {memo_off}(%rsp),%r11\nmov %r11,%r10\nand $0x7f,%r10\nshl $3,%r10\nleaq vmemok_{fid}(%rip),%r9\nmov %r11,(%r9,%r10)\nleaq vmemor_{fid}(%rip),%r9\nmov %rax,(%r9,%r10)\nleaq vmemov_{fid}(%rip),%r9\nmovq $1,(%r9,%r10)\n"
            );
            epilogue = format!("{mepi}{epilogue}");
        } else if memo_kind == 2 {
            let mepi = format!(
                "movq {memo_off}(%rsp),%r11\nmovq {memo_off2}(%rsp),%r10\nmovq %rax,{memo_off3}(%rsp)\nmov %r11,%r9\nimul $37,%r9,%r9\nxor %r10,%r9\nand $0x7ff,%r9\nshl $3,%r9\nleaq vmemoev_{fid}(%rip),%r8\ncmpq $0,(%r8,%r9)\nleaq vmemodummy_{fid}(%rip),%rdi\nleaq vmemoeo_{fid}(%rip),%r8\ncmovne (%r8,%r9),%rdi\ncall vtype_t{memo_rtid}_fulldrop\nmovq {memo_off}(%rsp),%r11\nmovq {memo_off2}(%rsp),%r10\nmovq {memo_off3}(%rsp),%rax\nmov %r11,%r9\nimul $37,%r9,%r9\nxor %r10,%r9\nand $0x7ff,%r9\nshl $3,%r9\nleaq vmemoe1_{fid}(%rip),%r8\nmov %r11,(%r8,%r9)\nleaq vmemoe2_{fid}(%rip),%r8\nmov %r10,(%r8,%r9)\nleaq vmemoeo_{fid}(%rip),%r8\nmov %rax,(%r8,%r9)\naddq $1,(%rax)\nleaq vmemoev_{fid}(%rip),%r8\nmovq $1,(%r8,%r9)\n"
            );
            epilogue = format!("{mepi}{epilogue}");
        } else if memo_kind == 3 {
            let mepi = format!(
                "movq {memo_off}(%rsp),%r11\nmovq %rax,{memo_off2}(%rsp)\nmov %r11,%r10\nshr $4,%r10\nand $0x3ff,%r10\nshl $3,%r10\nleaq vmemokv_{fid}(%rip),%r8\ncmpq $0,(%r8,%r10)\nleaq vmemokdummy_{fid}(%rip),%rdi\nleaq vmemokk_{fid}(%rip),%r8\ncmovne (%r8,%r10),%rdi\ncall vtype_t{memo_rtid}_fulldrop\nmovq {memo_off}(%rsp),%r11\nmovq {memo_off2}(%rsp),%rax\nmov %r11,%r10\nshr $4,%r10\nand $0x3ff,%r10\nshl $3,%r10\nleaq vmemokk_{fid}(%rip),%r8\nmov %r11,(%r8,%r10)\nleaq vmemokr_{fid}(%rip),%r8\nmov %rax,(%r8,%r10)\nleaq vmemokv_{fid}(%rip),%r8\nmovq $1,(%r8,%r10)\n"
            );
            epilogue = format!("{mepi}{epilogue}");
        }
        for (oi, bindex) in order.iter().enumerate() {
            let bi2 = *bindex;
            let b2 = &blocks[bi2];
            let nextb: i64 = if oi + 1 < order.len() { order[oi + 1] as i64 } else { -1 };
            if bi2 != f.entry && loop_headers[bi2] && oi > 0 {
                self.text.push_str(".p2align 4\n");
            }
            self.text.push_str(&format!(".L{slab}_b{bi2}:\n"));
            let insts2 = &b2.instructions;
            let nins2 = insts2.len();
            let mut bja_active = false;
            let mut bja_ok = true;
            let mut bja_count = 0usize;
            let mut bja_total = 0i64;
            let mut bja_prev_const = false;
            for bja_i in 0..nins2 {
                if !bja_ok {
                    break;
                }
                let bja_ins = &insts2[bja_i];
                match bja_ins {
                    Inst::MakeEnum { dst, enum_name, type_args, args, .. } => {
                        let di = dst.idx();
                        if bja_prev_const || args.is_empty() || di >= use_counts.len() || use_counts[di] != 1 || bja_i + 1 >= nins2 {
                            bja_ok = false;
                        } else {
                            let mut bja_fd = false;
                            if let Inst::Mov { dst: mdst, src: msrc } = &insts2[bja_i + 1] {
                                if *msrc == *dst && *mdst != *dst {
                                    bja_fd = true;
                                }
                            }
                            let bja_sz = self.make_enum_alloc_size(enum_name, type_args, args);
                            if !bja_fd || bja_sz <= 0 {
                                bja_ok = false;
                            } else {
                                bja_count += 1;
                                bja_total += bja_sz;
                            }
                        }
                    }
                    Inst::Mov { .. }
                    | Inst::ConstInt { .. }
                    | Inst::ConstBool { .. }
                    | Inst::ConstUnit { .. } => {}
                    Inst::Unary { op, operand_ty, .. } => {
                        if !matches!(operand_ty, Ty::I64 | Ty::Bool) || !matches!(op, UnOp::Neg | UnOp::Not) {
                            bja_ok = false;
                        }
                    }
                    Inst::Binary { op, operand_ty, .. } => {
                        if !matches!(operand_ty, Ty::I64 | Ty::Bool)
                            || !matches!(
                                op,
                                BinOp::Add | BinOp::Sub | BinOp::And | BinOp::Or | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                            )
                        {
                            bja_ok = false;
                        }
                    }
                    _ => {
                        bja_ok = false;
                    }
                }
                bja_prev_const = matches!(bja_ins, Inst::ConstInt { .. });
            }
            if bja_ok && bja_count >= 4 && bja_total <= 0x100000 {
                let bja_fl = self.next_label("bjaf");
                let bja_dl = self.next_label("bjad");
                let bja_imm = self.imm_frag(bja_total, 1);
                self.text.push_str(&format!(
                    "movq vice_pool_cur(%rip), %r11\nlea {}(%r11), %rdx\ncmpq vice_pool_end(%rip), %rdx\nja {bja_fl}\nmovq %rdx, vice_pool_cur(%rip)\n{bja_dl}:\n",
                    bja_total
                ));
                let bja_slow = format!(
                    "{bja_fl}:;{bja_imm}call vice_pool_alloc_batch\nmovq %rax, %r11\njmp {bja_dl}\n"
                );
                self.stubs.push_str(&bja_slow);
                bja_active = true;
            }
            let mut ii2 = 0usize;
            let mut has_pc = false;
            let mut pc_slot = Slot(0);
            let mut pc_val = 0i64;
            let mut skip_term = false;
            let mut preset_next: i64 = -1;
            while ii2 < nins2 {
                let inst = &insts2[ii2];
                let mut handled = false;
                match inst {
                    Inst::ConstInt { dst: __v_dst, val: __v_val } => {
                        let c = ViewConstInt { dst: (*__v_dst).clone(), val: (*__v_val).clone() };
                        if has_pc {
                            self.emit_const_int(pc_slot, pc_val);
                        }
                        has_pc = true;
                        pc_slot = c.dst;
                        pc_val = c.val;
                        ii2 += 1;
                        handled = true;
                    }
                    Inst::Unary { dst, op, src, operand_ty } => {
                        if *op == UnOp::Not && *operand_ty == Ty::Bool && ii2 == nins2 - 1 {
                            if let Some(Terminator::Br { cond, then_block, else_block }) = &b2.terminator {
                                if *cond == *dst && !is_owned(&slots[dst.idx()]) {
                                    if has_pc {
                                        self.emit_const_int(pc_slot, pc_val);
                                        has_pc = false;
                                    }
                                    let br_then = resolve_jmp(*then_block as i64, &jump_to);
                                    let br_else = resolve_jmp(*else_block as i64, &jump_to);
                                    let sr0 = self.slot_reg(*src);
                                    let mut ts = if sr0 >= 0 {
                                        format!("testq {}, {}\n", Self::phys_reg(sr0), Self::phys_reg(sr0))
                                    } else {
                                        format!("cmpq $0, {}(%rsp)\n", self.off(*src))
                                    };
                                    if br_then == nextb {
                                        ts.push_str(&format!("jne .L{slab}_b{br_else}\n"));
                                    } else if br_else == nextb {
                                        ts.push_str(&format!("je .L{slab}_b{br_then}\n"));
                                    } else {
                                        ts.push_str(&format!("je .L{slab}_b{br_then}\njmp .L{slab}_b{br_else}\n"));
                                    }
                                    self.text.push_str(&ts);
                                    skip_term = true;
                                    handled = true;
                                    ii2 += 1;
                                }
                            }
                        }
                    }
                    Inst::Binary { dst: __v_dst, op: __v_op, lhs: __v_lhs, rhs: __v_rhs, operand_ty: __v_operand_ty, span: __v_span } => {
                        let b = ViewBinary { dst: (*__v_dst).clone(), op: (*__v_op).clone(), lhs: (*__v_lhs).clone(), rhs: (*__v_rhs).clone(), operand_ty: (*__v_operand_ty).clone(), span: (*__v_span).clone() };
                        let mut tag_bin_done = false;
                        let mut tag_slot_id: i64 = -1;
                        let mut tag_other: i64 = -1;
                        if b.op == BinOp::Eq || b.op == BinOp::Ne {
                            let li = b.lhs.idx();
                            let ri = b.rhs.idx();
                            if li < nslots && tagrw.valid[li] {
                                tag_slot_id = li as i64;
                                tag_other = ri as i64;
                            } else if ri < nslots && tagrw.valid[ri] {
                                tag_slot_id = ri as i64;
                                tag_other = li as i64;
                            }
                        }
                        if tag_slot_id >= 0 && has_pc && pc_slot.idx() as i64 == tag_other {
                            let cval = pc_val;
                            has_pc = false;
                            let ti = tag_slot_id as usize;
                            let obj = tagrw.obj[ti];
                            let unit = tagrw.unit[ti];
                            let tid = tagrw.tid[ti];
                            let true_on_eq = if b.op == BinOp::Eq { cval == unit } else { cval != unit };
                            let mut br_then = 0i64;
                            let mut br_else = 0i64;
                            let mut br_ok = false;
                            if let Some(Terminator::Br { cond, then_block, else_block }) = &b2.terminator {
                                if cond.idx() == b.dst.idx() {
                                    br_then = resolve_jmp(*then_block as i64, &jump_to);
                                    br_else = resolve_jmp(*else_block as i64, &jump_to);
                                    br_ok = true;
                                }
                            }
                            if br_ok {
                                let oslot = Slot(obj as u32);
                                let obj_op = self.slot_operand(oslot);
                                let (cc, inv) = if true_on_eq { ("je", "jne") } else { ("jne", "je") };
                                let orid = self.slot_reg(oslot);
                                let mut s_cmp = if orid >= 0 {
                                    format!("cmpq vsinglep_t{tid}(%rip), {}\n", Self::phys_reg(orid))
                                } else {
                                    format!("leaq vsingle_t{tid}(%rip), %rcx\ncmpq %rcx, {obj_op}\n")
                                };
                                if br_then == nextb {
                                    s_cmp.push_str(&format!("{inv} .L{slab}_b{br_else}\n"));
                                } else if br_else == nextb {
                                    s_cmp.push_str(&format!("{cc} .L{slab}_b{br_then}\n"));
                                } else {
                                    s_cmp.push_str(&format!("{cc} .L{slab}_b{br_then}\njmp .L{slab}_b{br_else}\n"));
                                }
                                self.text.push_str(&s_cmp);
                                skip_term = true;
                                tag_bin_done = true;
                                handled = true;
                                ii2 += 1;
                            }
                        }
                        if !tag_bin_done {
                        let mut dst_slot = b.dst;
                        let mut skip_next = false;
                        if ii2 + 1 < nins2 {
                            if let Inst::Mov { dst: __v_dst, src: __v_src } = &insts2[ii2 + 1] {
                                let m = ViewMov { dst: (*__v_dst).clone(), src: (*__v_src).clone() };
                                if m.src == b.dst && !is_owned(&slots[b.dst.idx()]) && !is_owned(&slots[m.dst.idx()]) {
                                    dst_slot = m.dst;
                                    skip_next = true;
                                }
                            }
                        }
                        let is_arith = is_arith_op(b.op);
                        let mut chain_done = false;
                        if *(&b.operand_ty) == Ty::I64 && is_arith && !is_owned(&slots[b.dst.idx()]) && ii2 + 2 < nins2 {
                            let mut chain_b2 = false;
                            let mut chain_has_const = false;
                            let mut chain_val2 = 0i64;
                            let mut chain_op2 = BinOp::Add;
                            let mut chain_rhs2 = Slot(0);
                            let mut chain_dst = Slot(0);
                            let mut chain_skip = 0usize;
                            match &insts2[ii2 + 1] {
                                Inst::Binary { dst: __v_dst, op: __v_op, lhs: __v_lhs, rhs: __v_rhs, operand_ty: __v_operand_ty, span: __v_span } => {
                                    let b2 = ViewBinary { dst: (*__v_dst).clone(), op: (*__v_op).clone(), lhs: (*__v_lhs).clone(), rhs: (*__v_rhs).clone(), operand_ty: (*__v_operand_ty).clone(), span: (*__v_span).clone() };
                                    if b2.operand_ty == Ty::I64 && is_arith_op(b2.op) && b2.lhs == b.dst && !is_owned(&slots[b2.dst.idx()]) {
                                        if let Inst::Mov { dst: __v_dst, src: __v_src } = &insts2[ii2 + 2] {
                                            let m2 = ViewMov { dst: (*__v_dst).clone(), src: (*__v_src).clone() };
                                            if m2.src == b2.dst && !is_owned(&slots[m2.dst.idx()]) {
                                                chain_b2 = true;
                                                chain_has_const = false;
                                                chain_op2 = b2.op;
                                                chain_rhs2 = b2.rhs;
                                                chain_dst = m2.dst;
                                                chain_skip = 3;
                                            }
                                        }
                                    }
                                }
                                Inst::ConstInt { dst: __v_dst, val: __v_val } => {
                                    let c2 = ViewConstInt { dst: (*__v_dst).clone(), val: (*__v_val).clone() };
                                    if ii2 + 3 < nins2 {
                                        if let Inst::Binary { dst: __v_dst, op: __v_op, lhs: __v_lhs, rhs: __v_rhs, operand_ty: __v_operand_ty, span: __v_span } = &insts2[ii2 + 2] {
                                            let b2 = ViewBinary { dst: (*__v_dst).clone(), op: (*__v_op).clone(), lhs: (*__v_lhs).clone(), rhs: (*__v_rhs).clone(), operand_ty: (*__v_operand_ty).clone(), span: (*__v_span).clone() };
                                            if b2.operand_ty == Ty::I64 && is_arith_op(b2.op) && !is_owned(&slots[b2.dst.idx()]) && b2.lhs == b.dst && b2.rhs == c2.dst {
                                                if let Inst::Mov { dst: __v_dst, src: __v_src } = &insts2[ii2 + 3] {
                                                    let m2 = ViewMov { dst: (*__v_dst).clone(), src: (*__v_src).clone() };
                                                    if m2.src == b2.dst && !is_owned(&slots[m2.dst.idx()]) {
                                                        chain_b2 = true;
                                                        chain_has_const = true;
                                                        chain_val2 = c2.val;
                                                        chain_op2 = b2.op;
                                                        chain_dst = m2.dst;
                                                        chain_skip = 4;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                            if chain_b2 {
                                let mut cb_lhs = b.lhs;
                                let cb_op = b.op;
                                let mut cb_use_const = false;
                                let mut cb_val = 0i64;
                                if has_pc {
                                    if b.rhs == pc_slot && b.lhs != pc_slot {
                                        cb_use_const = true;
                                        cb_val = pc_val;
                                        cb_lhs = b.lhs;
                                        has_pc = false;
                                    } else if b.lhs == pc_slot && b.rhs != pc_slot && matches!(b.op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                                        cb_use_const = true;
                                        cb_val = pc_val;
                                        cb_lhs = b.rhs;
                                        has_pc = false;
                                    } else {
                                        self.emit_const_int(pc_slot, pc_val);
                                        has_pc = false;
                                    }
                                }
                                let mut opt_done = false;
                                if cb_use_const && chain_has_const && is_arith_op(cb_op) && is_arith_op(chain_op2) {
                                    let dreg_id = self.slot_reg(chain_dst);
                                    if dreg_id >= 0 && fits_i32(cb_val) && fits_i32(chain_val2) {
                                        let dname = Self::phys_reg(dreg_id);
                                        let mut cs = String::new();
                                        if self.slot_reg(cb_lhs) != dreg_id {
                                            cs.push_str(&self.slot_load_reg(cb_lhs, dname));
                                        }
                                        cs.push_str(&reg_const_op_frag(dname, cb_op, cb_val));
                                        cs.push_str(&reg_const_op_frag(dname, chain_op2, chain_val2));
                                        self.text.push_str(&cs);
                                        ii2 += chain_skip;
                                        handled = true;
                                        chain_done = true;
                                        opt_done = true;
                                    }
                                }
                                if !opt_done {
                                    if cb_use_const {
                                        self.emit_binary_to_reg_const("%rax", cb_op, cb_lhs, cb_val);
                                    } else {
                                        self.emit_binary_to_reg("%rax", b.op, b.lhs, b.rhs);
                                    }
                                    if chain_has_const {
                                        self.emit_rax_binary_const(chain_dst, chain_op2, chain_val2);
                                    } else {
                                        self.emit_rax_binary(chain_dst, chain_op2, chain_rhs2);
                                    }
                                    ii2 += chain_skip;
                                    handled = true;
                                    chain_done = true;
                                }
                            }
                        }
                        if !chain_done {
                            let mut fuse_call = false;
                            let mut call_idx = -1i64;
                            if ii2 + 1 < nins2 && b.operand_ty == Ty::I64 && is_arith && !is_owned(&slots[b.dst.idx()]) {
                                if let Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } = &insts2[ii2 + 1] {
                                    let c = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                                    if !is_builtin_fn(&c.callee) && !is_internal_mg(&c.callee) {
                                        for (ai, a) in c.args.iter().enumerate() {
                                            if *a == b.dst && ai < 6 {
                                                fuse_call = true;
                                                call_idx = ai as i64;
                                            }
                                        }
                                    }
                                }
                            }
                            if fuse_call {
                                let mut lhs_slot = b.lhs;
                                let mut fop = b.op;
                                let mut use_c = false;
                                let mut cval = 0i64;
                                if has_pc {
                                    if b.rhs == pc_slot && b.lhs != pc_slot {
                                        use_c = true;
                                        cval = pc_val;
                                        lhs_slot = b.lhs;
                                        has_pc = false;
                                    } else if b.lhs == pc_slot && b.rhs != pc_slot && matches!(b.op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                                        use_c = true;
                                        cval = pc_val;
                                        lhs_slot = b.rhs;
                                        fop = b.op;
                                        has_pc = false;
                                    } else {
                                        self.emit_const_int(pc_slot, pc_val);
                                        has_pc = false;
                                    }
                                }
                                let areg = Self::sysv_arg(call_idx as usize);
                                if use_c {
                                    self.emit_binary_to_reg_const(areg, fop, lhs_slot, cval);
                                } else {
                                    self.emit_binary_to_reg(areg, fop, lhs_slot, b.rhs);
                                }
                                preset_next = call_idx;
                                ii2 += 1;
                                handled = true;
                            } else {
                                let mut fuse_ret = false;
                                if ii2 == nins2 - 1 && b.operand_ty == Ty::I64 && is_arith && !is_owned(&slots[b.dst.idx()]) {
                                    if let Some(Terminator::Ret { value: Some(rv), .. }) = &b2.terminator {
                                        if *rv == b.dst {
                                            fuse_ret = true;
                                        }
                                    }
                                }
                                if fuse_ret {
                                    let mut lhs_slot_r = b.lhs;
                                    let mut fop_r = b.op;
                                    let mut use_cr = false;
                                    let mut cvalr = 0i64;
                                    if has_pc {
                                        if b.rhs == pc_slot && b.lhs != pc_slot {
                                            use_cr = true;
                                            cvalr = pc_val;
                                            lhs_slot_r = b.lhs;
                                            has_pc = false;
                                        } else if b.lhs == pc_slot && b.rhs != pc_slot && matches!(b.op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                                            use_cr = true;
                                            cvalr = pc_val;
                                            lhs_slot_r = b.rhs;
                                            fop_r = b.op;
                                            has_pc = false;
                                        } else {
                                            self.emit_const_int(pc_slot, pc_val);
                                            has_pc = false;
                                        }
                                    }
                                    if use_cr {
                                        self.emit_binary_to_reg_const("%rax", fop_r, lhs_slot_r, cvalr);
                                    } else {
                                        self.emit_binary_to_reg("%rax", fop_r, lhs_slot_r, b.rhs);
                                    }
                                    self.text.push_str(&epilogue);
                                    skip_term = true;
                                    ii2 += 1;
                                    handled = true;
                                } else {
                                    let mut fuse_br = false;
                                    let mut br_then = 0i64;
                                    let mut br_else = 0i64;
                                    if ii2 == nins2 - 1 && b.operand_ty == Ty::I64 && is_cmp_binop(b.op) {
                                        if let Some(Terminator::Br { cond, then_block, else_block }) = &b2.terminator {
                                            if *cond == b.dst && !is_owned(&slots[b.dst.idx()]) {
                                                fuse_br = true;
                                                br_then = resolve_jmp(*then_block as i64, &jump_to);
                                                br_else = resolve_jmp(*else_block as i64, &jump_to);
                                            }
                                        }
                                    }
                                    if fuse_br {
                                        let mut cmp_op = b.op;
                                        let mut left_slot = b.lhs;
                                        let mut use_const = false;
                                        let mut cval2 = 0i64;
                                        if has_pc {
                                            if b.rhs == pc_slot && b.lhs != pc_slot {
                                                use_const = true;
                                                cval2 = pc_val;
                                                left_slot = b.lhs;
                                                has_pc = false;
                                            } else if b.lhs == pc_slot && b.rhs != pc_slot {
                                                cmp_op = reverse_cmp(b.op);
                                                left_slot = b.rhs;
                                                use_const = true;
                                                cval2 = pc_val;
                                                has_pc = false;
                                            } else {
                                                self.emit_const_int(pc_slot, pc_val);
                                                has_pc = false;
                                            }
                                        }
                                        let lhs_op = self.slot_operand(left_slot);
                                        let mut s_cmp: String = if use_const {
                                            if fits_i32(cval2) {
                                                format!("cmpq ${cval2}, {lhs_op}\n")
                                            } else if self.slot_reg(left_slot) >= 0 {
                                                let lit = self.i64_lit(cval2);
                                                format!("cmpq {lit}(%rip), {lhs_op}\n")
                                            } else {
                                                format!("movabsq ${cval2}, %rdx\ncmpq %rdx, {lhs_op}\n")
                                            }
                                        } else {
                                            let rrid = self.slot_reg(b.rhs);
                                            if rrid >= 0 {
                                                format!("cmpq {}, {lhs_op}\n", Self::phys_reg(rrid))
                                            } else if self.slot_reg(left_slot) >= 0 {
                                                format!("cmpq {}(%rsp), {lhs_op}\n", self.off_strs[b.rhs.idx()])
                                            } else {
                                                format!("{}cmpq %rcx, {lhs_op}\n", self.fg(b.rhs, 3))
                                            }
                                        };
                                        let cc = jcc_for(cmp_op);
                                        if br_then == nextb {
                                            let icc = inv_jcc_for(cmp_op);
                                            s_cmp.push_str(&format!("{icc} .L{slab}_b{br_else}\n"));
                                        } else if br_else == nextb {
                                            s_cmp.push_str(&format!("{cc} .L{slab}_b{br_then}\n"));
                                        } else {
                                            s_cmp.push_str(&format!("{cc} .L{slab}_b{br_then}\njmp .L{slab}_b{br_else}\n"));
                                        }
                                        self.text.push_str(&s_cmp);
                                        skip_term = true;
                                        ii2 += 1;
                                        handled = true;
                                    } else {
                                        let mut did_fold = false;
                                        if has_pc && b.operand_ty == Ty::I64 {
                                            let mut fold_op = b.op;
                                            let mut other: i64 = -1;
                                            let mut ok = false;
                                            if b.rhs == pc_slot && b.lhs != pc_slot && foldable_imm_op(b.op) {
                                                other = b.lhs.idx() as i64;
                                                ok = true;
                                            } else if b.lhs == pc_slot && b.rhs != pc_slot {
                                                if matches!(b.op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                                                    fold_op = b.op;
                                                    other = b.rhs.idx() as i64;
                                                    ok = true;
                                                } else if matches!(b.op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne) {
                                                    fold_op = reverse_cmp(b.op);
                                                    other = b.rhs.idx() as i64;
                                                    ok = true;
                                                }
                                            }
                                            if ok {
                                                self.emit_binary_const(dst_slot, fold_op, Slot(other as u32), pc_val);
                                                has_pc = false;
                                                did_fold = true;
                                            }
                                        }
                                        if !did_fold {
                                            let mut keep_const = false;
                                            if has_pc && b.operand_ty == Ty::I64 && matches!(b.op, BinOp::Div | BinOp::Rem | BinOp::RemPos) && b.rhs == pc_slot && b.lhs != pc_slot && pc_val >= 2 {
                                                let pi = pc_slot.idx();
                                                if pi < self.cur_const_valid.len() && self.cur_const_valid[pi] == 1 && self.cur_const_val[pi] == pc_val {
                                                    keep_const = true;
                                                    has_pc = false;
                                                }
                                            }
                                            if !keep_const && has_pc {
                                                self.emit_const_int(pc_slot, pc_val);
                                                has_pc = false;
                                            }
                                            self.emit_binary(dst_slot, b.op, b.lhs, b.rhs, &b.operand_ty, b.span);
                                        }
                                        if skip_next {
                                            ii2 += 2;
                                        } else {
                                            ii2 += 1;
                                        }
                                        handled = true;
                                    }
                                }
                            }
                        }
                    }
                    }
                    Inst::LoadField { dst: __v_dst, obj: __v_obj, offset: __v_offset, ty: __v_ty } => {
                        let c = ViewLoadField { dst: (*__v_dst).clone(), obj: (*__v_obj).clone(), offset: (*__v_offset).clone(), ty: (*__v_ty).clone() };
                        let mut match_borrow = false;
                        let dst_slot = c.dst;
                        if self.cur_owned[dst_slot.idx()] && !has_pc && ii2 + 2 < nins2 {
                            if let Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } = &insts2[ii2 + 1] {
                                let cc = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                                let mut arg_hits = 0;
                                for a in &cc.args {
                                    if *a == dst_slot {
                                        arg_hits += 1;
                                    }
                                }
                                if arg_hits == 1 && cc.dst != dst_slot && call_borrows(&cc.callee) {
                                    if let Inst::Drop { slot: ds } = &insts2[ii2 + 2] {
                                        if *ds == dst_slot {
                                            match_borrow = true;
                                        }
                                    }
                                }
                            }
                        }
                        if match_borrow {
                            self.emit_inst(inst, Some(dst_slot));
                            self.emit_inst(&insts2[ii2 + 1], None);
                            ii2 += 3;
                            handled = true;
                        }
                    }
                    Inst::LoadIndex { dst: __v_dst, obj: __v_obj, index: __v_index, elem_ty: __v_elem_ty, is_vec: __v_is_vec, span: __v_span } => {
                        let c = ViewLoadIndex { dst: (*__v_dst).clone(), obj: (*__v_obj).clone(), index: (*__v_index).clone(), elem_ty: (*__v_elem_ty).clone(), is_vec: (*__v_is_vec).clone(), span: (*__v_span).clone() };
                        let mut match_borrow2 = false;
                        let dst_slot2 = c.dst;
                        if self.cur_owned[dst_slot2.idx()] && !has_pc && ii2 + 2 < nins2 {
                            if let Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } = &insts2[ii2 + 1] {
                                let cc = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                                let mut arg_hits2 = 0;
                                for a in &cc.args {
                                    if *a == dst_slot2 {
                                        arg_hits2 += 1;
                                    }
                                }
                                if arg_hits2 == 1 && cc.dst != dst_slot2 && call_borrows(&cc.callee) {
                                    if let Inst::Drop { slot: ds } = &insts2[ii2 + 2] {
                                        if *ds == dst_slot2 {
                                            match_borrow2 = true;
                                        }
                                    }
                                }
                            }
                        }
                        if match_borrow2 {
                            let mut did_br = false;
                            if let Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } = &insts2[ii2 + 1] {
                                let cc = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                                if cc.callee.starts_with("__mg_raw_") {
                                    if let Some(Terminator::Br { cond, then_block, else_block }) = &b2.terminator {
                                        if *cond == cc.dst {
                                            let rthen = resolve_jmp(*then_block as i64, &jump_to);
                                            let relse = resolve_jmp(*else_block as i64, &jump_to);
                                            self.emit_inst(inst, Some(dst_slot2));
                                            self.emit_map_raw_branch(&cc, &slab, rthen, relse, nextb);
                                            ii2 = nins2;
                                            skip_term = true;
                                            handled = true;
                                            did_br = true;
                                        }
                                    }
                                }
                            }
                            if !did_br {
                                self.emit_inst(inst, Some(dst_slot2));
                                self.emit_inst(&insts2[ii2 + 1], None);
                                ii2 += 3;
                                handled = true;
                            }
                        }
                    }
                    Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } => {
                        let c = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                        if is_internal_mg(&c.callee) && c.callee.starts_with("__mg_raw_") {
                            let mut trail_ok = false;
                            if ii2 + 1 == nins2 {
                                trail_ok = true;
                            } else if ii2 + 2 == nins2 && ii2 as i64 + 1 == drop_marks[bi2] {
                                if matches!(insts2[ii2 + 1], Inst::Drop { .. }) {
                                    trail_ok = true;
                                }
                            }
                            if trail_ok {
                                if let Some(Terminator::Br { cond, then_block, else_block }) = &b2.terminator {
                                    if *cond == c.dst {
                                        let rthen = resolve_jmp(*then_block as i64, &jump_to);
                                        let relse = resolve_jmp(*else_block as i64, &jump_to);
                                        self.emit_map_raw_branch(&c, &slab, rthen, relse, nextb);
                                        ii2 = nins2;
                                        skip_term = true;
                                        handled = true;
                                    }
                                }
                            }
                        }
                        let cur_preset = preset_next;
                        preset_next = -1;
                        let mut fuse_cb = false;
                        let mut cb_op = BinOp::Add;
                        let mut cb_other: i64 = -1;
                        let mut cb_dst: i64 = -1;
                        let mut cb_ret = false;
                        let mut cb_mov_dst: i64 = -1;
                        let mut cb_skip = 0usize;
                        if !has_pc && c.ret_ty == Ty::I64 && !is_builtin_fn(&c.callee) && !is_internal_mg(&c.callee) && !is_owned(&slots[c.dst.idx()]) && ii2 + 1 < nins2 {
                            if let Inst::Binary { dst: __v_dst, op: __v_op, lhs: __v_lhs, rhs: __v_rhs, operand_ty: __v_operand_ty, span: __v_span } = &insts2[ii2 + 1] {
                                let b = ViewBinary { dst: (*__v_dst).clone(), op: (*__v_op).clone(), lhs: (*__v_lhs).clone(), rhs: (*__v_rhs).clone(), operand_ty: (*__v_operand_ty).clone(), span: (*__v_span).clone() };
                                if b.operand_ty == Ty::I64 && is_arith_op(b.op) && !is_owned(&slots[b.dst.idx()]) {
                                    let mut other: i64 = -1;
                                    if b.lhs == c.dst && b.rhs != c.dst {
                                        other = b.rhs.idx() as i64;
                                    } else if b.rhs == c.dst && b.lhs != c.dst && b.op != BinOp::Sub {
                                        other = b.lhs.idx() as i64;
                                    }
                                    if other >= 0 && slots[other as usize] == Ty::I64 {
                                        fuse_cb = true;
                                        cb_op = b.op;
                                        cb_other = other;
                                        cb_dst = b.dst.idx() as i64;
                                    }
                                }
                            }
                            if fuse_cb {
                                if ii2 + 2 == nins2 {
                                    if let Some(Terminator::Ret { value: Some(rv), .. }) = &b2.terminator {
                                        if rv.idx() as i64 == cb_dst {
                                            cb_ret = true;
                                            cb_skip = 2;
                                        }
                                    }
                                }
                                if !cb_ret && ii2 + 2 < nins2 {
                                    if let Inst::Mov { dst: __v_dst, src: __v_src } = &insts2[ii2 + 2] {
                                        let m2 = ViewMov { dst: (*__v_dst).clone(), src: (*__v_src).clone() };
                                        if m2.src.idx() as i64 == cb_dst && !is_owned(&slots[m2.dst.idx()]) {
                                            cb_mov_dst = m2.dst.idx() as i64;
                                            cb_skip = 3;
                                        }
                                    }
                                }
                                if !cb_ret && cb_mov_dst < 0 {
                                    cb_skip = 2;
                                }
                            }
                        }
                        if fuse_cb {
                            self.emit_user_call_preset(c.dst, &c.callee, &c.args, &c.ret_ty, cur_preset, true);
                            self.emit_rax_op_slot(cb_op, Slot(cb_other as u32));
                            if cb_ret {
                                self.text.push_str(&epilogue);
                                skip_term = true;
                            } else if cb_mov_dst >= 0 {
                                let t = self.fg(Slot(cb_mov_dst as u32), 1);
                                self.text.push_str(&t);
                            } else {
                                let t = self.fg(Slot(cb_dst as u32), 1);
                                self.text.push_str(&t);
                            }
                            ii2 += cb_skip;
                            handled = true;
                        } else if cur_preset >= 0 {
                            self.emit_user_call_preset(c.dst, &c.callee, &c.args, &c.ret_ty, cur_preset, false);
                            ii2 += 1;
                            handled = true;
                        }
                    }
                    Inst::Mov { dst: __v_dst, src: __v_src } => {
                        let m = ViewMov { dst: (*__v_dst).clone(), src: (*__v_src).clone() };
                        if has_pc && m.src == pc_slot && !is_owned(&slots[m.dst.idx()]) {
                            self.emit_const_int(m.dst, pc_val);
                            has_pc = false;
                            ii2 += 1;
                            handled = true;
                        }
                    }
                    Inst::MakeStruct { dst, name, args } => {
                        let di = dst.idx();
                        if !args.is_empty() && !has_pc && di < use_counts.len() && use_counts[di] == 1 && ii2 + 1 < nins2 {
                            if let Inst::Mov { dst: mdst, src: msrc } = &insts2[ii2 + 1] {
                                if *msrc == *dst {
                                    self.emit_make_struct_impl(*mdst, name, args, true);
                                    ii2 += 2;
                                    handled = true;
                                }
                            }
                        }
                        if !handled && !args.is_empty() && !has_pc && ii2 == nins2 - 1 {
                            if let Some(Terminator::Ret { value: Some(v), .. }) = &b2.terminator {
                                if *v == *dst {
                                    self.emit_make_struct_impl(*dst, name, args, false);
                                    self.text.push_str(&epilogue);
                                    skip_term = true;
                                    ii2 += 1;
                                    handled = true;
                                }
                            }
                        }
                    }
                    Inst::MakeEnum { dst, enum_name, type_args, variant_idx, args } => {
                        let di = dst.idx();
                        if !args.is_empty() && !has_pc && di < use_counts.len() && use_counts[di] == 1 && ii2 + 1 < nins2 {
                            if let Inst::Mov { dst: mdst, src: msrc } = &insts2[ii2 + 1] {
                                if *msrc == *dst {
                                    if bja_active {
                                        let bja_sz = self.make_enum_alloc_size(enum_name, type_args, args);
                                        let bja_txt = self.make_enum_batch_text(*mdst, enum_name, type_args, *variant_idx, args, bja_sz);
                                        self.text.push_str(&bja_txt);
                                    } else {
                                        self.emit_make_enum_impl(*mdst, enum_name, type_args, *variant_idx, args, true);
                                    }
                                    ii2 += 2;
                                    handled = true;
                                }
                            }
                        }
                        if !handled && !args.is_empty() && !has_pc && ii2 == nins2 - 1 {
                            if let Some(Terminator::Ret { value: Some(v), .. }) = &b2.terminator {
                                if *v == *dst {
                                    self.emit_make_enum_impl(*dst, enum_name, type_args, *variant_idx, args, false);
                                    self.text.push_str(&epilogue);
                                    skip_term = true;
                                    ii2 += 1;
                                    handled = true;
                                }
                            }
                        }
                        if !handled && args.is_empty() && ii2 == nins2 - 1 && !has_pc {
                            let mut do_fuse = false;
                            if let Some(Terminator::Ret { value: Some(v), .. }) = &b2.terminator {
                                if *v == *dst {
                                    do_fuse = true;
                                }
                            }
                            if do_fuse {
                                let id = self.cur_tids[di];
                                let label = if self.prog.layouts.enum_tagless_info(enum_name, type_args).is_some() {
                                    format!("vsingle_t{id}")
                                } else {
                                    format!("vsingle_t{id}_v{variant_idx}")
                                };
                                self.text.push_str(&format!("leaq {label}(%rip), %rax\n"));
                                self.text.push_str(&epilogue);
                                skip_term = true;
                                ii2 += 1;
                                handled = true;
                            }
                        }
                    }
                    Inst::LoadTag { dst, .. } => {
                        let di = dst.idx();
                        if di < nslots && tagrw.valid[di] {
                            if has_pc {
                                self.emit_const_int(pc_slot, pc_val);
                                has_pc = false;
                            }
                            ii2 += 1;
                            handled = true;
                        }
                    }
                    Inst::Drop { slot: _ } => {
                        if ii2 as i64 == drop_marks[bi2] {
                            handled = true;
                            ii2 += 1;
                        }
                    }
                    _ => {}
                }
                if !handled {
                    if has_pc {
                        self.emit_const_int(pc_slot, pc_val);
                        has_pc = false;
                    }
                    self.emit_inst(inst, None);
                    ii2 += 1;
                }
            }
            if has_pc {
                let mut pc_ret_done = false;
                if let Some(Terminator::Ret { value: Some(v), .. }) = &b2.terminator {
                    if *v == pc_slot && self.cur_slots[v.idx()] != Ty::F64 {
                        self.text.push_str(&format!("movabsq ${pc_val}, %rax\n"));
                        self.text.push_str(&epilogue);
                        skip_term = true;
                        pc_ret_done = true;
                    }
                }
                if !pc_ret_done {
                    self.emit_const_int(pc_slot, pc_val);
                }
            }
            if !skip_term {
                if let Some(t2) = &b2.terminator {
                    let rt2 = resolve_term(t2, &jump_to);
                    self.emit_term(&slab, &rt2, nextb);
                    if matches!(rt2, Terminator::Ret { .. }) {
                        self.text.push_str(&epilogue);
                    }
                }
            }
        }
    }

    fn emit_map_raw_call(&mut self, c: &ViewCall) {
        let suffix = &c.callee[9..];
        let map_s = c.args[0];
        let key_s = c.args[1];
        let dst = c.dst;
        let slow = self.next_label("mgraw_slow");
        let done = self.next_label("mgraw_done");
        let fast = format!(
            "{}{}mov %rsi,%rax\nshr $3,%rax\nand $0x1fff,%rax\nshl $5,%rax\nlea vice_mget_cache(%rip),%r8\nadd %rax,%r8\ncmpq %rdi,(%r8);jne {slow}\ncmpq %rsi,8(%r8);jne {slow}\nmov vice_mget_epoch(%rip),%rax\ncmpq %rax,24(%r8);jne {slow}\nmov 16(%r8),%r9\nmov %rdi,vice_mlk_map(%rip)\nmov %r9,vice_mlk_idx(%rip)\nmov 0x8(%r9),%rax\nmovq %rax,vice_mgv_{suffix}(%rip)\nmov $1,%eax\n{}{done}:\n",
            self.slot_load_reg(map_s, "%rdi"),
            self.slot_load_reg(key_s, "%rsi"),
            self.fg(dst, 1)
        );
        let slow_s = format!(
            "{slow}:;{}leaq vice_mgv_{suffix}(%rip),%rdx\ncall vice_map_get_raw\n{}jmp {done}\n",
            self.slot_load_reg(map_s, "%rdi") + &self.slot_load_reg(key_s, "%rsi"),
            self.fg(dst, 1)
        );
        let bss = format!(".section .bss\n.align 8\nvice_mgv_{suffix}:;.skip 8\n.section .text\n");
        self.text.push_str(&bss);
        self.text.push_str(&fast);
        self.stubs.push_str(&slow_s);
    }

    fn emit_map_raw_branch(&mut self, c: &ViewCall, slab: &str, thenb: i64, elseb: i64, nextb: i64) {
        let suffix = &c.callee[9..];
        let map_s = c.args[0];
        let key_s = c.args[1];
        let slow = self.next_label("mgraw_slow");
        let fast_tail = if thenb != nextb {
            format!("jmp .L{slab}_b{thenb}\n")
        } else {
            String::new()
        };
        let fast = format!(
            "{}{}mov %rsi,%rax\nshr $3,%rax\nand $0x1fff,%rax\nshl $5,%rax\nlea vice_mget_cache(%rip),%r8\nadd %rax,%r8\ncmpq %rdi,(%r8);jne {slow}\ncmpq %rsi,8(%r8);jne {slow}\nmov vice_mget_epoch(%rip),%rax\ncmpq %rax,24(%r8);jne {slow}\nmov 16(%r8),%r9\nmov %rdi,vice_mlk_map(%rip)\nmov %r9,vice_mlk_idx(%rip)\nmov 0x8(%r9),%rax\nmovq %rax,vice_mgv_{suffix}(%rip)\n{fast_tail}",
            self.slot_load_reg(map_s, "%rdi"),
            self.slot_load_reg(key_s, "%rsi")
        );
        let slow_s = format!(
            "{slow}:;{}leaq vice_mgv_{suffix}(%rip),%rdx\ncall vice_map_get_raw\ntest   %rax,%rax\nje .L{slab}_b{elseb}\njmp .L{slab}_b{thenb}\n",
            self.slot_load_reg(map_s, "%rdi") + &self.slot_load_reg(key_s, "%rsi")
        );
        let bss = format!(".section .bss\n.align 8\nvice_mgv_{suffix}:;.skip 8\n.section .text\n");
        self.text.push_str(&bss);
        self.text.push_str(&fast);
        self.stubs.push_str(&slow_s);
    }

    fn emit_user_call(&mut self, dst: Slot, callee: &str, args: &[Slot], ret_ty: &Ty) {
        self.emit_user_call_preset(dst, callee, args, ret_ty, -1, false);
    }

    fn emit_user_call_preset(
        &mut self,
        dst: Slot,
        callee: &str,
        args: &[Slot],
        ret_ty: &Ty,
        preset: i64,
        keep: bool,
    ) {
        let n = args.len();
        let extras = if n > 6 { n - 6 } else { 0 };
        let mut s = String::new();
        for i in 0..n {
            if i as i64 == preset {
            } else if i < 6 {
                s.push_str(&self.slot_load_reg(args[i], Self::sysv_arg(i)));
            }
        }
        let mut pad = false;
        let mut bias = 0i64;
        if extras % 2 != 0 {
            pad = true;
            bias = 8;
            s.push_str("sub    $0x8,%rsp\n");
        }
        for i in 6..n {
            if i as i64 != preset {
                s.push_str(&self.slot_push_at(args[i], bias));
                bias += 8;
            }
        }
        let mcallee = mangle_fn(callee);
        s.push_str(&format!("call {mcallee}\n"));
        let mut bytes = extras * 8;
        if pad {
            bytes += 8;
        }
        if bytes > 0 {
            s.push_str(&format!("addq ${bytes}, %rsp\n"));
        }
        if keep {
        } else if *ret_ty == Ty::F64 {
            s.push_str(&format!("movsd %xmm0, {}(%rsp)\n", self.off(dst)));
        } else {
            s.push_str(&self.fg(dst, 1));
        }
        self.text.push_str(&s);
    }

    fn emit_print(&mut self, arg: Slot, ty: &Ty, stderr: bool) {
        let flag = if stderr { 1 } else { 0 };
        match ty {
            Ty::I64 => {
                let s = format!(
                    "{}{};call vice_print_i64\n",
                    self.fg(arg, 2),
                    self.imm_frag(flag, 0)
                );
                self.text.push_str(&s);
            }
            Ty::F64 => {
                let s = format!(
                    "movsd {}(%rsp), %xmm0;{};call vice_print_f64\n",
                    self.off(arg),
                    self.imm_frag(flag, 1)
                );
                self.text.push_str(&s);
            }
            Ty::Bool => {
                let s = format!(
                    "{}{};call vice_print_bool\n",
                    self.fg(arg, 2),
                    self.imm_frag(flag, 0)
                );
                self.text.push_str(&s);
            }
            Ty::String => {
                let s = format!(
                    "{}{};call vice_print_str\n",
                    self.fg(arg, 2),
                    self.imm_frag(flag, 0)
                );
                self.text.push_str(&s);
            }
            _ => {}
        }
    }

    fn emit_term(&mut self, label: &str, term: &Terminator, next_block: i64) {
        let lab = label;
        match term {
            Terminator::Jmp(t) => {
                if *t as i64 != next_block {
                    let s = format!("jmp .L{lab}_b{t}\n");
                    self.text.push_str(&s);
                }
            }
            Terminator::Br { cond, then_block, else_block } => {
                let cr = self.slot_reg(*cond);
                let ctest = if cr >= 0 {
                    let r = Self::phys_reg(cr);
                    format!("testq {r},{r}\n")
                } else {
                    format!("cmpq $0, {}(%rsp)\n", self.off(*cond))
                };
                if *then_block as i64 == next_block {
                    let s = format!("{ctest}je .L{lab}_b{else_block}\n");
                    self.text.push_str(&s);
                } else if *else_block as i64 == next_block {
                    let s = format!("{ctest}jne .L{lab}_b{then_block}\n");
                    self.text.push_str(&s);
                } else {
                    let s = format!("{ctest}jne .L{lab}_b{then_block};jmp .L{lab}_b{else_block}\n");
                    self.text.push_str(&s);
                }
            }
            Terminator::Ret { value, ty } => {
                if let Some(slot) = value {
                    match ty {
                        Ty::F64 => {
                            let s = format!("movsd {}(%rsp), %xmm0\n", self.off(*slot));
                            self.text.push_str(&s);
                        }
                        Ty::Unit => self.text.push_str("xor    %eax,%eax\n"),
                        _ => {
                            let s = self.fg(*slot, 0);
                            self.text.push_str(&s);
                        }
                    }
                } else if *ty == Ty::F64 {
                    self.text.push_str("xorpd  %xmm0,%xmm0\n");
                } else {
                    self.text.push_str("xor    %eax,%eax\n");
                }
            }
            Terminator::Unreachable => {
                self.text.push_str("ud2\n");
            }
        }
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

    fn emit_binary_const(&mut self, dst: Slot, op: BinOp, lhs_slot: Slot, val: i64) {
        let rid_d = self.slot_reg(dst);
        let rid_l = self.slot_reg(lhs_slot);
        let arith = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or);
        if arith && rid_d >= 0 {
            let dreg = Self::phys_reg(rid_d);
            let mut s = String::new();
            if rid_d == rid_l {
            } else if op == BinOp::Mul && rid_l >= 0 && fits_i32(val) {
                self.text.push_str(&format!(
                    "imulq ${val}, {}, {dreg}\n",
                    Self::phys_reg(rid_l)
                ));
                return;
            } else if matches!(op, BinOp::Add | BinOp::Sub)
                && rid_l >= 0
                && fits_i32(val)
                && fits_i32(-val)
            {
                let off = if op == BinOp::Sub { -val } else { val };
                self.text.push_str(&format!(
                    "leaq {off}({}), {dreg}\n",
                    Self::phys_reg(rid_l)
                ));
                return;
            } else {
                s = self.slot_load_reg(lhs_slot, dreg);
            }
            if fits_i32(val) {
                if op == BinOp::Mul {
                    s.push_str(&format!("imulq ${val}, {dreg}, {dreg}\n"));
                } else {
                    let mn = match op {
                        BinOp::Sub => "subq",
                        BinOp::And => "andq",
                        BinOp::Or => "orq",
                        _ => "addq",
                    };
                    s.push_str(&format!("{mn} ${val}, {dreg}\n"));
                }
            } else {
                let lit = self.i64_lit(val);
                if op == BinOp::Mul {
                    s.push_str(&format!("imulq {lit}(%rip), {dreg}\n"));
                } else {
                    let mn = match op {
                        BinOp::Sub => "subq",
                        BinOp::And => "andq",
                        BinOp::Or => "orq",
                        _ => "addq",
                    };
                    s.push_str(&format!("{mn} {lit}(%rip), {dreg}\n"));
                }
            }
            self.text.push_str(&s);
            return;
        }
        if arith && op == BinOp::Mul && rid_l >= 0 && fits_i32(val) {
            self.text.push_str(&format!(
                "imulq ${val}, {}, %rax\n{}",
                Self::phys_reg(rid_l),
                self.fg(dst, 1)
            ));
            return;
        }
        let mut s2 = self.fg(lhs_slot, 0);
        if arith {
            if fits_i32(val) {
                if op == BinOp::Mul {
                    s2.push_str(&format!("imulq ${val}, %rax, %rax\n"));
                } else {
                    let mn = match op {
                        BinOp::Sub => "subq",
                        BinOp::And => "andq",
                        BinOp::Or => "orq",
                        _ => "addq",
                    };
                    s2.push_str(&format!("{mn} ${val}, %rax\n"));
                }
            } else {
                let lit = self.i64_lit(val);
                if op == BinOp::Mul {
                    s2.push_str(&format!("imulq {lit}(%rip), %rax\n"));
                } else {
                    let mn = match op {
                        BinOp::Sub => "subq",
                        BinOp::And => "andq",
                        BinOp::Or => "orq",
                        _ => "addq",
                    };
                    s2.push_str(&format!("{mn} {lit}(%rip), %rax\n"));
                }
            }
            s2.push_str(&self.fg(dst, 1));
            self.text.push_str(&s2);
            return;
        }
        if fits_i32(val) {
            s2.push_str(&format!("cmpq ${val}, %rax\n"));
        } else {
            let lit = self.i64_lit(val);
            s2.push_str(&format!("cmpq {lit}(%rip), %rax\n"));
        }
        let setop = match op {
            BinOp::Lt => "setl",
            BinOp::Le => "setle",
            BinOp::Gt => "setg",
            BinOp::Ne => "setne",
            BinOp::Ge => "setge",
            _ => "sete",
        };
        s2.push_str(&format!("{setop} %al\nmovzbl %al, %eax\n"));
        s2.push_str(&self.fg(dst, 1));
        self.text.push_str(&s2);
    }

    fn emit_binary_to_reg(&mut self, reg: &str, op: BinOp, lhs_slot: Slot, rhs_slot: Slot) {
        let mut s = self.slot_load_reg(lhs_slot, reg);
        let rhs_op = self.slot_operand(rhs_slot);
        let mn = match op {
            BinOp::Sub => "subq",
            BinOp::Mul => "imulq",
            BinOp::And => "andq",
            BinOp::Or => "orq",
            _ => "addq",
        };
        s.push_str(&format!("{mn} {rhs_op}, {reg}\n"));
        self.text.push_str(&s);
    }

    fn emit_binary_to_reg_const(&mut self, reg: &str, op: BinOp, lhs_slot: Slot, val: i64) {
        let rid_l = self.slot_reg(lhs_slot);
        let neg = -val;
        if matches!(op, BinOp::Add | BinOp::Sub) && rid_l >= 0 && fits_i32(val) && fits_i32(neg) {
            let lreg = Self::phys_reg(rid_l);
            if lreg != reg {
                let off = if op == BinOp::Sub { neg } else { val };
                let s = format!("leaq {off}({lreg}), {reg}\n");
                self.text.push_str(&s);
                return;
            }
        }
        if op == BinOp::Mul && rid_l >= 0 && fits_i32(val) {
            let lreg = Self::phys_reg(rid_l);
            if lreg != reg {
                self.text.push_str(&format!("imulq ${val}, {lreg}, {reg}\n"));
                return;
            }
        }
        let mut s = self.slot_load_reg(lhs_slot, reg);
        if fits_i32(val) {
            if op == BinOp::Mul {
                s.push_str(&format!("imulq ${val}, {reg}, {reg}\n"));
            } else {
                let mn = match op {
                    BinOp::Sub => "subq",
                    BinOp::And => "andq",
                    BinOp::Or => "orq",
                    _ => "addq",
                };
                s.push_str(&format!("{mn} ${val}, {reg}\n"));
            }
        } else {
            let lit = self.i64_lit(val);
            if op == BinOp::Mul {
                s.push_str(&format!("imulq {lit}(%rip), {reg}\n"));
            } else {
                let mn = match op {
                    BinOp::Sub => "subq",
                    BinOp::And => "andq",
                    BinOp::Or => "orq",
                    _ => "addq",
                };
                s.push_str(&format!("{mn} {lit}(%rip), {reg}\n"));
            }
        }
        self.text.push_str(&s);
    }

    fn emit_rax_binary_const(&mut self, dst: Slot, op: BinOp, val: i64) {
        let rid_d = self.slot_reg(dst);
        if rid_d >= 0 {
            let dreg = Self::phys_reg(rid_d);
            let neg = -val;
            if fits_i32(val) {
                if matches!(op, BinOp::Add | BinOp::Sub) && fits_i32(neg) {
                    let off = if op == BinOp::Sub { neg } else { val };
                    let s = format!("leaq {off}(%rax), {dreg}\n");
                    self.text.push_str(&s);
                    return;
                }
                if op == BinOp::Mul {
                    let s = format!("imulq ${val}, %rax, {dreg}\n");
                    self.text.push_str(&s);
                    return;
                }
            }
            let mut s = format!("movq %rax, {dreg}\n");
            if fits_i32(val) {
                match op {
                    BinOp::And => s.push_str(&format!("andq ${val}, {dreg}\n")),
                    BinOp::Or => s.push_str(&format!("orq ${val}, {dreg}\n")),
                    BinOp::Add => s.push_str(&format!("addq ${val}, {dreg}\n")),
                    BinOp::Sub => s.push_str(&format!("subq ${val}, {dreg}\n")),
                    BinOp::Mul => s.push_str(&format!("imulq ${val}, {dreg}, {dreg}\n")),
                    _ => {}
                }
            } else {
                let lit = self.i64_lit(val);
                match op {
                    BinOp::Add => s.push_str(&format!("addq {lit}(%rip), {dreg}\n")),
                    BinOp::Sub => s.push_str(&format!("subq {lit}(%rip), {dreg}\n")),
                    BinOp::Mul => s.push_str(&format!("imulq {lit}(%rip), {dreg}\n")),
                    BinOp::And => s.push_str(&format!("andq {lit}(%rip), {dreg}\n")),
                    _ => s.push_str(&format!("orq {lit}(%rip), {dreg}\n")),
                }
            }
            self.text.push_str(&s);
            return;
        }
        let mut s2: String;
        if fits_i32(val) {
            match op {
                BinOp::Mul => s2 = format!("imulq ${val}, %rax, %rax\n"),
                BinOp::Add => s2 = format!("addq ${val}, %rax\n"),
                BinOp::Sub => s2 = format!("subq ${val}, %rax\n"),
                BinOp::And => s2 = format!("andq ${val}, %rax\n"),
                _ => s2 = format!("orq ${val}, %rax\n"),
            }
        } else {
            let lit = self.i64_lit(val);
            match op {
                BinOp::Add => s2 = format!("addq {lit}(%rip), %rax\n"),
                BinOp::Sub => s2 = format!("subq {lit}(%rip), %rax\n"),
                BinOp::Mul => s2 = format!("imulq {lit}(%rip), %rax\n"),
                BinOp::And => s2 = format!("andq {lit}(%rip), %rax\n"),
                _ => s2 = format!("orq {lit}(%rip), %rax\n"),
            }
        }
        s2.push_str(&self.fg(dst, 1));
        self.text.push_str(&s2);
    }

    fn emit_rax_op_slot(&mut self, op: BinOp, other_slot: Slot) {
        let rhs_op = self.slot_operand(other_slot);
        let mn = match op {
            BinOp::Sub => "subq",
            BinOp::Mul => "imulq",
            BinOp::And => "andq",
            BinOp::Or => "orq",
            _ => "addq",
        };
        let s = format!("{mn} {rhs_op}, %rax\n");
        self.text.push_str(&s);
    }

    fn emit_rax_binary(&mut self, dst: Slot, op: BinOp, rhs_slot: Slot) {
        let rid_d = self.slot_reg(dst);
        let rhs_op = self.slot_operand(rhs_slot);
        let mn = match op {
            BinOp::Sub => "subq",
            BinOp::Mul => "imulq",
            BinOp::And => "andq",
            BinOp::Or => "orq",
            _ => "addq",
        };
        if rid_d >= 0 {
            let dreg = Self::phys_reg(rid_d);
            let rid_r = self.slot_reg(rhs_slot);
            if rid_r >= 0 && Self::phys_reg(rid_r) == dreg {
                if op == BinOp::Sub {
                    let s = format!("subq {dreg}, %rax\nmovq %rax, {dreg}\n");
                    self.text.push_str(&s);
                    return;
                }
                let s = format!("{mn} %rax, {dreg}\n");
                self.text.push_str(&s);
                return;
            }
            if op == BinOp::Add && rid_r >= 0 {
                let s = format!("leaq (%rax,{},1), {dreg}\n", Self::phys_reg(rid_r));
                self.text.push_str(&s);
                return;
            }
            let s = format!("movq %rax, {dreg}\n{mn} {rhs_op}, {dreg}\n");
            self.text.push_str(&s);
            return;
        }
        let s = format!("{mn} {rhs_op}, %rax\n{}", self.fg(dst, 1));
        self.text.push_str(&s);
    }

    fn emit_binary(
        &mut self,
        dst: Slot,
        op: BinOp,
        lhs: Slot,
        rhs: Slot,
        operand_ty: &Ty,
        span: crate::Span,
    ) {
        use BinOp::*;
        if *operand_ty == Ty::I64 && op == RemPosFold {
            let rd = self.slot_reg(dst);
            let rl = self.slot_reg(lhs);
            if rd >= 0 && rd == rl {
                let reg = Self::phys_reg(rd);
                let s = format!("mov    {reg},%r8\nshr    $31,%r8\nand    $0x7fffffff,{reg}\nadd    %r8,{reg}\n");
                self.text.push_str(&s);
            } else {
                let s = format!(
                    "{}mov    %rax,%r8\nshr    $31,%r8\nand    $0x7fffffff,%rax\nadd    %r8,%rax\n{}",
                    self.fg(lhs, 0),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            return;
        }
        if *operand_ty == Ty::I64 && op == AddNonWrap {
            let rd = self.slot_reg(dst);
            let rl = self.slot_reg(lhs);
            let rr = self.slot_reg(rhs);
            if rd >= 0 && rd == rl && rr >= 0 {
                let dr = Self::phys_reg(rd);
                let rrreg = Self::phys_reg(rr);
                let s = format!("cmp    $0x7fffffff,{rrreg}\nadc    $0,{dr}\n");
                self.text.push_str(&s);
            } else {
                let s = format!(
                    "{}{}cmp    $0x7fffffff,%rdx\nadc    $0,%rax\n{}",
                    self.fg(lhs, 0),
                    self.fg(rhs, 6),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            return;
        }
        if *operand_ty == Ty::F64 {
            let lo = self.off(lhs);
            let ro = self.off(rhs);
            let s = format!("movsd {lo}(%rsp), %xmm0;movsd {ro}(%rsp), %xmm1\n");
            self.text.push_str(&s);
            match op {
                Add => self.text.push_str("addsd  %xmm1,%xmm0\n"),
                Sub => self.text.push_str("subsd  %xmm1,%xmm0\n"),
                Mul => self.text.push_str("mulsd  %xmm1,%xmm0\n"),
                Div => self.text.push_str("divsd  %xmm1,%xmm0\n"),
                Lt => self.text.push_str("ucomisd %xmm0,%xmm1\nseta   %al\nmovzbl %al,%eax\n"),
                Le => self.text.push_str("ucomisd %xmm0,%xmm1\nsetae  %al\nmovzbl %al,%eax\n"),
                Gt => self.text.push_str("ucomisd %xmm1,%xmm0\nseta   %al\nmovzbl %al,%eax\n"),
                Ge => self.text.push_str("ucomisd %xmm1,%xmm0\nsetae  %al\nmovzbl %al,%eax\n"),
                Eq => self.text.push_str("ucomisd %xmm1,%xmm0\nsete   %al\nsetnp  %dl\nand    %dl,%al\nmovzbl %al,%eax\n"),
                Ne => self.text.push_str("ucomisd %xmm1,%xmm0\nsetne  %al\nsetp   %dl\nor     %dl,%al\nmovzbl %al,%eax\n"),
                Rem | RemPos | RemPosFold | AddNonWrap | And | Or => {}
            }
            if matches!(op, Add | Sub | Mul | Div) {
                let s = format!("movsd %xmm0, {}(%rsp)\n", self.off(dst));
                self.text.push_str(&s);
            } else {
                self.store_rax(dst);
            }
            return;
        }
        if *operand_ty == Ty::String {
            if op == Add {
                let s = format!(
                    "{};call vice_str_concat\n{}",
                    format!("{}{}", self.fg(lhs, 2), self.fg(rhs, 5)),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            } else if matches!(op, Eq | Ne) {
                let s = format!(
                    "{}{};call vice_str_eq\n",
                    self.fg(lhs, 2),
                    self.fg(rhs, 5)
                );
                self.text.push_str(&s);
                if op == Ne {
                    self.text.push_str("xor    $0x1,%eax\n");
                }
                self.store_rax(dst);
            } else {
                let s = format!(
                    "{}{};call vice_str_cmp;cmp    $0x0,%eax\n",
                    self.fg(lhs, 2),
                    self.fg(rhs, 5)
                );
                self.text.push_str(&s);
                let set = match op {
                    Lt => "setl",
                    Le => "setle",
                    Gt => "setg",
                    Ge => "setge",
                    _ => "sete",
                };
                let s2 = format!("{set} %al;movzbl %al,%eax\n{}", self.fg(dst, 1));
                self.text.push_str(&s2);
            }
            return;
        }
        if is_owned(operand_ty) {
            let id = self.cur_tids[lhs.idx()];
            let s = format!(
                "{}{};call vtype_t{id}_eq\n",
                self.fg(lhs, 2),
                self.fg(rhs, 5)
            );
            self.text.push_str(&s);
            if op == Ne {
                self.text.push_str("xor    $0x1,%eax\n");
            }
            self.store_rax(dst);
            return;
        }
        if !is_owned(operand_ty) && *operand_ty == Ty::I64 && matches!(op, Div | Rem | RemPos) {
            let ri = rhs.idx();
            if ri < self.cur_const_valid.len() && self.cur_const_valid[ri] == 1 {
                let d = self.cur_const_val[ri];
                if d >= 2 {
                    let pk = pow2_log(d);
                    let mask = d - 1;
                    if pk >= 0 && fits_i32(mask) {
                        let rid_d = self.slot_reg(dst);
                        if rid_d >= 0 {
                            let dreg = Self::phys_reg(rid_d).to_string();
                            let rid_l = self.slot_reg(lhs);
                            let pre = if rid_l == rid_d {
                                String::new()
                            } else {
                                self.slot_load_reg(lhs, &dreg)
                            };
                            if op == BinOp::RemPos {
                                let out = format!("{pre}and    ${mask},{dreg}\n");
                                self.text.push_str(&out);
                                return;
                            }
                            let neg = self.next_label("pw2neg");
                            let done = self.next_label("pw2done");
                            let hop = if op == BinOp::Div {
                                format!("sar    ${pk},{dreg}\n")
                            } else {
                                format!("and    ${mask},{dreg}\n")
                            };
                            let hot = format!("{pre}test   {dreg},{dreg}\njs {neg}\n{hop}{done}:\n");
                            self.text.push_str(&hot);
                            let mut cold = format!(
                                "{neg}:;{}mov    %rax,%r8\nsar    $63,%r8\nand    ${mask},%r8\nadd    %r8,%rax\n",
                                self.fg(lhs, 0)
                            );
                            if op == BinOp::Div {
                                cold.push_str(&format!("sar    ${pk},%rax\n"));
                            } else {
                                cold.push_str(&format!("and    ${mask},%rax\nsub    %r8,%rax\n"));
                            }
                            cold.push_str(&store_reg_slot(self, "%rax", dst));
                            cold.push_str(&format!("jmp {done}\n"));
                            self.stubs.push_str(&cold);
                            return;
                        }
                        let mut out = self.fg(lhs, 0);
                        out.push_str(&format!("mov    %rax,%r8\nsar    $63,%r8\nand    ${mask},%r8\nadd    %r8,%rax\n"));
                        if op == BinOp::Div {
                            out.push_str(&format!("sar    ${pk},%rax\n"));
                        } else {
                            out.push_str(&format!("and    ${mask},%rax\nsub    %r8,%rax\n"));
                        }
                        self.text.push_str(&out);
                        self.store_rax(dst);
                        return;
                    }
                    if matches!(op, Rem | RemPos) && d < 9223372036854775807 {
                        let kk = pow2_log(d + 1);
                        if (31..=62).contains(&kk) {
                            if op == BinOp::RemPos && kk == 31 {
                                let kstr = kk.to_string();
                                let rid_d = self.slot_reg(dst);
                                let rid_l = self.slot_reg(lhs);
                                let inplace = rid_d >= 0 && rid_d == rid_l;
                                let reg = if inplace {
                                    Self::phys_reg(rid_d).to_string()
                                } else {
                                    "%rax".to_string()
                                };
                                let pre = if inplace { String::new() } else { self.fg(lhs, 0) };
                                let pos = format!(
                                    "mov    {reg},%r8\nshr    ${kstr},%r8\nand    ${d},{reg}\nadd    %r8,{reg}\nleaq   -{d}({reg}),%r8\ncmp    ${d},{reg}\ncmovge %r8,{reg}\n"
                                );
                                self.text.push_str(&format!("{pre}{pos}"));
                                if !inplace {
                                    self.store_rax(dst);
                                }
                                return;
                            }
                            if kk == 31 {
                                let neg = self.next_label("merneg");
                                let done = self.next_label("merdone");
                                let kstr = kk.to_string();
                                let rid_d = self.slot_reg(dst);
                                let rid_l = self.slot_reg(lhs);
                                let inplace = rid_d >= 0 && rid_d == rid_l;
                                let reg = if inplace {
                                    Self::phys_reg(rid_d).to_string()
                                } else {
                                    "%rax".to_string()
                                };
                                let pre = if inplace { String::new() } else { self.fg(lhs, 0) };
                                let pos = format!(
                                    "mov    {reg},%r8\nshr    ${kstr},%r8\ncmp    ${d},%r8\njae {neg}\nand    ${d},{reg}\nadd    %r8,{reg}\nleaq   -{d}({reg}),%r8\ncmp    ${d},{reg}\ncmovge %r8,{reg}\n"
                                );
                                let (m, s, add) = sdiv_magic(d);
                                let mut negs = format!("mov    {reg},%r8\n");
                                if inplace {
                                    negs.push_str(&format!("mov    {reg},%rax\n"));
                                }
                                negs.push_str(&format!("movabsq ${m},%r11\nimulq  %r11\n"));
                                if add {
                                    negs.push_str("add    %r8,%rdx\n");
                                }
                                if s > 0 {
                                    negs.push_str(&format!("sar    ${s},%rdx\n"));
                                }
                                negs.push_str(&format!("bt     $63,%r8\nadc    $0,%rdx\nimulq  ${d},%rdx,%rdx\nsub    %rdx,%r8\n"));
                                if inplace {
                                    negs.push_str(&format!("mov    %r8,{reg}\n"));
                                } else {
                                    negs.push_str("mov    %r8,%rax\n");
                                }
                                let full = format!("{pre}{pos}{done}:\n");
                                self.text.push_str(&full);
                                if !inplace {
                                    self.store_rax(dst);
                                }
                                self.stubs.push_str(&format!("{neg}:;{negs}jmp {done}\n"));
                                return;
                            }
                            let neg = self.next_label("merneg");
                            let fix = self.next_label("merfix");
                            let done = self.next_label("merdone");
                            let kstr = kk.to_string();
                            let rid_d = self.slot_reg(dst);
                            let rid_l = self.slot_reg(lhs);
                            let inplace = rid_d >= 0 && rid_d == rid_l;
                            let reg = if inplace {
                                Self::phys_reg(rid_d).to_string()
                            } else {
                                "%rax".to_string()
                            };
                            let pre = if inplace { String::new() } else { self.fg(lhs, 0) };
                            let pos = if fits_i32(d) {
                                format!(
                                    "mov    {reg},%r8\nshr    ${kstr},%r8\nand    ${d},{reg}\nadd    %r8,{reg}\nmov    {reg},%r8\nshr    ${kstr},%r8\nand    ${d},{reg}\nadd    %r8,{reg}\ncmp    ${d},{reg}\njge {fix}\n"
                                )
                            } else {
                                format!(
                                    "movabsq ${d},%r11\nmov    {reg},%r8\nshr    ${kstr},%r8\nand    %r11,{reg}\nadd    %r8,{reg}\nmov    {reg},%r8\nshr    ${kstr},%r8\nand    %r11,{reg}\nadd    %r8,{reg}\ncmp    %r11,{reg}\njge {fix}\n"
                                )
                            };
                            let (m, s, add) = sdiv_magic(d);
                            let mut negs = format!("mov    {reg},%r8\n");
                            if inplace {
                                negs.push_str(&format!("mov    {reg},%rax\n"));
                            }
                            negs.push_str(&format!("movabsq ${m},%r11\nimulq  %r11\n"));
                            if add {
                                negs.push_str("add    %r8,%rdx\n");
                            }
                            if s > 0 {
                                negs.push_str(&format!("sar    ${s},%rdx\n"));
                            }
                            negs.push_str("bt     $63,%r8\nadc    $0,%rdx\n");
                            if fits_i32(d) {
                                negs.push_str(&format!("imulq  ${d},%rdx,%rdx\n"));
                            } else {
                                negs.push_str(&format!(
                                    "movabsq ${d},%r11\nimulq  %r11,%rdx\n"
                                ));
                            }
                            negs.push_str("sub    %rdx,%r8\n");
                            if inplace {
                                negs.push_str(&format!("mov    %r8,{reg}\n"));
                            } else {
                                negs.push_str("mov    %r8,%rax\n");
                            }
                            let mut fixs = format!("{fix}:;");
                            if fits_i32(d) {
                                fixs.push_str(&format!("sub    ${d},{reg}\n"));
                            } else {
                                fixs.push_str(&format!(
                                    "movabsq ${d},%r11\nsub    %r11,{reg}\n"
                                ));
                            }
                            fixs.push_str(&format!("jmp {done}\n"));
                            let full = format!(
                                "{pre}test   {reg},{reg}\njs {neg}\n{pos}{done}:\n"
                            );
                            self.text.push_str(&full);
                            if !inplace {
                                self.store_rax(dst);
                            }
                            self.stubs.push_str(&fixs);
                            let neg_stub = format!("{neg}:;{negs}jmp {done}\n");
                            self.stubs.push_str(&neg_stub);
                            return;
                        }
                    }
                    let (m, s, add) = sdiv_magic(d);
                    let rid_d = self.slot_reg(dst);
                    let rid_l = self.slot_reg(lhs);
                    if rid_d >= 0 && rid_d == rid_l {
                        let dreg = Self::phys_reg(rid_d);
                        let mut out = self.fg(lhs, 0);
                        out.push_str(&format!("movabsq ${m},%r11\nimulq  %r11\n"));
                        if add {
                            out.push_str(&format!("add    {dreg},%rdx\n"));
                        }
                        if s > 0 {
                            out.push_str(&format!("sar    ${s},%rdx\n"));
                        }
                        out.push_str(&format!("bt     $63,{dreg}\nadc    $0,%rdx\n"));
                        if matches!(op, Rem | RemPos) {
                            if fits_i32(d) {
                                out.push_str(&format!("imulq  ${d},%rdx,%rdx\n"));
                            } else {
                                out.push_str(&format!(
                                    "movabsq ${d},%r11\nimulq  %r11,%rdx\n"
                                ));
                            }
                            out.push_str(&format!("sub    %rdx,{dreg}\n"));
                        } else {
                            out.push_str(&format!("movq   %rdx,{dreg}\n"));
                        }
                        self.text.push_str(&out);
                        return;
                    }
                    let mut out = self.fg(lhs, 0);
                    out.push_str(&format!(
                        "mov    %rax,%r8\nmovabsq ${m},%r11\nimulq  %r11\n"
                    ));
                    if add {
                        out.push_str("add    %r8,%rdx\n");
                    }
                    if s > 0 {
                        out.push_str(&format!("sar    ${s},%rdx\n"));
                    }
                    out.push_str("bt     $63,%r8\nadc    $0,%rdx\n");
                    if matches!(op, Rem | RemPos) {
                        if fits_i32(d) {
                            out.push_str(&format!("imulq  ${d},%rdx,%rdx\n"));
                        } else {
                            out.push_str(&format!(
                                "movabsq ${d},%r11\nimulq  %r11,%rdx\n"
                            ));
                        }
                        out.push_str("sub    %rdx,%r8\n");
                        out.push_str(&store_reg_slot(self, "%r8", dst));
                        self.text.push_str(&out);
                        return;
                    }
                    out.push_str(&store_reg_slot(self, "%rdx", dst));
                    self.text.push_str(&out);
                    return;
                }
            }
        }
        if op != BinOp::Div && op != BinOp::Rem && op != BinOp::RemPos {
            let rid_dst = self.slot_reg(dst);
            let arith_op = matches!(op, Add | Sub | Mul | And | Or);
            if rid_dst >= 0 && arith_op {
                let mut src_slot: i64 = -1;
                let mut handled = false;
                if rid_dst == self.slot_reg(lhs) {
                    src_slot = rhs.idx() as i64;
                    handled = true;
                } else if op != Sub && rid_dst == self.slot_reg(rhs) {
                    src_slot = lhs.idx() as i64;
                    handled = true;
                }
                if handled {
                    let sslot = Slot(src_slot as u32);
                    let srid = self.slot_reg(sslot);
                    let src = if srid >= 0 {
                        Self::phys_reg(srid).to_string()
                    } else {
                        format!("{}(%rsp)", self.off(sslot))
                    };
                    let mn = match op {
                        Sub => "subq",
                        Mul => "imulq",
                        And => "andq",
                        Or => "orq",
                        _ => "addq",
                    };
                    let s = format!("{mn} {src}, {}\n", Self::phys_reg(rid_dst));
                    self.text.push_str(&s);
                    return;
                }
            }
            let fop = match op {
                Add => "add    %rdx,%rax\n",
                Sub => "sub    %rdx,%rax\n",
                Mul => "imul   %rdx,%rax\n",
                Lt => "cmp    %rdx,%rax\nsetl   %al\nmovzbl %al,%eax\n",
                Le => "cmp    %rdx,%rax\nsetle  %al\nmovzbl %al,%eax\n",
                Gt => "cmp    %rdx,%rax\nsetg   %al\nmovzbl %al,%eax\n",
                Ge => "cmp    %rdx,%rax\nsetge  %al\nmovzbl %al,%eax\n",
                Eq => "cmp    %rdx,%rax\nsete   %al\nmovzbl %al,%eax\n",
                Ne => "cmp    %rdx,%rax\nsetne  %al\nmovzbl %al,%eax\n",
                And => "and    %rdx,%rax\n",
                _ => "or     %rdx,%rax\n",
            };
            let s = format!("{}{}{}{}", self.fg(lhs, 0), self.fg(rhs, 6), fop, self.fg(dst, 1));
            self.text.push_str(&s);
            return;
        }
        let s = format!("{}{}", self.fg(lhs, 0), self.fg(rhs, 6));
        self.text.push_str(&s);
        match op {
            Div => {
                let stub = self.make_error_stub("E0601", "integer division by zero or overflow", "integer division by zero or overflow", span);
                let err_lbl = self.next_label("div_err");
                let ok_lbl = self.next_label("div_ok");
                let done_lbl = self.next_label("div_done");
                let s = format!("test   %rdx,%rdx;je {err_lbl};movabs $0x8000000000000000,%rcx\ncmp    %rcx,%rax;jne {ok_lbl};cmp    $0xffffffffffffffff,%rdx;je {err_lbl}\n{ok_lbl}:;mov    %rdx,%rcx\ncqto\nidiv   %rcx\n");
                self.text.push_str(&s);
                let s2 = format!("jmp {done_lbl}\n{err_lbl}:;call {stub}\n{done_lbl}:\n");
                self.text.push_str(&s2);
            }
            Rem => {
                let stub = self.make_error_stub("E0601", "integer division by zero or overflow", "integer division by zero or overflow", span);
                let err_lbl = self.next_label("div_err");
                let ok_lbl = self.next_label("div_ok");
                let done_lbl = self.next_label("div_done");
                let s = format!("test   %rdx,%rdx;je {err_lbl};movabs $0x8000000000000000,%rcx\ncmp    %rcx,%rax;jne {ok_lbl};cmp    $0xffffffffffffffff,%rdx;je {err_lbl}\n{ok_lbl}:;mov    %rdx,%rcx\ncqto\nidiv   %rcx\n");
                self.text.push_str(&s);
                self.text.push_str("mov    %rdx,%rax\n");
                let s2 = format!("jmp {done_lbl}\n{err_lbl}:;call {stub}\n{done_lbl}:\n");
                self.text.push_str(&s2);
            }
            RemPos => {
                let stub = self.make_error_stub("E0601", "integer division by zero or overflow", "integer division by zero or overflow", span);
                let err_lbl = self.next_label("div_err");
                let ok_lbl = self.next_label("div_ok");
                let done_lbl = self.next_label("div_done");
                let s = format!("test   %rdx,%rdx;je {err_lbl};movabs $0x8000000000000000,%rcx\ncmp    %rcx,%rax;jne {ok_lbl};cmp    $0xffffffffffffffff,%rdx;je {err_lbl}\n{ok_lbl}:;mov    %rdx,%rcx\ncqto\nidiv   %rcx\n");
                self.text.push_str(&s);
                self.text.push_str("mov    %rdx,%rax\n");
                let s2 = format!("jmp {done_lbl}\n{err_lbl}:;call {stub}\n{done_lbl}:\n");
                self.text.push_str(&s2);
            }
            _ => {}
        }
        self.store_rax(dst);
    }

    fn emit_make_struct_impl(&mut self, dst: Slot, name: &str, args: &[Slot], store: bool) {
        let ops = format!("vops_t{}", self.cur_tids[dst.idx()]);
        let size = 16 + 8 * args.len();
        let mut s: String;
        if size <= 256 {
            s = self.obj_new_fast(size as i64, &ops, true);
        } else {
            s = format!(
                "{};leaq {ops}(%rip), %rsi;call vice_obj_new\n",
                self.imm_frag(size as i64, 1)
            );
        }
        for (i, a) in args.iter().enumerate() {
            let off = 16 + 8 * i;
            let arid = self.slot_reg(*a);
            if arid >= 0 {
                s.push_str(&format!("movq {}, {}(%rax)\n", Self::phys_reg(arid), off));
            } else {
                s.push_str(&format!(
                    "movq {}(%rsp), %rcx\nmovq %rcx, {}(%rax)\n",
                    self.off_strs[a.idx()], off
                ));
            }
        }
        if store {
            let fg = self.fg(dst, 1);
            s.push_str(&fg);
        }
        self.text.push_str(&s);
        let _ = name;
    }

    fn make_enum_alloc_size(&self, enum_name: &str, type_args: &[Ty], args: &[Slot]) -> i64 {
        if args.is_empty() {
            return 0;
        }
        let vr = self.prog.layouts.enum_variants(enum_name, type_args).unwrap_or_default();
        let tl = self.prog.layouts.enum_tagless_info(enum_name, type_args);
        let compact = enum_compact(enum_name);
        let mut hdr = if compact { 16 } else { 24 };
        let nfields = if tl.is_some() {
            hdr = if compact { 8 } else { 16 };
            args.len()
        } else {
            vr.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0)
        };
        let sz = hdr + 8 * nfields as i64;
        if sz > 256 || sz <= 0 {
            0
        } else {
            sz
        }
    }
    fn make_enum_batch_text(
        &self,
        dst: Slot,
        enum_name: &str,
        type_args: &[Ty],
        variant_idx: usize,
        args: &[Slot],
        size: i64,
    ) -> String {
        let id = self.cur_tids[dst.idx()];
        let ops = format!("vops_t{id}");
        let tl = self.prog.layouts.enum_tagless_info(enum_name, type_args);
        let compact = enum_compact(enum_name);
        let has_ops = !compact;
        let tagoff = if compact { 8 } else { 16 };
        let base = if tl.is_some() {
            if compact { 8 } else { 16 }
        } else if compact {
            16
        } else {
            24
        };
        let mut s = "movq $1,(%r11)\n".to_string();
        if has_ops {
            s.push_str(&format!("leaq {ops}(%rip),%rsi
mov %rsi,8(%r11)
"));
        }
        if tl.is_none() {
            s.push_str(&format!("movq ${variant_idx},{tagoff}(%r11)
"));
        }
        for (i, a) in args.iter().enumerate() {
            let off = base + 8 * i as i64;
            let arid = self.slot_reg(*a);
            if arid >= 0 {
                s.push_str(&format!("movq {}, {}(%r11)
", Self::phys_reg(arid), off));
            } else {
                s.push_str(&format!(
                    "movq {}(%rsp), %rcx
movq %rcx, {}(%r11)
",
                    self.off_strs[a.idx()], off
                ));
            }
        }
        let arid = self.slot_reg(dst);
        if arid >= 0 {
            s.push_str(&format!("movq %r11, {}\n", Self::phys_reg(arid)));
        } else {
            s.push_str(&format!("movq %r11, {}(%rsp)\n", self.off_strs[dst.idx()]));
        }
        s.push_str(&format!("addq ${size},%r11\n"));
        s
    }

    fn emit_make_enum_impl(
        &mut self,
        dst: Slot,
        enum_name: &str,
        type_args: &[Ty],
        variant_idx: usize,
        args: &[Slot],
        store: bool,
    ) {
        let id = self.cur_tids[dst.idx()];
        let vr = self.prog.layouts.enum_variants(enum_name, type_args).unwrap_or_default();
        let tl = self.prog.layouts.enum_tagless_info(enum_name, type_args);
        let compact = enum_compact(enum_name);
        let mut tail = String::new();
        if store {
            tail = self.fg(dst, 1);
        }
        if args.is_empty() {
            let label = if tl.is_some() {
                format!("vsingle_t{id}")
            } else {
                format!("vsingle_t{id}_v{variant_idx}")
            };
            self.text.push_str(&format!("leaq {label}(%rip), %rax\n{tail}"));
            return;
        }
        let ops = format!("vops_t{id}");
        if tl.is_some() {
            let mut base = 8i64;
            let mut hdr = 8i64;
            if !compact {
                base = 16;
                hdr = 16;
            }
            let size = hdr + 8 * args.len() as i64;
            let alloc = if size <= 256 {
                self.obj_new_fast(size, &ops, !compact)
            } else if compact {
                format!("{};xor    %esi,%esi;call vice_obj_new\n", self.imm_frag(size, 1))
            } else {
                format!("{};leaq {ops}(%rip), %rsi;call vice_obj_new\n", self.imm_frag(size, 1))
            };
            let mut s = alloc;
            for (i, a) in args.iter().enumerate() {
                let off = base + 8 * i as i64;
                let arid = self.slot_reg(*a);
                if arid >= 0 {
                    s.push_str(&format!("movq {}, {}(%rax)\n", Self::phys_reg(arid), off));
                } else {
                    s.push_str(&format!(
                        "movq {}(%rsp), %rcx\nmovq %rcx, {}(%rax)\n",
                        self.off_strs[a.idx()], off
                    ));
                }
            }
            s.push_str(&tail);
            self.text.push_str(&s);
            return;
        }
        let max_fields = vr.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0);
        let mut hdr = 16i64;
        let mut tagoff = 8i64;
        let mut base = 16i64;
        if !compact {
            hdr = 24;
            tagoff = 16;
            base = 24;
        }
        let size = hdr + 8 * max_fields as i64;
        let alloc = if size <= 256 {
            self.obj_new_fast(size, &ops, !compact)
        } else if compact {
            format!("{};xor    %esi,%esi;call vice_obj_new\n", self.imm_frag(size, 1))
        } else {
            format!("{};leaq {ops}(%rip), %rsi;call vice_obj_new\n", self.imm_frag(size, 1))
        };
        let mut s = alloc;
        s.push_str(&format!("movq ${variant_idx}, {tagoff}(%rax)\n"));
        for (i, a) in args.iter().enumerate() {
            let off = base + 8 * i as i64;
            let arid = self.slot_reg(*a);
            if arid >= 0 {
                s.push_str(&format!("movq {}, {}(%rax)\n", Self::phys_reg(arid), off));
            } else {
                s.push_str(&format!(
                    "movq {}(%rsp), %rcx\nmovq %rcx, {}(%rax)\n",
                    self.off_strs[a.idx()], off
                ));
            }
        }
        s.push_str(&tail);
        self.text.push_str(&s);
    }

    fn emit_inst(&mut self, inst: &Inst, skip_dup: Option<Slot>) {
        match inst {
            Inst::ConstInt { dst: __v_dst, val: __v_val } => {
                let c = ViewConstInt { dst: (*__v_dst).clone(), val: (*__v_val).clone() };
                let s = format!("movabsq ${}, %rax\n{}", c.val, self.fg(c.dst, 1));
                self.text.push_str(&s);
            }
            Inst::ConstFloat { dst: __v_dst, val: __v_val } => {
                let c = ViewConstFloat { dst: (*__v_dst).clone(), val: (*__v_val).clone() };
                let txt = format!("{}", c.val);
                let label = self.intern_float(&txt);
                let s = format!("movsd {label}(%rip), %xmm0\n");
                self.text.push_str(&s);
                self.store_slot(c.dst);
            }
            Inst::ConstBool { dst: __v_dst, val: __v_val } => {
                let c = ViewConstBool { dst: (*__v_dst).clone(), val: (*__v_val).clone() };
                let v = if c.val { 1 } else { 0 };
                let s = format!("{}{}", self.imm_frag(v, 2), self.fg(c.dst, 1));
                self.text.push_str(&s);
            }
            Inst::ConstUnit { dst } => {
                if self.cur_dead.get(dst.idx()).copied().unwrap_or(false) {
                    return;
                }
                let s = format!("xor    %eax,%eax\n{}", self.fg(*dst, 1));
                self.text.push_str(&s);
            }
            Inst::ConstStr { dst: __v_dst, bytes: __v_bytes } => {
                let c = ViewConstStr { dst: (*__v_dst).clone(), bytes: (*__v_bytes).clone() };
                let label = self.intern(&c.bytes);
                let s = format!(
                    "leaq {label}(%rip), %rdi;{};call vice_str_new\n{}",
                    self.imm_frag(c.bytes.len() as i64, 0),
                    self.fg(c.dst, 1)
                );
                self.text.push_str(&s);
            }
            Inst::Mov { dst, src } => {
                let rs = self.slot_reg(*src);
                let rd = self.slot_reg(*dst);
                let mut same = rs >= 0 && rs == rd;
                if !same && rs < 0 && rd < 0 {
                    same = self.off_vals[src.idx()] == self.off_vals[dst.idx()];
                }
                if !same {
                    let s = if rs >= 0 && rd >= 0 {
                        format!("movq {}, {}\n", Self::phys_reg(rs), Self::phys_reg(rd))
                    } else if rs >= 0 && rd < 0 {
                        format!("movq {}, {}(%rsp)\n", Self::phys_reg(rs), self.off(*dst))
                    } else if rs < 0 && rd >= 0 {
                        format!("movq {}(%rsp), {}\n", self.off(*src), Self::phys_reg(rd))
                    } else {
                        format!("{}{}", self.fg(*src, 0), self.fg(*dst, 1))
                    };
                    self.text.push_str(&s);
                }
            }
            Inst::Dup { dst, src } => {
                let s = format!("{};addq   $0x1,(%rdi)\nmov    %rdi,%rax\n{}", self.fg(*src, 2), self.fg(*dst, 1));
                self.text.push_str(&s);
            }
            Inst::Drop { slot } => {
                let ty = self.cur_slots[slot.idx()].clone();
                if uses_typed_drop(&ty) {
                    let skip = self.next_label("dr");
                    let tid = self.cur_tids[slot.idx()];
                    let s = format!(
                        "{};subq   $0x1,(%rdi);jne {skip}\ncall vtype_t{tid}_drop\n{skip}:\n",
                        self.fg(*slot, 2)
                    );
                    self.text.push_str(&s);
                } else {
                    let s = format!("{};call vice_drop\n", self.fg(*slot, 2));
                    self.text.push_str(&s);
                }
            }
            Inst::Unary { dst, op, src, operand_ty } => {
                let reg = if *operand_ty == Ty::F64 { "xmm0" } else { "rax" };
                self.load_slot(operand_ty, *src, reg);
                match op {
                    UnOp::Neg => {
                        if *operand_ty == Ty::F64 {
                            self.text.push_str("movabs $0x8000000000000000,%rdx\nmovq   %rdx,%xmm1\nxorpd  %xmm1,%xmm0\n");
                        } else {
                            self.text.push_str("neg    %rax\n");
                        }
                    }
                    UnOp::Not => {
                        self.text.push_str("xor    $0x1,%rax\n");
                    }
                }
                self.store_slot(*dst);
            }
            Inst::Binary { dst: __v_dst, op: __v_op, lhs: __v_lhs, rhs: __v_rhs, operand_ty: __v_operand_ty, span: __v_span } => {
                let c = ViewBinary { dst: (*__v_dst).clone(), op: (*__v_op).clone(), lhs: (*__v_lhs).clone(), rhs: (*__v_rhs).clone(), operand_ty: (*__v_operand_ty).clone(), span: (*__v_span).clone() };
                self.emit_binary(c.dst, c.op, c.lhs, c.rhs, &c.operand_ty, c.span);
            }
            Inst::Call { dst: __v_dst, callee: __v_callee, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } => {
                let c = ViewCall { dst: (*__v_dst).clone(), callee: (*__v_callee).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                if is_internal_mg(&c.callee) {
                    if c.callee.starts_with("__mg_raw_") {
                        self.emit_map_raw_call(&c);
                    } else {
                        let suffix = &c.callee[9..];
                        let s = format!("movq vice_mgv_{suffix}(%rip), %rax\n{}", self.fg(c.dst, 1));
                        self.text.push_str(&s);
                    }
                } else if (c.callee == "__vec_push4" && c.args.len() == 5)
                    || (c.callee == "__vec_push8" && c.args.len() == 9)
                {
                    let argc = c.args.len() - 1;
                    let elem = match self.cur_slots[c.args[0].idx()].clone() {
                        Ty::Vec(e) => (*e).clone(),
                        _ => Ty::I64,
                    };
                    let elem_id = self.tid(&elem);
                    let slow = self.next_label("vp4_slow");
                    let done = self.next_label("vp4_done");
                    let mut fast = format!(
                        "{}cmpq   $0x1,(%rdi);jne {slow}\nmov    0x10(%rdi),%rcx;lea    {argc}(%rcx),%r9;cmp    0x18(%rdi),%r9;jg {slow}\nmov    0x20(%rdi),%r10\n",
                        self.slot_load_reg(c.args[0], "%rdi")
                    );
                    for ak in 0..argc {
                        let asl = c.args[1 + ak];
                        let ard = self.slot_reg(asl);
                        let off = if ak == 0 { String::new() } else { format!("{}", ak * 8) };
                        if ard >= 0 {
                            fast.push_str(&format!(
                                "mov    {},{} (%r10,%rcx,8)\n",
                                Self::phys_reg(ard),
                                off
                            ).replace(" ,", ","));
                        } else {
                            fast.push_str(&format!(
                                "{}mov    %rax,{}(%r10,%rcx,8)\n",
                                self.slot_load_reg(asl, "%rax"),
                                off
                            ));
                        }
                    }
                    fast.push_str(&format!(
                        "mov    %r9,0x10(%rdi);mov    %rdi,%rax\n{}{done}:\n",
                        self.fg(c.dst, 1)
                    ));
                    let slow_s = if argc == 4 {
                        format!(
                            "{slow}:;{}{}{}{}{}leaq vops_t{elem_id}(%rip), %r9\ncall vice_vec_push4\n{}jmp {done}\n",
                            self.slot_load_reg(c.args[0], "%rdi"),
                            self.slot_load_reg(c.args[1], "%rsi"),
                            self.slot_load_reg(c.args[2], "%rdx"),
                            self.slot_load_reg(c.args[3], "%rcx"),
                            self.slot_load_reg(c.args[4], "%r8"),
                            self.fg(c.dst, 1)
                        )
                    } else {
                        format!(
                            "{slow}:;{}{}{}{}{}leaq vops_t{elem_id}(%rip), %r9\n{}{}{}{}call vice_vec_push8\nadd $32,%rsp\n{}jmp {done}\n",
                            self.slot_load_reg(c.args[0], "%rdi"),
                            self.slot_load_reg(c.args[1], "%rsi"),
                            self.slot_load_reg(c.args[2], "%rdx"),
                            self.slot_load_reg(c.args[3], "%rcx"),
                            self.slot_load_reg(c.args[4], "%r8"),
                            self.slot_push_at(c.args[8], 0),
                            self.slot_push_at(c.args[7], 8),
                            self.slot_push_at(c.args[6], 16),
                            self.slot_push_at(c.args[5], 24),
                            self.fg(c.dst, 1)
                        )
                    };
                    self.text.push_str(&fast);
                    self.stubs.push_str(&slow_s);
                } else if is_builtin_fn(&c.callee) {
                    let dst_tid = self.cur_tids[c.dst.idx()];
                    self.emit_builtin_call(c.dst, &c.callee, &c.args, &c.ret_ty, c.span, dst_tid);
                } else {
                    self.emit_user_call(c.dst, &c.callee, &c.args, &c.ret_ty);
                }
            }
            Inst::MutCall { dst: __v_dst, recv_in: __v_recv_in, recv_out: __v_recv_out, op: __v_op, args: __v_args, recv_ty: __v_recv_ty, ret_ty: __v_ret_ty, span: __v_span } => {
                let c = ViewMutCall { dst: (*__v_dst).clone(), recv_in: (*__v_recv_in).clone(), recv_out: (*__v_recv_out).clone(), op: (*__v_op).clone(), args: (*__v_args).clone(), recv_ty: (*__v_recv_ty).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                let dst_tid = self.cur_tids[c.dst.idx()];
                self.emit_mut_call(c.dst, c.recv_in, c.recv_out, &c.op, &c.args, &c.recv_ty, &c.ret_ty, c.span, dst_tid);
            }
            Inst::Print { arg: __v_arg, ty: __v_ty, stderr: __v_stderr } => {
            let p = ViewPrint { arg: (*__v_arg).clone(), ty: (*__v_ty).clone(), stderr: (*__v_stderr).clone() };
            self.emit_print(p.arg, &p.ty, p.stderr);
        }
            Inst::MakeClosure { dst: __v_dst, lambda_name: __v_lambda_name, lambda_id: __v_lambda_id, capture_tys: __v_capture_tys, captures: __v_captures } => {
                let c = ViewMakeClosure { dst: (*__v_dst).clone(), lambda_name: (*__v_lambda_name).clone(), lambda_id: (*__v_lambda_id).clone(), capture_tys: (*__v_capture_tys).clone(), captures: (*__v_captures).clone() };
                let cap_tys = c.capture_tys.clone();
                for t in &cap_tys {
                    self.register_ty(t);
                }
                let size = 24 + 8 * c.captures.len();
                let ops = format!("vops_lambda_{}", c.lambda_id);
                let fn_label = mangle_fn(&c.lambda_name);
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_obj_new\n{}",
                    self.imm_frag(size as i64, 1),
                    self.fg(c.dst, 1)
                );
                self.text.push_str(&s);
                let s2 = format!("leaq {fn_label}(%rip), %rax;{};mov    %rax,0x10(%rcx)\n", self.fg(c.dst, 3));
                self.text.push_str(&s2);
                for (i, cap) in c.captures.iter().enumerate() {
                    let s = format!(
                        "{};{}{}",
                        self.fg(*cap, 0),
                        self.fg(c.dst, 3),
                        self.fld_frag(24 + 8 * i as i64, 4)
                    );
                    self.text.push_str(&s);
                }
            }
            Inst::CallClosure { dst: __v_dst, closure: __v_closure, args: __v_args, ret_ty: __v_ret_ty, span: __v_span } => {
                let c = ViewCallClosure { dst: (*__v_dst).clone(), closure: (*__v_closure).clone(), args: (*__v_args).clone(), ret_ty: (*__v_ret_ty).clone(), span: (*__v_span).clone() };
                let n = 1 + c.args.len();
                let extras = if n > 6 { n - 6 } else { 0 };
                let mut pad = false;
                let s = format!(
                    "{}mov    0x10(%r11),%r10\nmovq %r11, %rdi\n",
                    self.slot_load_reg(c.closure, "%r11")
                );
                self.text.push_str(&s);
                for (i, a) in c.args.iter().enumerate() {
                    let pidx = i + 1;
                    if pidx < 6 {
                        let s = self.slot_load_reg(*a, Self::sysv_arg(pidx));
                        self.text.push_str(&s);
                    }
                }
                let mut bias = 0i64;
                if extras % 2 != 0 {
                    pad = true;
                    bias = 8;
                    self.text.push_str("sub    $0x8,%rsp\n");
                }
                for (i, a) in c.args.iter().enumerate() {
                    let pidx = i + 1;
                    if pidx >= 6 {
                        let s = self.slot_push_at(*a, bias);
                        self.text.push_str(&s);
                        bias += 8;
                    }
                }
                self.text.push_str("call *%r10\n");
                let mut total = extras * 8;
                if pad {
                    total += 8;
                }
                if total > 0 {
                    let s = format!("addq ${total}, %rsp\n");
                    self.text.push_str(&s);
                }
                if c.ret_ty == Ty::F64 {
                    let s = format!("movsd %xmm0, {}(%rsp)\n", self.off(c.dst));
                    self.text.push_str(&s);
                } else {
                    self.store_rax(c.dst);
                }
            }
            Inst::MakeStruct { dst: __v_dst, name: __v_name, args: __v_args } => {
                let c = ViewMakeStruct { dst: (*__v_dst).clone(), name: (*__v_name).clone(), args: (*__v_args).clone() };
                self.emit_make_struct_impl(c.dst, &c.name, &c.args, true);
            }
            Inst::MakeEnum { dst: __v_dst, enum_name: __v_enum_name, type_args: __v_type_args, variant_idx: __v_variant_idx, args: __v_args } => {
                let c = ViewMakeEnum { dst: (*__v_dst).clone(), enum_name: (*__v_enum_name).clone(), type_args: (*__v_type_args).clone(), variant_idx: (*__v_variant_idx).clone(), args: (*__v_args).clone() };
                self.emit_make_enum_impl(c.dst, &c.enum_name, &c.type_args, c.variant_idx, &c.args, true);
            }
            Inst::MakeArray { dst: __v_dst, elem_ty: __v_elem_ty, elems: __v_elems } => {
                let c = ViewMakeArray { dst: (*__v_dst).clone(), elem_ty: (*__v_elem_ty).clone(), elems: (*__v_elems).clone() };
                let ops = format!("vops_t{}", self.cur_tids[c.dst.idx()]);
                let size = 24 + 8 * c.elems.len();
                let mut s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_obj_new\n{}{};movq ${}, 16(%rcx)\n",
                    self.imm_frag(size as i64, 1),
                    self.fg(c.dst, 1),
                    self.fg(c.dst, 3),
                    c.elems.len()
                );
                for (i, e) in c.elems.iter().enumerate() {
                    s.push_str(&format!(
                        "{};{}{}",
                        self.fg(*e, 0),
                        self.fg(c.dst, 3),
                        self.fld_frag(24 + 8 * i as i64, 4)
                    ));
                }
                self.text.push_str(&s);
            }
            Inst::ArrayRepeat { dst, elem_ty, count, elem } => {
                let ops = format!("vops_t{}", self.cur_tids[dst.idx()]);
                let size = 24 + 8 * count;
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_obj_new\n{}",
                    self.imm_frag(size as i64, 1),
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
                if *count == 0 {
                    if is_owned(elem_ty) {
                        let droplbl = if uses_typed_drop(elem_ty) {
                            format!("vtype_t{}_fulldrop", self.cur_tids[elem.idx()])
                        } else {
                            "vice_drop".to_string()
                        };
                        let s = format!("{};call {droplbl}\n", self.fg(*elem, 2));
                        self.text.push_str(&s);
                    }
                } else {
                    let s = format!(
                        "{};movq ${}, 16(%rcx);{};mov    %rax,0x18(%rcx)\n",
                        self.fg(*dst, 3),
                        count,
                        self.fg(*elem, 0)
                    );
                    self.text.push_str(&s);
                    for i in 1..*count {
                        if is_owned(elem_ty) {
                            let s = format!(
                                "{};addq   $0x1,(%rdi)\nmov    %rdi,%rax;{}{}",
                                self.fg(*elem, 2),
                                self.fg(*dst, 3),
                                self.fld_frag(24 + 8 * i as i64, 4)
                            );
                            self.text.push_str(&s);
                        } else {
                            let s = format!(
                                "{}{}{}",
                                self.fg(*elem, 0),
                                self.fg(*dst, 3),
                                self.fld_frag(24 + 8 * i as i64, 4)
                            );
                            self.text.push_str(&s);
                        }
                    }
                }
            }
            Inst::VecNew { dst, elem_ty } => {
                let vops = format!("vops_t{}", self.cur_tids[dst.idx()]);
                let eops = {
                    let id = self.tid(elem_ty);
                    format!("vops_t{id}")
                };
                let s = format!(
                    "xor    %edi,%edi;leaq {eops}(%rip), %rsi;leaq {vops}(%rip), %rdx;call vice_vec_new\n{}",
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
            }
            Inst::VecWithCapacity { dst, elem_ty, cap, span } => {
                let vops = format!("vops_t{}", self.cur_tids[dst.idx()]);
                let eops = {
                    let id = self.tid(elem_ty);
                    format!("vops_t{id}")
                };
                let stub = self.make_error_stub("E0704", "negative vector capacity", "negative vector capacity", *span);
                let s = format!(
                    "{};leaq {eops}(%rip), %rsi;leaq {vops}(%rip), %rdx;leaq {stub}(%rip), %rcx;call vice_vec_with_capacity\n{}",
                    self.fg(*cap, 2),
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
            }
            Inst::MapNew { dst, key_ty, val_ty } => {
                let mops = format!("vops_t{}", self.cur_tids[dst.idx()]);
                let kops = {
                    let id = self.tid(key_ty);
                    format!("vops_t{id}")
                };
                let vops = {
                    let id = self.tid(val_ty);
                    format!("vops_t{id}")
                };
                let hashfn = if matches!(key_ty, Ty::String) { "vice_hash_str" } else { "vice_hash_i64" };
                let s = format!(
                    "leaq {kops}(%rip), %rdi;leaq {vops}(%rip), %rsi;leaq {mops}(%rip), %rdx;leaq {hashfn}(%rip), %rcx;call vice_map_new\n{}",
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
            }
            Inst::LoadField { dst, obj, offset, ty } => {
                let s = format!("{}{}", self.fg(*obj, 0), self.fld_frag(*offset as i64, 0));
                self.text.push_str(&s);
                if self.cur_owned[dst.idx()] && skip_dup != Some(*dst) {
                    let s = format!("mov    %rcx,%rdi;addq   $0x1,(%rdi)\nmov    %rdi,%rax;{}", self.fg(*dst, 1));
                    self.text.push_str(&s);
                } else {
                    let s = self.fg(*dst, 4);
                    self.text.push_str(&s);
                }
                let _ = ty;
            }
            Inst::UnpackStruct { obj, offset, size, dsts } => {
                let slow = self.next_label("unpslow");
                let done = self.next_label("unpdone");
                let objrr = self.slot_reg(*obj);
                let mut direct = objrr >= 0;
                let mut same_idx: i64 = -1;
                let mut same_count = 0usize;
                if direct {
                    for (k, d) in dsts.iter().enumerate() {
                        if self.slot_reg(*d) == objrr {
                            same_idx = k as i64;
                            same_count += 1;
                        }
                    }
                    if same_count > 1 {
                        direct = false;
                        same_idx = -1;
                    }
                }
                let base = if direct { Self::phys_reg(objrr) } else { "%rdx" };
                let mut s = if direct {
                    format!("cmpq   $0x1,({base})\njne {slow}\n")
                } else {
                    format!("{}cmpq   $0x1,(%rdx)\njne {slow}\n", self.slot_load_reg(*obj, "%rdx"))
                };
                for pass in 0..2 {
                    for (k, d) in dsts.iter().enumerate() {
                        if (pass == 0 && k as i64 != same_idx) || (pass == 1 && k as i64 == same_idx) {
                            let rr = self.slot_reg(*d);
                            if rr >= 0 {
                                s.push_str(&format!(
                                    "movq {}({base}), {}\n",
                                    offset + 8 * k,
                                    Self::phys_reg(rr)
                                ));
                            } else {
                                s.push_str(&format!(
                                    "mov    {}({base}),%rcx\n{}",
                                    offset + 8 * k,
                                    self.fg(*d, 4)
                                ));
                            }
                        }
                    }
                    if pass == 0 {
                        if *size <= 256 && (*size % 8) == 0 {
                            s.push_str(&format!(
                                "movq vice_free_lists+{size}(%rip), %rax\nmov    %rax,({base})\nmov    {base},vice_free_lists+{size}(%rip)\n"
                            ));
                        } else {
                            s.push_str(&format!(
                                "mov    {base},%rdi\nmov    ${size},%rsi\ncall vice_obj_free\n"
                            ));
                        }
                    }
                }
                s.push_str(&format!("{done}:\n"));
                self.text.push_str(&s);
                let mut slow_s = format!("{slow}:");
                if direct {
                    slow_s.push_str(&format!("mov    {base},%rdx\n"));
                }
                slow_s.push_str("subq   $0x1,(%rdx)\n");
                for (k, d) in dsts.iter().enumerate() {
                    slow_s.push_str(&format!("mov    {}(%rdx),%rcx\n{}", offset + 8 * k, self.fg(*d, 4)));
                    if self.cur_owned[d.idx()] {
                        slow_s.push_str("mov    %rcx,%rdi\naddq   $0x1,(%rdi)\n");
                    }
                }
                slow_s.push_str(&format!("jmp {done}\n"));
                self.stubs.push_str(&slow_s);
            }
            Inst::LoadTag { dst, obj } => {
                let ety = self.cur_slots[obj.idx()].clone();
                let mut tl_has = false;
                let mut tl_unit = 0usize;
                let mut tl_payload = 0usize;
                let mut tag_compact = false;
                if let Ty::Enum(n, a) = &ety {
                    if let Some((u, p, _)) = self.prog.layouts.enum_tagless_info(n, a) {
                        tl_has = true;
                        tl_unit = u;
                        tl_payload = p;
                    }
                    tag_compact = enum_compact(n);
                }
                if tl_has {
                    let id = self.cur_tids[obj.idx()];
                    let s = format!(
                        "{};cmpq vsinglep_t{id}(%rip),%rax;{};{};cmove  %r8,%rdx\n{}",
                        self.fg(*obj, 0),
                        self.imm_frag(tl_payload as i64, 3),
                        self.imm_frag(tl_unit as i64, 5),
                        self.fg(*dst, 7)
                    );
                    self.text.push_str(&s);
                } else {
                    let tag_off = if tag_compact { "0x8" } else { "0x10" };
                    let s = format!(
                        "{};mov    {tag_off}(%rax),%rax;{}",
                        self.fg(*obj, 0),
                        self.fg(*dst, 1)
                    );
                    self.text.push_str(&s);
                }
            }
            Inst::StoreField { dst, obj, offset, field_ty, value } => {
                let fops = {
                    let id = self.tid(field_ty);
                    format!("vops_t{id}")
                };
                let s = format!(
                    "{}{};{};leaq {fops}(%rip), %rcx;call vice_struct_store\n{}",
                    self.fg(*obj, 2),
                    self.imm_frag(*offset as i64, 0),
                    self.fg(*value, 6),
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
            }
            Inst::LoadIndex { dst, obj, index, elem_ty, is_vec, span } => {
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", *span);
                let err = self.next_label("idx_err");
                let done = self.next_label("idx_done");
                let obj_rid = self.slot_reg(*obj);
                let idx_rid = self.slot_reg(*index);
                let dst_rid = self.slot_reg(*dst);
                let out_owned = self.cur_owned[dst.idx()] && skip_dup != Some(*dst);
                if obj_rid >= 0 && idx_rid >= 0 && !out_owned {
                    let ob = Self::phys_reg(obj_rid).to_string();
                    let ix = Self::phys_reg(idx_rid).to_string();
                    let dt = if dst_rid >= 0 {
                        Self::phys_reg(dst_rid).to_string()
                    } else {
                        "%rcx".to_string()
                    };
                    let s = format!(
                        "cmp    0x10({ob}),{ix};jae {err}\n"
                    );
                    self.text.push_str(&s);
                    if *is_vec {
                        let s = format!("mov    0x20({ob}),%rdx\nmov    (%rdx,{ix},8),{dt}\n");
                        self.text.push_str(&s);
                    } else {
                        let s = format!("mov    0x18({ob},{ix},8),{dt}\n");
                        self.text.push_str(&s);
                    }
                    if dst_rid < 0 {
                        let s = self.fg(*dst, 4);
                        self.text.push_str(&s);
                    }
                } else {
                    let s = format!(
                        "{}{};cmp    0x10(%rax),%rcx;jae {err}\n",
                        self.fg(*obj, 0),
                        self.fg(*index, 3)
                    );
                    self.text.push_str(&s);
                    if *is_vec {
                        self.text.push_str("mov    0x20(%rax),%rdx\nmov    (%rdx,%rcx,8),%rcx\n");
                    } else {
                        self.text.push_str("mov    0x18(%rax,%rcx,8),%rcx\n");
                    }
                    if out_owned {
                        let s = format!("mov    %rcx,%rdi;addq   $0x1,(%rdi)\nmov    %rdi,%rax;{}", self.fg(*dst, 1));
                        self.text.push_str(&s);
                    } else {
                        let s = self.fg(*dst, 4);
                        self.text.push_str(&s);
                    }
                }
                self.text.push_str(&format!("{done}:\n"));
                self.stubs.push_str(&format!("{err}:;call {stub}\njmp {done}\n"));
                let _ = elem_ty;
            }
            Inst::StoreIndex { dst, obj, index, elem_ty, is_vec, value, span } => {
                let eops = {
                    let id = self.tid(elem_ty);
                    format!("vops_t{id}")
                };
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", *span);
                let helper = if *is_vec { "vice_vec_set" } else { "vice_array_set" };
                let s = format!(
                    "{}{}{};leaq {eops}(%rip), %rcx;leaq {stub}(%rip), %r8;call {helper}\n{}",
                    self.fg(*obj, 2),
                    self.fg(*index, 5),
                    self.fg(*value, 6),
                    self.fg(*dst, 1)
                );
                self.text.push_str(&s);
            }
        }
    }

    fn emit_len_rax(&mut self, slot: Slot, ty: &Ty) {
        let rid = self.slot_reg(slot);
        let (pre, base) = if rid >= 0 {
            (String::new(), Self::phys_reg(rid).to_string())
        } else {
            (self.fg(slot, 0), "%rax".to_string())
        };
        match ty {
            Ty::String => {
                let s = format!("{pre}movq 0x8({base}),%rax\n");
                self.text.push_str(&s);
            }
            Ty::Vec(_) => {
                let s = format!("{pre}movq 0x10({base}),%rax\n");
                self.text.push_str(&s);
            }
            Ty::Map(_, _) => {
                let s = format!("{pre}movq 0x10({base}),%rax\n");
                self.text.push_str(&s);
            }
            Ty::Array(_, n) => {
                let s = self.imm_frag(*n as i64, 2);
                self.text.push_str(&s);
            }
            _ => {}
        }
    }

    fn emit_builtin_call(
        &mut self,
        dst: Slot,
        callee: &str,
        args: &[Slot],
        ret_ty: &Ty,
        span: crate::Span,
        dst_tid: usize,
    ) {
        let cur_slots = self.cur_slots.clone();
        let slot_ty = |i: usize| cur_slots[args[i].idx()].clone();
        match callee {
            "len" => {
                let t = slot_ty(0);
                self.emit_len_rax(args[0], &t);
                self.store_rax(dst);
            }
            "is_empty" => {
                let t = slot_ty(0);
                self.emit_len_rax(args[0], &t);
                let s = format!("test   %rax,%rax\nsete   %al\nmovzbl %al,%eax\n{}", self.fg(dst, 1));
                self.text.push_str(&s);
            }
            "byte_at" => {
                let stub = self.make_error_stub("E0701", "string index out of bounds", "string index out of bounds", span);
                let s = format!(
                    "{};{};leaq {stub}(%rip), %rdx;call vice_str_byte_at\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "slice" => {
                let stub = self.make_error_stub("E0702", "invalid string slice", "invalid string slice", span);
                let s = format!(
                    "{};{};{};leaq {stub}(%rip), %rcx;call vice_str_slice\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(args[2], 6),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "to_i64" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_str_to_i64\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "to_f64" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_str_to_f64\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "from_byte" => {
                let stub = self.make_error_stub("E0704", "byte value out of range", "byte value out of range", span);
                let s = format!(
                    "{};leaq {stub}(%rip), %rsi;call vice_str_from_byte\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "join" => {
                let s = format!(
                    "{};{};call vice_str_join\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "to_string" => {
                let t = slot_ty(0);
                match t {
                    Ty::I64 => {
                        let slow = self.next_label("tslow");
                        let done = self.next_label("tdone");
                        let s = format!(
                            "{};cmpq $255,%rdi\nja {slow}\nleaq vice_small_str_table(%rip),%rax\nmovq (%rax,%rdi,8),%rax\n{}jmp {done}\n{slow}:;call vice_i64_to_string\n{}{done}:\n",
                            self.fg(args[0], 2), self.fg(dst, 1), self.fg(dst, 1)
                        );
                        self.text.push_str(&s);
                    }
                    Ty::F64 => {
                        let s = format!(
                            "movsd {}(%rsp), %xmm0;call vice_f64_to_string\n{}",
                            self.off(args[0]),
                            self.fg(dst, 1)
                        );
                        self.text.push_str(&s);
                    }
                    Ty::Bool => {
                        let s = format!("{};call vice_bool_to_string\n{}", self.fg(args[0], 2), self.fg(dst, 1));
                        self.text.push_str(&s);
                    }
                    Ty::String => {
                        let s = format!("{};addq   $0x1,(%rdi)\nmov    %rdi,%rax\n{}", self.fg(args[0], 2), self.fg(dst, 1));
                        self.text.push_str(&s);
                    }
                    _ => {}
                }
            }
            "get" => {
                let t = slot_ty(0);
                let opt_ops = format!("vops_t{dst_tid}");
                match t {
                    Ty::Vec(_) => {
                        let s = format!(
                            "{};{};leaq {opt_ops}(%rip), %rdx;call vice_vec_get\n",
                            self.fg(args[0], 2),
                            self.fg(args[1], 5)
                        );
                        self.text.push_str(&s);
                    }
                    Ty::Map(kty, vty) => {
                        if *kty == Ty::String && !is_owned(&vty) {
                            let slow = self.next_label("mgss_slow");
                            let done = self.next_label("mgss_done");
                            let fast = format!(
                                "{}{}mov %rsi,%rax\nshr $3,%rax\nand $0x1fff,%rax\nshl $5,%rax\nlea vice_mget_cache(%rip),%r8\nadd %rax,%r8\ncmpq %rdi,(%r8);jne {slow}\ncmpq %rsi,8(%r8);jne {slow}\nmov vice_mget_epoch(%rip),%rax\ncmpq %rax,24(%r8);jne {slow}\nmov 16(%r8),%r9\nmovq vice_free_lists+0x18(%rip),%rax\ntest %rax,%rax;je {slow}\nmov (%rax),%rcx\nmovq %rcx,vice_free_lists+0x18(%rip)\nmov %rdi,vice_mlk_map(%rip)\nmov %r9,vice_mlk_idx(%rip)\nmov 0x8(%r9),%r11\nmovq $1,(%rax)\nlea {opt_ops}(%rip),%rdx\nmov %rdx,0x8(%rax)\nmov %r11,0x10(%rax)\n{}{done}:\n",
                                self.slot_load_reg(args[0], "%rdi"),
                                self.slot_load_reg(args[1], "%rsi"),
                                self.fg(dst, 1)
                            );
                            let slow_s = format!(
                                "{slow}:;{};{};leaq {opt_ops}(%rip),%rdx;call vice_map_get_ss\n{}jmp {done}\n",
                                self.fg(args[0], 2),
                                self.fg(args[1], 5),
                                self.fg(dst, 1)
                            );
                            self.text.push_str(&fast);
                            self.stubs.push_str(&slow_s);
                            return;
                        } else {
                            let flagop = if is_owned(&vty) { "xor    %ecx,%ecx;" } else { "mov    $0x1,%ecx;" };
                            let s = format!(
                                "{};{};leaq {opt_ops}(%rip), %rdx;{flagop}call vice_map_get\n",
                                self.fg(args[0], 2),
                                self.fg(args[1], 5)
                            );
                            self.text.push_str(&s);
                        }
                    }
                    _ => {}
                }
                self.store_rax(dst);
            }
            "contains_key" => {
                let s = format!(
                    "{};{};call vice_map_contains_key\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "read_file" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_read_file\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "write_file" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};{};leaq {ops}(%rip), %rdx;call vice_write_file\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "remove_file" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_remove_file\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "assert" => {
                let stub = self.make_error_stub("E0703", "assertion failed", "assertion failed", span);
                let ok = self.next_label("assert_ok");
                let s = format!(
                    "{};test   %rax,%rax;jne {ok};call {stub}\n{ok}:\n",
                    self.fg(args[0], 0)
                );
                self.text.push_str(&s);
                let s2 = format!("xor    %eax,%eax\n{}", self.fg(dst, 1));
                self.text.push_str(&s2);
            }
            "assert_eq" => {
                let stub = self.make_error_stub("E0703", "assertion failed", "assertion failed", span);
                let t = slot_ty(0);
                let eq_id = self.tid(&t);
                let ok = self.next_label("assert_eq_ok");
                let s = format!(
                    "{};{};call vtype_t{eq_id}_eq;test   %rax,%rax;jne {ok};call {stub}\n{ok}:\n",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5)
                );
                self.text.push_str(&s);
                let s2 = format!("xor    %eax,%eax\n{}", self.fg(dst, 1));
                self.text.push_str(&s2);
            }
            "args" => {
                let vty = Ty::Vec(Box::new(Ty::String));
                let eops = self.ops_label(&Ty::String);
                let vops = self.ops_label(&vty);
                let s = format!(
                    "leaq {eops}(%rip), %rdi;leaq {vops}(%rip), %rsi;call vice_args\n{}",
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "get_env" => {
                let ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {ops}(%rip), %rsi;call vice_get_env\n{}",
                    self.fg(args[0], 2),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            "exit" => {
                let s = format!("xor    %eax,%eax\n{}", self.fg(dst, 1));
                self.text.push_str(&s);
                let s2 = format!("{};call exit@PLT\n", self.fg(args[0], 2));
                self.text.push_str(&s2);
            }
            "run_process" => {
                let ops = format!("vops_t{dst_tid}");
                let rrops = self.ops_label(&Ty::Struct("RunResult".into(), Vec::new()));
                let s = format!(
                    "{};{};leaq {ops}(%rip), %rdx;leaq {rrops}(%rip), %rcx;call vice_run_process\n{}",
                    self.fg(args[0], 2),
                    self.fg(args[1], 5),
                    self.fg(dst, 1)
                );
                self.text.push_str(&s);
            }
            _ => {
                let _ = ret_ty;
            }
        }
    }

    fn emit_mut_call(
        &mut self,
        dst: Slot,
        recv_in: Slot,
        recv_out: Slot,
        op: &str,
        args: &[Slot],
        recv_ty: &Ty,
        ret_ty: &Ty,
        span: crate::Span,
        dst_tid: usize,
    ) {
        let mut unit_out = format!("xor    %eax,%eax\n{}", self.fg(dst, 1));
        if ret_ty == &Ty::Unit && self.cur_dead.get(dst.idx()).copied().unwrap_or(false) {
            unit_out.clear();
        }
        let mut unit_tail = "\n".to_string();
        if !unit_out.is_empty() {
            unit_tail = format!(";{unit_out}");
        }
        match (op, recv_ty) {
            ("push", Ty::Vec(elem)) => {
                let eops = {
                    let id = self.tid(elem);
                    format!("vops_t{id}")
                };
                let slow = self.next_label("vp_slow");
                let done = self.next_label("vp_done");
                let arg_rid = self.slot_reg(args[0]);
                let elem_store = if arg_rid >= 0 {
                    format!("mov    {},(%rdx,%rcx,8)\n", Self::phys_reg(arg_rid))
                } else {
                    format!("{};mov    %rax,(%rdx,%rcx,8)\n", self.fg(args[0], 0))
                };
                let ri_loc = self.slot_reg(recv_in);
                let ro_loc = self.slot_reg(recv_out);
                let same_loc = recv_in == recv_out || (ri_loc >= 0 && ri_loc == ro_loc);
                let base = if ri_loc >= 0 { Self::phys_reg(ri_loc) } else { "%rdi" };
                let pre = if ri_loc >= 0 { String::new() } else { format!("{};", self.fg(recv_in, 2)) };
                let fast_store = if same_loc {
                    String::new()
                } else if ri_loc >= 0 {
                    store_reg_slot(self, base, recv_out)
                } else {
                    format!("mov    %rdi,%rax\n{}", self.fg(recv_out, 1))
                };
                let s = format!(
                    "{pre}cmpq   $0x1,({base});jne {slow};mov    0x10({base}),%rcx;cmp    0x18({base}),%rcx;jge {slow};mov    0x20({base}),%rdx;{}inc    %rcx;mov    %rcx,0x10({base})\n{}{done}:{unit_tail}",
                    elem_store, fast_store
                );
                self.text.push_str(&s);
                let slow_s = format!(
                    "{slow}:;{};{};leaq {eops}(%rip), %rdx;call vice_vec_push\n{}jmp {done}\n",
                    self.fg(recv_in, 2),
                    self.fg(args[0], 5),
                    self.fg(recv_out, 1)
                );
                self.stubs.push_str(&slow_s);
            }
            ("pop", Ty::Vec(_)) => {
                let opt_ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};leaq {opt_ops}(%rip), %rsi;call vice_vec_pop\n{}{}",
                    self.fg(recv_in, 2),
                    self.fg(recv_out, 1),
                    self.fg(dst, 7)
                );
                self.text.push_str(&s);
            }
            ("set", Ty::Vec(elem)) => {
                let stub = self.make_error_stub("E0701", "index out of bounds", "index out of bounds", span);
                let eops = {
                    let id = self.tid(elem);
                    format!("vops_t{id}")
                };
                let slow = self.next_label("vs_slow");
                let done = self.next_label("vs_done");
                let ri_loc = self.slot_reg(recv_in);
                let ro_loc = self.slot_reg(recv_out);
                let idx_loc = self.slot_reg(args[0]);
                let base = if ri_loc >= 0 {
                    Self::phys_reg(ri_loc).to_string()
                } else {
                    "%rdi".to_string()
                };
                let pre = if ri_loc >= 0 {
                    String::new()
                } else {
                    format!("{};", self.fg(recv_in, 2))
                };
                let ix = if idx_loc >= 0 {
                    Self::phys_reg(idx_loc).to_string()
                } else {
                    "%rcx".to_string()
                };
                let pre_ix = if idx_loc >= 0 {
                    String::new()
                } else {
                    format!("{};", self.fg(args[0], 3))
                };
                let mut fast = format!(
                    "{pre}cmpq   $1,({base});jne {slow}\n{pre_ix}cmp    0x10({base}),{ix};jae {slow}\nmov    0x20({base}),%r8\n"
                );
                if is_owned(elem) {
                    fast.push_str(&format!("mov    (%r8,{ix},8),%rax\ncmpq   $1,(%rax);je {slow}\nsubq   $1,(%rax)\n"));
                }
                let valrid = self.slot_reg(args[1]);
                let val_store = if valrid >= 0 {
                    format!("movq {}, (%r8,{ix},8)\n", Self::phys_reg(valrid))
                } else {
                    format!("{}mov    %rdx,(%r8,{ix},8)\n", self.fg(args[1], 6))
                };
                let same_loc = recv_in == recv_out || (ri_loc >= 0 && ri_loc == ro_loc) || (ri_loc < 0 && ro_loc < 0 && self.off_vals[recv_in.idx()] == self.off_vals[recv_out.idx()]);
                let fast_out = if same_loc {
                    String::new()
                } else {
                    store_reg_slot(self, &base, recv_out)
                };
                fast.push_str(&format!("{val_store}{fast_out}{unit_out}{done}:\n"));
                self.text.push_str(&fast);
                let slow_s = format!(
                    "{slow}:;{}{};{};leaq {eops}(%rip), %rcx;leaq {stub}(%rip), %r8;call vice_vec_set\n{}{unit_out}jmp {done}\n",
                    self.fg(recv_in, 2),
                    self.fg(args[0], 5),
                    self.fg(args[1], 6),
                    self.fg(recv_out, 1)
                );
                self.stubs.push_str(&slow_s);
            }
            ("clear", Ty::Vec(elem)) => {
                let eops = {
                    let id = self.tid(elem);
                    format!("vops_t{id}")
                };
                let s = format!(
                    "{};leaq {eops}(%rip), %rsi;call vice_vec_clear\n{}{unit_out}",
                    self.fg(recv_in, 2),
                    self.fg(recv_out, 1)
                );
                self.text.push_str(&s);
            }
            ("clear", Ty::Map(_, _)) => {
                let s = format!(
                    "{};call vice_map_clear\n{}{unit_out}",
                    self.fg(recv_in, 2),
                    self.fg(recv_out, 1)
                );
                self.text.push_str(&s);
            }
            ("insert", Ty::Map(key_ty, val_ty)) => {
                let insfn = if !is_owned(val_ty) && **key_ty == Ty::String {
                    "vice_map_insert_ss"
                } else {
                    "vice_map_insert"
                };
                let s = format!(
                    "{};{};{};call {insfn}\n{}{unit_out}",
                    self.fg(recv_in, 2),
                    self.fg(args[0], 5),
                    self.fg(args[1], 6),
                    self.fg(recv_out, 1)
                );
                self.text.push_str(&s);
            }
            ("remove", Ty::Map(_, _)) => {
                let opt_ops = format!("vops_t{dst_tid}");
                let s = format!(
                    "{};{};leaq {opt_ops}(%rip), %rdx;call vice_map_remove\n{}{}",
                    self.fg(recv_in, 2),
                    self.fg(args[0], 5),
                    self.fg(recv_out, 1),
                    self.fg(dst, 7)
                );
                self.text.push_str(&s);
            }
            _ => {}
        }
    }
}

fn store_reg_slot(e: &Emitter, reg: &str, slot: Slot) -> String {
    let rid = e.slot_reg(slot);
    if rid >= 0 {
        format!("movq {reg}, {}\n", Emitter::phys_reg(rid))
    } else {
        format!("movq {reg}, {}(%rsp)\n", e.off(slot))
    }
}

fn is_internal_mg(callee: &str) -> bool {
    callee.starts_with("__mg_raw_") || callee.starts_with("__mg_val_")
}

fn is_cmp_binop(op: BinOp) -> bool {
    matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne)
}

fn is_arith_op(op: BinOp) -> bool {
    matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or)
}

fn reg_const_op_frag(reg: &str, op: BinOp, val: i64) -> String {
    if op == BinOp::Mul {
        return format!("imulq ${val}, {reg}, {reg}\n");
    }
    let mn = match op {
        BinOp::Sub => "subq",
        BinOp::And => "andq",
        BinOp::Or => "orq",
        _ => "addq",
    };
    format!("{mn} ${val}, {reg}\n")
}

fn jcc_for(op: BinOp) -> &'static str {
    match op {
        BinOp::Lt => "jl",
        BinOp::Le => "jle",
        BinOp::Gt => "jg",
        BinOp::Ge => "jge",
        BinOp::Eq => "je",
        _ => "jne",
    }
}

fn inv_jcc_for(op: BinOp) -> &'static str {
    match op {
        BinOp::Lt => "jge",
        BinOp::Le => "jg",
        BinOp::Gt => "jle",
        BinOp::Ge => "jl",
        BinOp::Eq => "jne",
        _ => "je",
    }
}

fn resolve_jmp(target: i64, jump_to: &[i64]) -> i64 {
    let mut t = target;
    let lim = jump_to.len() as i64;
    let mut steps = 0i64;
    while steps < lim {
        if t >= 0 && t < lim && jump_to[t as usize] >= 0 {
            t = jump_to[t as usize];
            steps += 1;
        } else {
            return t;
        }
    }
    t
}

fn trace_block_order(blocks: &[BasicBlock], entry: BlockId, jump_to: &[i64]) -> Vec<BlockId> {
    let n = blocks.len();
    let mut seen = vec![false; n];
    let mut order: Vec<BlockId> = Vec::new();
    let mut pending: Vec<i64> = Vec::new();
    pending.push(entry as i64);
    let lim = n * 2 + 4;
    let mut steps = 0usize;
    while let Some(raw) = pending.pop() {
        if steps >= lim {
            break;
        }
        let b = resolve_jmp(raw, jump_to);
        if b >= 0 && (b as usize) < n {
            let bi = b as usize;
            if !seen[bi] {
                seen[bi] = true;
                order.push(bi);
                steps += 1;
                let mut s1 = -1i64;
                let mut s2 = -1i64;
                match &blocks[bi].terminator {
                    Some(Terminator::Jmp(t)) => {
                        s1 = resolve_jmp(*t as i64, jump_to);
                    }
                    Some(Terminator::Br { then_block, else_block, .. }) => {
                        s1 = resolve_jmp(*then_block as i64, jump_to);
                        s2 = resolve_jmp(*else_block as i64, jump_to);
                    }
                    _ => {}
                }
                if s2 >= 0 {
                    pending.push(s2);
                }
                if s1 >= 0 {
                    pending.push(s1);
                }
            }
        }
    }
    order
}

fn resolve_term(term: &Terminator, jump_to: &[i64]) -> Terminator {
    match term {
        Terminator::Jmp(t) => Terminator::Jmp(resolve_jmp(*t as i64, jump_to) as usize),
        Terminator::Br { cond, then_block, else_block } => Terminator::Br {
            cond: *cond,
            then_block: resolve_jmp(*then_block as i64, jump_to) as usize,
            else_block: resolve_jmp(*else_block as i64, jump_to) as usize,
        },
        _ => term.clone(),
    }
}

fn fits_i32(v: i64) -> bool {
    (-2147483648..=2147483647).contains(&v)
}

fn foldable_imm_op(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or
            | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
    )
}

fn reverse_cmp(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        _ => op,
    }
}

impl<'a> Emitter<'a> {
    fn emit_runtime(&mut self) {
        self.emit_runtime_impl();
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
        let _ = (fmt_i64_dec, fmt_i64_print, fmt_s_print);
        let runtime = format!(
            r#"vice_scalar_dup:;mov    %rdi,%rax
ret

vice_scalar_drop:;ret

vice_dup:;addq   $0x1,(%rdi)
mov    %rdi,%rax
ret

vice_drop:;subq   $0x1,(%rdi);jne .Ldrop_ret
leaq vice_drop_head(%rip), %rax
mov    (%rax),%rcx
mov    %rcx,(%rdi)
mov    %rdi,(%rax)
cmpq   $0, vice_drop_active(%rip)
jne .Ldrop_ret
movq   $1, vice_drop_active(%rip)
.Ldrop_loop:;mov    vice_drop_head(%rip),%rdi
test   %rdi,%rdi
je .Ldrop_done
mov    (%rdi),%rcx
mov    %rcx,vice_drop_head(%rip)
mov    0x8(%rdi),%rax
mov    0x20(%rax),%rax
sub    $0x8,%rsp
call   *%rax
add    $0x8,%rsp
jmp .Ldrop_loop
.Ldrop_done:;movq   $0, vice_drop_active(%rip)
.Ldrop_ret:;ret

vice_is_unique:;cmpq   $0x1,(%rdi)
sete   %al
movzbl %al,%eax
ret

vice_cow:;cmpq   $0x1,(%rdi);je .Lcow_unique;push   %rbp
mov    %rsp,%rbp
sub    $0x10,%rsp
mov    %rdi,-0x8(%rbp)
mov    0x8(%rdi),%rax
mov    0x10(%rax),%rax;call *%rax;mov    -0x8(%rbp),%rcx
subq   $0x1,(%rcx)
leave
ret
.Lcow_unique:;mov    %rdi,%rax
ret

vice_pool_alloc_batch:;movq vice_pool_cur(%rip), %rax
lea (%rax,%rdi,1), %rdx
cmpq vice_pool_end(%rip), %rdx
ja .Lvpb_slow
movq %rdx, vice_pool_cur(%rip)
ret
.Lvpb_slow:;push %rbp
mov %rsp,%rbp
push %rbx
sub $8,%rsp
mov %rdi,%rbx
cmpq $0, vice_pool_cur(%rip)
jne .Lvpb_huge
mov $0x100000,%edi
call malloc@PLT
test %rax,%rax
jne .Lvpb_first_ok
call abort@PLT
.Lvpb_first_ok:;movq %rax,vice_pool_cur(%rip)
lea 0x100000(%rax),%rdx
movq %rdx,vice_pool_end(%rip)
jmp .Lvpb_alloc
.Lvpb_huge:;mov $0x400000,%edi
call vice_vec_big_alloc
movq %rax,vice_pool_cur(%rip)
lea 0x400000(%rax),%rdx
movq %rdx,vice_pool_end(%rip)
.Lvpb_alloc:;movq vice_pool_cur(%rip), %rax
lea (%rax,%rbx,1), %rdx
cmpq vice_pool_end(%rip), %rdx
ja .Lvpb_fail
movq %rdx, vice_pool_cur(%rip)
add $8,%rsp
pop %rbx
pop %rbp
ret
.Lvpb_fail:;call abort@PLT
ud2

vice_obj_new:;add    $0x7,%rdi
and    $0xfffffffffffffff8,%rdi
cmp    $0x100,%rdi;ja .Lobj_big
mov    %rdi,%rcx
shr    $0x3,%rcx
leaq vice_free_lists(%rip), %r8
mov    (%r8,%rcx,8),%rax
test   %rax,%rax;je .Lobj_bump
mov    (%rax),%rdx
mov    %rdx,(%r8,%rcx,8)
movq   $0x1,(%rax)
test   %rsi,%rsi;je .Lobj_fast_ret
mov    %rsi,0x8(%rax)
.Lobj_fast_ret:;ret
.Lobj_bump:;movq vice_pool_cur(%rip), %rax
lea    (%rax,%rdi,1),%rdx
cmpq vice_pool_end(%rip), %rdx
jbe    .Lobj_bump_ok
push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
cmpq   $0, vice_pool_cur(%rip)
je .Lobj_chunk_first
xor    %edi,%edi;mov    $0x400000,%esi;mov    $3,%edx;mov    $0x22,%ecx;mov    $-1,%r8d;xor    %r9d,%r9d;call mmap@PLT
cmp $-1,%rax;jne .Lobj_chunk_huge_ok
call abort@PLT
.Lobj_chunk_huge_ok:;mov    %rax,-0x18(%rbp);mov    %rax,%rdi;mov    $0x400000,%esi;mov    $14,%edx;call madvise@PLT
mov    -0x18(%rbp),%rax;movq %rax, vice_pool_cur(%rip);lea    0x400000(%rax),%rdx;movq %rdx, vice_pool_end(%rip);jmp .Lobj_chunk_done
.Lobj_chunk_first:;mov    $0x100000,%edi;call malloc@PLT
test   %rax,%rax;jne .Lobj_chunk_first_ok
call abort@PLT
.Lobj_chunk_first_ok:;movq %rax, vice_pool_cur(%rip);lea    0x100000(%rax),%rdx;movq %rdx, vice_pool_end(%rip)
.Lobj_chunk_done:;mov    -0x8(%rbp),%rdi
mov    -0x10(%rbp),%rsi
leave
movq   vice_pool_cur(%rip), %rax
lea    (%rax,%rdi,1),%rdx
.Lobj_bump_ok:;movq %rdx, vice_pool_cur(%rip);movq   $0x1,(%rax)
test   %rsi,%rsi;je .Lobj_bump_ret
mov    %rsi,0x8(%rax)
.Lobj_bump_ret:;ret
.Lobj_big:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp);call malloc@PLT
test   %rax,%rax;jne .Lobj_big_ok
call abort@PLT
.Lobj_big_ok:;movq   $0x1,(%rax)
mov    -0x10(%rbp),%rcx
test   %rcx,%rcx;je .Lobj_big_done
mov    %rcx,0x8(%rax)
.Lobj_big_done:;leave
ret


vice_obj_free:;add    $0x7,%rsi
and    $0xfffffffffffffff8,%rsi
cmp    $0x100,%rsi;ja .Lof_big;mov    %rsi,%rcx
shr    $0x3,%rcx;leaq vice_free_lists(%rip), %r8;mov    (%r8,%rcx,8),%rdx
mov    %rdx,(%rdi)
mov    %rdi,(%r8,%rcx,8)
ret
.Lof_big:;jmp free@PLT

vice_str_new:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
add    $0x11,%rsi
mov    %rsi,%rdi;xor    %esi,%esi;call vice_obj_new;mov    %rax,-0x18(%rbp)
mov    -0x10(%rbp),%rcx
mov    %rcx,0x8(%rax)
mov    -0x8(%rbp),%rsi
lea    0x10(%rax),%rdi
mov    -0x10(%rbp),%rdx;call memcpy@PLT;mov    -0x18(%rbp),%rax
mov    -0x10(%rbp),%rcx
movb   $0x0,0x10(%rax,%rcx,1)
leave
ret

vice_str_eq:;mov    0x8(%rdi),%rdx
cmp    0x8(%rsi),%rdx;jne .Lseq_false
cmp    $0x10,%rdx;ja .Lseq_memcmp
lea    0x10(%rdi),%r8
lea    0x10(%rsi),%r9
.Lseq_w:;cmp    $0x4,%rdx
ja     .Lseq_long
je     .Lseq_d4b
cmp    $0x2,%rdx
ja     .Lseq_d3
jb     .Lseq_d01
movzwl (%r8),%eax
cmpw   %ax,(%r9)
jne    .Lseq_false
jmp    .Lseq_true
.Lseq_d01:;test   %rdx,%rdx
je     .Lseq_true
movzbl (%r8),%eax
cmpb   %al,(%r9)
jne    .Lseq_false
jmp    .Lseq_true
.Lseq_d3:;movzwl (%r8),%eax
cmpw   %ax,(%r9)
jne    .Lseq_false
movzbl 2(%r8),%eax
cmpb   %al,2(%r9)
jne    .Lseq_false
jmp    .Lseq_true
.Lseq_d4b:;mov    (%r8),%eax
cmp    (%r9),%eax
jne    .Lseq_false
jmp    .Lseq_true
.Lseq_long:;cmp    $0x8,%rdx
jb     .Lseq_d4
mov    (%r8),%rax
cmp    (%r9),%rax
jne    .Lseq_false
add    $0x8,%r8
add    $0x8,%r9
sub    $0x8,%rdx
jmp    .Lseq_w
.Lseq_d4:;cmp    $0x4,%rdx
jb     .Lseq_b
mov    (%r8),%eax
cmp    (%r9),%eax
jne    .Lseq_false
add    $0x4,%r8
add    $0x4,%r9
sub    $0x4,%rdx
.Lseq_b:;test   %rdx,%rdx
je     .Lseq_true
.Lseq_bl:;movzbl (%r8),%eax
cmpb   %al,(%r9)
jne    .Lseq_false
inc    %r8
inc    %r9
dec    %rdx
jne    .Lseq_bl
.Lseq_true:;mov    $0x1,%eax
ret
.Lseq_false:;xor    %eax,%eax
ret
.Lseq_memcmp:;push   %rbp
mov    %rsp,%rbp
add    $0x10,%rdi
add    $0x10,%rsi;call memcmp@PLT;test   %eax,%eax
sete   %al
movzbl %al,%eax
leave
ret

vice_str_cmp:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    0x8(%rdi),%rax
mov    %rax,-0x18(%rbp)
mov    0x8(%rsi),%rax
mov    %rax,-0x20(%rbp)
mov    -0x18(%rbp),%rdx
cmp    -0x20(%rbp),%rdx;jle .Lscmp_min_ok;mov    -0x20(%rbp),%rdx
.Lscmp_min_ok:;mov    -0x8(%rbp),%rdi
add    $0x10,%rdi
mov    -0x10(%rbp),%rsi
add    $0x10,%rsi;call memcmp@PLT;test   %eax,%eax;jne .Lscmp_done;mov    -0x18(%rbp),%rax
cmp    -0x20(%rbp),%rax;jl .Lscmp_less;jg .Lscmp_greater;xor    %eax,%eax
leave
ret
.Lscmp_less:;mov    $0xffffffff,%eax
leave
ret
.Lscmp_greater:;mov    $0x1,%eax
leave
ret
.Lscmp_done:;leave
ret

vice_str_concat:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    0x8(%rdi),%rax
mov    %rax,-0x18(%rbp)
mov    0x8(%rsi),%rax
mov    %rax,-0x20(%rbp)
add    -0x18(%rbp),%rax
mov    %rax,-0x28(%rbp)
add    $0x11,%rax
mov    %rax,%rdi;xor    %esi,%esi;call vice_obj_new;mov    %rax,-0x30(%rbp)
mov    -0x28(%rbp),%rcx
mov    %rcx,0x8(%rax)
lea    0x10(%rax),%rdi
mov    -0x8(%rbp),%rsi
add    $0x10,%rsi
mov    -0x18(%rbp),%rdx;call memcpy@PLT;mov    -0x30(%rbp),%rax
lea    0x10(%rax),%rdi
add    -0x18(%rbp),%rdi
mov    -0x10(%rbp),%rsi
add    $0x10,%rsi
mov    -0x20(%rbp),%rdx;call memcpy@PLT;mov    -0x30(%rbp),%rax
mov    -0x28(%rbp),%rcx
movb   $0x0,0x10(%rax,%rcx,1)
leave
ret

vice_str_clone:;push   %rbp
mov    %rsp,%rbp
sub    $0x10,%rsp
mov    %rdi,-0x8(%rbp)
mov    0x8(%rdi),%rsi
lea    0x10(%rdi),%rdi;call vice_str_new;leave
ret

vice_print_str:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
cmpq   $0x0,-0x10(%rbp);je .Lpstr_out;movq stderr@GOTPCREL(%rip), %rax;mov    (%rax),%rax;jmp .Lpstr_have
.Lpstr_out:;movq stdout@GOTPCREL(%rip), %rax;mov    (%rax),%rax
.Lpstr_have:;mov    %rax,-0x18(%rbp)
mov    -0x8(%rbp),%rdi
add    $0x10,%rdi
mov    $0x1,%esi
mov    -0x8(%rbp),%rax
mov    0x8(%rax),%rdx
mov    -0x18(%rbp),%rcx;call fwrite@PLT;leaq {nl}(%rip), %rdi;mov    $0x1,%esi
mov    $0x1,%edx
mov    -0x18(%rbp),%rcx;call fwrite@PLT;leave
ret

vice_print_i64:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rsi,-0x10(%rbp)
mov    %rdi,%rax
lea    -0x20(%rbp),%rsi
xor    %r8d,%r8d
test   %rax,%rax
jns    .Lpi_pos
mov    $0x1,%r8d
neg    %rax
.Lpi_pos:;movabs $0xcccccccccccccccd,%r9
.Lpi_loop:;mov    %rax,%r10
mul    %r9
shr    $0x3,%rdx
lea    (%rdx,%rdx,4),%rcx
add    %rcx,%rcx
sub    %rcx,%r10
add    $0x30,%r10
dec    %rsi
mov    %r10b,(%rsi)
mov    %rdx,%rax
test   %rax,%rax
jne    .Lpi_loop
test   %r8d,%r8d
je     .Lpi_nosign
dec    %rsi
movb   $0x2d,(%rsi)
.Lpi_nosign:;movb   $0xa,-0x20(%rbp)
lea    -0x1f(%rbp),%rdx
sub    %rsi,%rdx
cmpq   $0x0,-0x10(%rbp);je .Lpi_out
movq stderr@GOTPCREL(%rip), %rcx
mov    (%rcx),%rcx
jmp    .Lpi_have
.Lpi_out:;movq stdout@GOTPCREL(%rip), %rcx
mov    (%rcx),%rcx
.Lpi_have:;mov    %rsi,%rdi
mov    $0x1,%esi
call   fwrite@PLT
leave
ret

vice_print_f64:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
movq   %xmm0,-0x8(%rbp)
mov    %rdi,-0x10(%rbp)
cmpq   $0x0,-0x10(%rbp);je .Lpf_out;movq stderr@GOTPCREL(%rip), %rax;mov    (%rax),%rax;jmp .Lpf_have
.Lpf_out:;movq stdout@GOTPCREL(%rip), %rax;mov    (%rax),%rax
.Lpf_have:;mov    %rax,%rdi;leaq {fmt_f64_print}(%rip), %rsi;movsd  -0x8(%rbp),%xmm0
mov    $0x1,%eax;call fprintf@PLT;leave
ret

vice_print_bool:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
cmpq   $0x0,-0x8(%rbp);je .Lpb_false
movl   $0x65757274,-0x20(%rbp)
movb   $0xa,-0x1c(%rbp)
lea    -0x20(%rbp),%rdi
mov    $0x5,%edx
jmp    .Lpb_emit
.Lpb_false:;movl   $0x736c6166,-0x20(%rbp)
movb   $0x65,-0x1c(%rbp)
movb   $0xa,-0x1b(%rbp)
lea    -0x20(%rbp),%rdi
mov    $0x6,%edx
.Lpb_emit:;mov    $0x1,%esi
cmpq   $0x0,-0x10(%rbp);je .Lpb_out
movq stderr@GOTPCREL(%rip), %rcx
mov    (%rcx),%rcx
jmp    .Lpb_have
.Lpb_out:;movq stdout@GOTPCREL(%rip), %rcx
mov    (%rcx),%rcx
.Lpb_have:;call   fwrite@PLT
leave
ret

vice_str_byte_at:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    0x8(%rdi),%rcx
cmp    %rcx,%rsi;jae .Lba_fail;mov    -0x8(%rbp),%rax
mov    -0x10(%rbp),%rcx
movzbl 0x10(%rax,%rcx,1),%eax
mov    %rax,-0x20(%rbp)
mov    -0x20(%rbp),%rax
leave
ret
.Lba_fail:;mov    -0x18(%rbp),%rax;call *%rax;ud2

vice_str_slice:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
test   %rsi,%rsi;js .Lsl_fail;cmp    %rsi,%rdx;jl .Lsl_fail;mov    0x8(%rdi),%rcx
cmp    %rcx,%rdx;jg .Lsl_fail;mov    -0x10(%rbp),%rax
cmp    0x8(%rdi),%rax;jge .Lsl_start_ok;mov    -0x8(%rbp),%rcx
movzbl 0x10(%rcx,%rax,1),%ecx;andl $0xC0, %ecx;cmpl $0x80, %ecx;je .Lsl_fail
.Lsl_start_ok:;mov    -0x18(%rbp),%rax
mov    -0x8(%rbp),%rcx
cmp    0x8(%rcx),%rax;jge .Lsl_end_ok;mov    -0x8(%rbp),%rcx
movzbl 0x10(%rcx,%rax,1),%ecx;andl $0xC0, %ecx;cmpl $0x80, %ecx;je .Lsl_fail
.Lsl_end_ok:;mov    -0x8(%rbp),%rdi
add    $0x10,%rdi
add    -0x10(%rbp),%rdi
mov    -0x18(%rbp),%rsi
sub    -0x10(%rbp),%rsi;call vice_str_new;mov    %rax,-0x28(%rbp)
mov    -0x28(%rbp),%rax
leave
ret
.Lsl_fail:;mov    -0x20(%rbp),%rax;call *%rax;ud2

vice_str_to_i64:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    0x8(%rdi),%rax
mov    %rax,-0x20(%rbp)
test   %rax,%rax;je .Lti64_none;lea    0x10(%rdi),%rax
mov    %rax,-0x18(%rbp)
movzbl (%rax),%edx
cmp    $0x2d,%edx;je .Lti64_first_ok;cmp    $0x2b,%edx;je .Lti64_first_ok;cmp    $0x30,%edx;jl .Lti64_none;cmp    $0x39,%edx;jg .Lti64_none
.Lti64_first_ok:;call __errno_location@PLT;movl   $0x0,(%rax)
movq   $0x0,-0x28(%rbp)
mov    -0x18(%rbp),%rdi
lea    -0x28(%rbp),%rsi
mov    $0xa,%edx;call strtoll@PLT;mov    %rax,-0x30(%rbp);call __errno_location@PLT;mov    (%rax),%eax
test   %eax,%eax;jne .Lti64_none;mov    -0x18(%rbp),%rax
add    -0x20(%rbp),%rax
cmp    -0x28(%rbp),%rax;jne .Lti64_none;mov    $0x18,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;mov    -0x30(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x38(%rbp);jmp .Lti64_cleanup
.Lti64_none:;mov    -0x10(%rbp),%rax
mov    0x28(%rax),%rax
mov    %rax,-0x38(%rbp)
.Lti64_cleanup:;mov    -0x38(%rbp),%rax
leave
ret

vice_str_to_f64:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    0x8(%rdi),%rax
mov    %rax,-0x20(%rbp)
test   %rax,%rax;je .Ltf64_none;lea    0x10(%rdi),%rax
mov    %rax,-0x18(%rbp)
movzbl (%rax),%edx
cmp    $0x2d,%edx;je .Ltf64_first_ok;cmp    $0x2b,%edx;je .Ltf64_first_ok;cmp    $0x2e,%edx;je .Ltf64_first_ok;cmp    $0x30,%edx;jl .Ltf64_none;cmp    $0x39,%edx;jg .Ltf64_none
.Ltf64_first_ok:;call __errno_location@PLT;movl   $0x0,(%rax)
movq   $0x0,-0x28(%rbp)
mov    -0x18(%rbp),%rdi
lea    -0x28(%rbp),%rsi;call strtod@PLT;movq   %xmm0,-0x30(%rbp);call __errno_location@PLT;mov    (%rax),%eax
test   %eax,%eax;jne .Ltf64_none;mov    -0x18(%rbp),%rax
add    -0x20(%rbp),%rax
cmp    -0x28(%rbp),%rax;jne .Ltf64_none;mov    $0x18,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;mov    -0x30(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x38(%rbp);jmp .Ltf64_cleanup
.Ltf64_none:;mov    -0x10(%rbp),%rax
mov    0x28(%rax),%rax
mov    %rax,-0x38(%rbp)
.Ltf64_cleanup:;mov    -0x38(%rbp),%rax
leave
ret

vice_str_from_byte:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
cmp    $0x0,%rdi;jl .Lfb_fail;cmp    $0xff,%rdi;jg .Lfb_fail;mov    %dil,-0x18(%rbp)
lea    -0x18(%rbp),%rdi
mov    $0x1,%esi;call vice_str_new;leave
ret
.Lfb_fail:;mov    -0x10(%rbp),%rax;call *%rax;ud2

vice_str_join:;push   %rbx
push   %rbp
push   %r12
push   %r13
push   %r14
push   %r15
sub    $0x8,%rsp
mov    %rdi,%rbx
mov    %rsi,%r12
mov    0x10(%rdi),%r13
xor    %r14d,%r14d
cmpq   $0x0,%r13
jle .Ljoin_total_done
mov    0x8(%r12),%rax
lea    -0x1(%r13),%rcx
imul   %rcx,%rax
mov    %rax,%r14
.Ljoin_total_done:;xor    %ebp,%ebp
.Ljoin_sum:;cmp    %r13,%rbp
jge .Ljoin_alloc
mov    0x20(%rbx),%rax
mov    (%rax,%rbp,8),%rax
add    0x8(%rax),%r14
inc    %rbp
jmp .Ljoin_sum
.Ljoin_alloc:;mov %r14,0(%rsp)
mov    %r14,%rdi
add    $0x18,%rdi
xor    %esi,%esi
call vice_obj_new
mov    %rax,%r15
mov    %r14,0x8(%r15)
xor    %r14d,%r14d
xor    %ebp,%ebp
mov    0x8(%r12),%rax
cmp    $0x1,%rax
jne .Ljoin_copy
movzbl 0x10(%r12),%r12d
mov    0x20(%rbx),%r8
lea    0x10(%r15),%r9
test   %r13,%r13
jle .Ljoin_finish
mov    (%r8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_loop
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
inc    %rbp
.Ljoin_s1_q0:;lea    3(%rbp),%rcx
cmp    %r13,%rcx
jge .Ljoin_s1_pair
mov    (%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_loop
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
mov    8(%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_q1
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
mov    16(%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_q2
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
mov    24(%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_q3
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
add    $4,%rbp
jmp .Ljoin_s1_q0
.Ljoin_s1_q3:;add    $3,%rbp
jmp .Ljoin_s1_loop
.Ljoin_s1_q2:;add    $2,%rbp
jmp .Ljoin_s1_loop
.Ljoin_s1_q1:;inc    %rbp
jmp .Ljoin_s1_loop
.Ljoin_s1_pair:;lea    1(%rbp),%rcx
cmp    %r13,%rcx
jge .Ljoin_s1_loop
mov    (%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_loop
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
mov    8(%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_bmulti
mov    %r12b,(%r9)
inc    %r9
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
add    $2,%rbp
jmp .Ljoin_s1_pair
.Ljoin_s1_bmulti:;inc    %rbp
.Ljoin_s1_loop:;cmp    %r13,%rbp
jge .Ljoin_finish
test   %rbp,%rbp
je .Ljoin_s1_elem
mov    %r12b,(%r9)
inc    %r9
.Ljoin_s1_elem:;mov    (%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
cmp    $0x8,%rdx
ja .Ljoin_s1_multi
mov    0x10(%rax),%rax
mov    %rax,(%r9)
add    %rdx,%r9
inc    %rbp
jmp .Ljoin_s1_loop
.Ljoin_s1_multi:;lea    0x10(%rax),%rsi
mov    %r9,%rdi
call memcpy@PLT
mov    %rax,%r9
mov    0x20(%rbx),%r8
mov    (%r8,%rbp,8),%rax
mov    0x8(%rax),%rdx
add    %rdx,%r9
inc    %rbp
jmp .Ljoin_s1_loop
.Ljoin_copy:;cmp    %r13,%rbp
jge .Ljoin_finish
test   %rbp,%rbp
je .Ljoin_copy_elem
mov    0x8(%r12),%rdx
test   %rdx,%rdx
je .Ljoin_copy_elem
lea    0x10(%r15),%rdi
add    %r14,%rdi
cmp    $0x1,%rdx
jne .Ljoin_sep_multi
movzbl 0x10(%r12),%eax
mov    %al,(%rdi)
inc    %r14
jmp .Ljoin_copy_elem
.Ljoin_sep_multi:;lea    0x10(%r12),%rsi
call memcpy@PLT
mov    0x8(%r12),%rax
add    %rax,%r14
.Ljoin_copy_elem:;mov    0x20(%rbx),%rax
mov    (%rax,%rbp,8),%rax
mov    0x8(%rax),%rdx
lea    0x10(%r15),%rdi
add    %r14,%rdi
lea    0x10(%rax),%rsi
cmp    $0x8,%rdx
ja .Ljoin_elem_multi
test   %rdx,%rdx
je .Ljoin_elem_done
mov    0(%rsp),%rcx
sub    %r14,%rcx
cmp    $0x7,%rcx
jl .Ljoin_elem_small
mov    (%rsi),%rax
mov    %rax,(%rdi)
jmp .Ljoin_elem_done
.Ljoin_elem_small:;mov %rdx,%rcx
.Ljoin_elem_bytes:;movzbl (%rsi),%eax
mov    %al,(%rdi)
inc    %rsi
inc    %rdi
dec    %rcx
jne .Ljoin_elem_bytes
.Ljoin_elem_done:;add %rdx,%r14
jmp .Ljoin_copy_next
.Ljoin_elem_multi:;call memcpy@PLT
mov    0x20(%rbx),%rax
mov    (%rax,%rbp,8),%rax
mov    0x8(%rax),%rdx
add    %rdx,%r14
.Ljoin_copy_next:;inc %rbp
jmp .Ljoin_copy
.Ljoin_finish:;mov    0x8(%r15),%rcx
movb   $0x0,0x10(%r15,%rcx,1)
mov    %r15,%rax
add    $0x8,%rsp
pop    %r15
pop    %r14
pop    %r13
pop    %r12
pop    %rbp
pop    %rbx
ret


vice_i64_to_string:;cmp    $255,%rdi
jbe .Li64ts_small
cmp    $100000000,%rdi
jae .Li64ts_slow
cmp $1000,%rdi
jb .Li64tf_generic
cmp $1000000,%rdi
jae .Li64tf_generic
mov %rdi,%rax
imulq $0x68db8bad,%rax,%rdx
shr $44,%rdx
imulq $10000,%rdx,%rsi
sub %rsi,%rax
mov %rdx,%r9
imulq $0x51eb851f,%rax,%rdx
shr $37,%rdx
imulq $100,%rdx,%rsi
sub %rsi,%rax
lea vice_digits2(%rip),%r8
test %r9,%r9
je .Li64tf_four
cmp $10,%r9
jb .Li64tf_five
movzwl (%r8,%r9,2),%r11d
movzwl (%r8,%rdx,2),%esi
shl $16,%rsi
or %rsi,%r11
movzwl (%r8,%rax,2),%esi
shl $32,%rsi
or %rsi,%r11
mov $6,%r10d
jmp .Li64tf_alloc_fixed
.Li64tf_five:;add $0x30,%r9d
mov %r9d,%r11d
movzwl (%r8,%rdx,2),%esi
shl $8,%rsi
or %rsi,%r11
movzwl (%r8,%rax,2),%esi
shl $24,%rsi
or %rsi,%r11
mov $5,%r10d
jmp .Li64tf_alloc_fixed
.Li64tf_four:;movzwl (%r8,%rdx,2),%r11d
movzwl (%r8,%rax,2),%esi
shl $16,%rsi
or %rsi,%r11
mov $4,%r10d
jmp .Li64tf_alloc_fixed
.Li64tf_generic:;mov %rdi,%rax
xor %r10d,%r10d
xor %r11d,%r11d
lea vice_digits2(%rip),%r8
.Li64tf_pair:;cmp $0x64,%rax
jb .Li64tf_last
imulq $0x51eb851f,%rax,%rdx
shr $37,%rdx
imulq $0x64,%rdx,%rsi
sub %rsi,%rax
movzwl (%r8,%rax,2),%esi
shl $16,%r11
or %rsi,%r11
add $2,%r10
mov %rdx,%rax
jmp .Li64tf_pair
.Li64tf_last:;cmp $0xa,%rax
jb .Li64tf_one
movzwl (%r8,%rax,2),%esi
shl $16,%r11
or %rsi,%r11
add $2,%r10
jmp .Li64tf_alloc
.Li64tf_one:;add $0x30,%eax
shl $8,%r11
or %rax,%r11
inc %r10
.Li64tf_alloc:;mov %r10,%rdx
add $0x18,%rdx
and $-8,%rdx
mov %rdx,%rcx
shr $3,%rcx
lea vice_free_lists(%rip),%r8
mov (%r8,%rcx,8),%rax
test %rax,%rax
je .Li64tf_bump
mov (%rax),%r9
mov %r9,(%r8,%rcx,8)
jmp .Li64tf_hdr
.Li64tf_bump:;mov vice_pool_cur(%rip),%rax
lea (%rax,%rdx),%r9
cmp vice_pool_end(%rip),%r9
ja .Li64ts_slow
mov %r9,vice_pool_cur(%rip)
.Li64tf_hdr:;movq $1,(%rax)
mov %r10,0x8(%rax)
mov %r11,0x10(%rax)
movb $0,0x10(%rax,%r10,1)
ret
.Li64tf_alloc_fixed:;mov vice_free_lists+0x18(%rip),%rax
test %rax,%rax
je .Li64tf_ffbump
mov (%rax),%r9
mov %r9,vice_free_lists+0x18(%rip)
jmp .Li64tf_fhdr
.Li64tf_ffbump:;mov vice_pool_cur(%rip),%rax
lea 24(%rax),%r9
cmp vice_pool_end(%rip),%r9
ja .Li64ts_slow
mov %r9,vice_pool_cur(%rip)
.Li64tf_fhdr:;movq $1,(%rax)
mov %r10,0x8(%rax)
mov %r11,0x10(%rax)
ret
.Li64ts_slow:;sub    $0x38,%rsp
mov    %rdi,%rax
lea    0x20(%rsp),%rsi
xor    %r8d,%r8d
test   %rax,%rax
jns    .Li64ts_pos
mov    $1,%r8d
neg    %rax
.Li64ts_pos:;movabs $0xa3d70a3d70a3d70b,%r9
leaq vice_digits2(%rip),%r11
.Li64ts_pair:;cmp    $0x64,%rax
jb     .Li64ts_last
mov    %rax,%r10
mul    %r9
shr    $6,%rdx
imulq  $0x64,%rdx,%rcx
sub    %rcx,%r10
movzwl (%r11,%r10,2),%ecx
sub    $2,%rsi
mov    %cx,(%rsi)
mov    %rdx,%rax
jmp    .Li64ts_pair
.Li64ts_last:;cmp    $0xa,%rax
jb     .Li64ts_one
movzwl (%r11,%rax,2),%ecx
sub    $2,%rsi
mov    %cx,(%rsi)
jmp    .Li64ts_sign
.Li64ts_one:;add    $0x30,%eax
dec    %rsi
mov    %al,(%rsi)
.Li64ts_sign:;test   %r8d,%r8d
je     .Li64ts_nosign
dec    %rsi
movb   $0x2d,(%rsi)
.Li64ts_nosign:;lea    0x20(%rsp),%rdx
sub    %rsi,%rdx
mov    %rdx,%r10
mov    %rdx,%rdi
add    $0x18,%rdi
and    $-8,%rdi
mov    %rdi,%rcx
shr    $3,%rcx
lea    vice_free_lists(%rip),%r8
mov    (%r8,%rcx,8),%rax
test   %rax,%rax
je .Li64ts_alloc_bump
mov    (%rax),%r9
mov    %r9,(%r8,%rcx,8)
movq   $1,(%rax)
jmp .Li64ts_alloc_done
.Li64ts_alloc_bump:;mov vice_pool_cur(%rip),%rax
lea    (%rax,%rdi),%r9
cmp vice_pool_end(%rip),%r9
ja .Li64ts_alloc_slow
mov    %r9,vice_pool_cur(%rip)
movq   $1,(%rax)
jmp .Li64ts_alloc_done
.Li64ts_alloc_slow:;push   %rsi
push   %r10
xor    %esi,%esi
call   vice_obj_new
pop    %r10
pop    %rsi
.Li64ts_alloc_done:;mov    %r10,0x8(%rax)
lea    0x10(%rax),%rdi
cmp    $0x8,%r10
ja .Li64ts_long
mov    (%rsi),%rdx
mov    %rdx,(%rdi)
add    %r10,%rdi
jmp .Li64ts_nul
.Li64ts_long:;mov    %r10,%rcx
.Li64ts_lcopy:;movzbl (%rsi),%edx
mov    %dl,(%rdi)
inc    %rsi
inc    %rdi
dec    %rcx
jne .Li64ts_lcopy
.Li64ts_nul:;movb   $0,(%rdi)
add    $0x38,%rsp
ret
.Li64ts_small:;lea vice_small_str_table(%rip),%rax
mov    (%rax,%rdi,8),%rax
ret


vice_f64_to_string:;push   %rbp
mov    %rsp,%rbp
sub    $0x50,%rsp
movq   %xmm0,-0x8(%rbp)
lea    -0x50(%rbp),%rdi
mov    $0x40,%esi;leaq {fmt_f64_dec}(%rip), %rdx;movsd  -0x8(%rbp),%xmm0
mov    $0x1,%eax;call snprintf@PLT;mov    %eax,-0x10(%rbp)
lea    -0x50(%rbp),%rdi
mov    -0x10(%rbp),%esi;call vice_str_new;leave
ret

vice_bool_to_string:;push   %rbp
mov    %rsp,%rbp
sub    $0x10,%rsp
test   %rdi,%rdi;je .Lbts_false;leaq {true_str}(%rip), %rdi;mov    $0x4,%esi;call vice_str_new;leave
ret
.Lbts_false:;leaq {false_str}(%rip), %rdi;mov    $0x5,%esi;call vice_str_new;leave
ret

vice_vec_big_map:
push   %rbp
mov    %rsp,%rbp
push   %rbx
push   %r12
push   %r13
push   %r14
mov    %rdi,%rbx
mov    %rsi,%r12
xor    %edi,%edi
lea    0x200000(%rbx),%rsi
mov    %r12,%rdx
mov    $0x22,%ecx
mov    $-1,%r8d
xor    %r9d,%r9d
call   mmap@PLT
cmp    $-1,%rax
je     .Lvbm_fail
mov    %rax,%r13
lea    0x1fffff(%rax),%r14
and    $-0x200000,%r14
cmp    %r13,%r14
je     .Lvbm_nopre
mov    %r13,%rdi
mov    %r14,%rsi
sub    %r13,%rsi
call   munmap@PLT
.Lvbm_nopre:
mov    %r14,%rdi
add    %rbx,%rdi
mov    %r13,%rsi
add    $0x200000,%rsi
sub    %r14,%rsi
call   munmap@PLT
mov    %r14,%rax
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
pop    %rbp
ret
.Lvbm_fail:;call abort@PLT
ud2
vice_vec_big_alloc:
push   %rbp
push   %rbx
push   %r12
mov    %rdi,%r12
mov    $3,%esi
call   vice_vec_big_map
mov    %rax,%rbx
mov    %rbx,%rdi
mov    %r12,%rsi
mov    $14,%edx
call   madvise@PLT
mov    %rbx,%rax
pop    %r12
pop    %rbx
pop    %rbp
ret
vice_vec_big_move:
push   %rbp
push   %rbx
push   %r12
push   %r13
push   %r14
mov    %rdi,%rbx
mov    %rsi,%r12
mov    %rdx,%r13
mov    %r13,%rdi
xor    %esi,%esi
call   vice_vec_big_map
mov    %rax,%r14
mov    %r14,%rdi
mov    %r13,%rsi
call   munmap@PLT
mov    %rbx,%rdi
mov    %r12,%rsi
mov    %r13,%rdx
mov    $3,%ecx
mov    %r14,%r8
call   mremap@PLT
cmp    $-1,%rax
je     .Lvbmv_fail
mov    %rax,%r14
mov    %r14,%rdi
mov    %r13,%rsi
mov    $14,%edx
call   madvise@PLT
mov    %r14,%rax
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
pop    %rbp
ret
.Lvbmv_fail:;call abort@PLT
ud2
vice_vec_release_data:
test   $0x1fffff,%rsi
jne    .Lvrd_free
cmp    $0x200000,%rsi
jb     .Lvrd_free
jmp    munmap@PLT
.Lvrd_free:;jmp free@PLT
vice_vec_grow_data:
push   %rbp
push   %rbx
push   %r12
push   %r13
push   %r14
push   %r15
sub    $8,%rsp
mov    %rdi,%rbx
mov    %rsi,%r12
mov    %rdx,%r13
mov    %rcx,%r14
test   $0x1fffff,%r13
jne    .Lvgd_realloc
cmp    $0x200000,%r13
jb     .Lvgd_realloc
test   $0x1fffff,%r12
jne    .Lvgd_copy
cmp    $0x200000,%r12
jb     .Lvgd_copy
mov    %rbx,%rdi
mov    %r12,%rsi
mov    %r13,%rdx
call   vice_vec_big_move
jmp    .Lvgd_done
.Lvgd_copy:
mov    %r13,%rdi
call   vice_vec_big_alloc
mov    %rax,%r15
mov    %r15,%rdi
mov    %rbx,%rsi
mov    %r14,%rdx
call   memcpy@PLT
mov    %rbx,%rdi
mov    %r12,%rsi
call   vice_vec_release_data
mov    %r15,%rax
jmp    .Lvgd_done
.Lvgd_realloc:
mov    %rbx,%rdi
mov    %r13,%rsi
call   realloc@PLT
.Lvgd_done:;add    $8,%rsp
pop    %r15
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
pop    %rbp
ret
vice_vec_new:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
cmpq   $0x0,-0x8(%rbp);jge .Lvn_cap_ok;movq   $0x0,-0x8(%rbp)
.Lvn_cap_ok:;cmpq   $0x10000,-0x8(%rbp);jl .Lvn_no_round
cmpq   $0x40000,-0x8(%rbp);jge .Lvn_no_round
movq   $0x40000,-0x8(%rbp)
.Lvn_no_round:;mov    $0x30,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;mov    %rax,-0x20(%rbp)
movq   $0x0,0x10(%rax)
mov    -0x8(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    -0x10(%rbp),%rcx
mov    %rcx,0x28(%rax)
movq   $0x0,0x20(%rax)
cmpq   $0x0,-0x8(%rbp);jle .Lvn_done;mov    -0x8(%rbp),%rdi
shl    $0x3,%rdi
mov    %rdi,%rsi
test   $0x1fffff,%rsi
jne .Lvn_alloc_malloc
cmp    $0x200000,%rsi
jb .Lvn_alloc_malloc
call vice_vec_big_alloc
jmp .Lvn_alloc_done
.Lvn_alloc_malloc:;call malloc@PLT
.Lvn_alloc_done:;mov    -0x20(%rbp),%rcx
mov    %rax,0x20(%rcx)
.Lvn_done:;mov    -0x20(%rbp),%rax
leave
ret

vice_vec_with_capacity:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
cmpq   $0x0,-0x8(%rbp);jge .Lvwc_ok;mov    -0x20(%rbp),%rax;call *%rax;ud2
.Lvwc_ok:;mov    -0x8(%rbp),%rdi
mov    -0x10(%rbp),%rsi
mov    -0x18(%rbp),%rdx;call vice_vec_new;leave
ret

vice_vec_push4:;cmpq $1,(%rdi);jne .vpush4_slow;mov 0x10(%rdi),%rax;lea 4(%rax),%r10;cmp 0x18(%rdi),%r10;jg .vpush4_slow;mov 0x20(%rdi),%r11;mov %rsi,(%r11,%rax,8);mov %rdx,8(%r11,%rax,8);mov %rcx,16(%r11,%rax,8);mov %r8,24(%r11,%rax,8);mov %r10,0x10(%rdi);mov %rdi,%rax;ret
.vpush4_slow:;push %rbp;mov %rsp,%rbp;push %rbx;push %r12;push %r13;push %r14;push %r15;push %r9;mov %rdi,%rbx;mov %rsi,%r12;mov %rdx,%r13;mov %rcx,%r14;mov %r8,%r15;mov %rbx,%rdi;mov %r12,%rsi;mov -0x30(%rbp),%rdx;call vice_vec_push;mov %rax,%rbx;mov %rbx,%rdi;mov %r13,%rsi;mov -0x30(%rbp),%rdx;call vice_vec_push;mov %rax,%rbx;mov %rbx,%rdi;mov %r14,%rsi;mov -0x30(%rbp),%rdx;call vice_vec_push;mov %rax,%rbx;mov %rbx,%rdi;mov %r15,%rsi;mov -0x30(%rbp),%rdx;call vice_vec_push;mov %rax,%rbx;pop %r9;pop %r15;pop %r14;pop %r13;pop %r12;pop %rbx;pop %rbp;ret
vice_vec_push8:;push %rbx;mov %r9,%rbx;call vice_vec_push4;mov %rax,%rdi;mov 16(%rsp),%rsi;mov 24(%rsp),%rdx;mov 32(%rsp),%rcx;mov 40(%rsp),%r8;mov %rbx,%r9;call vice_vec_push4;pop %rbx;ret
vice_vec_push:;cmpq   $0x1,(%rdi);jne .Lvp_slow;mov    0x10(%rdi),%rcx;cmp    0x18(%rdi),%rcx;jge .Lvp_slow;mov    0x20(%rdi),%rdx;mov    %rsi,(%rdx,%rcx,8);inc    %rcx;mov    %rcx,0x10(%rdi);mov    %rdi,%rax;ret
.Lvp_slow:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp);call vice_cow;mov    %rax,-0x8(%rbp)
mov    0x10(%rax),%rcx
cmp    0x18(%rax),%rcx;jl .Lvp_store;mov    0x18(%rax),%rcx
test   %rcx,%rcx;jne .Lvp_double;mov    $0x4,%rcx;jmp .Lvp_have
.Lvp_double:;shl    $1,%rcx
cmpq   $0x20000,%rcx;jne .Lvp_have
mov    $0x40000,%rcx
.Lvp_have:;mov    %rcx,-0x20(%rbp)
mov    -0x8(%rbp),%rax
mov    0x20(%rax),%rdi
mov    0x18(%rax),%rsi
shl    $3,%rsi
mov    -0x20(%rbp),%rdx
shl    $3,%rdx
mov    0x10(%rax),%rcx
shl    $3,%rcx
call   vice_vec_grow_data
mov    -0x8(%rbp),%rcx
mov    %rax,0x20(%rcx)
mov    -0x20(%rbp),%rdx
mov    %rdx,0x18(%rcx)
.Lvp_store:;mov    -0x8(%rbp),%rax
mov    0x10(%rax),%rcx
mov    0x20(%rax),%rdx
mov    -0x10(%rbp),%r8
mov    %r8,(%rdx,%rcx,8)
inc    %rcx
mov    %rcx,0x10(%rax)
leave
ret

vice_vec_pop:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp);call vice_cow;mov    %rax,-0x8(%rbp)
mov    0x10(%rax),%rcx
test   %rcx,%rcx;je .Lvpop_empty;dec    %rcx
mov    %rcx,0x10(%rax)
mov    0x20(%rax),%rdx
mov    (%rdx,%rcx,8),%r8
mov    %r8,-0x18(%rbp)
mov    $0x18,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;mov    -0x18(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x20(%rbp);jmp .Lvpop_done
.Lvpop_empty:;mov    -0x10(%rbp),%rax
mov    0x28(%rax),%rax
mov    %rax,-0x20(%rbp)
.Lvpop_done:;mov    -0x8(%rbp),%rax
mov    -0x20(%rbp),%rdx
leave
ret

vice_vec_get:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    0x10(%rdi),%rcx
cmp    %rcx,%rsi;jae .Lvg_none;mov    0x20(%rdi),%rdx
mov    (%rdx,%rsi,8),%rcx
mov    %rcx,-0x20(%rbp)
mov    0x28(%rdi),%r9
mov    (%r9),%r9
mov    -0x20(%rbp),%rdi;call *%r9;mov    %rax,-0x20(%rbp)
mov    $0x18,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;mov    -0x20(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x28(%rbp);jmp .Lvg_drop
.Lvg_none:;mov    -0x18(%rbp),%rax
mov    0x28(%rax),%rax
mov    %rax,-0x28(%rbp)
.Lvg_drop:;mov    -0x28(%rbp),%rax
leave
ret

vice_vec_set:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
mov    %r8,-0x28(%rbp)
cmpq   $0x1,(%rdi);je .Lvs_unique;call vice_cow;jmp .Lvs_cow_done
.Lvs_unique:;mov    %rdi,%rax
.Lvs_cow_done:;mov    %rax,-0x8(%rbp)
mov    -0x10(%rbp),%rcx
cmp    0x10(%rax),%rcx;jae .Lvs_fail;mov    0x20(%rax),%rdx
mov    (%rdx,%rcx,8),%rdi
mov    %rdi,-0x30(%rbp)
mov    -0x20(%rbp),%rax
mov    0x8(%rax),%rax
test   %rax,%rax;je .Lvs_nodrop;mov    -0x30(%rbp),%rdi;call *%rax
.Lvs_nodrop:;mov    -0x8(%rbp),%rax
mov    0x20(%rax),%rdx
mov    -0x10(%rbp),%rcx
mov    -0x18(%rbp),%r8
mov    %r8,(%rdx,%rcx,8)
mov    -0x8(%rbp),%rax
leave
ret
.Lvs_fail:;mov    -0x28(%rbp),%rax;call *%rax;ud2

vice_array_set:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
mov    %r8,-0x28(%rbp)
cmpq   $0x1,(%rdi);je .Las_unique;call vice_cow;jmp .Las_cow_done
.Las_unique:;mov    %rdi,%rax
.Las_cow_done:;mov    %rax,-0x8(%rbp)
mov    -0x10(%rbp),%rcx
cmp    0x10(%rax),%rcx;jae .Las_fail;mov    0x18(%rax,%rcx,8),%rdi
mov    %rdi,-0x30(%rbp)
mov    -0x20(%rbp),%rax
mov    0x8(%rax),%rax
test   %rax,%rax;je .Las_nodrop;mov    -0x30(%rbp),%rdi;call *%rax
.Las_nodrop:;mov    -0x8(%rbp),%rax
mov    -0x10(%rbp),%rcx
mov    -0x18(%rbp),%r8
mov    %r8,0x18(%rax,%rcx,8)
mov    -0x8(%rbp),%rax
leave
ret
.Las_fail:;mov    -0x28(%rbp),%rax;call *%rax;ud2

vice_vec_clear:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
cmpq   $0x1,(%rdi);je .Lvc_unique;call vice_cow;jmp .Lvc_cow_done
.Lvc_unique:;mov    %rdi,%rax
.Lvc_cow_done:;mov    %rax,-0x8(%rbp)
mov    0x10(%rax),%rcx
mov    %rcx,-0x20(%rbp)
movq   $0x0,-0x18(%rbp)
.Lvc_loop:;mov    -0x18(%rbp),%rax
cmp    -0x20(%rbp),%rax;jge .Lvc_done;mov    -0x8(%rbp),%rcx
mov    0x20(%rcx),%rdx
mov    (%rdx,%rax,8),%rdi
mov    -0x10(%rbp),%r9
mov    0x8(%r9),%r9
test   %r9,%r9;je .Lvc_nodrop;call *%r9
.Lvc_nodrop:;incq   -0x18(%rbp);jmp .Lvc_loop
.Lvc_done:;mov    -0x8(%rbp),%rax
movq   $0x0,0x10(%rax)
leave
ret

vice_hash_i64:;mov    %rdi,%rax
mov    %rax,%rcx
shr    $0x1e,%rcx
xor    %rcx,%rax
movabs $0xbf58476d1ce4e5b9,%rcx
imul   %rcx,%rax
mov    %rax,%rcx
shr    $0x1b,%rcx
xor    %rcx,%rax
movabs $0x94d049bb133111eb,%rcx
imul   %rcx,%rax
mov    %rax,%rcx
shr    $0x1f,%rcx
xor    %rcx,%rax
ret

vice_hash_str:;mov    0x8(%rdi),%rdx
lea    0x10(%rdi),%rsi
movabs $0xcbf29ce484222325,%rax
movabs $0x100000001b3,%rcx
cmp    $0x4,%rdx
jb     .Lvmap_hstr_sl
.Lvmap_hstr_w:;cmp    $0x8,%rdx
jb     .Lvmap_hstr_d4
mov    (%rsi),%r8
xor    %r8,%rax
imul   %rcx,%rax
add    $0x8,%rsi
sub    $0x8,%rdx
jmp    .Lvmap_hstr_w
.Lvmap_hstr_d4:;cmp    $0x4,%rdx
jb     .Lvmap_hstr_b
mov    (%rsi),%r8d
xor    %r8,%rax
imul   %rcx,%rax
add    $0x4,%rsi
sub    $0x4,%rdx
.Lvmap_hstr_b:;test   %rdx,%rdx
je     .Lvmap_hstr_done
.Lvmap_hstr_bl:;movzbl (%rsi),%r8d
inc    %rsi
xor    %r8,%rax
imul   %rcx,%rax
dec    %rdx
jne    .Lvmap_hstr_bl
.Lvmap_hstr_done:;mov %rax,%r8
shr $0x20,%r8
xor %r8,%rax
imul %rcx,%rax
mov %rax,%r8
shr $0x10,%r8
xor %r8,%rax
ret
.Lvmap_hstr_sl:;test %rdx,%rdx
je .Lvmap_hstr_sret
movzbl (%rsi),%r8d
xor %r8,%rax
imul %rcx,%rax
cmp $1,%rdx
je .Lvmap_hstr_sret
movzbl 1(%rsi),%r8d
xor %r8,%rax
imul %rcx,%rax
cmp $2,%rdx
je .Lvmap_hstr_sret
movzbl 2(%rsi),%r8d
xor %r8,%rax
imul %rcx,%rax
.Lvmap_hstr_sret:;ret

vice_map_lookup:
leaq vice_hash_str(%rip), %rax
cmpq %rax, 0x38(%rdi)
jne .Lvmap_ml_generic
mov %rdi, -0x8(%rsp)
mov %rdx, -0x10(%rsp)
mov 0x8(%rsi), %rdx
lea 0x10(%rsi), %rdi
movabs $0xcbf29ce484222325, %rax
movabs $0x100000001b3, %rcx
cmp $0x4, %rdx
jb .Lvmap_ml_fhash_sl
.Lvmap_ml_fhash_w:;cmp $0x8, %rdx
jb .Lvmap_ml_fhash_d4
mov (%rdi), %r8
xor %r8, %rax
imul %rcx, %rax
add $0x8, %rdi
sub $0x8, %rdx
jmp .Lvmap_ml_fhash_w
.Lvmap_ml_fhash_d4:;cmp $0x4, %rdx
jb .Lvmap_ml_fhash_b
mov (%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
add $0x4, %rdi
sub $0x4, %rdx
.Lvmap_ml_fhash_b:;test %rdx, %rdx
je .Lvmap_ml_fhash_done
.Lvmap_ml_fhash_bl:;movzbl (%rdi), %r8d
inc %rdi
xor %r8, %rax
imul %rcx, %rax
dec %rdx
jne .Lvmap_ml_fhash_bl
.Lvmap_ml_fhash_done:;mov %rax,%r8
shr $0x20,%r8
xor %r8,%rax
imul %rcx,%rax
mov %rax,%r8
shr $0x10,%r8
xor %r8,%rax
.Lvmap_ml_fhash_out:
mov -0x10(%rsp), %r8
test %r8, %r8
je .Lvmap_ml_fnoout
mov %rax, (%r8)
.Lvmap_ml_fnoout:;mov -0x8(%rsp), %rdi
mov 0x48(%rdi), %rcx
test %rcx, %rcx
je .Lvmap_ml_fnone
dec %rcx
mov 0x40(%rdi), %r8
and %rcx, %rax
mov %rax, %r10
.Lvmap_ml_fprobe:;movl (%r8,%r10,4), %r11d
test %r11d, %r11d
je .Lvmap_ml_fnone
dec %r11
mov %r11, %rax
shl $0x4, %rax
mov 0x20(%rdi), %r9
add %r9, %rax
mov (%rax), %rax
cmp %rsi, %rax
je .Lvmap_ml_ffound
mov 0x8(%rax), %rdx
cmp 0x8(%rsi), %rdx
jne .Lvmap_ml_fnext
lea 0x10(%rax), %rdi
lea 0x10(%rsi), %rax
.Lvmap_ml_fcmp_w:;cmp $0x4, %rdx
ja .Lvmap_ml_fcmp_long
je .Lvmap_ml_fcmp_d4b
cmp $0x2, %rdx
ja .Lvmap_ml_fcmp_d3
jb .Lvmap_ml_fcmp_d01
movzwl (%rdi), %ecx
cmpw %cx, (%rax)
jne .Lvmap_ml_fnext
jmp .Lvmap_ml_ffound
.Lvmap_ml_fcmp_d01:;test %rdx, %rdx
je .Lvmap_ml_ffound
movzbl (%rdi), %ecx
cmpb %cl, (%rax)
jne .Lvmap_ml_fnext
jmp .Lvmap_ml_ffound
.Lvmap_ml_fcmp_d3:;movzwl (%rdi), %ecx
cmpw %cx, (%rax)
jne .Lvmap_ml_fnext
movzbl 2(%rdi), %ecx
cmpb %cl, 2(%rax)
jne .Lvmap_ml_fnext
jmp .Lvmap_ml_ffound
.Lvmap_ml_fcmp_d4b:;mov (%rdi), %ecx
cmp (%rax), %ecx
jne .Lvmap_ml_fnext
jmp .Lvmap_ml_ffound
.Lvmap_ml_fcmp_long:;cmp $0x8, %rdx
jb .Lvmap_ml_fcmp_d4
mov (%rdi), %rcx
cmp (%rax), %rcx
jne .Lvmap_ml_fnext
add $0x8, %rdi
add $0x8, %rax
sub $0x8, %rdx
jmp .Lvmap_ml_fcmp_w
.Lvmap_ml_fcmp_d4:;cmp $0x4, %rdx
jb .Lvmap_ml_fcmp_b
mov (%rdi), %ecx
cmp (%rax), %ecx
jne .Lvmap_ml_fnext
add $0x4, %rdi
add $0x4, %rax
sub $0x4, %rdx
.Lvmap_ml_fcmp_b:;test %rdx, %rdx
je .Lvmap_ml_ffound
.Lvmap_ml_fcmp_bl:;movzbl (%rdi), %ecx
cmpb %cl, (%rax)
jne .Lvmap_ml_fnext
inc %rdi
inc %rax
dec %rdx
jne .Lvmap_ml_fcmp_bl
jmp .Lvmap_ml_ffound
.Lvmap_ml_fnext:;mov -0x8(%rsp), %rdi
mov 0x48(%rdi), %rcx
dec %rcx
inc %r10
and %rcx, %r10
mov 0x40(%rdi), %r8
jmp .Lvmap_ml_fprobe
.Lvmap_ml_ffound:;mov %r11, %rax
ret
.Lvmap_ml_fnone:;mov $-1, %rax
ret
.Lvmap_ml_fhash_sl:;test %rdx, %rdx
je .Lvmap_ml_fhash_out
movzbl (%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
cmp $1, %rdx
je .Lvmap_ml_fhash_out
movzbl 1(%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
cmp $2, %rdx
je .Lvmap_ml_fhash_out
movzbl 2(%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
jmp .Lvmap_ml_fhash_out
.Lvmap_ml_generic:;push %rbx
push %r12
push %r13
mov %rdi, %rbx
mov %rsi, %r12
mov %rdx, %r13
mov %r12, %rdi
mov 0x38(%rbx), %rax
call *%rax
test %r13, %r13
je .Lvmap_ml_noout
mov %rax, (%r13)
.Lvmap_ml_noout:;mov 0x48(%rbx), %r9
test %r9, %r9
je .Lvmap_ml_none
dec %r9
mov 0x40(%rbx), %r8
and %r9, %rax
mov %rax, %r10
.Lvmap_ml_loop:;movl (%r8,%r10,4), %ecx
test %ecx, %ecx
je .Lvmap_ml_none
dec %rcx
mov %rcx, %r11
shl $0x4, %rcx
add 0x20(%rbx), %rcx
mov (%rcx), %rdi
cmp %r12, %rdi
je .Lvmap_ml_found
push %r10
push %r11
mov 0x28(%rbx), %rax
mov 0x18(%rax), %rax
mov %r12, %rsi
call *%rax
pop %r11
pop %r10
test %rax, %rax
jne .Lvmap_ml_found
mov 0x48(%rbx), %r9
test %r9, %r9
je .Lvmap_ml_none
dec %r9
mov 0x40(%rbx), %r8
inc %r10
and %r9, %r10
jmp .Lvmap_ml_loop
.Lvmap_ml_found:;mov %r11, %rax
jmp .Lvmap_ml_done
.Lvmap_ml_none:;mov $-1, %rax
jmp .Lvmap_ml_done
.Lvmap_ml_done:;pop %r13
pop %r12
pop %rbx
ret
vice_map_new:;push   %rbp
mov    %rsp,%rbp
sub    $0x20,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
incq   vice_mget_epoch(%rip)
mov    $0x50,%edi
mov    -0x18(%rbp),%rsi
call   vice_obj_new
movq   $0x0,0x10(%rax)
movq   $0x0,0x18(%rax)
movq   $0x0,0x20(%rax)
mov    -0x8(%rbp),%rcx
mov    %rcx,0x28(%rax)
mov    -0x10(%rbp),%rcx
mov    %rcx,0x30(%rax)
mov    -0x20(%rbp),%rcx
mov    %rcx,0x38(%rax)
movq   $0x0,0x40(%rax)
movq   $0x0,0x48(%rax)
leave
ret

vice_map_insert_ss:
cmpq $1,(%rdi)
jne .Lvmap_mi_slow
mov vice_mlk_map(%rip),%rax
cmp %rax,%rdi
jne .Lvmap_mi_slow
mov vice_mlk_idx(%rip),%rcx
cmp (%rcx),%rsi
jne .Lvmap_mi_slow
btq $62,(%rsi)
jc .Lvmap_mi_fast_nodrop
mov 0x28(%rdi),%rax
mov 0x8(%rax),%rax
test %rax,%rax
je .Lvmap_mi_fast_nodrop
jmp .Lvmap_mi_fast_drop
vice_map_insert:
cmpq $1,(%rdi)
jne .Lvmap_mi_slow
mov vice_mlk_map(%rip),%rax
cmp %rax,%rdi
jne .Lvmap_mi_slow
mov vice_mlk_idx(%rip),%rcx
cmp (%rcx),%rsi
jne .Lvmap_mi_slow
mov 0x30(%rdi),%rax
mov 0x8(%rax),%rax
test %rax,%rax
jne .Lvmap_mi_slow
mov 0x28(%rdi),%rax
mov 0x8(%rax),%rax
test %rax,%rax
je .Lvmap_mi_fast_nodrop
btq $62,(%rsi)
jc .Lvmap_mi_fast_nodrop
jmp .Lvmap_mi_fast_drop
.Lvmap_mi_fast_nodrop:;mov %rdx,0x8(%rcx)
movq $0,vice_mlk_map(%rip)
mov %rdi,%rax
ret
.Lvmap_mi_fast_drop:
push %rbx
push %r12
push %r13
mov %rdi,%rbx
mov %rdx,%r12
mov %rcx,%r13
mov %rsi,%rdi
call *%rax
mov %r12,0x8(%r13)
movq $0,vice_mlk_map(%rip)
mov %rbx,%rax
pop %r13
pop %r12
pop %rbx
ret
.Lvmap_mi_slow:;push %rbp
mov    %rsp,%rbp
push   %rbx
push   %r12
push   %r13
push   %r14
push   %r15
sub    $0x68,%rsp
mov    %rdi,%rbx
mov    %rsi,%r12
mov    %rdx,%r13
cmpq   $0x1,(%rbx)
je     .Lvmap_mi_cow_ok
mov    %rbx,%rdi
call   vice_cow
mov    %rax,%rbx
.Lvmap_mi_cow_ok:;mov vice_mlk_map(%rip),%rax;cmp %rax,%rbx;jne .Lvmap_mi_do_lookup;mov vice_mlk_idx(%rip),%r14;cmp (%r14),%r12;jne .Lvmap_mi_do_lookup;jmp .Lvmap_mi_got_entry;.Lvmap_mi_do_lookup:;mov %rbx,%rdi;mov %r12,%rsi;lea -0x48(%rbp),%rdx;call vice_map_lookup;cmp $-1,%rax;je .Lvmap_mi_new;mov %rax,%rcx;shl $0x4,%rcx;add 0x20(%rbx),%rcx;mov %rcx,%r14;.Lvmap_mi_got_entry:;mov 0x30(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mi_drop_newkey
mov    0x8(%r14),%rdi
call   *%rax
.Lvmap_mi_drop_newkey:;mov    0x28(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mi_store_val
mov    %r12,%rdi
call   *%rax
.Lvmap_mi_store_val:;mov    %r13,0x8(%r14)
jmp    .Lvmap_mi_done
.Lvmap_mi_new:;mov    0x10(%rbx),%rax
cmp    0x18(%rbx),%rax
jl     .Lvmap_mi_entries_ok
mov    0x18(%rbx),%rcx
test   %rcx,%rcx
jne    .Lvmap_mi_cap_double
mov    $0x4,%rcx
jmp    .Lvmap_mi_cap_have
.Lvmap_mi_cap_double:;shl    $1,%rcx
.Lvmap_mi_cap_have:;mov    %rcx,-0x68(%rbp)
incq   vice_mget_epoch(%rip)
mov    0x20(%rbx),%rdi
mov    %rcx,%rsi
shl    $0x4,%rsi
call   realloc@PLT
mov    %rax,0x20(%rbx)
mov    -0x68(%rbp),%rcx
mov    %rcx,0x18(%rbx)
.Lvmap_mi_entries_ok:;mov    0x10(%rbx),%rax
inc    %rax
shl    $0x2,%rax
mov    0x48(%rbx),%rdx
lea    (%rdx,%rdx,1),%r8
cmp    %rax,%r8
jae    .Lvmap_mi_buckets_ok
mov    %rdx,%rcx
test   %rcx,%rcx
jne    .Lvmap_mi_bcap_double
mov    $0x8,%rcx
jmp    .Lvmap_mi_bcap_have
.Lvmap_mi_bcap_double:;shl    $1,%rcx
.Lvmap_mi_bcap_have:;mov    %rcx,-0x70(%rbp)
mov    %rcx,%rdi
shl    $0x2,%rdi
call   malloc@PLT
mov    %rax,%r14
mov    0x40(%rbx),%rdi
test   %rdi,%rdi
je .Lvmap_mi_nofree_left
call   free@PLT
.Lvmap_mi_nofree_left:
mov    %r14,0x40(%rbx)
mov    -0x70(%rbp),%rdx
mov    %rdx,0x48(%rbx)
mov    %r14,%rdi
xor    %esi,%esi
mov    -0x70(%rbp),%rdx
shl    $0x2,%rdx
call   memset@PLT
movq   $0x0,-0x50(%rbp)
.Lvmap_mi_rehash_loop:;mov    0x10(%rbx),%rax
cmp    -0x50(%rbp),%rax
jle    .Lvmap_mi_buckets_ok
mov    -0x50(%rbp),%rax
shl    $0x4,%rax
add    0x20(%rbx),%rax
mov    (%rax),%rdi
mov    0x38(%rbx),%r9
call   *%r9
mov    -0x70(%rbp),%rdx
dec    %rdx
mov    %rax,%rcx
and    %rdx,%rcx
.Lvmap_mi_rehash_probe:;cmpl   $0,(%r14,%rcx,4)
je     .Lvmap_mi_rehash_put
inc    %rcx
and    %rdx,%rcx
jmp    .Lvmap_mi_rehash_probe
.Lvmap_mi_rehash_put:;mov    -0x50(%rbp),%rax
inc    %rax
movl   %eax,(%r14,%rcx,4)
incq   -0x50(%rbp)
jmp    .Lvmap_mi_rehash_loop
.Lvmap_mi_buckets_ok:;mov    0x10(%rbx),%rax
mov    %rax,%rcx
shl    $0x4,%rcx
add    0x20(%rbx),%rcx
mov    %r12,(%rcx)
mov    %r13,0x8(%rcx)
mov    -0x48(%rbp),%r8
mov    0x48(%rbx),%rdx
dec    %rdx
mov    %r8,%rcx
and    %rdx,%rcx
mov    0x40(%rbx),%r14
.Lvmap_mi_ins_probe:;cmpl   $0,(%r14,%rcx,4)
je     .Lvmap_mi_ins_put
inc    %rcx
and    %rdx,%rcx
jmp    .Lvmap_mi_ins_probe
.Lvmap_mi_ins_put:;mov    0x10(%rbx),%rax
inc    %rax
movl   %eax,(%r14,%rcx,4)
incq   0x10(%rbx)
.Lvmap_mi_done:;movq $0,vice_mlk_map(%rip);mov    %rbx,%rax
add    $0x68,%rsp
pop    %r15
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
leave
ret

vice_map_get_raw:;push %rbp
mov %rsp,%rbp
push %rbx
push %r12
push %r13
sub $8,%rsp
mov %rdi,%rbx
mov %rsi,%r13
mov %rdx,%r12
mov %rbx,%rdi
mov %r13,%rsi
xor %edx,%edx
call vice_map_lookup
cmp $-1,%rax
je .Lmgr_none
mov 0x20(%rbx),%rcx
mov %rax,%rdx
shl $4,%rdx
add %rcx,%rdx
mov 0x8(%rdx),%rcx
mov %rcx,(%r12)
mov %rbx,vice_mlk_map(%rip)
mov %rdx,vice_mlk_idx(%rip)
cmp %r13,(%rdx)
jne .Lmgr_done
mov %r13,%rcx
and $0xfff8,%rcx
lea vice_mget_cache(%rip),%r8
lea (%r8,%rcx,4),%r8
mov %rbx,(%r8)
mov %r13,8(%r8)
mov %rdx,16(%r8)
mov vice_mget_epoch(%rip),%rcx
mov %rcx,24(%r8)
.Lmgr_done:;mov $1,%eax
add $8,%rsp
pop %r13
pop %r12
pop %rbx
pop %rbp
ret
.Lmgr_none:;xor %eax,%eax
add $8,%rsp
pop %r13
pop %r12
pop %rbx
pop %rbp
ret

vice_map_get:
cmpq $0x1, %rcx
jne .Lvmap_mg_slow
leaq vice_hash_str(%rip), %rax
cmpq %rax, 0x38(%rdi)
jne .Lvmap_mg_slow
vice_map_get_ss:;mov %rsi,%rax
and $0xfff8,%rax
lea vice_mget_cache(%rip),%r8
lea (%r8,%rax,4),%r8
cmpq %rdi,(%r8)
jne .Lvmap_mg_cmiss
cmpq %rsi,8(%r8)
jne .Lvmap_mg_cmiss
mov vice_mget_epoch(%rip),%rax
cmpq %rax,24(%r8)
jne .Lvmap_mg_cmiss
mov 16(%r8),%r9
mov %rdi,vice_mlk_map(%rip)
mov %r9,vice_mlk_idx(%rip)
mov 0x8(%r9),%rsi
movq vice_free_lists+0x18(%rip),%rax
test %rax,%rax
je .Lvmap_mg_hbump
mov (%rax),%rcx
movq %rcx,vice_free_lists+0x18(%rip)
movq $0x1,(%rax)
mov %rdx,0x8(%rax)
mov %rsi,0x10(%rax)
ret
.Lvmap_mg_hbump:;mov vice_pool_cur(%rip),%rax
lea 24(%rax),%rcx
cmp vice_pool_end(%rip),%rcx
ja .Lvmap_mg_hslow
mov %rcx,vice_pool_cur(%rip)
movq $0x1,(%rax)
mov %rdx,0x8(%rax)
mov %rsi,0x10(%rax)
ret
.Lvmap_mg_hslow:;push %rsi
push %rdx
sub $8,%rsp
mov $0x18,%edi
mov 0x8(%rsp),%rsi
call vice_obj_new
mov 0x10(%rsp),%rcx
mov %rcx,0x10(%rax)
add $0x18,%rsp
ret
.Lvmap_mg_cmiss:;mov %rdx, -0x8(%rsp)
mov %rdi, -0x10(%rsp)
mov 0x8(%rsi), %rdx
lea 0x10(%rsi), %rdi
movabs $0xcbf29ce484222325, %rax
movabs $0x100000001b3, %rcx
cmp $0x4, %rdx
jb .Lvmap_mg_fhash_sl
.Lvmap_mg_fhash_w:;cmp $0x8, %rdx
jb .Lvmap_mg_fhash_d4
mov (%rdi), %r8
xor %r8, %rax
imul %rcx, %rax
add $0x8, %rdi
sub $0x8, %rdx
jmp .Lvmap_mg_fhash_w
.Lvmap_mg_fhash_d4:;cmp $0x4, %rdx
jb .Lvmap_mg_fhash_b
mov (%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
add $0x4, %rdi
sub $0x4, %rdx
.Lvmap_mg_fhash_b:;test %rdx, %rdx
je .Lvmap_mg_fhash_done
.Lvmap_mg_fhash_bl:;movzbl (%rdi), %r8d
inc %rdi
xor %r8, %rax
imul %rcx, %rax
dec %rdx
jne .Lvmap_mg_fhash_bl
.Lvmap_mg_fhash_done:;mov %rax,%r8
shr $0x20,%r8
xor %r8,%rax
imul %rcx,%rax
mov %rax,%r8
shr $0x10,%r8
xor %r8,%rax
.Lvmap_mg_fhash_out:
mov -0x10(%rsp), %rdi
mov 0x48(%rdi), %rcx
test %rcx, %rcx
je .Lvmap_mg_fnone
dec %rcx
mov 0x40(%rdi), %r8
and %rcx, %rax
mov %rax, %r10
.Lvmap_mg_fprobe:;movl (%r8,%r10,4), %r11d
test %r11d, %r11d
je .Lvmap_mg_fnone
dec %r11
mov %r11, %rax
shl $0x4, %rax
mov 0x20(%rdi), %r9
add %r9, %rax
mov %rax, %r9
mov (%rax), %rax
cmp %rsi, %rax
je .Lvmap_mg_ffound
mov 0x8(%rax), %rdx
cmp 0x8(%rsi), %rdx
jne .Lvmap_mg_fnext
lea 0x10(%rax), %rax
lea 0x10(%rsi), %rdi
.Lvmap_mg_fcmp_w:;cmp $0x4, %rdx
ja .Lvmap_mg_fcmp_long
je .Lvmap_mg_fcmp_d4b
cmp $0x2, %rdx
ja .Lvmap_mg_fcmp_d3
jb .Lvmap_mg_fcmp_d01
movzwl (%rax), %ecx
cmpw %cx, (%rdi)
jne .Lvmap_mg_fnext
jmp .Lvmap_mg_ffound
.Lvmap_mg_fcmp_d01:;test %rdx, %rdx
je .Lvmap_mg_ffound
movzbl (%rax), %ecx
cmpb %cl, (%rdi)
jne .Lvmap_mg_fnext
jmp .Lvmap_mg_ffound
.Lvmap_mg_fcmp_d3:;movzwl (%rax), %ecx
cmpw %cx, (%rdi)
jne .Lvmap_mg_fnext
movzbl 2(%rax), %ecx
cmpb %cl, 2(%rdi)
jne .Lvmap_mg_fnext
jmp .Lvmap_mg_ffound
.Lvmap_mg_fcmp_d4b:;mov (%rax), %ecx
cmp (%rdi), %ecx
jne .Lvmap_mg_fnext
jmp .Lvmap_mg_ffound
.Lvmap_mg_fcmp_long:;cmp $0x8, %rdx
jb .Lvmap_mg_fcmp_d4
mov (%rax), %rcx
cmp (%rdi), %rcx
jne .Lvmap_mg_fnext
add $0x8, %rax
add $0x8, %rdi
sub $0x8, %rdx
jmp .Lvmap_mg_fcmp_w
.Lvmap_mg_fcmp_d4:;cmp $0x4, %rdx
jb .Lvmap_mg_fcmp_b
mov (%rax), %ecx
cmp (%rdi), %ecx
jne .Lvmap_mg_fnext
add $0x4, %rax
add $0x4, %rdi
sub $0x4, %rdx
.Lvmap_mg_fcmp_b:;test %rdx, %rdx
je .Lvmap_mg_ffound
.Lvmap_mg_fcmp_bl:;movzbl (%rax), %ecx
cmpb %cl, (%rdi)
jne .Lvmap_mg_fnext
inc %rax
inc %rdi
dec %rdx
jne .Lvmap_mg_fcmp_bl
jmp .Lvmap_mg_ffound
.Lvmap_mg_fnext:;mov -0x10(%rsp), %rdi
mov 0x48(%rdi), %rcx
dec %rcx
inc %r10
and %rcx, %r10
mov 0x40(%rdi), %r8
jmp .Lvmap_mg_fprobe
.Lvmap_mg_ffound:;cmp %rsi,(%r9)
jne .Lvmap_mg_fmlk
mov %rsi,%rax
and $0xfff8,%rax
lea vice_mget_cache(%rip),%r8
lea (%r8,%rax,4),%r8
mov -0x10(%rsp),%rcx
mov %rcx,(%r8)
mov %rsi,8(%r8)
mov %r9,16(%r8)
mov vice_mget_epoch(%rip),%rax
mov %rax,24(%r8)
.Lvmap_mg_fmlk:;mov -0x10(%rsp),%rcx
mov %rcx,vice_mlk_map(%rip)
mov %r9,vice_mlk_idx(%rip)
mov 0x8(%r9), %rsi
mov -0x8(%rsp), %rdx
movq vice_free_lists+0x18(%rip), %rax
test %rax, %rax
je .Lvmap_mg_fbump
mov (%rax), %rcx
movq %rcx, vice_free_lists+0x18(%rip)
movq $0x1, (%rax)
mov %rdx, 0x8(%rax)
mov %rsi, 0x10(%rax)
ret
.Lvmap_mg_fbump:;mov vice_pool_cur(%rip), %rax
lea 24(%rax), %rcx
cmp vice_pool_end(%rip), %rcx
ja .Lvmap_mg_fslow_alloc
mov %rcx, vice_pool_cur(%rip)
movq $0x1, (%rax)
mov %rdx, 0x8(%rax)
mov %rsi, 0x10(%rax)
ret
.Lvmap_mg_fslow_alloc:;push %rsi
push %rdx
sub $0x8, %rsp
mov $0x18, %edi
mov 0x8(%rsp), %rsi
call vice_obj_new
mov 0x10(%rsp), %rcx
mov %rcx, 0x10(%rax)
add $0x18, %rsp
ret
.Lvmap_mg_fnone:;movq $0,vice_mlk_map(%rip);mov -0x8(%rsp), %rdx
mov 0x28(%rdx), %rax
ret
.Lvmap_mg_fhash_sl:;test %rdx, %rdx
je .Lvmap_mg_fhash_out
movzbl (%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
cmp $1, %rdx
je .Lvmap_mg_fhash_out
movzbl 1(%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
cmp $2, %rdx
je .Lvmap_mg_fhash_out
movzbl 2(%rdi), %r8d
xor %r8, %rax
imul %rcx, %rax
jmp .Lvmap_mg_fhash_out
.Lvmap_mg_slow:;push %rbp
mov %rsp, %rbp
push %rbx
push %r12
push %r13
sub $0x28, %rsp
mov %rdi, %rbx
mov %rsi, %r12
mov %rdx, %r13
mov %rcx, -0x30(%rbp)
mov %rbx, %rdi
mov %r12, %rsi
xor %edx, %edx
call vice_map_lookup
cmp $-1, %rax
je .Lvmap_mg_none
shl $0x4, %rax
add 0x20(%rbx), %rax
cmpq $0, -0x30(%rbp)
jne .Lvmap_mg_scalar
mov 0x30(%rbx), %rcx
mov (%rcx), %rcx
mov 0x8(%rax), %rdi
call *%rcx
mov %rax, -0x28(%rbp)
jmp .Lvmap_mg_wrap
.Lvmap_mg_scalar:;mov 0x8(%rax), %rax
mov %rax, -0x28(%rbp)
.Lvmap_mg_wrap:;mov $0x18, %edi
mov %r13, %rsi
call vice_obj_new
mov -0x28(%rbp), %rcx
mov %rcx, 0x10(%rax)
jmp .Lvmap_mg_done
.Lvmap_mg_none:;mov 0x28(%r13), %rax
.Lvmap_mg_done:;add $0x28, %rsp
pop %r13
pop %r12
pop %rbx
leave
ret
vice_map_contains_key:;sub    $0x8,%rsp
xor    %edx,%edx
call   vice_map_lookup
cmp    $-1,%rax
setne  %al
movzbl %al,%eax
add    $0x8,%rsp
ret

vice_map_clear:;movq $0,vice_mlk_map(%rip);incq vice_mget_epoch(%rip);push   %rbp
mov    %rsp,%rbp
push   %rbx
push   %r12
push   %r13
push   %r14
mov    %rdi,%rbx
cmpq   $0x1,(%rbx)
je     .Lvmap_mcl_cow_ok
mov    %rbx,%rdi
call   vice_cow
mov    %rax,%rbx
.Lvmap_mcl_cow_ok:;mov    0x10(%rbx),%r13
xor    %r12,%r12
.Lvmap_mcl_loop:;cmp    %r12,%r13
jle    .Lvmap_mcl_done
mov    %r12,%rax
shl    $0x4,%rax
add    0x20(%rbx),%rax
mov    %rax,%r14
mov    0x28(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mcl_skipkey
mov    (%r14),%rdi
call   *%rax
.Lvmap_mcl_skipkey:;mov    0x30(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mcl_skipval
mov    0x8(%r14),%rdi
call   *%rax
.Lvmap_mcl_skipval:;inc    %r12
jmp    .Lvmap_mcl_loop
.Lvmap_mcl_done:;movq   $0x0,0x10(%rbx)
mov    0x48(%rbx),%rdx
test   %rdx,%rdx
je     .Lvmap_mcl_zeroed
mov    0x40(%rbx),%rdi
xor    %esi,%esi
shl    $0x2,%rdx
call   memset@PLT
.Lvmap_mcl_zeroed:;mov    %rbx,%rax
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
leave
ret

vice_map_remove:;movq $0,vice_mlk_map(%rip);incq vice_mget_epoch(%rip);push   %rbp
mov    %rsp,%rbp
push   %rbx
push   %r12
push   %r13
push   %r14
push   %r15
sub    $0x38,%rsp
mov    %rdi,%rbx
mov    %rsi,%r12
mov    %rdx,%r13
cmpq   $0x1,(%rbx)
je     .Lvmap_mr_cow_ok
mov    %rbx,%rdi
call   vice_cow
mov    %rax,%rbx
.Lvmap_mr_cow_ok:;mov    %rbx,%rdi
mov    %r12,%rsi
xor    %edx,%edx
call   vice_map_lookup
cmp    $-1,%rax
je     .Lvmap_mr_none
mov    %rax,-0x50(%rbp)
mov    %rax,%rcx
shl    $0x4,%rcx
add    0x20(%rbx),%rcx
mov    %rcx,%r14
mov    0x8(%rcx),%rax
mov    %rax,-0x48(%rbp)
mov    0x28(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mr_skip_stored
mov    (%r14),%rdi
call   *%rax
.Lvmap_mr_skip_stored:;mov    0x10(%rbx),%rdx
sub    -0x50(%rbp),%rdx
dec    %rdx
jle    .Lvmap_mr_no_shift
shl    $0x4,%rdx
mov    %r14,%rdi
add    $0x10,%rdi
lea    0x10(%r14),%rsi
call   memmove@PLT
.Lvmap_mr_no_shift:;decq   0x10(%rbx)
mov    0x48(%rbx),%rdx
test   %rdx,%rdx
je     .Lvmap_mr_rebuild_done
mov    0x40(%rbx),%rdi
xor    %esi,%esi
shl    $0x2,%rdx
call   memset@PLT
movq   $0x0,-0x58(%rbp)
.Lvmap_mr_rebuild_loop:;mov    0x10(%rbx),%rax
cmp    -0x58(%rbp),%rax
jle    .Lvmap_mr_rebuild_done
mov    -0x58(%rbp),%rax
shl    $0x4,%rax
add    0x20(%rbx),%rax
mov    (%rax),%rdi
mov    0x38(%rbx),%r9
call   *%r9
mov    0x48(%rbx),%rdx
dec    %rdx
mov    %rax,%rcx
and    %rdx,%rcx
mov    0x40(%rbx),%r14
.Lvmap_mr_rebuild_probe:;cmpl   $0,(%r14,%rcx,4)
je     .Lvmap_mr_rebuild_put
inc    %rcx
and    %rdx,%rcx
jmp    .Lvmap_mr_rebuild_probe
.Lvmap_mr_rebuild_put:;mov    -0x58(%rbp),%rax
inc    %rax
movl   %eax,(%r14,%rcx,4)
incq   -0x58(%rbp)
jmp    .Lvmap_mr_rebuild_loop
.Lvmap_mr_rebuild_done:;mov    $0x18,%edi
mov    %r13,%rsi
call   vice_obj_new
mov    -0x48(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x50(%rbp)
jmp    .Lvmap_mr_cleanup
.Lvmap_mr_none:;mov    0x28(%r13),%rax
mov    %rax,-0x50(%rbp)
.Lvmap_mr_cleanup:;mov    0x28(%rbx),%rax
mov    0x8(%rax),%rax
test   %rax,%rax
je     .Lvmap_mr_skip_arg
mov    %r12,%rdi
call   *%rax
.Lvmap_mr_skip_arg:;mov    -0x50(%rbp),%rdx
mov    %rbx,%rax
add    $0x38,%rsp
pop    %r15
pop    %r14
pop    %r13
pop    %r12
pop    %rbx
leave
ret


vice_struct_store:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
cmpq   $0x1,(%rdi);je .Lss_unique;call vice_cow;jmp .Lss_cow_done
.Lss_unique:;mov    %rdi,%rax
.Lss_cow_done:;mov    %rax,-0x8(%rbp)
mov    -0x10(%rbp),%rcx
mov    (%rax,%rcx,1),%rdi
mov    %rdi,-0x28(%rbp)
mov    -0x20(%rbp),%rax
mov    0x8(%rax),%rax
test   %rax,%rax;je .Lss_skipdrop;mov    -0x28(%rbp),%rdi;call *%rax
.Lss_skipdrop:;mov    -0x8(%rbp),%rax
mov    -0x10(%rbp),%rcx
mov    -0x18(%rbp),%rdx
mov    %rdx,(%rax,%rcx,1)
mov    -0x8(%rbp),%rax
leave
ret

vice_read_file:;push   %rbp
mov    %rsp,%rbp
sub    $0x60,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
lea    0x10(%rdi),%rdi;leaq {mode_rb}(%rip), %rsi;call fopen@PLT;mov    %rax,-0x18(%rbp)
test   %rax,%rax;je .Lrf_err;mov    -0x18(%rbp),%rdi
xor    %esi,%esi
mov    $0x2,%edx;call fseek@PLT;mov    -0x18(%rbp),%rdi;call ftell@PLT;mov    %rax,-0x20(%rbp)
cmpq   $0x0,-0x20(%rbp);jl .Lrf_err_close;mov    -0x18(%rbp),%rdi
xor    %esi,%esi
xor    %edx,%edx;call fseek@PLT;mov    -0x20(%rbp),%rdi
inc    %rdi;call malloc@PLT;mov    %rax,-0x28(%rbp)
mov    -0x28(%rbp),%rdi
mov    $0x1,%esi
mov    -0x20(%rbp),%rdx
mov    -0x18(%rbp),%rcx;call fread@PLT;mov    -0x18(%rbp),%rdi;call fclose@PLT;mov    -0x28(%rbp),%rdi
mov    -0x20(%rbp),%rsi;call vice_str_new;mov    %rax,-0x30(%rbp)
mov    -0x28(%rbp),%rdi;call free@PLT;mov    $0x20,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;movq   $0x0,0x10(%rax)
mov    -0x30(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0x38(%rbp);jmp .Lrf_cleanup
.Lrf_err_close:;mov    -0x18(%rbp),%rdi;call fclose@PLT
.Lrf_err:;leaq {errmsg}(%rip), %rdi;mov    $0x9,%esi;call vice_str_new;mov    %rax,-0x30(%rbp)
mov    $0x20,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;movq   $0x1,0x10(%rax)
mov    -0x30(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0x38(%rbp)
.Lrf_cleanup:;mov    -0x38(%rbp),%rax
leave
ret

vice_write_file:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
lea    0x10(%rdi),%rdi;leaq {mode_wb}(%rip), %rsi;call fopen@PLT;mov    %rax,-0x20(%rbp)
test   %rax,%rax;je .Lwf_err;mov    -0x10(%rbp),%rax
lea    0x10(%rax),%rdi
mov    $0x1,%esi
mov    0x8(%rax),%rdx
mov    -0x20(%rbp),%rcx;call fwrite@PLT;mov    -0x20(%rbp),%rdi;call fclose@PLT;mov    $0x20,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;movq   $0x0,0x10(%rax)
movq   $0x0,0x18(%rax)
mov    %rax,-0x28(%rbp);jmp .Lwf_cleanup
.Lwf_err:;leaq {errmsg}(%rip), %rdi;mov    $0x9,%esi;call vice_str_new;mov    %rax,-0x30(%rbp)
mov    $0x20,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;movq   $0x1,0x10(%rax)
mov    -0x30(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0x28(%rbp)
.Lwf_cleanup:;mov    -0x28(%rbp),%rax
leave
ret

vice_remove_file:;push   %rbp
mov    %rsp,%rbp
sub    $0x30,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
lea    0x10(%rdi),%rdi;call remove@PLT;test   %eax,%eax;jne .Lrmf_err;mov    $0x20,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;movq   $0x0,0x10(%rax)
movq   $0x0,0x18(%rax)
mov    %rax,-0x18(%rbp);jmp .Lrmf_cleanup
.Lrmf_err:;leaq {errmsg}(%rip), %rdi;mov    $0x9,%esi;call vice_str_new;mov    %rax,-0x20(%rbp)
mov    $0x20,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;movq   $0x1,0x10(%rax)
mov    -0x20(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0x18(%rbp)
.Lrmf_cleanup:;mov    -0x18(%rbp),%rax
leave
ret

vice_args:;push   %rbp
mov    %rsp,%rbp
sub    $0x50,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp);movq vice_argc(%rip), %rdi;mov    -0x8(%rbp),%rsi
mov    -0x10(%rbp),%rdx;call vice_vec_new;mov    %rax,-0x18(%rbp)
movq   $0x0,-0x20(%rbp)
.Largs_loop:;mov    -0x20(%rbp),%rax;cmpq vice_argc(%rip), %rax;jge .Largs_done;movq vice_argv(%rip), %rcx;mov    (%rcx,%rax,8),%rdi
mov    %rdi,-0x28(%rbp);call strlen@PLT;mov    %rax,-0x30(%rbp)
mov    -0x28(%rbp),%rdi
mov    -0x30(%rbp),%rsi;call vice_str_new;mov    -0x18(%rbp),%rdi
mov    %rax,%rsi
mov    -0x8(%rbp),%rdx;call vice_vec_push;mov    %rax,-0x18(%rbp)
incq   -0x20(%rbp);jmp .Largs_loop
.Largs_done:;mov    -0x18(%rbp),%rax
leave
ret

vice_get_env:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
lea    0x10(%rdi),%rdi;call getenv@PLT;mov    %rax,-0x18(%rbp)
test   %rax,%rax;je .Lge_none;mov    %rax,%rdi;call strlen@PLT;mov    %rax,-0x20(%rbp)
mov    -0x18(%rbp),%rdi
mov    -0x20(%rbp),%rsi;call vice_str_new;mov    %rax,-0x28(%rbp)
mov    $0x18,%edi
mov    -0x10(%rbp),%rsi;call vice_obj_new;mov    -0x28(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    %rax,-0x30(%rbp);jmp .Lge_cleanup
.Lge_none:;mov    -0x10(%rbp),%rax
mov    0x28(%rax),%rax
mov    %rax,-0x30(%rbp)
.Lge_cleanup:;mov    -0x30(%rbp),%rax
leave
ret

vice_buf_append:;push   %rbp
mov    %rsp,%rbp
sub    $0x40,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
mov    %r8,-0x28(%rbp)
mov    -0x10(%rbp),%rax
mov    (%rax),%rcx
mov    %rcx,-0x30(%rbp)
add    %r8,%rcx
mov    %rcx,-0x38(%rbp)
mov    -0x18(%rbp),%rax
mov    (%rax),%rdx
cmp    %rdx,%rcx;jle .Lba_copy;test   %rdx,%rdx;jne .Lba_dbl;mov    $0x4,%rdx;jmp .Lba_grow
.Lba_dbl:;shl    $1,%rdx
.Lba_grow:;cmp    %rcx,%rdx;jge .Lba_have_cap;shl    $1,%rdx;jmp .Lba_grow
.Lba_have_cap:;mov    %rdx,-0x40(%rbp)
mov    -0x8(%rbp),%rax
mov    (%rax),%rdi
mov    %rdx,%rsi;call realloc@PLT;mov    -0x8(%rbp),%rcx
mov    %rax,(%rcx)
mov    -0x18(%rbp),%rcx
mov    -0x40(%rbp),%rdx
mov    %rdx,(%rcx)
.Lba_copy:;mov    -0x8(%rbp),%rax
mov    (%rax),%rdi
add    -0x30(%rbp),%rdi
mov    -0x20(%rbp),%rsi
mov    -0x28(%rbp),%rdx;call memcpy@PLT;mov    -0x10(%rbp),%rax
mov    -0x38(%rbp),%rcx
mov    %rcx,(%rax)
leave
ret

vice_run_process:;push   %rbp
mov    %rsp,%rbp
sub    $0xe0,%rsp
mov    %rdi,-0x8(%rbp)
mov    %rsi,-0x10(%rbp)
mov    %rdx,-0x18(%rbp)
mov    %rcx,-0x20(%rbp)
movq   $0x0,-0x28(%rbp)
mov    0x10(%rsi),%rax
mov    %rax,-0x30(%rbp)
mov    %rax,%rdi
add    $0x2,%rdi
shl    $0x3,%rdi;call malloc@PLT;mov    %rax,-0x28(%rbp)
mov    -0x8(%rbp),%rcx
lea    0x10(%rcx),%rdx
mov    %rdx,(%rax)
movq   $0x0,-0xb8(%rbp)
.Lrp_argv:;mov    -0xb8(%rbp),%rax
cmp    -0x30(%rbp),%rax;jge .Lrp_argv_done;mov    -0x10(%rbp),%rcx
mov    0x20(%rcx),%rdx
mov    (%rdx,%rax,8),%rdx
add    $0x10,%rdx
mov    -0x28(%rbp),%rcx
mov    %rdx,0x8(%rcx,%rax,8)
incq   -0xb8(%rbp);jmp .Lrp_argv
.Lrp_argv_done:;mov    -0x28(%rbp),%rax
mov    -0x30(%rbp),%rcx
inc    %rcx
movq   $0x0,(%rax,%rcx,8)
lea    -0xd0(%rbp),%rdi;call pipe@PLT;test   %eax,%eax;jne .Lrp_err;lea    -0xc8(%rbp),%rdi;call pipe@PLT;test   %eax,%eax;jne .Lrp_err;lea    -0xd8(%rbp),%rdi;call pipe@PLT;test   %eax,%eax;jne .Lrp_err;mov    -0xd4(%rbp),%edi
mov    $0x2,%esi
mov    $0x1,%edx;call fcntl@PLT;call fork@PLT;test   %rax,%rax;js .Lrp_err;jne .Lrp_parent;mov    -0xcc(%rbp),%edi
mov    $0x1,%esi;call dup2@PLT;mov    -0xc4(%rbp),%edi
mov    $0x2,%esi;call dup2@PLT;mov    -0xd0(%rbp),%edi;call close@PLT;mov    -0xc8(%rbp),%edi;call close@PLT;mov    -0xcc(%rbp),%edi;call close@PLT;mov    -0xc4(%rbp),%edi;call close@PLT;mov    -0xd8(%rbp),%edi;call close@PLT;mov    -0x28(%rbp),%rax
mov    (%rax),%rdi
mov    -0x28(%rbp),%rsi;call execvp@PLT;movb   $0x45,-0xdc(%rbp)
mov    -0xd4(%rbp),%edi
lea    -0xdc(%rbp),%rsi
mov    $0x1,%edx;call write@PLT;mov    -0xd4(%rbp),%edi;call close@PLT;mov    $0x7f,%edi;call _exit@PLT;ud2
.Lrp_parent:;mov    %rax,-0x38(%rbp)
mov    -0xcc(%rbp),%edi;call close@PLT;mov    -0xc4(%rbp),%edi;call close@PLT;mov    -0xd4(%rbp),%edi;call close@PLT;movq   $0x0,-0x58(%rbp)
movq   $0x0,-0x60(%rbp)
movq   $0x0,-0x68(%rbp)
movq   $0x0,-0x70(%rbp)
movq   $0x0,-0x78(%rbp)
movq   $0x0,-0x80(%rbp)
mov    $0x1000,%edi;call malloc@PLT;mov    %rax,-0x88(%rbp)
.Lrp_poll:;mov    -0xd0(%rbp),%eax
test   %eax,%eax;jns .Lrp_poll_continue;cmpl   $0x0,-0xc8(%rbp);js .Lrp_done_io
.Lrp_poll_continue:;mov    -0xd0(%rbp),%eax
mov    %eax,-0xb0(%rbp)
movw   $0x1,-0xac(%rbp)
movw   $0x0,-0xaa(%rbp)
mov    -0xc8(%rbp),%eax
mov    %eax,-0xa8(%rbp)
movw   $0x1,-0xa4(%rbp)
movw   $0x0,-0xa2(%rbp)
lea    -0xb0(%rbp),%rdi
mov    $0x2,%esi
mov    $0xffffffff,%edx;call poll@PLT;test   %eax,%eax;js .Lrp_poll_retry;cmpl   $0x0,-0xb0(%rbp);js .Lrp_check_err;movzwl -0xaa(%rbp),%eax;testl $0x1b, %eax;je .Lrp_check_err;mov    -0xb0(%rbp),%edi
mov    -0x88(%rbp),%rsi
mov    $0x1000,%edx;call read@PLT;test   %rax,%rax;jle .Lrp_out_eof;mov    %rax,-0xc0(%rbp)
lea    -0x58(%rbp),%rdi
lea    -0x60(%rbp),%rsi
lea    -0x68(%rbp),%rdx
mov    -0x88(%rbp),%rcx
mov    -0xc0(%rbp),%r8;call vice_buf_append;jmp .Lrp_check_err
.Lrp_out_eof:;mov    -0xb0(%rbp),%edi;call close@PLT;movl   $0xffffffff,-0xd0(%rbp)
.Lrp_check_err:;cmpl   $0x0,-0xa8(%rbp);js .Lrp_poll;movzwl -0xa2(%rbp),%eax;testl $0x1b, %eax;je .Lrp_poll;mov    -0xa8(%rbp),%edi
mov    -0x88(%rbp),%rsi
mov    $0x1000,%edx;call read@PLT;test   %rax,%rax;jle .Lrp_err_eof;mov    %rax,-0xc0(%rbp)
lea    -0x70(%rbp),%rdi
lea    -0x78(%rbp),%rsi
lea    -0x80(%rbp),%rdx
mov    -0x88(%rbp),%rcx
mov    -0xc0(%rbp),%r8;call vice_buf_append;jmp .Lrp_poll
.Lrp_err_eof:;mov    -0xa8(%rbp),%edi;call close@PLT;movl   $0xffffffff,-0xc8(%rbp);jmp .Lrp_poll
.Lrp_poll_retry:;call __errno_location@PLT;cmpl   $0x4,(%rax);je .Lrp_poll
.Lrp_done_io:;mov    -0x88(%rbp),%rdi;call free@PLT;mov    -0x38(%rbp),%rdi
lea    -0x40(%rbp),%rsi
xor    %edx,%edx;call waitpid@PLT;mov    -0xd8(%rbp),%edi
lea    -0xdc(%rbp),%rsi
mov    $0x1,%edx;call read@PLT;mov    %rax,-0xc0(%rbp)
mov    -0xd8(%rbp),%edi;call close@PLT;cmpq   $0x0,-0xc0(%rbp);jg .Lrp_exec_failed;mov    -0x40(%rbp),%rax
mov    %eax,%ecx;andl $0x7f, %ecx;test   %ecx,%ecx;jne .Lrp_signaled;shr    $0x8,%eax;andl $0xff, %eax;mov    %rax,-0xb8(%rbp);jmp .Lrp_build
.Lrp_signaled:;mov    -0x40(%rbp),%eax;andl $0x7f, %eax;add    $0x80,%eax
mov    %rax,-0xb8(%rbp)
.Lrp_exec_failed:;mov    -0x58(%rbp),%rdi;call free@PLT;mov    -0x70(%rbp),%rdi;call free@PLT;jmp .Lrp_err
.Lrp_build:;mov    -0x58(%rbp),%rdi
mov    -0x60(%rbp),%rsi;call vice_str_new;mov    %rax,-0x88(%rbp)
mov    -0x70(%rbp),%rdi
mov    -0x78(%rbp),%rsi;call vice_str_new;mov    %rax,-0x90(%rbp)
mov    -0x58(%rbp),%rdi;call free@PLT;mov    -0x70(%rbp),%rdi;call free@PLT;mov    $0x28,%edi
mov    -0x20(%rbp),%rsi;call vice_obj_new;mov    %rax,-0x98(%rbp)
mov    -0xb8(%rbp),%rcx
mov    %rcx,0x10(%rax)
mov    -0x88(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    -0x90(%rbp),%rcx
mov    %rcx,0x20(%rax)
mov    $0x20,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;movq   $0x0,0x10(%rax)
mov    -0x98(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0xa0(%rbp);jmp .Lrp_cleanup
.Lrp_err:;leaq {errproc}(%rip), %rdi;mov    $0xe,%esi;call vice_str_new;mov    %rax,-0x88(%rbp)
mov    $0x20,%edi
mov    -0x18(%rbp),%rsi;call vice_obj_new;movq   $0x1,0x10(%rax)
mov    -0x88(%rbp),%rcx
mov    %rcx,0x18(%rax)
mov    %rax,-0xa0(%rbp)
.Lrp_cleanup:;mov    -0x28(%rbp),%rdi
test   %rdi,%rdi;je .Lrp_no_argv_free;call free@PLT
.Lrp_no_argv_free:;mov    -0xa0(%rbp),%rax
leave
ret

.section .rodata
.align 2
vice_digits2:;.asciz "00010203040506070809101112131415161718192021222324252627282930313233343536373839404142434445464748495051525354555657585960616263646566676869707172737475767778798081828384858687888990919293949596979899"
.section .text
"#
        );
        self.text.push_str(&runtime);
        let mut small = String::from("\n.section .rodata\n.align 8\nvice_small_str_table:\n");
        for i in 0..256 {
            small.push_str(&format!(".quad vsstr_i{i}\n"));
        }
        small.push_str("\n.section .data\n.align 8\n");
        for i in 0..256 {
            let st = i.to_string();
            let mut qv = 0i64;
            for (bi, b) in st.as_bytes().iter().enumerate() {
                qv += (*b as i64) * (1i64 << (8 * bi));
            }
            small.push_str(&format!(
                "vsstr_i{i}:;.quad 0x4000000000000000;.quad {};.quad {}\n",
                st.len(),
                qv
            ));
        }
        small.push_str(".section .bss\n.align 8\nvice_mlk_map:;.zero 8\nvice_mlk_idx:;.zero 8\nvice_mget_epoch:;.zero 8\nvice_mget_cache:;.zero 262144\n.section .text\n");
        self.text.push_str(&small);
    }
}

fn arena_free_code(size: i64, ptr: &str) -> String {
    format!(
        "movq vice_free_lists+{size}(%rip), %rdx\nmov    %rdx,({ptr})\nmov    {ptr},vice_free_lists+{size}(%rip)\n"
    )
}

struct TagRewrite {
    valid: Vec<bool>,
    obj: Vec<i64>,
    unit: Vec<i64>,
    tid: Vec<i64>,
}

fn find_tagless_tags(f: &IrFunc, slots: &[Ty], tids: &[usize], layouts: &Layouts) -> TagRewrite {
    let nslots = slots.len();
    let mut cand = vec![0i64; nslots];
    let mut objv = vec![-1i64; nslots];
    let mut unitv = vec![0i64; nslots];
    let mut payloadv = vec![0i64; nslots];
    let mut tidv = vec![0i64; nslots];
    for blk in &f.blocks {
        for inst in &blk.instructions {
            if let Inst::LoadTag { dst, obj } = inst {
                let d = dst.idx();
                let o = obj.idx();
                if d < nslots && o < nslots {
                    if let Ty::Enum(name, args) = &slots[o] {
                        if let Some((unit_idx, payload_idx, _)) = layouts.enum_tagless_info(name, args) {
                            if cand[d] == 0 {
                                cand[d] = 1;
                                objv[d] = o as i64;
                                unitv[d] = unit_idx as i64;
                                payloadv[d] = payload_idx as i64;
                                tidv[d] = tids[o] as i64;
                            } else {
                                cand[d] = 2;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut use_count = vec![0i64; nslots];
    for blk in &f.blocks {
        for inst in &blk.instructions {
            let (uses, _) = all_inst_ud(f, inst);
            for u in uses {
                let ui = u.idx();
                if ui < nslots {
                    use_count[ui] += 1;
                }
            }
        }
        if let Some(t) = &blk.terminator {
            match t {
                Terminator::Br { cond, .. } => {
                    let ci = cond.idx();
                    if ci < nslots {
                        use_count[ci] += 1;
                    }
                }
                Terminator::Ret { value: Some(v), .. } => {
                    let vi = v.idx();
                    if vi < nslots {
                        use_count[vi] += 1;
                    }
                }
                _ => {}
            }
        }
    }
    let mut bad = vec![0i64; nslots];
    for bs in &f.blocks {
        let nins = bs.instructions.len();
        for (ii, inst) in bs.instructions.iter().enumerate() {
            let (uses, defs) = all_inst_ud(f, inst);
            for d in defs {
                let di = d.idx();
                if di < nslots && cand[di] > 0 {
                    let def_ok = match inst {
                        Inst::LoadTag { dst, .. } => dst.idx() == di && cand[di] == 1,
                        _ => false,
                    };
                    if !def_ok {
                        bad[di] = 1;
                    }
                }
            }
            for u in uses {
                let ui = u.idx();
                if ui < nslots && cand[ui] > 0 {
                    let mut use_ok = false;
                    if let Inst::Binary { dst: bdst, op, lhs, rhs, .. } = inst {
                        if (*op == BinOp::Eq || *op == BinOp::Ne) && ii == nins - 1 {
                            let l = lhs.idx() as i64;
                            let r = rhs.idx() as i64;
                            let (other, is_use) = if l == ui as i64 && r != ui as i64 {
                                (r, true)
                            } else if r == ui as i64 && l != ui as i64 {
                                (l, true)
                            } else {
                                (-1, false)
                            };
                            if is_use && ii > 0 && other >= 0 && (other as usize) < nslots {
                                if let Inst::ConstInt { dst: cdst, val } = &bs.instructions[ii - 1] {
                                    if cdst.idx() as i64 == other
                                        && use_count[other as usize] == 1
                                        && (*val == unitv[ui] || *val == payloadv[ui])
                                    {
                                        if let Some(Terminator::Br { cond, .. }) = &bs.terminator {
                                            if cond.idx() == bdst.idx() {
                                                use_ok = true;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !use_ok {
                        bad[ui] = 1;
                    }
                }
            }
        }
        if let Some(t) = &bs.terminator {
            match t {
                Terminator::Br { cond, .. } => {
                    let ci = cond.idx();
                    if ci < nslots && cand[ci] > 0 {
                        bad[ci] = 1;
                    }
                }
                Terminator::Ret { value: Some(v), .. } => {
                    let vi = v.idx();
                    if vi < nslots && cand[vi] > 0 {
                        bad[vi] = 1;
                    }
                }
                _ => {}
            }
        }
    }
    let mut valid = vec![false; nslots];
    for i in 0..nslots {
        valid[i] = cand[i] == 1 && bad[i] == 0;
    }
    TagRewrite { valid, obj: objv, unit: unitv, tid: tidv }
}

fn function_const_slots(f: &IrFunc, nslots: usize) -> (Vec<i64>, Vec<i64>) {
    // Marks slots set exactly once by a ConstInt so codegen can fold constant operands.
    let mut valid = vec![0i64; nslots];
    let mut vals = vec![0i64; nslots];
    for blk in &f.blocks {
        for inst in &blk.instructions {
            match inst {
                Inst::ConstInt { dst, val } => {
                    let d = dst.idx();
                    if d < nslots {
                        if valid[d] == 0 {
                            valid[d] = 1;
                            vals[d] = *val;
                        } else {
                            valid[d] = 2;
                        }
                    }
                }
                _ => {
                    let (_, defs) = all_inst_ud(f, inst);
                    for d in &defs {
                        let di = d.idx();
                        if di < nslots {
                            valid[di] = 2;
                        }
                    }
                }
            }
        }
    }
    (valid, vals)
}

fn find_spill_slots(f: &IrFunc, slots: &[Ty]) -> (Vec<bool>, Vec<i64>) {
    let nslots = slots.len();
    let mut use_count = vec![0i64; nslots];
    let mut def_count = vec![0i64; nslots];
    for blk in &f.blocks {
        for inst in &blk.instructions {
            let (uses, defs) = all_inst_ud(f, inst);
            for d in defs {
                let di = d.idx();
                if di < nslots {
                    def_count[di] += 1;
                }
            }
            for u in uses {
                let ui = u.idx();
                if ui < nslots {
                    use_count[ui] += 1;
                }
            }
        }
        if let Some(t) = &blk.terminator {
            match t {
                Terminator::Br { cond, .. } => {
                    let ci = cond.idx();
                    if ci < nslots {
                        use_count[ci] += 1;
                    }
                }
                Terminator::Ret { value: Some(v), .. } => {
                    let vi = v.idx();
                    if vi < nslots {
                        use_count[vi] += 1;
                    }
                }
                _ => {}
            }
        }
    }
    let mut spill = vec![false; nslots];
    for bs in &f.blocks {
        let ins = &bs.instructions;
        let nins = ins.len();
        for (ii, inst) in ins.iter().enumerate() {
            match inst {
                Inst::ConstInt { dst: cdst, .. } => {
                    let d = cdst.idx() as i64;
                    if d >= 0 && (d as usize) < nslots && def_count[d as usize] == 1 && use_count[d as usize] == 1 {
                        let mut ok = false;
                        if ii == nins - 1 {
                            if let Some(Terminator::Ret { value: Some(v), .. }) = &bs.terminator {
                                if v.idx() as i64 == d {
                                    ok = true;
                                }
                            }
                        } else if let Inst::Binary { op, lhs, rhs, operand_ty, .. } = &ins[ii + 1] {
                            if *operand_ty == Ty::I64 {
                                let l = lhs.idx() as i64;
                                let r = rhs.idx() as i64;
                                let cval = match inst {
                                    Inst::ConstInt { val, .. } => *val,
                                    _ => 0,
                                };
                                if r == d && l != d {
                                    if foldable_imm_op(*op) || (matches!(op, BinOp::Div | BinOp::Rem | BinOp::RemPos) && cval >= 2) {
                                        ok = true;
                                    }
                                } else if l == d && r != d && matches!(op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) || (l == d && r != d && is_cmp_binop(*op)) {
                                    ok = true;
                                }
                            }
                        }
                        if ok {
                            spill[d as usize] = true;
                        }
                    }
                }
                Inst::Binary { dst: bdst, op, operand_ty, .. } => {
                    let d = bdst.idx() as i64;
                    if d >= 0 && (d as usize) < nslots && def_count[d as usize] == 1 && use_count[d as usize] == 1 && !is_owned(&slots[d as usize]) && *operand_ty == Ty::I64 && !f.params.iter().any(|p| p.idx() as i64 == d) {
                        let mut ok = false;
                        if ii + 1 < nins {
                            match &ins[ii + 1] {
                                Inst::Mov { dst: mdst, src } => {
                                    if src.idx() as i64 == d && !is_owned(&slots[mdst.idx()]) {
                                        ok = true;
                                    }
                                }
                                Inst::Call { callee, args, .. } => {
                                    if is_arith_op(*op) && !is_builtin_fn(callee) && !is_internal_mg(callee) {
                                        let mut hits = 0;
                                        for (ai, a) in args.iter().enumerate() {
                                            if a.idx() as i64 == d && ai < 6 {
                                                hits += 1;
                                            }
                                        }
                                        if hits == 1 {
                                            ok = true;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        } else if let Some(t) = &bs.terminator {
                            match t {
                                Terminator::Ret { value: Some(v), .. } => {
                                    if v.idx() as i64 == d && is_arith_op(*op) {
                                        ok = true;
                                    }
                                }
                                Terminator::Br { cond, .. } => {
                                    if cond.idx() as i64 == d && is_cmp_binop(*op) {
                                        ok = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                        if ok {
                            spill[d as usize] = true;
                        }
                    }
                }
                Inst::MakeEnum { dst, args, .. } => {
                    let d = dst.idx() as i64;
                    if args.is_empty() && ii == nins - 1 && d >= 0 && (d as usize) < nslots && def_count[d as usize] == 1 && use_count[d as usize] == 1 {
                        let mut prev_const = false;
                        if ii > 0 {
                            if let Inst::ConstInt { .. } = &ins[ii - 1] {
                                prev_const = true;
                            }
                        }
                        if !prev_const {
                            if let Some(Terminator::Ret { value: Some(v), .. }) = &bs.terminator {
                                if v.idx() as i64 == d {
                                    spill[d as usize] = true;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    (spill, use_count)
}

struct DropInfo {
    label: String,
    drop: String,
    typed: bool,
}

impl<'a> Emitter<'a> {
    fn drop_call(&mut self, ty: &Ty) -> DropInfo {
        if uses_typed_drop(ty) {
            let id = self.tid(ty);
            return DropInfo {
                label: format!("vtype_t{id}_fulldrop"),
                drop: format!("vtype_t{id}_drop"),
                typed: true,
            };
        }
        DropInfo { label: "vice_drop".to_string(), drop: "vice_drop".to_string(), typed: false }
    }

    fn emit_type_funcs(&mut self, id: usize, ty: &Ty) {
        match ty {
            Ty::I64 | Ty::Bool | Ty::Unit | Ty::Error => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    cmp %rsi, %rdi\n    sete %al\n    movzbl %al, %eax\n    ret\n\n"
                ));
            }
            Ty::F64 => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    movq %rdi, %xmm0\n    movq %rsi, %xmm1\n    ucomisd %xmm1, %xmm0\n    sete %al\n    setnp %dl\n    and %dl, %al\n    movzbl %al, %eax\n    ret\n\n"
                ));
            }
            Ty::String => {
                self.text.push_str(&format!(
                    "vtype_t{id}_drop:\n    mov 0x8(%rdi), %rsi\n    add $0x11, %rsi\n    jmp vice_obj_free\n\nvtype_t{id}_clone:\n    jmp vice_str_clone\n\nvtype_t{id}_eq:\n    jmp vice_str_eq\n\n"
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
                let compact = enum_compact(name);
                if tagless.is_some() {
                    if compact {
                        let _ = writeln!(
                            self.rodata,
                            ".section .data\n.align 8\nvsingle_t{id}:\n    .quad 0x4000000000000000\n.section .rodata\n.align 8\nvsinglep_t{id}:\n    .quad vsingle_t{id}"
                        );
                    } else {
                        let _ = writeln!(
                            self.rodata,
                            ".section .data\n.align 8\nvsingle_t{id}:\n    .quad 0x4000000000000000\n    .quad vops_t{id}\n.section .rodata\n.align 8\nvsinglep_t{id}:\n    .quad vsingle_t{id}"
                        );
                    }
                } else {
                    for (i, (_, fields)) in variants.iter().enumerate() {
                        if fields.is_empty() {
                            if compact {
                                let _ = writeln!(
                                    self.rodata,
                                    ".section .data\n.align 8\nvsingle_t{id}_v{i}:\n    .quad 0x4000000000000000\n    .quad {i}\n.section .rodata"
                                );
                            } else {
                                let _ = writeln!(
                                    self.rodata,
                                    ".section .data\n.align 8\nvsingle_t{id}_v{i}:\n    .quad 0x4000000000000000\n    .quad vops_t{id}\n    .quad {i}\n.section .rodata"
                                );
                            }
                        }
                    }
                }
                self.emit_enum_drop(id, &variants, tagless.is_some(), compact);
                self.emit_enum_clone(id, &variants, tagless.as_ref(), compact);
                self.emit_enum_eq(id, &variants, tagless.is_some(), compact);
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
                    "vtype_t{id}_drop:\n    jmp free@PLT\n\nvtype_t{id}_clone:\n    mov %rdi, %rax\n    ret\n\nvtype_t{id}_eq:\n    xor %eax, %eax\n    ret\n\n"
                ));
            }
            Ty::Var(_) | Ty::Named(_, _) => {
                self.text.push_str(&format!(
                    "vtype_t{id}_eq:\n    xor %eax, %eax\n    ret\n\n"
                ));
            }
        }
        if uses_typed_drop(ty) {
            self.text.push_str(&format!(
                "vtype_t{id}_fulldrop:\n    subq $0x1, (%rdi)\n    jne .Lvfd_{id}\n    jmp vtype_t{id}_drop\n.Lvfd_{id}:\n    ret\n\n"
            ));
        }
    }

    fn emit_struct_drop(&mut self, id: usize, fields: &[Ty]) {
        let owned_count = fields.iter().filter(|f| is_owned(f)).count();
        if owned_count == 0 {
            let size = 16 + 8 * fields.len();
            let s = if size <= 256 && size % 8 == 0 {
                format!(
                    "vtype_t{id}_drop:;{}ret\n\n",
                    arena_free_code(size as i64, "%rdi")
                )
            } else {
                format!(
                    "vtype_t{id}_drop:;{};jmp vice_obj_free\n\n",
                    self.imm_frag(size as i64, 0)
                )
            };
            self.text.push_str(&s);
            return;
        }
        let mut s = String::new();
        let _ = writeln!(s, "vtype_t{id}_drop:\n    push %rbx\n    mov %rdi, %rbx");
        for (i, f) in fields.iter().enumerate() {
            if !is_owned(f) {
                continue;
            }
            let dc = self.drop_call(f);
            let off = 16 + 8 * i;
            if dc.typed {
                let skip = format!(".Ldfd_{id}_{i}");
                let _ = writeln!(
                    s,
                    "    mov %rbx, %rax\n{}    subq $1, (%rdi)\n    jne {skip}\n    call {}\n{skip}:",
                    self.fld_frag(off as i64, 1),
                    dc.drop
                );
            } else {
                let _ = writeln!(
                    s,
                    "    mov %rbx, %rax\n{}    call {}",
                    self.fld_frag(off as i64, 1),
                    dc.label
                );
            }
        }
        let size = 16 + 8 * fields.len();
        if size <= 256 && size % 8 == 0 {
            let _ = write!(s, "{}    pop %rbx\n    ret\n", arena_free_code(size as i64, "%rbx"));
        } else {
            let _ = writeln!(
                s,
                "    mov %rbx, %rdi\n{}    call vice_obj_free\n    pop %rbx\n    ret\n",
                self.imm_frag(size as i64, 0)
            );
        }
        self.text.push_str(&s);
    }

    fn emit_enum_drop(
        &mut self,
        id: usize,
        variants: &[(String, Vec<Ty>)],
        tagless: bool,
        compact: bool,
    ) {
        if tagless {
            let payload_fields = variants
                .iter()
                .find(|(_, fs)| !fs.is_empty())
                .map(|(_, fs)| fs.clone())
                .unwrap_or_default();
            let base = if compact { 8 } else { 16 };
            let mut parts = String::new();
            let _ = writeln!(parts, "vtype_t{id}_drop:\n    push %rbx\n    mov %rdi, %rbx");
            for (j, f) in payload_fields.iter().enumerate() {
                if !is_owned(f) {
                    continue;
                }
                let dc = self.drop_call(f);
                let off = base + 8 * j;
                if dc.typed {
                    let skip = format!(".Ldfd_{id}_{j}");
                    let _ = writeln!(
                        parts,
                        "    mov %rbx, %rax\n{}    subq $1, (%rdi)\n    jne {skip}\n    call {}\n{skip}:",
                        self.fld_frag(off as i64, 1),
                        dc.drop
                    );
                } else {
                    let _ = writeln!(
                        parts,
                        "    mov %rbx, %rax\n{}    call {}",
                        self.fld_frag(off as i64, 1),
                        dc.label
                    );
                }
            }
            let size = base + 8 * payload_fields.len();
            let any_owned = payload_fields.iter().any(|f| is_owned(f));
            if !any_owned {
                let s = if size <= 256 && size % 8 == 0 {
                    format!(
                        "vtype_t{id}_drop:;{}ret\n\n",
                        arena_free_code(size as i64, "%rdi")
                    )
                } else {
                    format!(
                        "vtype_t{id}_drop:;{};jmp vice_obj_free\n\n",
                        self.imm_frag(size as i64, 0)
                    )
                };
                self.text.push_str(&s);
                return;
            }
            if size <= 256 && size % 8 == 0 {
                let _ = write!(parts, "{}    pop %rbx\n    ret\n", arena_free_code(size as i64, "%rbx"));
            } else {
                let _ = writeln!(
                    parts,
                    "    mov %rbx, %rdi\n{}    call vice_obj_free\n    pop %rbx\n    ret\n",
                    self.imm_frag(size as i64, 0)
                );
            }
            self.text.push_str(&parts);
            return;
        }
        let tagoff = 8i64;
        let base = if compact { 16i64 } else { 24i64 };
        let mut s = format!(
            "vtype_t{id}_drop:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x10, %rsp\n    mov %rdi, -8(%rbp)\n    mov {tagoff}(%rdi), %rcx\n"
        );
        for i in 0..variants.len() {
            let _ = writeln!(s, "    cmpq ${i}, %rcx\n    je .Ltdrop_{id}_v{i}");
        }
        let _ = writeln!(s, "    jmp .Ltdrop_{id}_free");
        for (i, (_, fields)) in variants.iter().enumerate() {
            let _ = writeln!(s, ".Ltdrop_{id}_v{i}:");
            for (j, f) in fields.iter().enumerate() {
                if is_owned(f) {
                    let dc = self.drop_call(f);
                    let _ = writeln!(
                        s,
                        "    mov -8(%rbp), %rax\n{}    call {}",
                        self.fld_frag(base + 8 * j as i64, 1),
                        dc.label
                    );
                }
            }
            let _ = writeln!(s, "    jmp .Ltdrop_{id}_free");
        }
        let max_fields = variants.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0);
        let size = base + 8 * max_fields as i64;
        if size <= 256 && size % 8 == 0 {
            let _ = writeln!(
                s,
                ".Ltdrop_{id}_free:\n    mov -8(%rbp), %rcx\n{}    leave\n    ret",
                arena_free_code(size, "%rcx")
            );
        } else {
            let _ = writeln!(
                s,
                ".Ltdrop_{id}_free:\n    mov -8(%rbp), %rdi\n{}    call vice_obj_free\n    leave\n    ret\n",
                self.imm_frag(size, 0)
            );
        }
        self.text.push_str(&s);
    }

    fn emit_struct_clone(&mut self, id: usize, fields: &[Ty]) {
        let size = 16 + 8 * fields.len();
        let mut s = format!(
            "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n{}    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    mov %rax, -16(%rbp)\n",
            self.imm_frag(size as i64, 1)
        );
        for (i, f) in fields.iter().enumerate() {
            let off = 16 + 8 * i;
            if is_owned(f) {
                let _ = writeln!(
                    s,
                    "    mov -8(%rbp), %rax\n{}    call vice_dup\n    mov -16(%rbp), %rcx\n{}",
                    self.fld_frag(off as i64, 1),
                    self.fld_frag(off as i64, 4)
                );
            } else {
                let _ = writeln!(
                    s,
                    "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}",
                    self.fld_frag(off as i64, 3),
                    self.fld_frag(off as i64, 5)
                );
            }
        }
        let _ = writeln!(s, "    mov -16(%rbp), %rax\n    leave\n    ret\n");
        self.text.push_str(&s);
    }

    fn emit_enum_clone(
        &mut self,
        id: usize,
        variants: &[(String, Vec<Ty>)],
        tl: Option<&(usize, usize, Vec<Ty>)>,
        compact: bool,
    ) {
        let mut s = String::new();
        if let Some((_, _, fields)) = tl {
            let base = if compact { 8i64 } else { 16i64 };
            let hdr = base;
            let size = hdr + 8 * fields.len() as i64;
            let alloc = if compact {
                format!("{}    xor %esi, %esi\n    call vice_obj_new\n", self.imm_frag(size, 1))
            } else {
                format!(
                    "{}    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n",
                    self.imm_frag(size, 1)
                )
            };
            let _ = writeln!(
                s,
                "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n    cmpq vsinglep_t{id}(%rip), %rdi\n    jne .Ltclone_{id}_alloc\n    mov %rdi, %rax\n    leave\n    ret\n.Ltclone_{id}_alloc:\n{}    mov %rax, -16(%rbp)",
                alloc
            );
            for (j, f) in fields.iter().enumerate() {
                let off = base + 8 * j as i64;
                if is_owned(f) {
                    let _ = write!(
                        s,
                        "\n    mov -8(%rbp), %rax\n{}    call vice_dup\n    mov -16(%rbp), %rcx\n{}",
                        self.fld_frag(off, 1),
                        self.fld_frag(off, 4)
                    );
                } else {
                    let _ = write!(
                        s,
                        "\n    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}",
                        self.fld_frag(off, 3),
                        self.fld_frag(off, 5)
                    );
                }
            }
            let _ = writeln!(s, "\n    mov -16(%rbp), %rax\n    leave\n    ret\n");
        } else {
            let tagoff = 8i64;
            let base = if compact { 16i64 } else { 24i64 };
            let hdr = base;
            let max_fields = variants.iter().map(|(_, fs)| fs.len()).max().unwrap_or(0);
            let size = hdr + 8 * max_fields as i64;
            let alloc = if compact {
                format!("{}    xor %esi, %esi\n    call vice_obj_new\n", self.imm_frag(size, 1))
            } else {
                format!(
                    "{}    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n",
                    self.imm_frag(size, 1)
                )
            };
            let _ = writeln!(
                s,
                "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n{}    mov %rax, -16(%rbp)\n    mov -8(%rbp), %rcx\n    mov {tagoff}(%rcx), %rdx\n    mov -16(%rbp), %rax\n    mov %rdx, {tagoff}(%rax)\n    cmp $0x0, %rdx\n    je .Ltclone_{id}_v0",
                alloc
            );
            for i in 1..variants.len() {
                let _ = writeln!(s, "    cmpq ${i}, %rdx\n    je .Ltclone_{id}_v{i}");
            }
            let _ = writeln!(s, "    jmp .Ltclone_{id}_done");
            for (i, (_, fields)) in variants.iter().enumerate() {
                let _ = writeln!(s, ".Ltclone_{id}_v{i}:");
                for (j, f) in fields.iter().enumerate() {
                    let off = base + 8 * j as i64;
                    if is_owned(f) {
                        let _ = writeln!(
                            s,
                            "    mov -8(%rbp), %rax\n{}    call vice_dup\n    mov -16(%rbp), %rcx\n{}",
                            self.fld_frag(off, 1),
                            self.fld_frag(off, 4)
                        );
                    } else {
                        let _ = writeln!(
                            s,
                            "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}",
                            self.fld_frag(off, 3),
                            self.fld_frag(off, 5)
                        );
                    }
                }
                let _ = writeln!(s, "    jmp .Ltclone_{id}_done");
            }
            let _ = writeln!(
                s,
                ".Ltclone_{id}_done:\n    mov -16(%rbp), %rax\n    leave\n    ret\n"
            );
        }
        self.text.push_str(&s);
    }

    fn emit_array_drop(&mut self, id: usize, elem: &Ty, n: usize) {
        let size = 24 + 8 * n;
        if !is_owned(elem) || n == 0 {
            let s = if size <= 256 && size % 8 == 0 {
                format!(
                    "vtype_t{id}_drop:;{}ret\n\n",
                    arena_free_code(size as i64, "%rdi")
                )
            } else {
                format!(
                    "vtype_t{id}_drop:;{};jmp vice_obj_free\n\n",
                    self.imm_frag(size as i64, 0)
                )
            };
            self.text.push_str(&s);
            return;
        }
        let dc = self.drop_call(elem);
        let free_tail = if size <= 256 && size % 8 == 0 {
            format!("    mov -8(%rbp), %rdi\n{}    leave\n    ret\n", arena_free_code(size as i64, "%rdi"))
        } else {
            format!("    mov -8(%rbp), %rdi\n{}    call vice_obj_free\n    leave\n    ret\n", self.imm_frag(size as i64, 0))
        };
        let call_seq = if dc.typed {
            format!(
                "    subq $1, (%rdi)\n    jne .Ltdrop_{id}_skip\n    call {}\n.Ltdrop_{id}_skip:",
                dc.drop
            )
        } else {
            format!("    call {}", dc.label)
        };
        let s = format!(
            "vtype_t{id}_drop:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n    movq $0x0, -16(%rbp)\n.Ltdrop_{id}_loop:\n    cmpq ${n}, -16(%rbp)\n    jge .Ltdrop_{id}_free\n    mov -8(%rbp), %rax\n    mov -16(%rbp), %rcx\n    mov 0x18(%rax,%rcx,8), %rdi\n{}    incq -16(%rbp)\n    jmp .Ltdrop_{id}_loop\n.Ltdrop_{id}_free:\n{}",
            call_seq,
            free_tail
        );
        self.text.push_str(&s);
    }

    fn emit_array_clone(&mut self, id: usize, elem: &Ty, n: usize) {
        let size = 24 + 8 * n;
        let mut s = format!(
            "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x30, %rsp\n    mov %rdi, -8(%rbp)\n{}    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    mov %rax, -16(%rbp)\n    movq ${n}, 16(%rax)\n",
            self.imm_frag(size as i64, 1)
        );
        if n > 0 {
            let _ = writeln!(
                s,
                "    movq $0x0, -24(%rbp)\n.Ltclone_{id}_loop:\n    cmpq ${n}, -24(%rbp)\n    jge .Ltclone_{id}_done\n    mov -24(%rbp), %rcx"
            );
            if is_owned(elem) {
                let _ = writeln!(
                    s,
                    "    mov -8(%rbp), %rax\n    mov 0x18(%rax,%rcx,8), %rdi\n    call vice_dup\n    mov -24(%rbp), %rcx\n    mov -16(%rbp), %rdx\n    mov %rax, 0x18(%rdx,%rcx,8)"
                );
            } else {
                let _ = writeln!(
                    s,
                    "    mov -8(%rbp), %rax\n    mov 0x18(%rax,%rcx,8), %rdx\n    mov -16(%rbp), %rax\n    mov %rdx, 0x18(%rax,%rcx,8)"
                );
            }
            let _ = writeln!(s, "    incq -24(%rbp)\n    jmp .Ltclone_{id}_loop");
        }
        let _ = writeln!(
            s,
            ".Ltclone_{id}_done:\n    mov -16(%rbp), %rax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_vec_drop(&mut self, id: usize, elem: &Ty) {
        let owned = is_owned(elem);
        let dc = self.drop_call(elem);
        if owned {
            let is_string = matches!(elem, Ty::String);
            let call_seq = if dc.typed && is_string {
                format!(
                    "subq   $0x1,(%rdi)\njne .Ltdrop_{id}_skip\nmov    0x8(%rdi),%rsi\ncmp    $7,%rsi\nja .Ltdrop_{id}_flong\nmov    %rbp,(%rdi)\nmov    %rdi,%rbp\n.Ltdrop_{id}_skip:"
                )
            } else if dc.typed {
                format!(
                    "subq   $0x1,(%rdi)\njne .Ltdrop_{id}_skip\ncall {}\n.Ltdrop_{id}_skip:",
                    dc.drop
                )
            } else {
                format!("call {}", dc.label)
            };
            let cold = if dc.typed && is_string {
                format!(
                    ".Ltdrop_{id}_flong:;mov    %rbp,vice_free_lists+0x18(%rip)\nadd    $0x18,%rsi\nand    $-8,%rsi\ncmp    $0x100,%rsi\njbe .Ltdrop_{id}_fsmall\ncall vice_obj_free\njmp .Ltdrop_{id}_fresume\n.Ltdrop_{id}_fsmall:;mov    %rsi,%rcx\nshr    $0x3,%rcx\nlea    vice_free_lists(%rip),%r8\nmov    (%r8,%rcx,8),%rdx\nmov    %rdx,(%rdi)\nmov    %rdi,(%r8,%rcx,8)\n.Ltdrop_{id}_fresume:;mov    vice_free_lists+0x18(%rip),%rbp\njmp .Ltdrop_{id}_skip\n"
                )
            } else { String::new() };
            let s = format!(
                "vtype_t{id}_drop:;push   %rbx\npush   %r12\npush   %r13\npush   %r14\npush   %rbp\nmov    %rdi,%rbx\nmov    0x20(%rdi),%r12\nmov    0x10(%rdi),%r13\nxor    %r14d,%r14d\nmov    vice_free_lists+0x18(%rip),%rbp\n.Ltdrop_{id}_loop:;cmp    %r13,%r14\njge .Ltdrop_{id}_free_data\nmov    (%r12,%r14,8),%rdi\n{}\ninc    %r14\njmp .Ltdrop_{id}_loop\n.Ltdrop_{id}_free_data:;mov    %rbp,vice_free_lists+0x18(%rip)\nmov    %r12,%rdi\nmov    0x18(%rbx),%rsi\nshl    $3,%rsi\ncall vice_vec_release_data\n{}pop    %rbp\npop    %r14\npop    %r13\npop    %r12\npop    %rbx\nret\n{}\n",
                call_seq,
                arena_free_code(48, "%rbx"),
                cold
            );
            self.text.push_str(&s);
            return;
        }
        let mut s = format!(
            "vtype_t{id}_drop:;push   %rbp\nmov    %rsp,%rbp\nsub    $0x30,%rsp\nmov    %rdi,-0x8(%rbp)\nmov    0x20(%rdi),%rax\nmov    %rax,-0x20(%rbp)\n"
        );
        let _ = writeln!(
            s,
            ".Ltdrop_{id}_free_data:;mov    -0x20(%rbp),%rdi;mov    -0x8(%rbp),%rax;mov    0x18(%rax),%rsi;shl    $3,%rsi;call vice_vec_release_data;mov    -0x8(%rbp),%rdi\n{}leave\nret\n\n",
            arena_free_code(48, "%rdi")
        );
        self.text.push_str(&s);
    }


    fn emit_vec_clone(&mut self, id: usize, elem: &Ty) {
        let mut s = format!(
            "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x40, %rsp\n    mov %rdi, -8(%rbp)\n    mov $0x30, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    mov %rax, -16(%rbp)\n    mov -8(%rbp), %rcx\n    mov 0x10(%rcx), %rdx\n    mov %rdx, -24(%rbp)\n    mov %rdx, 16(%rax)\n    mov %rdx, 24(%rax)\n    mov 0x28(%rcx), %rdx\n    mov %rdx, 0x28(%rax)\n    movq $0x0, 0x20(%rax)\n    cmpq $0x0, -24(%rbp)\n    jle .Ltclone_{id}_done\n    mov -24(%rbp), %rdi\n    shl $3, %rdi\n    mov %rdi, %rsi\n    test $0x1fffff, %rsi\n    jne .Ltclone_{id}_aman\n    cmp $0x200000, %rsi\n    jb .Ltclone_{id}_aman\n    call vice_vec_big_alloc\n    jmp .Ltclone_{id}_adone\n.Ltclone_{id}_aman:\n    call malloc@PLT\n.Ltclone_{id}_adone:\n    mov %rax, -48(%rbp)\n    mov -16(%rbp), %rcx\n    mov %rax, 0x20(%rcx)\n    movq $0x0, -32(%rbp)\n.Ltclone_{id}_loop:\n    mov -32(%rbp), %rax\n    cmp -24(%rbp), %rax\n    jge .Ltclone_{id}_done\n    mov -8(%rbp), %rcx\n    mov 0x20(%rcx), %rdx\n    mov -32(%rbp), %rax\n    mov (%rdx,%rax,8), %rdi\n"
        );
        if is_owned(elem) {
            let _ = writeln!(s, "    call vice_dup");
        } else {
            let _ = writeln!(s, "    mov %rdi, %rax");
        }
        let _ = writeln!(
            s,
            "    mov -48(%rbp), %rdx\n    mov -32(%rbp), %rcx\n    mov %rax, (%rdx,%rcx,8)\n    incq -32(%rbp)\n    jmp .Ltclone_{id}_loop\n.Ltclone_{id}_done:\n    mov -16(%rbp), %rax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_map_drop(&mut self, id: usize, k: &Ty, v: &Ty) {
        let mut kdl = "vice_drop".to_string();
        let mut vdl = "vice_drop".to_string();
        let mut ktyped = false;
        let mut vtyped = false;
        let mut kdrop = "vice_drop".to_string();
        let mut vdrop = "vice_drop".to_string();
        if is_owned(k) {
            let dck = self.drop_call(k);
            kdl = dck.label;
            ktyped = dck.typed;
            kdrop = dck.drop;
        }
        if is_owned(v) {
            let dcv = self.drop_call(v);
            vdl = dcv.label;
            vtyped = dcv.typed;
            vdrop = dcv.drop;
        }
        let mut s = format!(
            "vtype_t{id}_drop:;cmp vice_mlk_map(%rip), %rdi;jne .Lmld_{id};movq $0, vice_mlk_map(%rip);.Lmld_{id}:;push %rbp\n    mov %rsp, %rbp\n    sub $0x30, %rsp\n    mov %rdi, -8(%rbp)\n    mov 0x20(%rdi), %rax\n    mov %rax, -32(%rbp)\n"
        );
        if is_owned(k) || is_owned(v) {
            let _ = writeln!(
                s,
                "    movq $0x0, -16(%rbp)\n    mov 0x10(%rdi), %rax\n    mov %rax, -24(%rbp)\n.Ltdrop_{id}_loop:\n    mov -16(%rbp), %rax\n    cmp -24(%rbp), %rax\n    jge .Ltdrop_{id}_free_data\n    mov -32(%rbp), %rdx\n    mov %rax, %rcx\n    shl $4, %rcx\n    add %rcx, %rdx"
            );
            if is_owned(k) {
                if ktyped {
                    let _ = writeln!(
                        s,
                        "    mov (%rdx), %rdi\n    subq $1, (%rdi)\n    jne .Ltdrop_{id}_kskip\n    call {kdrop}\n.Ltdrop_{id}_kskip:\n    mov -32(%rbp), %rdx\n    mov -16(%rbp), %rcx\n    shl $4, %rcx\n    add %rcx, %rdx"
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "    mov (%rdx), %rdi\n    call {kdl}\n    mov -32(%rbp), %rdx\n    mov -16(%rbp), %rcx\n    shl $4, %rcx\n    add %rcx, %rdx"
                    );
                }
            }
            if is_owned(v) {
                if vtyped {
                    let _ = writeln!(
                        s,
                        "    mov 8(%rdx), %rdi\n    subq $1, (%rdi)\n    jne .Ltdrop_{id}_vskip\n    call {vdrop}\n.Ltdrop_{id}_vskip:"
                    );
                } else {
                    let _ = writeln!(s, "    mov 8(%rdx), %rdi\n    call {vdl}");
                }
            }
            let _ = writeln!(s, "    incq -16(%rbp)\n    jmp .Ltdrop_{id}_loop");
        }
        let _ = writeln!(
            s,
            ".Ltdrop_{id}_free_data:\n    mov -32(%rbp), %rdi\n    call free@PLT\n    mov -8(%rbp), %rax\n    mov 0x40(%rax), %rdi\n    call free@PLT\n    mov -8(%rbp), %rdi\n{}    leave\n    ret",
            arena_free_code(80, "%rdi")
        );
        self.text.push_str(&s);
    }

    fn emit_map_clone(&mut self, id: usize, k: &Ty, v: &Ty) {
        let mut s = format!(
            "vtype_t{id}_clone:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x50, %rsp\n    mov %rdi, -8(%rbp)\n    incq vice_mget_epoch(%rip)\n    mov $0x50, %rdi\n    leaq vops_t{id}(%rip), %rsi\n    call vice_obj_new\n    mov %rax, -16(%rbp)\n    mov -8(%rbp), %rcx\n    mov 0x10(%rcx), %rdx\n    mov %rdx, -24(%rbp)\n    mov %rdx, 16(%rax)\n    mov %rdx, 24(%rax)\n    mov 0x28(%rcx), %rdx\n    mov %rdx, 0x28(%rax)\n    mov 0x30(%rcx), %rdx\n    mov %rdx, 0x30(%rax)\n    mov 0x38(%rcx), %rdx\n    mov %rdx, 0x38(%rax)\n    movq $0x0, 0x20(%rax)\n    movq $0x0, 0x40(%rax)\n    movq $0x0, 0x48(%rax)\n    cmpq $0x0, -24(%rbp)\n    jle .Ltclone_{id}_done\n    mov -24(%rbp), %rdi\n    shl $4, %rdi\n    call malloc@PLT\n    mov %rax, -48(%rbp)\n    mov -16(%rbp), %rcx\n    mov %rax, 0x20(%rcx)\n    mov -8(%rbp), %rcx\n    mov 0x48(%rcx), %rdx\n    test %rdx, %rdx\n    je .Ltclone_{id}_no_buckets\n    mov %rdx, -72(%rbp)\n    mov %rdx, %rdi\n    shl $2, %rdi\n    call malloc@PLT\n    mov -16(%rbp), %rcx\n    mov %rax, 0x40(%rcx)\n    mov -72(%rbp), %rdx\n    mov %rdx, 0x48(%rcx)\n    mov %rax, %rdi\n    mov -8(%rbp), %rcx\n    mov 0x40(%rcx), %rsi\n    mov -72(%rbp), %rdx\n    shl $2, %rdx\n    call memcpy@PLT\n.Ltclone_{id}_no_buckets:\n    movq $0x0, -32(%rbp)\n.Ltclone_{id}_loop:\n    mov -32(%rbp), %rax\n    cmp -24(%rbp), %rax\n    jge .Ltclone_{id}_done\n    mov -8(%rbp), %rcx\n    mov 0x20(%rcx), %rdx\n    mov -32(%rbp), %rax\n    shl $4, %rax\n    add %rax, %rdx\n    mov %rdx, -56(%rbp)\n    mov -48(%rbp), %rdx\n    mov -32(%rbp), %rax\n    shl $4, %rax\n    add %rax, %rdx\n    mov %rdx, -64(%rbp)\n"
        );
        let _ = writeln!(s, "    mov -56(%rbp), %rax\n    mov (%rax), %rcx");
        if is_owned(k) {
            let _ = writeln!(s, "    mov %rcx, %rdi\n    call vice_dup");
        } else {
            let _ = writeln!(s, "    mov %rcx, %rax");
        }
        let _ = writeln!(s, "    mov -64(%rbp), %rdx\n    mov %rax, (%rdx)");
        let _ = writeln!(s, "    mov -56(%rbp), %rax\n    mov 0x8(%rax), %rcx");
        if is_owned(v) {
            let _ = writeln!(s, "    mov %rcx, %rdi\n    call vice_dup");
        } else {
            let _ = writeln!(s, "    mov %rcx, %rax");
        }
        let _ = writeln!(
            s,
            "    mov -64(%rbp), %rdx\n    mov %rax, 0x8(%rdx)\n    incq -32(%rbp)\n    jmp .Ltclone_{id}_loop\n.Ltclone_{id}_done:\n    mov -16(%rbp), %rax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_struct_eq(&mut self, id: usize, fields: &[Ty]) {
        let mut s = format!(
            "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n"
        );
        for (i, f) in fields.iter().enumerate() {
            let fid = self.tid(f);
            let off = 16 + 8 * i;
            let _ = writeln!(
                s,
                "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}    call vtype_t{fid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false",
                self.fld_frag(off as i64, 1),
                self.fld_frag(off as i64, 2)
            );
        }
        let _ = writeln!(
            s,
            "    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_enum_eq(
        &mut self,
        id: usize,
        variants: &[(String, Vec<Ty>)],
        tagless: bool,
        compact: bool,
    ) {
        let mut s = String::new();
        if tagless {
            let payload_fields = variants
                .iter()
                .find(|(_, fs)| !fs.is_empty())
                .map(|(_, fs)| fs.clone())
                .unwrap_or_default();
            let base = if compact { 8i64 } else { 16i64 };
            let _ = writeln!(
                s,
                "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n    cmp %rsi, %rdi\n    je .Lteq_{id}_true\n    cmpq vsinglep_t{id}(%rip), %rdi\n    je .Lteq_{id}_false\n    cmpq vsinglep_t{id}(%rip), %rsi\n    je .Lteq_{id}_false"
            );
            for (j, f) in payload_fields.iter().enumerate() {
                let fid = self.tid(f);
                let off = base + 8 * j as i64;
                let _ = writeln!(
                    s,
                    "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}    call vtype_t{fid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false",
                    self.fld_frag(off, 1),
                    self.fld_frag(off, 2)
                );
            }
            let _ = writeln!(
                s,
                "    jmp .Lteq_{id}_true\n.Lteq_{id}_true:\n    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
            );
        } else {
            let tagoff = 8i64;
            let base = if compact { 16i64 } else { 24i64 };
            let _ = writeln!(
                s,
                "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n    mov {tagoff}(%rdi), %rax\n    cmp {tagoff}(%rsi), %rax\n    jne .Lteq_{id}_false\n    cmp $0x0, %rax\n    je .Lteq_{id}_v0"
            );
            for i in 1..variants.len() {
                let _ = writeln!(s, "    cmpq ${i}, %rax\n    je .Lteq_{id}_v{i}");
            }
            let _ = writeln!(s, "    jmp .Lteq_{id}_false");
            for (i, (_, fields)) in variants.iter().enumerate() {
                let _ = writeln!(s, ".Lteq_{id}_v{i}:");
                for (j, f) in fields.iter().enumerate() {
                    let fid = self.tid(f);
                    let off = base + 8 * j as i64;
                    let _ = writeln!(
                        s,
                        "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}    call vtype_t{fid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false",
                        self.fld_frag(off, 1),
                        self.fld_frag(off, 2)
                    );
                }
                let _ = writeln!(s, "    jmp .Lteq_{id}_true");
            }
            let _ = writeln!(
                s,
                ".Lteq_{id}_true:\n    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
            );
        }
        self.text.push_str(&s);
    }

    fn emit_array_eq(&mut self, id: usize, elem: &Ty, n: usize) {
        let eid = self.tid(elem);
        let mut s = format!(
            "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x30, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n"
        );
        if n > 0 {
            let _ = writeln!(
                s,
                "    movq $0x0, -24(%rbp)\n.Lteq_{id}_loop:\n    cmpq ${n}, -24(%rbp)\n    jge .Lteq_{id}_true\n    mov -8(%rbp), %rax\n    mov -24(%rbp), %rcx\n    mov 0x18(%rax,%rcx,8), %rdi\n    mov -16(%rbp), %rax\n    mov 0x18(%rax,%rcx,8), %rsi\n    call vtype_t{eid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false\n    incq -24(%rbp)\n    jmp .Lteq_{id}_loop"
            );
        }
        let _ = writeln!(
            s,
            ".Lteq_{id}_true:\n    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_vec_eq(&mut self, id: usize, elem: &Ty) {
        let eid = self.tid(elem);
        let s = format!(
            "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x30, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n    mov 0x10(%rdi), %rax\n    cmp 0x10(%rsi), %rax\n    jne .Lteq_{id}_false\n    mov %rax, -24(%rbp)\n    movq $0x0, -32(%rbp)\n.Lteq_{id}_loop:\n    mov -32(%rbp), %rax\n    cmp -24(%rbp), %rax\n    jge .Lteq_{id}_true\n    mov -8(%rbp), %rcx\n    mov 0x20(%rcx), %rdx\n    mov (%rdx,%rax,8), %rdi\n    mov -16(%rbp), %rcx\n    mov 0x20(%rcx), %rdx\n    mov (%rdx,%rax,8), %rsi\n    call vtype_t{eid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false\n    incq -32(%rbp)\n    jmp .Lteq_{id}_loop\n.Lteq_{id}_true:\n    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }

    fn emit_map_eq(&mut self, id: usize, k: &Ty, v: &Ty) {
        let kid = self.tid(k);
        let vid = self.tid(v);
        let s = format!(
            "vtype_t{id}_eq:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x40, %rsp\n    mov %rdi, -8(%rbp)\n    mov %rsi, -16(%rbp)\n    mov 0x10(%rdi), %rax\n    cmp 0x10(%rsi), %rax\n    jne .Lteq_{id}_false\n    mov %rax, -24(%rbp)\n    movq $0x0, -32(%rbp)\n.Lteq_{id}_loop:\n    mov -32(%rbp), %rax\n    cmp -24(%rbp), %rax\n    jge .Lteq_{id}_true\n    mov %rax, %rcx\n    shl $4, %rcx\n    mov -8(%rbp), %rdx\n    mov 0x20(%rdx), %r8\n    add %rcx, %r8\n    mov %r8, -40(%rbp)\n    mov -16(%rbp), %rdx\n    mov 0x20(%rdx), %r9\n    add %rcx, %r9\n    mov %r9, -48(%rbp)\n    mov -40(%rbp), %rax\n    mov (%rax), %rdi\n    mov -48(%rbp), %rax\n    mov (%rax), %rsi\n    call vtype_t{kid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false\n    mov -40(%rbp), %rax\n    mov 0x8(%rax), %rdi\n    mov -48(%rbp), %rax\n    mov 0x8(%rax), %rsi\n    call vtype_t{vid}_eq\n    test %rax, %rax\n    je .Lteq_{id}_false\n    incq -32(%rbp)\n    jmp .Lteq_{id}_loop\n.Lteq_{id}_true:\n    mov $0x1, %eax\n    leave\n    ret\n.Lteq_{id}_false:\n    xor %eax, %eax\n    leave\n    ret\n"
        );
        self.text.push_str(&s);
    }
}

impl<'a> Emitter<'a> {
    fn emit_closure_helpers(&mut self) {
        let mut ids: Vec<u32> = self.closures.keys().copied().collect();
        ids.sort_unstable();
        for lid in ids {
            let caps = self
                .closures
                .get(&lid)
                .map(|(_, caps)| caps.clone())
                .unwrap_or_default();
            let size = 24 + 8 * caps.len();
            let _ = writeln!(
                self.rodata,
                ".section .data\n.align 8\nvops_lambda_{lid}:\n    .quad vice_dup\n    .quad vice_drop\n    .quad lambda_clone_{lid}\n    .quad lambda_eq_{lid}\n    .quad lambda_drop_{lid}\n.section .rodata"
            );
            let mut parts = format!(
                "lambda_drop_{lid}:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x10, %rsp\n    mov %rdi, -8(%rbp)\n"
            );
            for (i, f) in caps.iter().enumerate() {
                if is_owned(f) {
                    let dc = self.drop_call(f);
                    let off = 24 + 8 * i;
                    let _ = writeln!(
                        parts,
                        "    mov -8(%rbp), %rax\n{}    call {}",
                        self.fld_frag(off as i64, 1),
                        dc.label
                    );
                }
            }
            let _ = writeln!(
                parts,
                "    mov -8(%rbp), %rdi\n{}    call vice_obj_free\n    leave\n    ret\n",
                self.imm_frag(size as i64, 0)
            );
            let _ = writeln!(
                parts,
                "lambda_clone_{lid}:\n    push %rbp\n    mov %rsp, %rbp\n    sub $0x20, %rsp\n    mov %rdi, -8(%rbp)\n{}    leaq vops_lambda_{lid}(%rip), %rsi\n    call vice_obj_new\n    mov %rax, -16(%rbp)\n    mov -8(%rbp), %rcx\n    mov 0x10(%rcx), %rdx\n    mov %rdx, 16(%rax)",
                self.imm_frag(size as i64, 1)
            );
            for (i, f) in caps.iter().enumerate() {
                let off = 24 + 8 * i;
                if is_owned(f) {
                    let _ = writeln!(
                        parts,
                        "    mov -8(%rbp), %rax\n{}    call vice_dup\n    mov -16(%rbp), %rcx\n{}",
                        self.fld_frag(off as i64, 1),
                        self.fld_frag(off as i64, 4)
                    );
                } else {
                    let _ = writeln!(
                        parts,
                        "    mov -8(%rbp), %rax\n{}    mov -16(%rbp), %rax\n{}",
                        self.fld_frag(off as i64, 3),
                        self.fld_frag(off as i64, 5)
                    );
                }
            }
            let _ = writeln!(
                parts,
                "    mov -16(%rbp), %rax\n    leave\n    ret\n\nlambda_eq_{lid}:\n    xor %eax, %eax\n    ret\n"
            );
            self.text.push_str(&parts);
        }
    }
}
