use std::collections::{HashMap, HashSet, VecDeque};

use crate::ast::*;
use crate::checker::{is_builtin_fn, is_mutating_builtin};
use crate::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(pub u32);

impl Slot {
    pub fn idx(self) -> usize {
        self.0 as usize
    }
}

pub type BlockId = usize;

#[derive(Clone, Debug, Default)]
pub struct Layouts {
    pub structs: HashMap<String, Vec<Ty>>,
    pub enums: HashMap<String, Vec<(String, Vec<Ty>)>>,
}

impl Layouts {
    pub fn struct_fields(&self, name: &str) -> Option<Vec<Ty>> {
        self.structs.get(name).cloned()
    }

    pub fn enum_variants(&self, name: &str, type_args: &[Ty]) -> Option<Vec<(String, Vec<Ty>)>> {
        if name == "Option" {
            let t = type_args.first()?.clone();
            return Some(vec![("Some".into(), vec![t]), ("None".into(), Vec::new())]);
        }
        if name == "Result" {
            let t = type_args.first()?.clone();
            let e = type_args.get(1)?.clone();
            return Some(vec![("Ok".into(), vec![t]), ("Err".into(), vec![e])]);
        }
        self.enums.get(name).cloned()
    }

    /// Returns `(unit_variant_index, payload_variant_index, payload_fields)` for enums
    /// optimized to a tagless two-variant representation (one unit variant + one payload variant).
    pub fn enum_tagless_info(
        &self,
        name: &str,
        type_args: &[Ty],
    ) -> Option<(usize, usize, Vec<Ty>)> {
        let variants = self.enum_variants(name, type_args)?;
        if variants.len() != 2 {
            return None;
        }
        let e0 = variants[0].1.is_empty();
        let e1 = variants[1].1.is_empty();
        if e0 && !e1 {
            Some((0, 1, variants[1].1.clone()))
        } else if !e0 && e1 {
            Some((1, 0, variants[0].1.clone()))
        } else {
            None
        }
    }

    pub fn enum_payload_offset(&self, name: &str, type_args: &[Ty], variant_idx: usize) -> usize {
        let compact = enum_compact(name);
        if let Some((_, payload_idx, _)) = self.enum_tagless_info(name, type_args) {
            if variant_idx == payload_idx {
                if compact { 8 } else { 16 }
            } else if compact {
                16
            } else {
                24
            }
        } else if compact {
            16
        } else {
            24
        }
    }
}

pub fn call_borrows(callee: &str) -> bool {
    if callee.starts_with("__mg_raw_") || callee.starts_with("__mg_val_") {
        return true;
    }
    is_builtin_fn(callee) && !is_mutating_builtin(callee)
}

pub fn uses_typed_drop(ty: &Ty) -> bool {
    !matches!(ty, Ty::Fn(_, _)) && is_owned(ty)
}

pub fn enum_compact(name: &str) -> bool {
    name != "Option" && name != "Result"
}

pub fn is_owned(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::String
            | Ty::Struct(_, _)
            | Ty::Enum(_, _)
            | Ty::Array(_, _)
            | Ty::Vec(_)
            | Ty::Map(_, _)
            | Ty::Fn(_, _)
    )
}

#[derive(Clone, Debug)]
pub struct IrProgram {
    pub funcs: Vec<IrFunc>,
    pub layouts: Layouts,
}

#[derive(Clone, Debug)]
pub struct IrFunc {
    pub name: String,
    /// Parameter slots are the first `params.len()` slots (in declaration order).
    pub params: Vec<Slot>,
    pub ret: Ty,
    pub slots: Vec<Ty>,
    pub blocks: Vec<BasicBlock>,
    pub entry: BlockId,
}

#[derive(Clone, Debug, Default)]
pub struct BasicBlock {
    pub instructions: Vec<Inst>,
    pub terminator: Option<Terminator>,
}

#[derive(Clone, Debug)]
pub enum Inst {
    ConstInt { dst: Slot, val: i64 },
    ConstFloat { dst: Slot, val: f64 },
    ConstBool { dst: Slot, val: bool },
    ConstUnit { dst: Slot },
    ConstStr { dst: Slot, bytes: String },
    Mov { dst: Slot, src: Slot },
    /// Owned copy: increments RC and copies the handle into a new owner.
    Dup { dst: Slot, src: Slot },
    /// Releases one owned reference.
    Drop { slot: Slot },
    Unary { dst: Slot, op: UnOp, src: Slot, operand_ty: Ty },
    Binary { dst: Slot, op: BinOp, lhs: Slot, rhs: Slot, operand_ty: Ty, span: Span },
    Call { dst: Slot, callee: String, args: Vec<Slot>, ret_ty: Ty, span: Span },
    MutCall {
        dst: Slot,
        recv_in: Slot,
        recv_out: Slot,
        op: String,
        args: Vec<Slot>,
        recv_ty: Ty,
        ret_ty: Ty,
        span: Span,
    },
    Print { arg: Slot, ty: Ty, stderr: bool },
    MakeClosure {
        dst: Slot,
        lambda_name: String,
        lambda_id: u32,
        capture_tys: Vec<Ty>,
        captures: Vec<Slot>,
    },
    CallClosure {
        dst: Slot,
        closure: Slot,
        args: Vec<Slot>,
        ret_ty: Ty,
        span: Span,
    },
    MakeStruct { dst: Slot, name: String, args: Vec<Slot> },
    MakeEnum { dst: Slot, enum_name: String, type_args: Vec<Ty>, variant_idx: usize, args: Vec<Slot> },
    MakeArray { dst: Slot, elem_ty: Ty, elems: Vec<Slot> },
    ArrayRepeat { dst: Slot, elem_ty: Ty, count: usize, elem: Slot },
    VecNew { dst: Slot, elem_ty: Ty },
    VecWithCapacity { dst: Slot, elem_ty: Ty, cap: Slot, span: Span },
    MapNew { dst: Slot, key_ty: Ty, val_ty: Ty },
    LoadField { dst: Slot, obj: Slot, offset: usize, ty: Ty },
    LoadTag { dst: Slot, obj: Slot },
    StoreField { dst: Slot, obj: Slot, offset: usize, field_ty: Ty, value: Slot },
    LoadIndex { dst: Slot, obj: Slot, index: Slot, elem_ty: Ty, is_vec: bool, span: Span },
    StoreIndex {
        dst: Slot,
        obj: Slot,
        index: Slot,
        elem_ty: Ty,
        is_vec: bool,
        value: Slot,
        span: Span,
    },
    UnpackStruct { obj: Slot, offset: usize, size: usize, dsts: Vec<Slot> },
}

#[derive(Clone, Debug)]
pub enum Terminator {
    Jmp(BlockId),
    Br { cond: Slot, then_block: BlockId, else_block: BlockId },
    Ret { value: Option<Slot>, ty: Ty },
    Unreachable,
}

impl IrProgram {
    pub fn verify(&self) -> Result<(), String> {
        for f in &self.funcs {
            if f.blocks.is_empty() {
                return Err(format!("`{}`: no blocks", f.name));
            }
            if f.entry >= f.blocks.len() {
                return Err(format!("`{}`: bad entry block", f.name));
            }
            let check_slot = |slot: Slot, what: &str| -> Result<(), String> {
                if slot.idx() >= f.slots.len() {
                    Err(format!("`{}`: {what} references out-of-range slot {}", f.name, slot.0))
                } else {
                    Ok(())
                }
            };
            for (i, slot) in f.params.iter().enumerate() {
                if *slot != Slot(i as u32) || i >= f.slots.len() {
                    return Err(format!("`{}`: parameter slot layout mismatch at {i}", f.name));
                }
            }
            for (bi, b) in f.blocks.iter().enumerate() {
                let term = b
                    .terminator
                    .as_ref()
                    .ok_or_else(|| format!("`{}`: block {bi} has no terminator", f.name))?;
                match term {
                    Terminator::Jmp(t) => {
                        if *t >= f.blocks.len() {
                            return Err(format!("`{}`: block {bi} jmp out of range", f.name));
                        }
                    }
                    Terminator::Br { cond, then_block, else_block } => {
                        check_slot(*cond, "branch condition")?;
                        require_ty(f, *cond, &Ty::Bool)?;
                        if *then_block >= f.blocks.len() || *else_block >= f.blocks.len() {
                            return Err(format!("`{}`: block {bi} branch target out of range", f.name));
                        }
                    }
                    Terminator::Ret { value, ty } => {
                        if *ty != f.ret {
                            return Err(format!("`{}`: block {bi} return type mismatch", f.name));
                        }
                        if let Some(v) = value {
                            check_slot(*v, "return value")?;
                            if f.slots[v.idx()] != *ty {
                                return Err(format!("`{}`: block {bi} return slot type mismatch", f.name));
                            }
                        } else if *ty != Ty::Unit {
                            return Err(format!("`{}`: block {bi} missing return value", f.name));
                        }
                    }
                    Terminator::Unreachable => {}
                }
                for inst in &b.instructions {
                    if let Some(d) = inst.dst() {
                        check_slot(d, "instruction destination")?;
                    }
                    match inst {
                        Inst::ConstInt { dst, .. } => require_ty(f, *dst, &Ty::I64)?,
                        Inst::ConstFloat { dst, .. } => require_ty(f, *dst, &Ty::F64)?,
                        Inst::ConstBool { dst, .. } => require_ty(f, *dst, &Ty::Bool)?,
                        Inst::ConstUnit { dst, .. } => require_ty(f, *dst, &Ty::Unit)?,
                        Inst::ConstStr { dst, .. } => require_ty(f, *dst, &Ty::String)?,
                        Inst::Mov { dst, src } => {
                            check_slot(*src, "mov source")?;
                            if f.slots[dst.idx()] != f.slots[src.idx()] {
                                return Err(format!("`{}`: mov type mismatch", f.name));
                            }
                        }
                        Inst::Dup { dst, src } => {
                            check_slot(*src, "dup source")?;
                            if !is_owned(&f.slots[dst.idx()]) || !is_owned(&f.slots[src.idx()]) {
                                return Err(format!("`{}`: dup on non-owned type", f.name));
                            }
                            if f.slots[dst.idx()] != f.slots[src.idx()] {
                                return Err(format!("`{}`: dup type mismatch", f.name));
                            }
                        }
                        Inst::Drop { slot } => {
                            check_slot(*slot, "drop")?;
                            if !is_owned(&f.slots[slot.idx()]) {
                                return Err(format!("`{}`: drop on non-owned type", f.name));
                            }
                        }
                        Inst::Unary { dst, src, operand_ty, .. } => {
                            check_slot(*src, "unary source")?;
                            require_ty(f, *src, operand_ty)?;
                            require_ty(f, *dst, operand_ty)?;
                        }
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. } => {
                            check_slot(*lhs, "binary lhs")?;
                            check_slot(*rhs, "binary rhs")?;
                            require_ty(f, *lhs, operand_ty)?;
                            require_ty(f, *rhs, operand_ty)?;
                            let expected = match op {
                                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
                                | BinOp::And | BinOp::Or => Ty::Bool,
                                BinOp::Rem | BinOp::RemPos | BinOp::RemPosFold | BinOp::AddNonWrap => Ty::I64,
                                BinOp::Add if *operand_ty == Ty::String => Ty::String,
                                _ => operand_ty.clone(),
                            };
                            require_ty(f, *dst, &expected)?;
                        }
                        Inst::Call { dst, args, ret_ty, .. } => {
                            for a in args {
                                check_slot(*a, "call argument")?;
                            }
                            require_ty(f, *dst, ret_ty)?;
                        }
                        Inst::MutCall { dst, recv_in, recv_out, args, recv_ty, ret_ty, .. } => {
                            check_slot(*recv_in, "mutcall recv")?;
                            check_slot(*recv_out, "mutcall recv out")?;
                            require_ty(f, *recv_in, recv_ty)?;
                            require_ty(f, *recv_out, recv_ty)?;
                            for a in args {
                                check_slot(*a, "mutcall argument")?;
                            }
                            require_ty(f, *dst, ret_ty)?;
                        }
                        Inst::Print { arg, ty, .. } => {
                            check_slot(*arg, "print arg")?;
                            require_ty(f, *arg, ty)?;
                        }
                        Inst::MakeClosure { dst, capture_tys, captures, .. } => {
                            if !matches!(f.slots[dst.idx()], Ty::Fn(_, _)) {
                                return Err(format!("`{}`: closure destination is not a function type", f.name));
                            }
                            if capture_tys.len() != captures.len() {
                                return Err(format!("`{}`: closure capture count mismatch", f.name));
                            }
                            for (t, c) in capture_tys.iter().zip(captures.iter()) {
                                check_slot(*c, "closure capture")?;
                                require_ty(f, *c, t)?;
                            }
                        }
                        Inst::CallClosure { dst, closure, args, ret_ty, .. } => {
                            check_slot(*closure, "closure call target")?;
                            let Ty::Fn(params, ret) = &f.slots[closure.idx()] else {
                                return Err(format!("`{}`: call target is not a function", f.name));
                            };
                            if params.len() != args.len() {
                                return Err(format!("`{}`: closure argument count mismatch", f.name));
                            }
                            for (p, a) in params.iter().zip(args.iter()) {
                                check_slot(*a, "closure argument")?;
                                require_ty(f, *a, p)?;
                            }
                            if **ret != *ret_ty {
                                return Err(format!("`{}`: closure return type mismatch", f.name));
                            }
                            require_ty(f, *dst, ret_ty)?;
                        }
                        Inst::MakeStruct { dst, name, args } => {
                            require_ty(f, *dst, &Ty::Struct(name.clone(), Vec::new()))?;
                            for a in args {
                                check_slot(*a, "struct field")?;
                            }
                        }
                        Inst::MakeEnum { dst, enum_name, type_args, args, .. } => {
                            require_ty(f, *dst, &Ty::Enum(enum_name.clone(), type_args.clone()))?;
                            for a in args {
                                check_slot(*a, "enum field")?;
                            }
                        }
                        Inst::MakeArray { dst, elem_ty, elems } => {
                            require_ty(f, *dst, &Ty::Array(Box::new(elem_ty.clone()), elems.len()))?;
                            for e in elems {
                                check_slot(*e, "array element")?;
                                require_ty(f, *e, elem_ty)?;
                            }
                        }
                        Inst::ArrayRepeat { dst, elem_ty, count, elem } => {
                            require_ty(f, *dst, &Ty::Array(Box::new(elem_ty.clone()), *count))?;
                            check_slot(*elem, "array repeat element")?;
                            require_ty(f, *elem, elem_ty)?;
                        }
                        Inst::VecNew { dst, elem_ty } => {
                            require_ty(f, *dst, &Ty::Vec(Box::new(elem_ty.clone())))?;
                        }
                        Inst::VecWithCapacity { dst, elem_ty, cap, .. } => {
                            require_ty(f, *dst, &Ty::Vec(Box::new(elem_ty.clone())))?;
                            check_slot(*cap, "capacity")?;
                            require_ty(f, *cap, &Ty::I64)?;
                        }
                        Inst::MapNew { dst, key_ty, val_ty } => {
                            require_ty(f, *dst, &Ty::Map(Box::new(key_ty.clone()), Box::new(val_ty.clone())))?;
                        }
                        Inst::LoadField { dst, obj, ty, .. } => {
                            check_slot(*obj, "field object")?;
                            require_ty(f, *dst, ty)?;
                        }
                        Inst::LoadTag { dst, obj } => {
                            check_slot(*obj, "tag object")?;
                            require_ty(f, *dst, &Ty::I64)?;
                        }
                        Inst::StoreField { dst, obj, field_ty, value, .. } => {
                            check_slot(*obj, "store object")?;
                            check_slot(*value, "store value")?;
                            require_ty(f, *value, field_ty)?;
                            if f.slots[dst.idx()] != f.slots[obj.idx()] {
                                return Err(format!("`{}`: store result type mismatch", f.name));
                            }
                        }
                        Inst::LoadIndex { dst, obj, index, elem_ty, .. } => {
                            check_slot(*obj, "index object")?;
                            check_slot(*index, "index")?;
                            require_ty(f, *index, &Ty::I64)?;
                            require_ty(f, *dst, elem_ty)?;
                        }
                        Inst::StoreIndex { dst, obj, index, elem_ty, value, .. } => {
                            check_slot(*obj, "store index object")?;
                            check_slot(*index, "store index")?;
                            require_ty(f, *index, &Ty::I64)?;
                            check_slot(*value, "store index value")?;
                            require_ty(f, *value, elem_ty)?;
                            if f.slots[dst.idx()] != f.slots[obj.idx()] {
                                return Err(format!("`{}`: store index result type mismatch", f.name));
                            }
                        }
                        Inst::UnpackStruct { obj, dsts, .. } => {
                            check_slot(*obj, "unpack object")?;
                            for d in dsts {
                                check_slot(*d, "unpack field")?;
                                if *d == *obj {
                                    return Err(format!("`{}`: unpack field aliases object", f.name));
                                }
                            }
                        }
                    }
                }
            }
            verify_ownership(f).map_err(|e| format!("`{}`: {e}", f.name))?;
        }
        Ok(())
    }
}

fn require_ty(f: &IrFunc, slot: Slot, ty: &Ty) -> Result<(), String> {
    if slot.idx() >= f.slots.len() || f.slots[slot.idx()] != *ty {
        Err(format!(
            "`{}`: slot {} has wrong type (expected {})",
            f.name,
            slot.0,
            ty.name()
        ))
    } else {
        Ok(())
    }
}

fn verify_ownership(f: &IrFunc) -> Result<(), String> {
    let mut initial = vec![false; f.slots.len()];
    for &p in &f.params {
        if is_owned(&f.slots[p.idx()]) {
            initial[p.idx()] = true;
        }
    }
    let mut in_states: Vec<Option<Vec<bool>>> = vec![None; f.blocks.len()];
    in_states[f.entry] = Some(initial);
    let mut work = VecDeque::new();
    work.push_back(f.entry);

    while let Some(bi) = work.pop_front() {
        let mut state = in_states[bi].clone().unwrap();
        let block = &f.blocks[bi];
        for (ii, inst) in block.instructions.iter().enumerate() {
            apply_ownership(f, inst, &mut state)
                .map_err(|e| format!("block {bi} instruction {ii}: {e}"))?;
        }
        match block.terminator.as_ref().unwrap() {
            Terminator::Jmp(target) => {
                merge_state(*target, &state, &mut in_states, &mut work)?;
            }
            Terminator::Br { then_block, else_block, .. } => {
                merge_state(*then_block, &state, &mut in_states, &mut work)?;
                merge_state(*else_block, &state, &mut in_states, &mut work)?;
            }
            Terminator::Ret { value, ty } => {
                if is_owned(ty) {
                    let v = value.ok_or_else(|| format!("block {bi}: owned return without value"))?;
                    require_owned(&state, v).map_err(|e| format!("block {bi} return: {e}"))?;
                    state[v.idx()] = false;
                } else if let Some(v) = value {
                    if is_owned(&f.slots[v.idx()]) {
                        return Err(format!("block {bi}: owned value returned as scalar"));
                    }
                }
                if let Some(slot) = state.iter().position(|&owned| owned) {
                    return Err(format!("block {bi}: return leaks owned slot {slot}"));
                }
            }
            Terminator::Unreachable => {}
        }
    }
    Ok(())
}

fn merge_state(
    target: BlockId,
    state: &[bool],
    in_states: &mut [Option<Vec<bool>>],
    work: &mut VecDeque<BlockId>,
) -> Result<(), String> {
    match &in_states[target] {
        None => {
            in_states[target] = Some(state.to_vec());
            work.push_back(target);
        }
        Some(prev) => {
            if prev != state {
                let slot = prev
                    .iter()
                    .zip(state)
                    .position(|(a, b)| a != b)
                    .unwrap_or(0);
                return Err(format!("ownership state mismatch at block {target} slot {slot}"));
            }
        }
    }
    Ok(())
}

fn define_owned(state: &mut [bool], slot: Slot) -> Result<(), String> {
    if state[slot.idx()] {
        return Err(format!("slot {} overwritten while already owned", slot.0));
    }
    state[slot.idx()] = true;
    Ok(())
}

fn require_owned(state: &[bool], slot: Slot) -> Result<(), String> {
    if state[slot.idx()] {
        Ok(())
    } else {
        Err(format!("slot {} used without ownership", slot.0))
    }
}

fn consume(state: &mut [bool], f: &IrFunc, slot: Slot) -> Result<(), String> {
    if is_owned(&f.slots[slot.idx()]) {
        require_owned(state, slot)?;
        state[slot.idx()] = false;
    }
    Ok(())
}

fn apply_ownership(f: &IrFunc, inst: &Inst, state: &mut [bool]) -> Result<(), String> {
    match inst {
        Inst::ConstStr { dst, .. }
        | Inst::VecNew { dst, .. }
        | Inst::MapNew { dst, .. } => define_owned(state, *dst),
        Inst::VecWithCapacity { dst, .. } => define_owned(state, *dst),
        Inst::Mov { dst, src } => {
            if is_owned(&f.slots[dst.idx()]) {
                if dst == src {
                    require_owned(state, *src)?;
                } else {
                    require_owned(state, *src)?;
                    state[src.idx()] = false;
                    define_owned(state, *dst)?;
                }
            }
            Ok(())
        }
        Inst::Dup { dst, src } => {
            require_owned(state, *src)?;
            define_owned(state, *dst)
        }
        Inst::Drop { slot } => {
            require_owned(state, *slot)?;
            state[slot.idx()] = false;
            Ok(())
        }
        Inst::Call { dst, callee, args, ret_ty, .. } => {
            if call_borrows(callee) {
                for &a in args {
                    if is_owned(&f.slots[a.idx()]) {
                        require_owned(state, a)?;
                    }
                }
            } else {
                for &a in args {
                    consume(state, f, a)?;
                }
            }
            if is_owned(ret_ty) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::MutCall { dst, recv_in, recv_out, args, recv_ty, ret_ty, .. } => {
            consume(state, f, *recv_in)?;
            for &a in args {
                consume(state, f, a)?;
            }
            if is_owned(recv_ty) {
                define_owned(state, *recv_out)?;
            }
            if is_owned(ret_ty) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::Print { arg, .. } | Inst::LoadTag { obj: arg, .. } => {
            if is_owned(&f.slots[arg.idx()]) {
                require_owned(state, *arg)?;
            }
            Ok(())
        }
        Inst::LoadField { dst, obj, ty, .. } => {
            if is_owned(&f.slots[obj.idx()]) {
                require_owned(state, *obj)?;
            }
            if is_owned(ty) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::LoadIndex { dst, obj, elem_ty, .. } => {
            if is_owned(&f.slots[obj.idx()]) {
                require_owned(state, *obj)?;
            }
            if is_owned(elem_ty) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::StoreField { dst, obj, value, .. } => {
            consume(state, f, *obj)?;
            consume(state, f, *value)?;
            define_owned(state, *dst)
        }
        Inst::StoreIndex { dst, obj, value, .. } => {
            consume(state, f, *obj)?;
            consume(state, f, *value)?;
            define_owned(state, *dst)
        }
        Inst::MakeClosure { dst, capture_tys, captures, .. } => {
            for (t, c) in capture_tys.iter().zip(captures.iter()) {
                if is_owned(t) {
                    consume(state, f, *c)?;
                }
            }
            define_owned(state, *dst)
        }
        Inst::CallClosure { dst, closure, args, ret_ty, .. } => {
            if is_owned(&f.slots[closure.idx()]) {
                require_owned(state, *closure)?;
            }
            for &a in args {
                consume(state, f, a)?;
            }
            if is_owned(ret_ty) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::MakeStruct { dst, args, .. } | Inst::MakeEnum { dst, args, .. } => {
            for &a in args {
                consume(state, f, a)?;
            }
            define_owned(state, *dst)
        }
        Inst::MakeArray { dst, elems, .. } => {
            for &e in elems {
                consume(state, f, e)?;
            }
            define_owned(state, *dst)
        }
        Inst::ArrayRepeat { dst, elem, .. } => {
            consume(state, f, *elem)?;
            define_owned(state, *dst)
        }
        Inst::Unary { src, operand_ty, .. } => {
            if is_owned(operand_ty) {
                require_owned(state, *src)?;
            }
            Ok(())
        }
        Inst::Binary { dst, lhs, rhs, operand_ty, .. } => {
            if is_owned(operand_ty) {
                require_owned(state, *lhs)?;
                if rhs != lhs {
                    require_owned(state, *rhs)?;
                }
            }
            if is_owned(&f.slots[dst.idx()]) {
                define_owned(state, *dst)?;
            }
            Ok(())
        }
        Inst::UnpackStruct { obj, dsts, .. } => {
            consume(state, f, *obj)?;
            for &d in dsts {
                if is_owned(&f.slots[d.idx()]) {
                    define_owned(state, d)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

impl Inst {
    pub fn dst(&self) -> Option<Slot> {
        match self {
            Inst::ConstInt { dst, .. }
            | Inst::ConstFloat { dst, .. }
            | Inst::ConstBool { dst, .. }
            | Inst::ConstUnit { dst, .. }
            | Inst::ConstStr { dst, .. }
            | Inst::Mov { dst, .. }
            | Inst::Dup { dst, .. }
            | Inst::Unary { dst, .. }
            | Inst::Binary { dst, .. }
            | Inst::Call { dst, .. }
            | Inst::MutCall { dst, .. }
            | Inst::MakeClosure { dst, .. }
            | Inst::CallClosure { dst, .. }
            | Inst::MakeStruct { dst, .. }
            | Inst::MakeEnum { dst, .. }
            | Inst::MakeArray { dst, .. }
            | Inst::ArrayRepeat { dst, .. }
            | Inst::VecNew { dst, .. }
            | Inst::VecWithCapacity { dst, .. }
            | Inst::MapNew { dst, .. }
            | Inst::LoadField { dst, .. }
            | Inst::LoadTag { dst, .. }
            | Inst::StoreField { dst, .. }
            | Inst::LoadIndex { dst, .. }
            | Inst::StoreIndex { dst, .. } => Some(*dst),
            Inst::Drop { .. } | Inst::Print { .. } | Inst::UnpackStruct { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Binding {
    slot: Slot,
}

pub fn layouts_from_program(prog: &Program) -> Layouts {
    let mut layouts = Layouts::default();
    layouts.structs.insert(
        "RunResult".into(),
        vec![Ty::I64, Ty::String, Ty::String],
    );
    for item in &prog.items {
        match item {
            Item::Struct(s) if s.type_params.is_empty() => {
                layouts
                    .structs
                    .insert(s.name.clone(), s.fields.iter().map(|(_, t, _)| t.clone()).collect());
            }
            Item::Enum(e) if e.type_params.is_empty() => {
                layouts.enums.insert(
                    e.name.clone(),
                    e.variants
                        .iter()
                        .map(|v| (v.name.clone(), v.fields.clone()))
                        .collect(),
                );
            }
            _ => {}
        }
    }
    layouts
}

fn si_type_ok(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::I64
            | Ty::Bool
            | Ty::String
            | Ty::Struct(_, _)
            | Ty::Enum(_, _)
            | Ty::Array(_, _)
            | Ty::Vec(_)
            | Ty::Map(_, _)
            | Ty::Fn(_, _)
    )
}

fn si_qualifies(f: &IrFunc) -> bool {
    if !si_type_ok(&f.ret) {
        return false;
    }
    let params = &f.params;
    if params.is_empty() || params.len() > 4 {
        return false;
    }
    for t in &f.slots {
        if !si_type_ok(t) {
            return false;
        }
    }
    let blocks = &f.blocks;
    let nb = blocks.len();
    if nb == 0 || nb > 16 || f.entry >= nb {
        return false;
    }
    let mut ninstr = 0usize;
    let mut ncall = 0usize;
    for blk in blocks {
        for inst in &blk.instructions {
            ninstr += 1;
            if ninstr > 64 {
                return false;
            }
            match inst {
                Inst::ConstInt { dst, .. }
                | Inst::ConstBool { dst, .. }
                | Inst::ConstUnit { dst }
                | Inst::Mov { dst, .. }
                | Inst::Dup { dst, .. }
                | Inst::LoadField { dst, .. }
                | Inst::LoadTag { dst, .. }
                | Inst::MakeStruct { dst, .. }
                | Inst::MakeEnum { dst, .. }
                | Inst::MakeArray { dst, .. } => {
                    if params.contains(dst) {
                        return false;
                    }
                }
                Inst::Drop { .. } => {}
                Inst::Binary { dst, op, operand_ty, .. } => {
                    if params.contains(dst) {
                        return false;
                    }
                    let okop = matches!(
                        *op,
                        BinOp::Add
                            | BinOp::Sub
                            | BinOp::Mul
                            | BinOp::And
                            | BinOp::Or
                            | BinOp::Lt
                            | BinOp::Le
                            | BinOp::Gt
                            | BinOp::Ge
                            | BinOp::Eq
                            | BinOp::Ne
                    );
                    if !okop || (*operand_ty != Ty::I64 && *operand_ty != Ty::Bool) {
                        return false;
                    }
                }
                Inst::Call { dst, callee, args, ret_ty, .. } => {
                    if params.contains(dst) {
                        return false;
                    }
                    if callee != &f.name || *ret_ty != f.ret || args.len() != params.len() {
                        return false;
                    }
                    ncall += 1;
                }
                Inst::UnpackStruct { dsts, .. } => {
                    if dsts.iter().any(|d| params.contains(d)) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        match &blk.terminator {
            Some(Terminator::Jmp(t)) => {
                if *t >= nb || *t == f.entry {
                    return false;
                }
            }
            Some(Terminator::Br { then_block, else_block, .. }) => {
                if *then_block >= nb
                    || *else_block >= nb
                    || *then_block == f.entry
                    || *else_block == f.entry
                {
                    return false;
                }
            }
            Some(Terminator::Ret { value, ty }) => {
                if *ty != f.ret {
                    return false;
                }
                match value {
                    Some(v) => {
                        if v.idx() >= f.slots.len() || f.slots[v.idx()] != f.ret {
                            return false;
                        }
                    }
                    None => return false,
                }
            }
            Some(Terminator::Unreachable) => {}
            _ => return false,
        }
    }
    ncall > 0
}

fn si_remap_inst(inst: &Inst, slot_map: &[Slot]) -> Inst {
    match inst {
        Inst::ConstInt { dst, val } => Inst::ConstInt { dst: slot_map[dst.idx()], val: *val },
        Inst::ConstFloat { dst, val } => Inst::ConstFloat { dst: slot_map[dst.idx()], val: *val },
        Inst::ConstBool { dst, val } => Inst::ConstBool { dst: slot_map[dst.idx()], val: *val },
        Inst::ConstUnit { dst } => Inst::ConstUnit { dst: slot_map[dst.idx()] },
        Inst::ConstStr { dst, bytes } => Inst::ConstStr {
            dst: slot_map[dst.idx()],
            bytes: bytes.clone(),
        },
        Inst::Mov { dst, src } => Inst::Mov {
            dst: slot_map[dst.idx()],
            src: slot_map[src.idx()],
        },
        Inst::Dup { dst, src } => Inst::Dup {
            dst: slot_map[dst.idx()],
            src: slot_map[src.idx()],
        },
        Inst::Drop { slot } => Inst::Drop { slot: slot_map[slot.idx()] },
        Inst::Unary { dst, op, src, operand_ty } => Inst::Unary {
            dst: slot_map[dst.idx()],
            op: *op,
            src: slot_map[src.idx()],
            operand_ty: operand_ty.clone(),
        },
        Inst::Binary { dst, op, lhs, rhs, operand_ty, span } => Inst::Binary {
            dst: slot_map[dst.idx()],
            op: *op,
            lhs: slot_map[lhs.idx()],
            rhs: slot_map[rhs.idx()],
            operand_ty: operand_ty.clone(),
            span: span.clone(),
        },
        Inst::Call { dst, callee, args, ret_ty, span } => Inst::Call {
            dst: slot_map[dst.idx()],
            callee: callee.clone(),
            args: args.iter().map(|a| slot_map[a.idx()]).collect(),
            ret_ty: ret_ty.clone(),
            span: span.clone(),
        },
        Inst::MutCall { dst, recv_in, recv_out, op, args, recv_ty, ret_ty, span } => Inst::MutCall {
            dst: slot_map[dst.idx()],
            recv_in: slot_map[recv_in.idx()],
            recv_out: slot_map[recv_out.idx()],
            op: op.clone(),
            args: args.iter().map(|a| slot_map[a.idx()]).collect(),
            recv_ty: recv_ty.clone(),
            ret_ty: ret_ty.clone(),
            span: span.clone(),
        },
        Inst::Print { arg, ty, stderr } => Inst::Print {
            arg: slot_map[arg.idx()],
            ty: ty.clone(),
            stderr: *stderr,
        },
        Inst::MakeClosure { dst, lambda_name, lambda_id, capture_tys, captures } => Inst::MakeClosure {
            dst: slot_map[dst.idx()],
            lambda_name: lambda_name.clone(),
            lambda_id: *lambda_id,
            capture_tys: capture_tys.clone(),
            captures: captures.iter().map(|c| slot_map[c.idx()]).collect(),
        },
        Inst::CallClosure { dst, closure, args, ret_ty, span } => Inst::CallClosure {
            dst: slot_map[dst.idx()],
            closure: slot_map[closure.idx()],
            args: args.iter().map(|a| slot_map[a.idx()]).collect(),
            ret_ty: ret_ty.clone(),
            span: span.clone(),
        },
        Inst::MakeStruct { dst, name, args } => Inst::MakeStruct {
            dst: slot_map[dst.idx()],
            name: name.clone(),
            args: args.iter().map(|a| slot_map[a.idx()]).collect(),
        },
        Inst::MakeEnum { dst, enum_name, type_args, variant_idx, args } => Inst::MakeEnum {
            dst: slot_map[dst.idx()],
            enum_name: enum_name.clone(),
            type_args: type_args.clone(),
            variant_idx: *variant_idx,
            args: args.iter().map(|a| slot_map[a.idx()]).collect(),
        },
        Inst::MakeArray { dst, elem_ty, elems } => Inst::MakeArray {
            dst: slot_map[dst.idx()],
            elem_ty: elem_ty.clone(),
            elems: elems.iter().map(|e| slot_map[e.idx()]).collect(),
        },
        Inst::ArrayRepeat { dst, elem_ty, count, elem } => Inst::ArrayRepeat {
            dst: slot_map[dst.idx()],
            elem_ty: elem_ty.clone(),
            count: *count,
            elem: slot_map[elem.idx()],
        },
        Inst::VecNew { dst, elem_ty } => Inst::VecNew {
            dst: slot_map[dst.idx()],
            elem_ty: elem_ty.clone(),
        },
        Inst::VecWithCapacity { dst, elem_ty, cap, span } => Inst::VecWithCapacity {
            dst: slot_map[dst.idx()],
            elem_ty: elem_ty.clone(),
            cap: slot_map[cap.idx()],
            span: span.clone(),
        },
        Inst::MapNew { dst, key_ty, val_ty } => Inst::MapNew {
            dst: slot_map[dst.idx()],
            key_ty: key_ty.clone(),
            val_ty: val_ty.clone(),
        },
        Inst::LoadField { dst, obj, offset, ty } => Inst::LoadField {
            dst: slot_map[dst.idx()],
            obj: slot_map[obj.idx()],
            offset: *offset,
            ty: ty.clone(),
        },
        Inst::LoadTag { dst, obj } => Inst::LoadTag {
            dst: slot_map[dst.idx()],
            obj: slot_map[obj.idx()],
        },
        Inst::StoreField { dst, obj, offset, field_ty, value } => Inst::StoreField {
            dst: slot_map[dst.idx()],
            obj: slot_map[obj.idx()],
            offset: *offset,
            field_ty: field_ty.clone(),
            value: slot_map[value.idx()],
        },
        Inst::LoadIndex { dst, obj, index, elem_ty, is_vec, span } => Inst::LoadIndex {
            dst: slot_map[dst.idx()],
            obj: slot_map[obj.idx()],
            index: slot_map[index.idx()],
            elem_ty: elem_ty.clone(),
            is_vec: *is_vec,
            span: span.clone(),
        },
        Inst::StoreIndex { dst, obj, index, elem_ty, is_vec, value, span } => Inst::StoreIndex {
            dst: slot_map[dst.idx()],
            obj: slot_map[obj.idx()],
            index: slot_map[index.idx()],
            elem_ty: elem_ty.clone(),
            is_vec: *is_vec,
            value: slot_map[value.idx()],
            span: span.clone(),
        },
        Inst::UnpackStruct { obj, offset, size, dsts } => Inst::UnpackStruct {
            obj: slot_map[obj.idx()],
            offset: *offset,
            size: *size,
            dsts: dsts.iter().map(|d| slot_map[d.idx()]).collect(),
        },
    }
}

fn si_inline_with(target: &IrFunc, tmpl: &IrFunc) -> IrFunc {
    let target_blocks = target.blocks.clone();
    let n0 = target_blocks.len();
    let tmpl_blocks = tmpl.blocks.clone();
    let nt = tmpl_blocks.len();
    let tmpl_slots = tmpl.slots.clone();
    let tmpl_params = tmpl.params.clone();
    let mut out_slots = target.slots.clone();
    let mut out_blocks = target_blocks.clone();
    for bi in 0..n0 {
        let ob = target_blocks[bi].clone();
        let mut cur_id = bi;
        let mut seg: Vec<Inst> = Vec::new();
        for inst in &ob.instructions {
            match inst {
                Inst::Call { dst, args, .. } => {
                    let mut slot_map: Vec<Slot> = Vec::new();
                    for s in 0..tmpl_slots.len() {
                        if let Some(pi) = tmpl_params.iter().position(|p| p.idx() == s) {
                            slot_map.push(args[pi]);
                        } else {
                            slot_map.push(Slot(out_slots.len() as u32));
                            out_slots.push(tmpl_slots[s].clone());
                        }
                    }
                    let mut block_map: Vec<BlockId> = Vec::new();
                    for _oj in 0..nt {
                        block_map.push(out_blocks.len());
                        out_blocks.push(BasicBlock::default());
                    }
                    let cont_id = out_blocks.len();
                    out_blocks.push(BasicBlock::default());
                    for oj in 0..nt {
                        let cb = &tmpl_blocks[oj];
                        let mut ninsts: Vec<Inst> = Vec::new();
                        for ci in &cb.instructions {
                            ninsts.push(si_remap_inst(ci, &slot_map));
                        }
                        let nterm: Option<Terminator> = match &cb.terminator {
                            Some(Terminator::Jmp(tt)) => Some(Terminator::Jmp(block_map[*tt])),
                            Some(Terminator::Br { cond, then_block, else_block }) => {
                                Some(Terminator::Br {
                                    cond: slot_map[cond.idx()],
                                    then_block: block_map[*then_block],
                                    else_block: block_map[*else_block],
                                })
                            }
                            Some(Terminator::Ret { value, .. }) => {
                                if let Some(v) = value {
                                    ninsts.push(Inst::Mov {
                                        dst: *dst,
                                        src: slot_map[v.idx()],
                                    });
                                }
                                Some(Terminator::Jmp(cont_id))
                            }
                            Some(Terminator::Unreachable) => Some(Terminator::Unreachable),
                            _ => None,
                        };
                        let clone_id = block_map[oj];
                        out_blocks[clone_id] = BasicBlock {
                            instructions: ninsts,
                            terminator: nterm,
                        };
                    }
                    out_blocks[cur_id] = BasicBlock {
                        instructions: seg,
                        terminator: Some(Terminator::Jmp(block_map[tmpl.entry])),
                    };
                    seg = Vec::new();
                    cur_id = cont_id;
                }
                _ => seg.push(inst.clone()),
            }
        }
        out_blocks[cur_id] = BasicBlock {
            instructions: seg,
            terminator: ob.terminator.clone(),
        };
    }
    IrFunc {
        name: target.name.clone(),
        params: target.params.clone(),
        ret: target.ret.clone(),
        slots: out_slots,
        blocks: out_blocks,
        entry: target.entry,
    }
}

fn si_inline_budget_ok(f: &IrFunc, max_blocks: usize, max_instr: usize) -> bool {
    if f.blocks.len() > max_blocks {
        return false;
    }
    let mut ninstr = 0usize;
    for b in &f.blocks {
        ninstr += b.instructions.len();
        if ninstr > max_instr {
            return false;
        }
    }
    true
}

fn si_inline_all(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let mut out = Vec::new();
    for f in funcs {
        let mut g = f;
        if si_qualifies(&g) {
            let tmpl = g.clone();
            g = si_inline_with(&g, &tmpl);
            let mut steps = 1;
            while steps < 6 {
                let next = si_inline_with(&g, &tmpl);
                if !si_inline_budget_ok(&next, 768, 2048) {
                    steps = 6;
                } else {
                    g = next;
                    steps += 1;
                }
            }
        }
        out.push(g);
    }
    out
}


fn unroll_affine_loops(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let sp = Span::new(0, 0);
    let mut out = Vec::new();
    for mut f in funcs {
        let mut blocks = std::mem::take(&mut f.blocks);
        let mut slots = std::mem::take(&mut f.slots);
        let mut transformed = false;
        let mut h = 0usize;
        while h < blocks.len() && !transformed {
            let mut cond_slot = Slot(u32::MAX);
            let mut body = usize::MAX;
            let mut exitb = usize::MAX;
            if let Some(Terminator::Br { cond, then_block, else_block }) = blocks[h].terminator.clone() {
                cond_slot = cond;
                body = then_block;
                exitb = else_block;
            }
            let mut ok = cond_slot != Slot(u32::MAX)
                && body < blocks.len()
                && body != h
                && matches!(blocks[body].terminator.as_ref(), Some(Terminator::Jmp(t)) if *t == h);
            let mut limit = 0i64;
            let mut counter = Slot(u32::MAX);
            if ok {
                let hi = &blocks[h].instructions;
                if hi.len() != 2 {
                    ok = false;
                } else if let (
                    Inst::ConstInt { dst: c0d, val: c0v },
                    Inst::Binary { dst: b0d, op, lhs, rhs, operand_ty, .. },
                ) = (&hi[0], &hi[1])
                {
                    if *b0d == cond_slot
                        && *op == BinOp::Lt
                        && *operand_ty == Ty::I64
                        && *rhs == *c0d
                        && *lhs != *c0d
                    {
                        limit = *c0v;
                        counter = *lhs;
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            let mut a_slot = Slot(0);
            let mut a_val = 0i64;
            let mut c_slot = Slot(0);
            let mut c_val = 0i64;
            let mut one_slot = Slot(0);
            let mut xmul_slot = Slot(0);
            let mut mul_lhs = Slot(0);
            let mut xtmp_slot = Slot(0);
            let mut x_slot = Slot(0);
            let mut ttmp_slot = Slot(0);
            let mut t_slot = Slot(0);
            let mut itmp_slot = Slot(0);
            let mut i_slot = Slot(0);
            if ok {
                let bi = blocks[body].instructions.clone();
                if bi.len() != 10 {
                    ok = false;
                }
                if ok {
                    match &bi[0] {
                        Inst::ConstInt { dst, val } => {
                            a_slot = *dst;
                            a_val = *val;
                        }
                        _ => ok = false,
                    }
                    match &bi[1] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Mul && *operand_ty == Ty::I64 && *rhs == a_slot =>
                        {
                            xmul_slot = *dst;
                            mul_lhs = *lhs;
                        }
                        _ => ok = false,
                    }
                    match &bi[2] {
                        Inst::ConstInt { dst, val } => {
                            c_slot = *dst;
                            c_val = *val;
                        }
                        _ => ok = false,
                    }
                    match &bi[3] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *lhs == xmul_slot
                                && *rhs == c_slot =>
                        {
                            xtmp_slot = *dst;
                        }
                        _ => ok = false,
                    }
                    match &bi[4] {
                        Inst::Mov { dst, src } if *src == xtmp_slot => x_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[5] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *rhs == x_slot =>
                        {
                            ttmp_slot = *dst;
                            t_slot = *lhs;
                        }
                        _ => ok = false,
                    }
                    match &bi[6] {
                        Inst::Mov { dst, src } if *src == ttmp_slot && *dst == t_slot => {}
                        _ => ok = false,
                    }
                    match &bi[7] {
                        Inst::ConstInt { dst, val } if *val == 1 => one_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[8] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *rhs == one_slot =>
                        {
                            itmp_slot = *dst;
                            i_slot = *lhs;
                        }
                        _ => ok = false,
                    }
                    match &bi[9] {
                        Inst::Mov { dst, src } if *src == itmp_slot && *dst == i_slot => {}
                        _ => ok = false,
                    }
                }
                if ok && (mul_lhs != x_slot || counter != i_slot) {
                    ok = false;
                }
                if ok {
                    let used = [
                        x_slot, t_slot, i_slot, a_slot, c_slot, one_slot, xmul_slot,
                        xtmp_slot, ttmp_slot, itmp_slot,
                    ];
                    for (ui, &su) in used.iter().enumerate() {
                        let uidx = su.idx();
                        if uidx >= slots.len() || slots[uidx] != Ty::I64 {
                            ok = false;
                        }
                        for &sv in used.iter().skip(ui + 1) {
                            if sv == su {
                                ok = false;
                            }
                        }
                    }
                }
            }
            if ok {
                let base = slots.len() as i64;
                let ns_asum = base;
                let ns_csum = base + 1;
                let ns_a4 = base + 2;
                let ns_c4 = base + 3;
                let ns_cond = base + 4;
                let ns_limit = base + 5;
                for nk in 0..6 {
                    if nk == 4 {
                        slots.push(Ty::Bool);
                    } else {
                        slots.push(Ty::I64);
                    }
                }
                let s = |i: i64| Slot(i as u32);
                let max_w = 1024i64;
                let mut ap: Vec<i64> = Vec::new();
                let mut cp: Vec<i64> = Vec::new();
                let mut asums: Vec<i64> = Vec::new();
                let mut csums: Vec<i64> = Vec::new();
                let mut cur_a = a_val;
                let mut cur_c = c_val;
                let mut sum_a = 0i64;
                let mut sum_c = 0i64;
                for _ in 1..=max_w {
                    ap.push(cur_a);
                    cp.push(cur_c);
                    sum_a = sum_a.wrapping_add(cur_a);
                    sum_c = sum_c.wrapping_add(cur_c);
                    asums.push(sum_a);
                    csums.push(sum_c);
                    cur_a = cur_a.wrapping_mul(a_val);
                    cur_c = cur_c.wrapping_mul(a_val).wrapping_add(c_val);
                }
                let bin = |dst: Slot, op: BinOp, lhs: Slot, rhs: Slot| -> Inst {
                    Inst::Binary { dst, op, lhs, rhs, operand_ty: Ty::I64, span: sp }
                };
                let cint = |dst: Slot, val: i64| -> Inst { Inst::ConstInt { dst, val } };
                let mv = |dst: Slot, src: Slot| -> Inst { Inst::Mov { dst, src } };
                let check_first = blocks.len();
                let mut w = max_w;
                while w >= 2 {
                    let check_id = blocks.len();
                    let b_id = check_id + 1;
                    let else_id = if w > 2 { check_id + 2 } else { body };
                    let chk = vec![
                        cint(one_slot, w - 1),
                        bin(itmp_slot, BinOp::Add, i_slot, one_slot),
                        cint(s(ns_limit), limit),
                        bin(s(ns_cond), BinOp::Lt, itmp_slot, s(ns_limit)),
                    ];
                    blocks.push(BasicBlock {
                        instructions: chk,
                        terminator: Some(Terminator::Br {
                            cond: s(ns_cond),
                            then_block: b_id,
                            else_block: else_id,
                        }),
                    });
                    let wi = (w - 1) as usize;
                    let bwi = vec![
                        cint(s(ns_asum), asums[wi]),
                        bin(xmul_slot, BinOp::Mul, x_slot, s(ns_asum)),
                        cint(s(ns_csum), csums[wi]),
                        bin(xmul_slot, BinOp::Add, xmul_slot, s(ns_csum)),
                        bin(ttmp_slot, BinOp::Add, t_slot, xmul_slot),
                        cint(s(ns_a4), ap[wi]),
                        bin(xmul_slot, BinOp::Mul, x_slot, s(ns_a4)),
                        cint(s(ns_c4), cp[wi]),
                        bin(xmul_slot, BinOp::Add, xmul_slot, s(ns_c4)),
                        mv(t_slot, ttmp_slot),
                        mv(x_slot, xmul_slot),
                        cint(one_slot, w),
                        bin(itmp_slot, BinOp::Add, i_slot, one_slot),
                        mv(i_slot, itmp_slot),
                    ];
                    blocks.push(BasicBlock {
                        instructions: bwi,
                        terminator: Some(Terminator::Jmp(h)),
                    });
                    w /= 2;
                }
                let hi = blocks[h].instructions.clone();
                blocks[h] = BasicBlock {
                    instructions: hi,
                    terminator: Some(Terminator::Br {
                        cond: cond_slot,
                        then_block: check_first,
                        else_block: exitb,
                    }),
                };
                transformed = true;
            }
            h += 1;
        }
        f.blocks = blocks;
        f.slots = slots;
        out.push(f);
    }
    out
}



fn func_idx(funcs: &[IrFunc], name: &str) -> i64 {
    for (i, f) in funcs.iter().enumerate() {
        if f.name == name {
            return i as i64;
        }
    }
    -1
}

fn reorder_pure_calls(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let nf = funcs.len();
    let mut cand = vec![1i64; nf];
    for fi in 0..nf {
        let f = &funcs[fi];
        let mut ok = true;
        for b in &f.blocks {
            for inst in &b.instructions {
                match inst {
                    Inst::ConstInt { .. }
                    | Inst::ConstBool { .. }
                    | Inst::ConstUnit { .. }
                    | Inst::Mov { .. }
                    | Inst::Dup { .. }
                    | Inst::Drop { .. }
                    | Inst::Call { .. }
                    | Inst::LoadTag { .. }
                    | Inst::UnpackStruct { .. } => {}
                    Inst::Unary { operand_ty, .. } => {
                        if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                            ok = false;
                        }
                    }
                    Inst::Binary { operand_ty, op, .. } => {
                        if *operand_ty != Ty::I64 && *operand_ty != Ty::Bool {
                            ok = false;
                        }
                        let a = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or);
                        let c = matches!(*op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne);
                        if !a && !c {
                            ok = false;
                        }
                    }
                    _ => ok = false,
                }
            }
            let term_ok = match &b.terminator {
                Some(Terminator::Jmp(_)) | Some(Terminator::Br { .. }) | Some(Terminator::Ret { .. }) | Some(Terminator::Unreachable) => true,
                None => false,
            };
            if !term_ok {
                ok = false;
            }
        }
        if !ok {
            cand[fi] = 0;
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for fi in 0..nf {
            if cand[fi] != 0 {
                let f = &funcs[fi];
                for b in &f.blocks {
                    for inst in &b.instructions {
                        if let Inst::Call { callee, .. } = inst {
                            let found = func_idx(&funcs, callee);
                            if found < 0 || cand[found as usize] == 0 {
                                cand[fi] = 0;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for fi in 0..nf {
        let mut f = funcs[fi].clone();
        if cand[fi] != 0 {
            let mut blocks = std::mem::take(&mut f.blocks);
            for bi in 0..blocks.len() {
                let mut ins = std::mem::take(&mut blocks[bi].instructions);
                let mut ii = 0usize;
                while ii + 3 < ins.len() {
                    let mut okp = false;
                    let sentinel = Slot(u32::MAX);
                    let mut c0d = sentinel;
                    let mut c0a = sentinel;
                    let mut c2d = sentinel;
                    let mut c2a = sentinel;
                    let mut t1 = sentinel;
                    let mut t2 = sentinel;
                    let mut op = BinOp::Add;
                    let mut base_slot = sentinel;
                    let mut op_ok = false;
                    if let Inst::Call { dst, callee, args, ret_ty, .. } = &ins[ii] {
                        if *ret_ty == Ty::I64 && args.len() == 1 {
                            let ci = func_idx(&funcs, callee);
                            if ci >= 0 && cand[ci as usize] != 0 {
                                c0d = *dst;
                                c0a = args[0];
                                if let Inst::Binary { dst: d1, op: op1, lhs, rhs, operand_ty, .. } = &ins[ii + 1] {
                                    if *operand_ty == Ty::I64 {
                                        let mut match_l = false;
                                        if *lhs == c0d && *rhs != c0d {
                                            match_l = true;
                                            base_slot = *rhs;
                                        } else if *rhs == c0d && *lhs != c0d {
                                            match_l = true;
                                            base_slot = *lhs;
                                        }
                                        if match_l && matches!(op1, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                                            t1 = *d1;
                                            op = *op1;
                                            op_ok = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if op_ok && base_slot != t1 && base_slot != c0d {
                        if let Inst::Call { dst, callee, args, ret_ty, .. } = &ins[ii + 2] {
                            if *ret_ty == Ty::I64 && args.len() == 1 {
                                let ci = func_idx(&funcs, callee);
                                if ci >= 0 && cand[ci as usize] != 0 {
                                    c2d = *dst;
                                    c2a = args[0];
                                    let mut op2_ok = false;
                                    let mut lhs2 = sentinel;
                                    let mut rhs2 = sentinel;
                                    if let Inst::Binary { dst: d3, op: op3, lhs, rhs, operand_ty, .. } = &ins[ii + 3] {
                                        if *operand_ty == Ty::I64 && *op3 == op && *d3 != t1 && *d3 != base_slot {
                                            op2_ok = true;
                                            lhs2 = *lhs;
                                            rhs2 = *rhs;
                                            t2 = *d3;
                                        }
                                    }
                                    if op2_ok {
                                        let uses = (lhs2 == c2d && rhs2 == t1) || (rhs2 == c2d && lhs2 == t1);
                                        if uses
                                            && c2d != c0d && c2d != t1 && c0d != t1 && c2d != base_slot
                                            && c2a != c0d && c2a != t1 && c0a != c2d && c2a != c2d
                                            && t2 != c0d && t2 != c2d
                                        {
                                            okp = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if okp {
                        let i0 = ins[ii].clone();
                        let i2 = ins[ii + 2].clone();
                        ins[ii] = i2;
                        ins[ii + 2] = i0;
                        let sp = Span::new(0, 0);
                        ins[ii + 1] = Inst::Binary { dst: t1, op, lhs: base_slot, rhs: c2d, operand_ty: Ty::I64, span: sp };
                        ins[ii + 3] = Inst::Binary { dst: t2, op, lhs: t1, rhs: c0d, operand_ty: Ty::I64, span: sp };
                        ii += 4;
                    } else {
                        ii += 1;
                    }
                }
                blocks[bi].instructions = ins;
            }
            f.blocks = blocks;
        }
        out.push(f);
    }
    out
}

fn unroll_mod_loops(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let sp = Span::new(0, 0);
    let mut out = Vec::new();
    for mut f in funcs {
        let mut blocks = std::mem::take(&mut f.blocks);
        let mut slots = std::mem::take(&mut f.slots);
        let mut transformed = false;
        let mut h = 0usize;
        while h < blocks.len() && !transformed {
            let sentinel = Slot(u32::MAX);
            let mut cond_slot = sentinel;
            let mut body = usize::MAX;
            let mut exitb = usize::MAX;
            if let Some(Terminator::Br { cond, then_block, else_block }) = blocks[h].terminator.clone() {
                cond_slot = cond;
                body = then_block;
                exitb = else_block;
            }
            let mut ok = cond_slot != sentinel
                && body < blocks.len()
                && body != h
                && matches!(blocks[body].terminator.as_ref(), Some(Terminator::Jmp(t)) if *t == h);
            let mut limit_val = 0i64;
            let mut counter = sentinel;
            if ok {
                let hi = &blocks[h].instructions;
                if hi.len() != 2 {
                    ok = false;
                } else if let (
                    Inst::ConstInt { dst: c0d, val: c0v },
                    Inst::Binary { dst: b0d, op, lhs, rhs, operand_ty, .. },
                ) = (&hi[0], &hi[1])
                {
                    if *b0d == cond_slot
                        && *op == BinOp::Lt
                        && *operand_ty == Ty::I64
                        && *rhs == *c0d
                        && *lhs != *c0d
                    {
                        limit_val = *c0v;
                        counter = *lhs;
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            let mut a_slot = sentinel;
            let mut a_val = 0i64;
            let mut c_slot = sentinel;
            let mut c_val = 0i64;
            let mut d_slot = sentinel;
            let mut d_val = 0i64;
            let mut one_slot = sentinel;
            let mut t1_slot = sentinel;
            let mut t2_slot = sentinel;
            let mut t3_slot = sentinel;
            let mut x_slot = sentinel;
            let mut acc_slot = sentinel;
            let mut acc_in = sentinel;
            let mut itmp_slot = sentinel;
            let mut i_slot = sentinel;
            if ok {
                let bi = blocks[body].instructions.clone();
                if bi.len() != 12 {
                    ok = false;
                }
                if ok {
                    match &bi[0] {
                        Inst::ConstInt { dst, val } => {
                            a_slot = *dst;
                            a_val = *val;
                        }
                        _ => ok = false,
                    }
                    match &bi[1] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Mul && *operand_ty == Ty::I64 && *rhs == a_slot =>
                        {
                            t1_slot = *dst;
                            x_slot = *lhs;
                        }
                        _ => ok = false,
                    }
                    match &bi[2] {
                        Inst::ConstInt { dst, val } => {
                            c_slot = *dst;
                            c_val = *val;
                        }
                        _ => ok = false,
                    }
                    match &bi[3] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *lhs == t1_slot
                                && *rhs == c_slot =>
                        {
                            t2_slot = *dst;
                        }
                        _ => ok = false,
                    }
                    match &bi[4] {
                        Inst::ConstInt { dst, val } => {
                            d_slot = *dst;
                            d_val = *val;
                        }
                        _ => ok = false,
                    }
                    match &bi[5] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Rem
                                && *operand_ty == Ty::I64
                                && *lhs == t2_slot
                                && *rhs == d_slot =>
                        {
                            t3_slot = *dst;
                        }
                        _ => ok = false,
                    }
                    match &bi[6] {
                        Inst::Mov { dst, src } if *src == t3_slot && *dst == x_slot => {}
                        _ => ok = false,
                    }
                    match &bi[7] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *rhs == x_slot =>
                        {
                            acc_in = *lhs;
                            acc_slot = *dst;
                        }
                        _ => ok = false,
                    }
                    match &bi[8] {
                        Inst::Mov { dst, src } if *src == acc_slot && *dst == acc_in => {}
                        _ => ok = false,
                    }
                    match &bi[9] {
                        Inst::ConstInt { dst, val } if *val == 1 => one_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[10] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *rhs == one_slot =>
                        {
                            itmp_slot = *dst;
                            i_slot = *lhs;
                        }
                        _ => ok = false,
                    }
                    match &bi[11] {
                        Inst::Mov { dst, src } if *src == itmp_slot && *dst == i_slot => {}
                        _ => ok = false,
                    }
                }
                if ok {
                    if counter != i_slot
                        || a_slot == sentinel
                        || c_slot == sentinel
                        || d_slot == sentinel
                        || one_slot == sentinel
                    {
                        ok = false;
                    }
                    if d_val <= 1
                        || a_val <= 0
                        || c_val < 0
                        || d_val > 3000000000
                        || a_val >= d_val
                        || c_val >= d_val
                    {
                        ok = false;
                    }
                    if ok {
                        let max_a = (9223372036854775807i64 - c_val) / (d_val - 1);
                        if a_val > max_a {
                            ok = false;
                        }
                    }
                }
                if ok {
                    let used = [
                        x_slot, acc_in, i_slot, a_slot, c_slot, d_slot, one_slot,
                        t1_slot, t2_slot, t3_slot, acc_slot, itmp_slot,
                    ];
                    for (ui, &su) in used.iter().enumerate() {
                        let uidx = su.idx();
                        if uidx >= slots.len() || slots[uidx] != Ty::I64 {
                            ok = false;
                        }
                        for &sv in used.iter().skip(ui + 1) {
                            if sv == su {
                                ok = false;
                            }
                        }
                    }
                }
            }
            if ok {
                let base = slots.len() as i64;
                let s = |i: i64| Slot(i as u32);
                let mut chain_a: Vec<i64> = Vec::new();
                let mut chain_c: Vec<i64> = Vec::new();
                let mut chain_av: Vec<i64> = Vec::new();
                let mut chain_cv: Vec<i64> = Vec::new();
                let mut prev_a = a_val;
                let mut prev_c = c_val;
                for kc in 2..=128 {
                    let sa = base + 2 * (kc - 2);
                    chain_a.push(sa);
                    chain_c.push(sa + 1);
                    let na = (prev_a * a_val) % d_val;
                    let nc = (prev_c * a_val + c_val) % d_val;
                    chain_av.push(na);
                    chain_cv.push(nc);
                    prev_a = na;
                    prev_c = nc;
                    slots.push(Ty::I64);
                    slots.push(Ty::I64);
                }
                let ns_zero = slots.len() as i64;
                let ns_d = ns_zero + 1;
                let ns_limit = ns_zero + 2;
                let ns_cond = ns_zero + 3;
                let ns_cnt = ns_zero + 4;
                let use_cnt = d_val == 2147483647i64;
                slots.push(Ty::I64);
                slots.push(Ty::I64);
                slots.push(Ty::I64);
                slots.push(Ty::Bool);
                slots.push(Ty::I64);
                let bin = |dst: Slot, op: BinOp, lhs: Slot, rhs: Slot| -> Inst {
                    Inst::Binary { dst, op, lhs, rhs, operand_ty: Ty::I64, span: sp }
                };
                let cint = |dst: Slot, val: i64| -> Inst { Inst::ConstInt { dst, val } };
                let mv = |dst: Slot, src: Slot| -> Inst { Inst::Mov { dst, src } };
                let g1_id = blocks.len();
                let g2_id = g1_id + 1;
                let hf_id = g1_id + 2;
                let check_first = g1_id + 3;
                let g1 = vec![
                    cint(s(ns_zero), 0),
                    bin(s(ns_cond), BinOp::Lt, x_slot, s(ns_zero)),
                ];
                blocks.push(BasicBlock {
                    instructions: g1,
                    terminator: Some(Terminator::Br {
                        cond: s(ns_cond),
                        then_block: body,
                        else_block: g2_id,
                    }),
                });
                let g2 = vec![
                    cint(s(ns_d), d_val),
                    bin(s(ns_cond), BinOp::Lt, x_slot, s(ns_d)),
                ];
                blocks.push(BasicBlock {
                    instructions: g2,
                    terminator: Some(Terminator::Br {
                        cond: s(ns_cond),
                        then_block: check_first,
                        else_block: body,
                    }),
                });
                let hf = vec![
                    cint(s(ns_limit), limit_val),
                    bin(s(ns_cond), BinOp::Lt, i_slot, s(ns_limit)),
                ];
                blocks.push(BasicBlock {
                    instructions: hf,
                    terminator: Some(Terminator::Br {
                        cond: s(ns_cond),
                        then_block: check_first,
                        else_block: exitb,
                    }),
                });
                for (wi, &w) in [128i64, 64, 32, 16, 8, 4, 2].iter().enumerate() {
                    let check_id = g1_id + 3 + wi * 2;
                    let b_id = check_id + 1;
                    let else_id = if w > 2 { check_id + 2 } else { body };
                    let chk = vec![
                        cint(one_slot, w - 1),
                        bin(itmp_slot, BinOp::Add, i_slot, one_slot),
                        cint(s(ns_limit), limit_val),
                        bin(s(ns_cond), BinOp::Lt, itmp_slot, s(ns_limit)),
                    ];
                    blocks.push(BasicBlock {
                        instructions: chk,
                        terminator: Some(Terminator::Br {
                            cond: s(ns_cond),
                            then_block: b_id,
                            else_block: else_id,
                        }),
                    });
                    let mut bw = Vec::new();
                    if use_cnt {
                        bw.push(cint(s(ns_cnt), 0));
                    }
                    for k in 1..=w {
                        let (asl, csl, avv, cvv) = if k == 1 {
                            (a_slot, c_slot, a_val, c_val)
                        } else {
                            (
                                s(chain_a[k as usize - 2]),
                                s(chain_c[k as usize - 2]),
                                chain_av[k as usize - 2],
                                chain_cv[k as usize - 2],
                            )
                        };
                        bw.push(cint(asl, avv));
                        bw.push(bin(t1_slot, BinOp::Mul, x_slot, asl));
                        bw.push(cint(csl, cvv));
                        bw.push(bin(t1_slot, BinOp::Add, t1_slot, csl));
                        if use_cnt {
                            bw.push(bin(t1_slot, BinOp::RemPosFold, t1_slot, s(ns_d)));
                        } else {
                            bw.push(bin(t1_slot, BinOp::RemPos, t1_slot, s(ns_d)));
                        }
                        if k == 1 {
                            bw.push(bin(t3_slot, BinOp::Add, acc_in, t1_slot));
                        } else {
                            bw.push(bin(t3_slot, BinOp::Add, t3_slot, t1_slot));
                        }
                        if use_cnt {
                            bw.push(bin(s(ns_cnt), BinOp::AddNonWrap, s(ns_cnt), t1_slot));
                        }
                    }
                    if use_cnt {
                        bw.push(bin(x_slot, BinOp::RemPos, t1_slot, s(ns_d)));
                        bw.push(cint(t1_slot, d_val * w));
                        bw.push(bin(t3_slot, BinOp::Sub, t3_slot, t1_slot));
                        bw.push(cint(s(ns_limit), d_val));
                        bw.push(bin(t1_slot, BinOp::Mul, s(ns_cnt), s(ns_limit)));
                        bw.push(bin(t3_slot, BinOp::Add, t3_slot, t1_slot));
                    } else {
                        bw.push(mv(x_slot, t1_slot));
                    }
                    bw.push(mv(acc_in, t3_slot));
                    bw.push(cint(one_slot, w));
                    bw.push(bin(itmp_slot, BinOp::Add, i_slot, one_slot));
                    bw.push(mv(i_slot, itmp_slot));
                    blocks.push(BasicBlock {
                        instructions: bw,
                        terminator: Some(Terminator::Jmp(hf_id)),
                    });
                }
                let hi = blocks[h].instructions.clone();
                blocks[h] = BasicBlock {
                    instructions: hi,
                    terminator: Some(Terminator::Br {
                        cond: cond_slot,
                        then_block: g1_id,
                        else_block: exitb,
                    }),
                };
                transformed = true;
            }
            h += 1;
        }
        f.blocks = blocks;
        f.slots = slots;
        out.push(f);
    }
    out
}

fn inst_uses_slot(inst: &Inst, slot: Slot) -> bool {
    match inst {
        Inst::Mov { src, .. } => *src == slot,
        Inst::Dup { src, .. } => *src == slot,
        Inst::Drop { slot: s } => *s == slot,
        Inst::Unary { src, .. } => *src == slot,
        Inst::Binary { lhs, rhs, .. } => *lhs == slot || *rhs == slot,
        Inst::Call { args, .. } => args.contains(&slot),
        Inst::MutCall { recv_in, recv_out, args, .. } => {
            *recv_in == slot || *recv_out == slot || args.contains(&slot)
        }
        Inst::Print { arg, .. } => *arg == slot,
        Inst::MakeClosure { captures, .. } => captures.contains(&slot),
        Inst::CallClosure { closure, args, .. } => *closure == slot || args.contains(&slot),
        Inst::MakeStruct { args, .. } => args.contains(&slot),
        Inst::MakeEnum { args, .. } => args.contains(&slot),
        Inst::MakeArray { elems, .. } => elems.contains(&slot),
        Inst::ArrayRepeat { elem, .. } => *elem == slot,
        Inst::VecWithCapacity { cap, .. } => *cap == slot,
        Inst::LoadField { obj, .. } => *obj == slot,
        Inst::LoadTag { obj, .. } => *obj == slot,
        Inst::StoreField { obj, value, .. } => *obj == slot || *value == slot,
        Inst::LoadIndex { obj, index, .. } => *obj == slot || *index == slot,
        Inst::StoreIndex { obj, index, value, .. } => *obj == slot || *index == slot || *value == slot,
        Inst::UnpackStruct { obj, .. } => *obj == slot,
        _ => false,
    }
}
fn fold_set_loads(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let mut out = Vec::new();
    for mut f in funcs {
        let mut blocks = std::mem::take(&mut f.blocks);
        for bi in 0..blocks.len() {
            let ins = std::mem::take(&mut blocks[bi].instructions);
            let mut ni = Vec::new();
            let mut ii = 0usize;
            while ii < ins.len() {
                let mut folded = false;
                if ii + 2 < ins.len() {
                    if let (
                        Inst::MutCall { dst, recv_in, recv_out, op, args, recv_ty, ret_ty, span },
                        Inst::Mov { dst: mdst, src: msrc },
                        Inst::LoadIndex { dst: ldst, obj, index, elem_ty, is_vec, span: lspan },
                    ) = (&ins[ii], &ins[ii + 1], &ins[ii + 2])
                    {
                        if op == "set"
                            && args.len() == 2
                            && *msrc == *recv_out
                            && *is_vec
                            && *obj == *mdst
                            && *index == args[0]
                            && *elem_ty == Ty::I64
                        {
                            let vec_ok = match recv_ty {
                                Ty::Vec(e) => **e == Ty::I64,
                                _ => false,
                            };
                            if vec_ok && f.slots[args[1].idx()] == Ty::I64 && f.slots[ldst.idx()] == Ty::I64 && *ldst != args[0] && *ldst != args[1] {
                                let mut direct = false;
                                if ii + 3 < ins.len() {
                                    if let Inst::Binary { lhs, rhs, .. } = &ins[ii + 3] {
                                        if *lhs == *ldst || *rhs == *ldst {
                                            direct = true;
                                        }
                                    }
                                }
                                let mut used_else = false;
                                if direct {
                                    for (jj, inst2) in ins.iter().enumerate() {
                                        if jj != ii + 2 && jj != ii + 3 && inst_uses_slot(inst2, *ldst) {
                                            used_else = true;
                                        }
                                    }
                                    for bb in blocks.iter() {
                                        for inst2 in bb.instructions.iter() {
                                            if inst_uses_slot(inst2, *ldst) {
                                                used_else = true;
                                            }
                                        }
                                        match bb.terminator.as_ref() {
                                            Some(Terminator::Br { cond, .. }) if *cond == *ldst => used_else = true,
                                            Some(Terminator::Ret { value: Some(rv), .. }) if *rv == *ldst => used_else = true,
                                            _ => {}
                                        }
                                    }
                                }
                                if direct && !used_else {
                                    ni.push(ins[ii].clone());
                                    ni.push(ins[ii + 1].clone());
                                    if let Inst::Binary { dst, op, lhs, rhs, operand_ty, span } = &ins[ii + 3] {
                                        let nl = if *lhs == *ldst { args[1] } else { *lhs };
                                        let nr = if *rhs == *ldst { args[1] } else { *rhs };
                                        ni.push(Inst::Binary { dst: *dst, op: *op, lhs: nl, rhs: nr, operand_ty: operand_ty.clone(), span: *span });
                                    }
                                    folded = true;
                                    ii += 4;
                                } else {
                                    ni.push(ins[ii].clone());
                                    ni.push(ins[ii + 1].clone());
                                    ni.push(Inst::Mov { dst: *ldst, src: args[1] });
                                    folded = true;
                                    ii += 3;
                                }
                            }
                        }
                        let _ = (dst, recv_in, ret_ty, span, lspan);
                    }
                }
                if !folded {
                    ni.push(ins[ii].clone());
                    ii += 1;
                }
            }
            blocks[bi].instructions = ni;
        }
        f.blocks = blocks;
        out.push(f);
    }
    out
}


fn inst_writes_slot(inst: &Inst, slot: Slot) -> bool {
    if inst.dst() == Some(slot) {
        return true;
    }
    match inst {
        Inst::MutCall { recv_out, .. } => *recv_out == slot,
        Inst::UnpackStruct { dsts, .. } => dsts.contains(&slot),
        _ => false,
    }
}

fn scalar_nonf64_slot(slots: &[Ty], slot: Slot) -> bool {
    let ty = &slots[slot.idx()];
    !is_owned(ty) && *ty != Ty::F64
}

fn pure_scalar_inst(slots: &[Ty], inst: &Inst) -> bool {
    match inst {
        Inst::ConstInt { dst, .. } => slots[dst.idx()] == Ty::I64,
        Inst::ConstBool { dst, .. } => slots[dst.idx()] == Ty::Bool,
        Inst::Mov { dst, src } => scalar_nonf64_slot(slots, *dst) && scalar_nonf64_slot(slots, *src),
        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. } => {
            matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::And | BinOp::Or
                    | BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
            ) && !is_owned(operand_ty)
                && *operand_ty != Ty::F64
                && scalar_nonf64_slot(slots, *dst)
                && scalar_nonf64_slot(slots, *lhs)
                && scalar_nonf64_slot(slots, *rhs)
        }
        Inst::Unary { dst, op, src, operand_ty } => {
            matches!(op, UnOp::Neg | UnOp::Not)
                && !is_owned(operand_ty)
                && *operand_ty != Ty::F64
                && scalar_nonf64_slot(slots, *dst)
                && scalar_nonf64_slot(slots, *src)
        }
        Inst::Call { dst, callee, args, ret_ty, .. } => {
            callee == "to_string"
                && args.len() == 1
                && slots[args[0].idx()] == Ty::I64
                && *ret_ty == Ty::String
                && slots[dst.idx()] == Ty::String
        }
        _ => false,
    }
}

fn unroll_push_loops(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let sp = Span::new(0, 0);
    let mut out = Vec::new();
    for mut f in funcs {
        let mut blocks = std::mem::take(&mut f.blocks);
        let mut slots = std::mem::take(&mut f.slots);
        let mut transformed = false;
        let mut h = 0usize;
        while h < blocks.len() && !transformed {
            let sentinel = Slot(u32::MAX);
            let mut cond_slot = sentinel;
            let mut body = usize::MAX;
            let mut exitb = usize::MAX;
            if let Some(Terminator::Br { cond, then_block, else_block }) = blocks[h].terminator.clone() {
                cond_slot = cond;
                body = then_block;
                exitb = else_block;
            }
            let mut ok = cond_slot != sentinel
                && body < blocks.len()
                && body != h
                && exitb < blocks.len()
                && matches!(blocks[body].terminator.as_ref(), Some(Terminator::Jmp(t)) if *t == h);
            let mut limit_slot = sentinel;
            let mut limit_val = 0i64;
            let mut counter = sentinel;
            if ok {
                let hi = &blocks[h].instructions;
                if hi.len() != 2 {
                    ok = false;
                } else if let (
                    Inst::ConstInt { dst: c0d, val: c0v },
                    Inst::Binary { dst: b0d, op, lhs, rhs, operand_ty, .. },
                ) = (&hi[0], &hi[1])
                {
                    if *b0d == cond_slot
                        && *op == BinOp::Lt
                        && *operand_ty == Ty::I64
                        && *rhs == *c0d
                        && *lhs != *c0d
                    {
                        limit_slot = *c0d;
                        limit_val = *c0v;
                        counter = *lhs;
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            let mut u = 4i64;
            let mut argexpr = sentinel;
            let mut recv_in = sentinel;
            let mut recv_out = sentinel;
            let mut elem_ty = Ty::Unit;
            if ok {
                let bi = blocks[body].instructions.clone();
                let nb = bi.len();
                if limit_val < u || limit_val > 9223372036854775807i64 - (u - 1) || nb < 5 || nb > 24 {
                    ok = false;
                }
                let mut one_slot = sentinel;
                let mut itmp_slot = sentinel;
                if ok {
                    match &bi[nb - 3] {
                        Inst::ConstInt { dst, val } if *val == 1 => one_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[nb - 2] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *lhs == counter
                                && *rhs == one_slot =>
                        {
                            itmp_slot = *dst;
                        }
                        _ => ok = false,
                    }
                    match &bi[nb - 1] {
                        Inst::Mov { dst, src } if *dst == counter && *src == itmp_slot => {}
                        _ => ok = false,
                    }
                }
                if ok {
                    if one_slot == sentinel
                        || itmp_slot == sentinel
                        || one_slot == counter
                        || itmp_slot == counter
                        || itmp_slot == one_slot
                    {
                        ok = false;
                    }
                }
                if ok {
                    for inst in bi.iter().take(nb - 3) {
                        if inst_writes_slot(inst, counter)
                            || inst_writes_slot(inst, limit_slot)
                            || inst_writes_slot(inst, cond_slot)
                        {
                            ok = false;
                        }
                    }
                }
                let mut pidx = usize::MAX;
                if ok {
                    let mut found = 0usize;
                    let mut pi = 0usize;
                    while pi + 1 < nb - 3 {
                        if let (
                            Inst::MutCall { recv_in: rin, recv_out: rout, op, args, recv_ty, ret_ty, .. },
                            Inst::Mov { dst: mdst, src: msrc },
                        ) = (&bi[pi], &bi[pi + 1])
                        {
                            if op == "push"
                                && matches!(recv_ty, Ty::Vec(e) if **e != Ty::Unit)
                                && *ret_ty == Ty::Unit
                                && args.len() == 1
                                && *mdst == *rin
                                && *msrc == *rout
                            {
                                found += 1;
                                pidx = pi;
                                recv_in = *rin;
                                recv_out = *rout;
                                argexpr = args[0];
                                if let Ty::Vec(e) = recv_ty {
                                    elem_ty = (**e).clone();
                                }
                            }
                        }
                        pi += 1;
                    }
                    if found != 1 {
                        ok = false;
                    }
                }
                if ok {
                    if recv_in == sentinel || recv_out == sentinel || argexpr == sentinel {
                        ok = false;
                    }
                    let mut call_count = 0usize;
                    for (j, inst) in bi.iter().enumerate() {
                        if j == pidx || j == pidx + 1 {
                            continue;
                        }
                        if !pure_scalar_inst(&slots, inst) {
                            ok = false;
                        }
                        if let Inst::Call { dst, .. } = inst {
                            call_count += 1;
                            if *dst != argexpr {
                                ok = false;
                            }
                        }
                    }
                    if call_count > 1 {
                        ok = false;
                    }
                }
                if ok {
                    let ci = counter.idx();
                    let li = limit_slot.idx();
                    let qi = cond_slot.idx();
                    let ai = argexpr.idx();
                    let ri = recv_in.idx();
                    let ro = recv_out.idx();
                    if ci >= slots.len() || slots[ci] != Ty::I64
                        || li >= slots.len() || slots[li] != Ty::I64
                        || qi >= slots.len() || slots[qi] != Ty::Bool
                        || ai >= slots.len() || slots[ai] != elem_ty
                        || ri >= slots.len() || slots[ri] != Ty::Vec(Box::new(elem_ty.clone()))
                        || ro >= slots.len() || slots[ro] != Ty::Vec(Box::new(elem_ty.clone()))
                    {
                        ok = false;
                    }
                }
                if ok && !is_owned(&elem_ty) && limit_val >= 8 && limit_val <= i64::MAX - 7 {
                    u = 8;
                }
                if ok {
                    let base_arg = slots.len() as i64;
                    for _ in 0..u {
                        slots.push(elem_ty.clone());
                    }
                    let vec_out = (base_arg + u) as u32;
                    slots.push(Ty::Vec(Box::new(elem_ty.clone())));
                    let base_arg_slots: Vec<Slot> = (0..u).map(|k| Slot((base_arg + k) as u32)).collect();
                    let bi_slots = bi.clone();
                    let check_id = blocks.len();
                    let ub_id = check_id + 1;
                    let cutoff = limit_val - u + 1;
                    for pi in 0..blocks.len() {
                        if pi == body {
                            continue;
                        }
                        let nt = match blocks[pi].terminator.clone() {
                            Some(Terminator::Jmp(tg)) if tg == h => Some(Terminator::Jmp(check_id)),
                            Some(Terminator::Br { cond, then_block, else_block }) => {
                                let tb = if then_block == h { check_id } else { then_block };
                                let eb = if else_block == h { check_id } else { else_block };
                                if tb != then_block || eb != else_block {
                                    Some(Terminator::Br { cond, then_block: tb, else_block: eb })
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(t) = nt {
                            blocks[pi].terminator = Some(t);
                        }
                    }
                    if f.entry == h {
                        f.entry = check_id;
                    }
                    let chk = vec![
                        Inst::ConstInt { dst: limit_slot, val: cutoff },
                        Inst::Binary { dst: cond_slot, op: BinOp::Lt, lhs: counter, rhs: limit_slot, operand_ty: Ty::I64, span: sp },
                    ];
                    blocks.push(BasicBlock {
                        instructions: chk,
                        terminator: Some(Terminator::Br { cond: cond_slot, then_block: ub_id, else_block: h }),
                    });
                    let mut uins = Vec::new();
                    for k in 0..u as usize {
                        let mut j = 0usize;
                        while j < bi_slots.len() {
                            if j == pidx {
                                uins.push(Inst::Mov { dst: base_arg_slots[k], src: argexpr });
                                j += 2;
                            } else {
                                uins.push(bi_slots[j].clone());
                                j += 1;
                            }
                        }
                    }
                    let mut cargs = vec![recv_in];
                    for k in 0..u as usize {
                        cargs.push(base_arg_slots[k]);
                    }
                    let pcallee = if u == 8 { "__vec_push8" } else { "__vec_push4" };
                    uins.push(Inst::Call {
                        dst: Slot(vec_out),
                        callee: pcallee.to_string(),
                        args: cargs,
                        ret_ty: Ty::Vec(Box::new(elem_ty.clone())),
                        span: sp,
                    });
                    uins.push(Inst::Mov { dst: recv_in, src: Slot(vec_out) });
                    blocks.push(BasicBlock {
                        instructions: uins,
                        terminator: Some(Terminator::Jmp(check_id)),
                    });
                    transformed = true;
                }
            }
            h += 1;
        }
        f.blocks = blocks;
        f.slots = slots;
        out.push(f);
    }
    out
}

fn simple_loop_inst_ok(inst: &Inst) -> bool {
    match inst {
        Inst::ConstInt { .. }
        | Inst::ConstBool { .. }
        | Inst::ConstUnit { .. }
        | Inst::ConstFloat { .. }
        | Inst::ConstStr { .. }
        | Inst::Mov { .. }
        | Inst::Dup { .. }
        | Inst::Unary { .. }
        | Inst::Binary { .. }
        | Inst::MakeStruct { .. }
        | Inst::MakeEnum { .. }
        | Inst::MakeArray { .. }
        | Inst::ArrayRepeat { .. }
        | Inst::LoadField { .. }
        | Inst::LoadTag { .. }
        | Inst::LoadIndex { .. }
        | Inst::StoreField { .. }
        | Inst::StoreIndex { .. }
        | Inst::UnpackStruct { .. } => true,
        Inst::MutCall { op, .. } => op != "push" && op != "pop",
        _ => false,
    }
}

fn slot_used_outside_body(blocks: &[BasicBlock], body: usize, slot: Slot) -> bool {
    for (bi, blk) in blocks.iter().enumerate() {
        if bi == body {
            continue;
        }
        for inst in &blk.instructions {
            if inst_uses_slot(inst, slot) || inst_writes_slot(inst, slot) {
                return true;
            }
        }
        match &blk.terminator {
            Some(Terminator::Br { cond, .. }) if *cond == slot => return true,
            Some(Terminator::Ret { value: Some(v), .. }) if *v == slot => return true,
            _ => {}
        }
    }
    false
}

fn unroll_simple_loops(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let sp = Span::new(0, 0);
    let mut out = Vec::new();
    for mut f in funcs {
        let mut blocks = std::mem::take(&mut f.blocks);
        let mut slots = std::mem::take(&mut f.slots);
        let orig_nblocks = blocks.len();
        let mut transformed = false;
        let mut h = 0usize;
        while h < orig_nblocks && !transformed {
            let sentinel = Slot(u32::MAX);
            let mut cond_slot = sentinel;
            let mut body = usize::MAX;
            let mut exitb = usize::MAX;
            if let Some(Terminator::Br { cond, then_block, else_block }) = blocks[h].terminator.clone() {
                cond_slot = cond;
                body = then_block;
                exitb = else_block;
            }
            let mut ok = cond_slot != sentinel
                && body < orig_nblocks
                && body != h
                && exitb < orig_nblocks
                && matches!(blocks[body].terminator.as_ref(), Some(Terminator::Jmp(t)) if *t == h);
            let mut limit_slot = sentinel;
            let mut limit_val = 0i64;
            let mut counter = sentinel;
            if ok {
                let hi = &blocks[h].instructions;
                if hi.len() != 2 {
                    ok = false;
                } else if let (
                    Inst::ConstInt { dst: c0d, val: c0v },
                    Inst::Binary { dst: b0d, op, lhs, rhs, operand_ty, .. },
                ) = (&hi[0], &hi[1])
                {
                    if *b0d == cond_slot
                        && *op == BinOp::Lt
                        && *operand_ty == Ty::I64
                        && *rhs == *c0d
                        && *lhs != *c0d
                    {
                        limit_slot = *c0d;
                        limit_val = *c0v;
                        counter = *lhs;
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            let mut u = 0i64;
            if ok {
                let bi = blocks[body].instructions.clone();
                let nb = bi.len();
                if nb >= 3 && nb <= 8 && limit_val >= 32 && limit_val <= 9223372036854775807i64 - 32 {
                    u = 32;
                } else if nb >= 3 && nb <= 12 && limit_val >= 16 && limit_val <= 9223372036854775807i64 - 16 {
                    u = 16;
                } else if nb >= 3 && nb <= 18 && limit_val >= 4 && limit_val <= 9223372036854775807i64 - 4 {
                    u = 4;
                } else if nb >= 3 && nb <= 20 && limit_val >= 2 && limit_val <= 9223372036854775807i64 - 2 {
                    u = 2;
                }
                if u == 0 {
                    ok = false;
                } else {
                    let mut one_slot = sentinel;
                    let mut itmp_slot = sentinel;
                    match &bi[nb - 3] {
                        Inst::ConstInt { dst, val } if *val == 1 => one_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[nb - 2] {
                        Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                            if *op == BinOp::Add
                                && *operand_ty == Ty::I64
                                && *lhs == counter
                                && *rhs == one_slot => itmp_slot = *dst,
                        _ => ok = false,
                    }
                    match &bi[nb - 1] {
                        Inst::Mov { dst, src } if *dst == counter && *src == itmp_slot => {}
                        _ => ok = false,
                    }
                    if ok && (one_slot == sentinel || itmp_slot == sentinel || one_slot == counter || itmp_slot == counter || itmp_slot == one_slot) {
                        ok = false;
                    }
                    if ok {
                        for inst in bi.iter().take(nb - 3) {
                            if inst_writes_slot(inst, counter)
                                || inst_writes_slot(inst, limit_slot)
                                || inst_writes_slot(inst, cond_slot)
                                || !simple_loop_inst_ok(inst)
                            {
                                ok = false;
                            }
                        }
                    }
                    if ok {
                        let ci = counter.idx();
                        let li = limit_slot.idx();
                        let qi = cond_slot.idx();
                        if ci >= slots.len() || slots[ci] != Ty::I64
                            || li >= slots.len() || slots[li] != Ty::I64
                            || qi >= slots.len() || slots[qi] != Ty::Bool
                        {
                            ok = false;
                        }
                    }
                    if ok {
                        let old_nslots = slots.len();
                        let mut clone_list: Vec<Slot> = Vec::new();
                        for cs in 0..old_nslots {
                            let slot = Slot(cs as u32);
                            if !bi.iter().any(|inst| inst_writes_slot(inst, slot)) {
                                continue;
                            }
                            let mut defined = false;
                            let mut bad = false;
                            for inst in &bi {
                                let wr = inst_writes_slot(inst, slot);
                                let us = inst_uses_slot(inst, slot);
                                if !defined && us {
                                    let out_only = matches!(
                                        inst,
                                        Inst::MutCall { recv_in, recv_out, args, .. }
                                            if *recv_out == slot && *recv_in != slot && !args.contains(&slot)
                                    );
                                    if !out_only {
                                        bad = true;
                                    }
                                }
                                if wr {
                                    defined = true;
                                }
                            }
                            if !bad && slot_used_outside_body(&blocks, body, slot) {
                                bad = true;
                            }
                            if !bad {
                                clone_list.push(slot);
                            }
                        }
                        let check_id = blocks.len();
                        let ub_id = check_id + 1;
                        let cutoff = limit_val - u + 1;
                        for pi in 0..orig_nblocks {
                            if pi == body {
                                continue;
                            }
                            let nt = match blocks[pi].terminator.clone() {
                                Some(Terminator::Jmp(tg)) if tg == h => Some(Terminator::Jmp(check_id)),
                                Some(Terminator::Br { cond, then_block, else_block }) => {
                                    let tb = if then_block == h { check_id } else { then_block };
                                    let eb = if else_block == h { check_id } else { else_block };
                                    if tb != then_block || eb != else_block {
                                        Some(Terminator::Br { cond, then_block: tb, else_block: eb })
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            };
                            if let Some(t) = nt {
                                blocks[pi].terminator = Some(t);
                            }
                        }
                        if f.entry == h {
                            f.entry = check_id;
                        }
                        let chk = vec![
                            Inst::ConstInt { dst: limit_slot, val: cutoff },
                            Inst::Binary { dst: cond_slot, op: BinOp::Lt, lhs: counter, rhs: limit_slot, operand_ty: Ty::I64, span: sp },
                        ];
                        blocks.push(BasicBlock {
                            instructions: chk,
                            terminator: Some(Terminator::Br { cond: cond_slot, then_block: ub_id, else_block: h }),
                        });
                        let mut uins = Vec::new();
                        for _ in 0..u {
                            let mut smap: Vec<Slot> = (0..old_nslots).map(|i| Slot(i as u32)).collect();
                            for old in &clone_list {
                                let fresh = Slot(slots.len() as u32);
                                slots.push(slots[old.idx()].clone());
                                smap[old.idx()] = fresh;
                            }
                            for inst in &bi {
                                uins.push(si_remap_inst(inst, &smap));
                            }
                        }
                        blocks.push(BasicBlock {
                            instructions: uins,
                            terminator: Some(Terminator::Jmp(check_id)),
                        });
                        transformed = true;
                    }
                }
            }
            h += 1;
        }
        f.blocks = blocks;
        f.slots = slots;
        out.push(f);
    }
    out
}

fn is_option_i64_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Enum(n, targs) if n == "Option" && targs.len() == 1 && targs[0] == Ty::I64)
}

fn is_string_i64_map_ty(ty: &Ty) -> bool {
    matches!(ty, Ty::Map(k, v) if **k == Ty::String && **v == Ty::I64)
}

fn fold_get_matches(funcs: Vec<IrFunc>) -> Vec<IrFunc> {
    let sp = Span::new(0, 0);
    let mut out = Vec::new();
    for (fi, mut f) in funcs.into_iter().enumerate() {
        let mut blocks = std::mem::take(&mut f.blocks);
        let nblocks = blocks.len();
        let slots = f.slots.clone();
        for bi in 0..nblocks {
            let ins = blocks[bi].instructions.clone();
            let mut call_i: isize = -1;
            let mut opt = Slot(0);
            let mut map_s = Slot(0);
            let mut key_s = Slot(0);
            let mut call_span = sp.clone();
            for (si, inst) in ins.iter().enumerate() {
                if call_i >= 0 {
                    continue;
                }
                if let Inst::Call { dst, callee, args, ret_ty, span, .. } = inst {
                    if callee == "get"
                        && args.len() == 2
                        && is_option_i64_ty(ret_ty)
                        && args[0].idx() < slots.len()
                        && is_string_i64_map_ty(&slots[args[0].idx()])
                    {
                        call_i = si as isize;
                        opt = *dst;
                        map_s = args[0];
                        key_s = args[1];
                        call_span = span.clone();
                    }
                }
            }
            if call_i < 0 {
                continue;
            }
            let call_i = call_i as usize;
            let mut tag_i: isize = -1;
            let mut tag_s = Slot(0);
            for si2 in (call_i + 1)..ins.len() {
                if tag_i >= 0 {
                    break;
                }
                if let Inst::LoadTag { dst, obj } = &ins[si2] {
                    if *obj == opt {
                        tag_i = si2 as isize;
                        tag_s = *dst;
                    }
                }
            }
            let mut ok = tag_i >= 0 && (tag_i as usize) + 2 < ins.len();
            let tag_i = if tag_i >= 0 { tag_i as usize } else { 0 };
            let mut const_s = Slot(0);
            let mut cmp_s = Slot(0);
            if ok {
                match &ins[tag_i + 1] {
                    Inst::ConstInt { dst, val } if *val == 0 => const_s = *dst,
                    _ => ok = false,
                }
                match &ins[tag_i + 2] {
                    Inst::Binary { dst, op, lhs, rhs, operand_ty, .. }
                        if *op == BinOp::Eq
                            && *operand_ty == Ty::I64
                            && ((*lhs == tag_s && *rhs == const_s) || (*lhs == const_s && *rhs == tag_s)) =>
                    {
                        cmp_s = *dst;
                    }
                    _ => ok = false,
                }
            }
            let mut br_then = usize::MAX;
            let mut br_else = usize::MAX;
            if ok {
                if let Some(Terminator::Br { cond, then_block, else_block }) = &blocks[bi].terminator {
                    if *cond == cmp_s {
                        br_then = *then_block;
                        br_else = *else_block;
                    } else {
                        ok = false;
                    }
                } else {
                    ok = false;
                }
            }
            let mut some_b = usize::MAX;
            let mut none_b = usize::MAX;
            let mut val_slot = Slot(0);
            if ok {
                if br_then >= nblocks || br_else >= nblocks || br_then == br_else {
                    ok = false;
                }
            }
            if ok {
                for tb in [br_then, br_else] {
                    let tins = &blocks[tb].instructions;
                    if tins.is_empty() {
                        ok = false;
                        break;
                    }
                    match &tins[0] {
                        Inst::UnpackStruct { obj, offset, size, dsts } => {
                            if *obj == opt && *offset == 16 && *size == 24 && dsts.len() == 1 {
                                some_b = tb;
                                val_slot = dsts[0];
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        Inst::Drop { slot } => {
                            if *slot == opt {
                                none_b = tb;
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if some_b == usize::MAX || none_b == usize::MAX {
                    ok = false;
                }
            }
            if ok {
                'outer: for (bj, blk) in blocks.iter().enumerate() {
                    for (ij, inst) in blk.instructions.iter().enumerate() {
                        let allowed = (bj == bi && ij == call_i)
                            || (bj == bi && ij == tag_i)
                            || (bj == some_b && ij == 0)
                            || (bj == none_b && ij == 0);
                        if !allowed && (inst_uses_slot(inst, opt) || inst_writes_slot(inst, opt)) {
                            ok = false;
                            break 'outer;
                        }
                    }
                }
            }
            if ok {
                'outer2: for (bj2, blk2) in blocks.iter().enumerate() {
                    for (ij2, inst2) in blk2.instructions.iter().enumerate() {
                        let in_removed = bj2 == bi && (ij2 == tag_i || ij2 == tag_i + 1 || ij2 == tag_i + 2);
                        if !in_removed {
                            if inst_uses_slot(inst2, tag_s) || inst_writes_slot(inst2, tag_s) {
                                ok = false;
                                break 'outer2;
                            }
                            if inst_uses_slot(inst2, const_s) || inst_writes_slot(inst2, const_s) {
                                ok = false;
                                break 'outer2;
                            }
                        }
                    }
                }
            }
            if ok {
                let sfx = format!("{fi}_{bi}_{call_i}");
                let mut new_ins = Vec::new();
                for (j, inst) in ins.iter().enumerate() {
                    if j == call_i {
                        new_ins.push(Inst::Call {
                            dst: cmp_s,
                            callee: format!("__mg_raw_{sfx}"),
                            args: vec![map_s, key_s],
                            ret_ty: Ty::Bool,
                            span: call_span.clone(),
                        });
                    } else if j != tag_i && j != tag_i + 1 && j != tag_i + 2 {
                        new_ins.push(inst.clone());
                    }
                }
                blocks[bi] = BasicBlock {
                    instructions: new_ins,
                    terminator: Some(Terminator::Br { cond: cmp_s, then_block: some_b, else_block: none_b }),
                };
                let sins = blocks[some_b].instructions.clone();
                let mut new_some = vec![Inst::Call {
                    dst: val_slot,
                    callee: format!("__mg_val_{sfx}"),
                    args: Vec::new(),
                    ret_ty: Ty::I64,
                    span: sp.clone(),
                }];
                new_some.extend_from_slice(&sins[1..]);
                blocks[some_b] = BasicBlock { instructions: new_some, terminator: blocks[some_b].terminator.clone() };
                let nins = blocks[none_b].instructions.clone();
                blocks[none_b] = BasicBlock {
                    instructions: nins[1..].to_vec(),
                    terminator: blocks[none_b].terminator.clone(),
                };
            }
        }
        f.blocks = blocks;
        out.push(f);
    }
    out
}

pub fn lower(prog: &Program) -> IrProgram {
    let layouts = layouts_from_program(prog);
    let mut field_names = HashMap::new();
    field_names.insert(
        "RunResult".to_string(),
        vec!["code".to_string(), "stdout".to_string(), "stderr".to_string()],
    );
    for item in &prog.items {
        if let Item::Struct(sd) = item {
            if !sd.type_params.is_empty() {
                continue;
            }
            field_names.insert(
                sd.name.clone(),
                sd.fields.iter().map(|(n, _, _)| n.clone()).collect(),
            );
        }
    }
    let ctx = Ctx { layouts: &layouts, field_names };
    let mut funcs = Vec::new();
    let mut lambda_counter = 0u32;
    let mut lambdas = Vec::new();
    for item in &prog.items {
        if let Item::Func(f) = item {
            if !f.type_params.is_empty() {
                continue;
            }
            let mut irf = lower_func(f, &ctx, &mut lambda_counter, &mut lambdas);
            ownership_pass(&mut irf, &layouts);
            funcs.push(irf);
        }
    }
    funcs.extend(lambdas);
    let funcs = fold_get_matches(unroll_simple_loops(unroll_push_loops(unroll_mod_loops(unroll_affine_loops(fold_set_loads(si_inline_all(reorder_pure_calls(funcs))))))));
    let ir = IrProgram { funcs, layouts };
    if let Err(e) = ir.verify() {
        panic!("IR verifier failed: {e}");
    }
    ir
}

pub fn lower_tests(prog: &Program, tests: &[(String, String)]) -> IrProgram {
    let layouts = layouts_from_program(prog);
    let mut field_names = HashMap::new();
    field_names.insert(
        "RunResult".to_string(),
        vec!["code".to_string(), "stdout".to_string(), "stderr".to_string()],
    );
    for item in &prog.items {
        if let Item::Struct(sd) = item {
            if !sd.type_params.is_empty() {
                continue;
            }
            field_names.insert(
                sd.name.clone(),
                sd.fields.iter().map(|(n, _, _)| n.clone()).collect(),
            );
        }
    }
    let ctx = Ctx { layouts: &layouts, field_names };
    let mut funcs = Vec::new();
    let mut lambda_counter = 0u32;
    let mut lambdas = Vec::new();
    for item in &prog.items {
        if let Item::Func(f) = item {
            if f.name == "main" || !f.type_params.is_empty() {
                continue;
            }
            let mut irf = lower_func(f, &ctx, &mut lambda_counter, &mut lambdas);
            ownership_pass(&mut irf, &layouts);
            funcs.push(irf);
        }
    }
    let mut stmts = Vec::new();
    for (callee, display) in tests {
        let mut call = Expr::new(
            ExprKind::Call { path: vec![callee.clone()], args: Vec::new() },
            Span::new(0, 0),
        );
        call.ty = Ty::Unit;
        stmts.push(Stmt::Expr(call));
        let mut msg = Expr::new(ExprKind::Str(format!("ok {display}")), Span::new(0, 0));
        msg.ty = Ty::String;
        let mut pr = Expr::new(
            ExprKind::Call { path: vec!["print".into()], args: vec![msg] },
            Span::new(0, 0),
        );
        pr.ty = Ty::Unit;
        stmts.push(Stmt::Expr(pr));
    }
    let mut summary = Expr::new(
        ExprKind::Str(format!("{} tests passed", tests.len())),
        Span::new(0, 0),
    );
    summary.ty = Ty::String;
    let mut pr = Expr::new(
        ExprKind::Call { path: vec!["print".into()], args: vec![summary] },
        Span::new(0, 0),
    );
    pr.ty = Ty::Unit;
    stmts.push(Stmt::Expr(pr));
    let harness = Func {
        name: "main".into(),
        type_params: Vec::new(),
        params: Vec::new(),
        ret: Ty::Unit,
        body: Block { stmts },
        span: Span::new(0, 0),
    };
    let mut irf = lower_func(&harness, &ctx, &mut lambda_counter, &mut lambdas);
    ownership_pass(&mut irf, &layouts);
    funcs.push(irf);
    funcs.extend(lambdas);
    let funcs = fold_get_matches(unroll_simple_loops(unroll_push_loops(unroll_mod_loops(unroll_affine_loops(fold_set_loads(si_inline_all(reorder_pure_calls(funcs))))))));
    let ir = IrProgram { funcs, layouts };
    if let Err(e) = ir.verify() {
        panic!("IR verifier failed: {e}");
    }
    ir
}

fn unpack_size(layouts: &Layouts, ty: &Ty) -> usize {
    match ty {
        Ty::Struct(name, _) => {
            if let Some(fields) = layouts.struct_fields(name) {
                return 16 + 8 * fields.len();
            }
        }
        Ty::Enum(name, args) => {
            if let Some(variants) = layouts.enum_variants(name, args) {
                let compact = enum_compact(name);
                if let Some((_, _, fields)) = layouts.enum_tagless_info(name, args) {
                    let hdr = if compact { 8 } else { 16 };
                    return hdr + 8 * fields.len();
                }
                let mut max_fields = 0usize;
                for (_, fields) in &variants {
                    if fields.len() > max_fields {
                        max_fields = fields.len();
                    }
                }
                let hdr = if compact { 16 } else { 24 };
                return hdr + 8 * max_fields;
            }
        }
        _ => {}
    }
    0
}

fn inst_slot_mentioned(inst: &Inst, slot: Slot) -> bool {
    let in_list = |v: &[Slot]| v.contains(&slot);
    match inst {
        Inst::ConstInt { dst, .. }
        | Inst::ConstFloat { dst, .. }
        | Inst::ConstBool { dst, .. }
        | Inst::ConstUnit { dst }
        | Inst::ConstStr { dst, .. }
        | Inst::VecNew { dst, .. }
        | Inst::MapNew { dst, .. } => *dst == slot,
        Inst::Mov { dst, src } | Inst::Dup { dst, src } => *dst == slot || *src == slot,
        Inst::Drop { slot: s } => *s == slot,
        Inst::Unary { dst, src, .. } => *dst == slot || *src == slot,
        Inst::Binary { dst, lhs, rhs, .. } => *dst == slot || *lhs == slot || *rhs == slot,
        Inst::Call { dst, args, .. } => *dst == slot || in_list(args),
        Inst::MutCall { dst, recv_in, recv_out, args, .. } => {
            *dst == slot || *recv_in == slot || *recv_out == slot || in_list(args)
        }
        Inst::Print { arg, .. } => *arg == slot,
        Inst::MakeClosure { dst, captures, .. } => *dst == slot || in_list(captures),
        Inst::CallClosure { dst, closure, args, .. } => {
            *dst == slot || *closure == slot || in_list(args)
        }
        Inst::MakeStruct { dst, args, .. } | Inst::MakeEnum { dst, args, .. } => {
            *dst == slot || in_list(args)
        }
        Inst::MakeArray { dst, elems, .. } => *dst == slot || in_list(elems),
        Inst::ArrayRepeat { dst, elem, .. } => *dst == slot || *elem == slot,
        Inst::VecWithCapacity { dst, cap, .. } => *dst == slot || *cap == slot,
        Inst::LoadField { dst, obj, .. } | Inst::LoadTag { dst, obj } => {
            *dst == slot || *obj == slot
        }
        Inst::StoreField { dst, obj, value, .. } => {
            *dst == slot || *obj == slot || *value == slot
        }
        Inst::LoadIndex { dst, obj, index, .. } => {
            *dst == slot || *obj == slot || *index == slot
        }
        Inst::StoreIndex { dst, obj, index, value, .. } => {
            *dst == slot || *obj == slot || *index == slot || *value == slot
        }
        Inst::UnpackStruct { obj, dsts, .. } => *obj == slot || in_list(dsts),
    }
}

fn term_slot_mentioned(term: &Option<Terminator>, slot: Slot) -> bool {
    match term {
        Some(Terminator::Jmp(_)) => false,
        Some(Terminator::Br { cond, .. }) => *cond == slot,
        Some(Terminator::Ret { value, .. }) => match value {
            Some(v) => *v == slot,
            None => false,
        },
        Some(Terminator::Unreachable) | None => false,
    }
}

fn pattern_subs_irrefutable(subs: &[Pattern]) -> bool {
    subs.iter().all(|p| matches!(p, Pattern::Wild(_) | Pattern::Binding(_, _)))
}

fn rewrite_unpack_block(
    f: &mut IrFunc,
    bi: usize,
    live_out: &HashSet<Slot>,
    layouts: &Layouts,
) {
    let insts = f.blocks[bi].instructions.clone();
    let mut out: Vec<Inst> = Vec::new();
    let mut i = 0usize;
    while i < insts.len() {
        let mut did = false;
        if let Inst::LoadField { obj: obj_slot, offset: base_off, .. } = &insts[i] {
            let obj = *obj_slot;
            let offset = *base_off;
            let size = unpack_size(layouts, &f.slots[obj.idx()]);
            if is_owned(&f.slots[obj.idx()]) && size > 0 && !live_out.contains(&obj) {
                let mut clean = !term_slot_mentioned(&f.blocks[bi].terminator, obj);
                let mut p = 0usize;
                while p < i && clean {
                    if inst_slot_mentioned(&insts[p], obj) {
                        let mut def_only = false;
                        if let Inst::Mov { dst, src } = &insts[p] {
                            if *dst == obj && *src != obj {
                                def_only = true;
                            }
                        }
                        if !def_only {
                            clean = false;
                        }
                    }
                    p += 1;
                }
                if clean {
                    let mut dsts: Vec<Slot> = Vec::new();
                    let mut moves: Vec<Inst> = Vec::new();
                    let mut j = i;
                    let mut scanning = true;
                    while scanning && j < insts.len() {
                        match &insts[j] {
                            Inst::LoadField { obj: o2, offset: off2, dst, .. } => {
                                if *o2 == obj
                                    && *off2 == offset + 8 * dsts.len()
                                    && *dst != obj
                                    && !dsts.contains(dst)
                                {
                                    dsts.push(*dst);
                                    j += 1;
                                } else {
                                    scanning = false;
                                }
                            }
                            Inst::Mov { dst, src } => {
                                if *dst != obj && !dsts.contains(dst) && dsts.contains(src) {
                                    moves.push(insts[j].clone());
                                    j += 1;
                                } else {
                                    scanning = false;
                                }
                            }
                            _ => scanning = false,
                        }
                    }
                    if dsts.is_empty() {
                        clean = false;
                    }
                    if let Ty::Struct(_, _) = &f.slots[obj.idx()] {
                        if offset != 16 || 16 + 8 * dsts.len() != size {
                            clean = false;
                        }
                    }
                    let mut k = j;
                    while k < insts.len() && clean {
                        if inst_slot_mentioned(&insts[k], obj) {
                            clean = false;
                        }
                        k += 1;
                    }
                    if clean {
                        out.push(Inst::UnpackStruct { obj, offset, size, dsts });
                        out.extend(moves);
                        i = j;
                        did = true;
                    }
                }
            }
        }
        if !did {
            out.push(insts[i].clone());
            i += 1;
        }
    }
    f.blocks[bi].instructions = out;
}

fn rewrite_unpacks(f: &mut IrFunc, live_out: &[HashSet<Slot>], layouts: &Layouts) {
    for bi in 0..f.blocks.len() {
        rewrite_unpack_block(f, bi, &live_out[bi], layouts);
    }
}

fn scalar_struct_fields(ty: &Ty, layouts: &Layouts) -> Option<Vec<Ty>> {
    let Ty::Struct(name, _) = ty else {
        return None;
    };
    let fields = layouts.struct_fields(name)?;
    if fields.iter().all(|field| matches!(field, Ty::I64 | Ty::F64 | Ty::Bool)) {
        Some(fields)
    } else {
        None
    }
}

fn scalar_candidate_inst_ok(inst: &Inst, slot: Slot, cand: &[bool], slots: &[Ty]) -> bool {
    match inst {
        Inst::Mov { dst, src } => {
            if *dst == slot {
                return *src != slot && cand[src.idx()] && slots[src.idx()] == slots[slot.idx()];
            }
            if *src == slot {
                return *dst != slot && cand[dst.idx()] && slots[dst.idx()] == slots[slot.idx()];
            }
            true
        }
        Inst::MakeStruct { dst, args, .. } => *dst == slot || !args.contains(&slot),
        Inst::LoadField { dst, obj, .. } => {
            if *obj == slot {
                *dst != slot
            } else {
                *dst != slot && !inst_uses_slot(inst, slot)
            }
        }
        Inst::StoreField { dst, obj, value, .. } => {
            if *obj == slot {
                *value != slot && cand[dst.idx()]
            } else if *dst == slot {
                *value != slot && cand[obj.idx()]
            } else {
                !inst_uses_slot(inst, slot) && !inst_writes_slot(inst, slot)
            }
        }
        Inst::Drop { slot: dropped } => *dropped != slot,
        _ => !inst_uses_slot(inst, slot) && !inst_writes_slot(inst, slot),
    }
}

fn scalar_candidate_term_ok(term: &Option<Terminator>, slot: Slot) -> bool {
    match term {
        Some(Terminator::Ret { value: Some(value), .. }) => *value != slot,
        _ => true,
    }
}

fn scalar_replace_structs(f: &mut IrFunc, layouts: &Layouts) {
    let nslots = f.slots.len();
    let mut cand = vec![false; nslots];
    for i in 0..nslots {
        if !f.params.contains(&Slot(i as u32))
            && scalar_struct_fields(&f.slots[i], layouts).is_some()
        {
            cand[i] = true;
        }
    }
    loop {
        let mut changed = false;
        for i in 0..nslots {
            if !cand[i] {
                continue;
            }
            let slot = Slot(i as u32);
            let mut ok = true;
            for block in &f.blocks {
                if block
                    .instructions
                    .iter()
                    .any(|inst| !scalar_candidate_inst_ok(inst, slot, &cand, &f.slots))
                    || !scalar_candidate_term_ok(&block.terminator, slot)
                {
                    ok = false;
                    break;
                }
            }
            if !ok {
                cand[i] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if !cand.iter().any(|candidate| *candidate) {
        return;
    }

    let mut field_base = vec![None; nslots];
    for i in 0..nslots {
        if !cand[i] {
            continue;
        }
        let fields = scalar_struct_fields(&f.slots[i], layouts).unwrap();
        let base = f.slots.len();
        f.slots.extend(fields);
        field_base[i] = Some(base);
    }

    let old_blocks = f.blocks.clone();
    let mut new_blocks = Vec::with_capacity(old_blocks.len());
    for block in old_blocks {
        let mut nins = Vec::new();
        for inst in block.instructions {
            let mut handled = false;
            match &inst {
                Inst::MakeStruct { dst, args, .. } if cand[dst.idx()] => {
                    let base = field_base[dst.idx()].unwrap();
                    for (i, arg) in args.iter().enumerate() {
                        nins.push(Inst::Mov { dst: Slot((base + i) as u32), src: *arg });
                    }
                    handled = true;
                }
                Inst::Mov { dst, src } if cand[dst.idx()] && cand[src.idx()] => {
                    let dbase = field_base[dst.idx()].unwrap();
                    let sbase = field_base[src.idx()].unwrap();
                    let fields = scalar_struct_fields(&f.slots[dst.idx()], layouts).unwrap();
                    for i in 0..fields.len() {
                        nins.push(Inst::Mov {
                            dst: Slot((dbase + i) as u32),
                            src: Slot((sbase + i) as u32),
                        });
                    }
                    handled = true;
                }
                Inst::LoadField { dst, obj, offset, .. } if cand[obj.idx()] => {
                    if *offset >= 16 {
                        let idx = (*offset - 16) / 8;
                        let fields = scalar_struct_fields(&f.slots[obj.idx()], layouts).unwrap();
                        if idx < fields.len() {
                            let base = field_base[obj.idx()].unwrap();
                            nins.push(Inst::Mov { dst: *dst, src: Slot((base + idx) as u32) });
                            handled = true;
                        }
                    }
                }
                Inst::StoreField { dst, obj, offset, value, .. }
                    if cand[obj.idx()] && cand[dst.idx()] =>
                {
                    if *offset >= 16 {
                        let idx = (*offset - 16) / 8;
                        let fields = scalar_struct_fields(&f.slots[obj.idx()], layouts).unwrap();
                        if idx < fields.len() {
                            let dbase = field_base[dst.idx()].unwrap();
                            let obase = field_base[obj.idx()].unwrap();
                            for i in 0..fields.len() {
                                nins.push(Inst::Mov {
                                    dst: Slot((dbase + i) as u32),
                                    src: Slot((obase + i) as u32),
                                });
                            }
                            nins.push(Inst::Mov {
                                dst: Slot((dbase + idx) as u32),
                                src: *value,
                            });
                            handled = true;
                        }
                    }
                }
                Inst::Drop { slot } if cand[slot.idx()] => {
                    handled = true;
                }
                _ => {}
            }
            if !handled {
                nins.push(inst);
            }
        }
        new_blocks.push(BasicBlock { instructions: nins, terminator: block.terminator });
    }
    f.blocks = new_blocks;
}

fn ownership_pass(f: &mut IrFunc, layouts: &Layouts) {
    scalar_replace_structs(f, layouts);
    let (_, live_out0, _) = compute_liveness(f);
    rewrite_unpacks(f, &live_out0, layouts);
    let (live_in, live_out, after) = compute_liveness(f);
    let orig_blocks = f.blocks.len();

    let mut entry_drops = Vec::new();
    for &p in &f.params {
        if is_owned(&f.slots[p.idx()]) && !live_in[f.entry].contains(&p) {
            entry_drops.push(p);
        }
    }
    entry_drops.sort();

    for bi in 0..orig_blocks {
        let old = f.blocks[bi].instructions.clone();
        let mut new_insts = Vec::new();
        if bi == f.entry {
            for slot in entry_drops.iter().copied() {
                new_insts.push(Inst::Drop { slot });
            }
        }
        for (ii, inst) in old.into_iter().enumerate() {
            transform_inst(f, inst, &after[bi][ii], &mut new_insts);
        }
        f.blocks[bi].instructions = new_insts;
    }

    for bi in 0..orig_blocks {
        let term = f.blocks[bi].terminator.clone().unwrap();
        match term {
            Terminator::Jmp(target) => {
                let drops = edge_drops(&live_out[bi], &live_in[target]);
                for slot in drops {
                    f.blocks[bi].instructions.push(Inst::Drop { slot });
                }
            }
            Terminator::Br { cond, then_block, else_block } => {
                let then_drops = edge_drops(&live_out[bi], &live_in[then_block]);
                let else_drops = edge_drops(&live_out[bi], &live_in[else_block]);
                let new_then = if then_drops.is_empty() {
                    then_block
                } else {
                    add_edge_block(f, then_drops, then_block)
                };
                let new_else = if else_drops.is_empty() {
                    else_block
                } else {
                    add_edge_block(f, else_drops, else_block)
                };
                f.blocks[bi].terminator = Some(Terminator::Br {
                    cond,
                    then_block: new_then,
                    else_block: new_else,
                });
            }
            Terminator::Ret { .. } | Terminator::Unreachable => {}
        }
    }
}

fn add_edge_block(f: &mut IrFunc, drops: Vec<Slot>, target: BlockId) -> BlockId {
    let id = f.blocks.len();
    let instructions = drops.into_iter().map(|slot| Inst::Drop { slot }).collect();
    f.blocks.push(BasicBlock {
        instructions,
        terminator: Some(Terminator::Jmp(target)),
    });
    id
}

fn edge_drops(live_out: &HashSet<Slot>, live_in: &HashSet<Slot>) -> Vec<Slot> {
    let mut drops: Vec<Slot> = live_out.difference(live_in).copied().collect();
    drops.sort();
    drops
}

fn alloc_temp(f: &mut IrFunc, ty: Ty) -> Slot {
    let slot = Slot(f.slots.len() as u32);
    f.slots.push(ty);
    slot
}

fn dup_if_live(f: &mut IrFunc, slot: Slot, live_after: &HashSet<Slot>, dups: &mut Vec<Inst>) -> Slot {
    if is_owned(&f.slots[slot.idx()]) && live_after.contains(&slot) {
        let ty = f.slots[slot.idx()].clone();
        let tmp = alloc_temp(f, ty);
        dups.push(Inst::Dup { dst: tmp, src: slot });
        tmp
    } else {
        slot
    }
}

fn consume_args(
    f: &mut IrFunc,
    args: &mut [Slot],
    live_after: &HashSet<Slot>,
    dups: &mut Vec<Inst>,
) {
    for k in 0..args.len() {
        let slot = args[k];
        if !is_owned(&f.slots[slot.idx()]) {
            continue;
        }
        let repeated_later = args[k + 1..].iter().any(|&s| s == slot);
        if live_after.contains(&slot) || repeated_later {
            let ty = f.slots[slot.idx()].clone();
            let tmp = alloc_temp(f, ty);
            dups.push(Inst::Dup { dst: tmp, src: slot });
            args[k] = tmp;
        }
    }
}

fn drop_if_dead(
    f: &IrFunc,
    slot: Slot,
    live_after: &HashSet<Slot>,
    drops: &mut Vec<Inst>,
) {
    if is_owned(&f.slots[slot.idx()]) && !live_after.contains(&slot) {
        drops.push(Inst::Drop { slot });
    }
}

fn borrow_drop(f: &IrFunc, slot: Slot, live_after: &HashSet<Slot>, drops: &mut Vec<Inst>) {
    if is_owned(&f.slots[slot.idx()]) && !live_after.contains(&slot) && !drops.iter().any(|d| matches!(d, Inst::Drop { slot: s } if *s == slot)) {
        drops.push(Inst::Drop { slot });
    }
}

fn transform_inst(
    f: &mut IrFunc,
    mut inst: Inst,
    live_after: &HashSet<Slot>,
    out: &mut Vec<Inst>,
) {
    let mut dups: Vec<Inst> = Vec::new();
    let mut drops: Vec<Inst> = Vec::new();
    let mut def_drops: Vec<Inst> = Vec::new();

    match &mut inst {
        Inst::Mov { dst, src } => {
            if is_owned(&f.slots[dst.idx()]) {
                if dst == src {
                    if !live_after.contains(dst) {
                        drops.push(Inst::Drop { slot: *dst });
                    }
                } else {
                    if live_after.contains(src) {
                        let ty = f.slots[src.idx()].clone();
                        let tmp = alloc_temp(f, ty);
                        dups.push(Inst::Dup { dst: tmp, src: *src });
                        *src = tmp;
                    }
                    if !live_after.contains(dst) {
                        def_drops.push(Inst::Drop { slot: *dst });
                    }
                }
            }
        }
        Inst::ConstStr { dst, .. }
        | Inst::VecNew { dst, .. }
        | Inst::VecWithCapacity { dst, .. }
        | Inst::MapNew { dst, .. } => {
            if !live_after.contains(dst) {
                def_drops.push(Inst::Drop { slot: *dst });
            }
        }
        Inst::Dup { dst, src } => {
            borrow_drop(f, *src, live_after, &mut drops);
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::Call { dst, callee, args, ret_ty, .. } => {
            if call_borrows(callee) {
                for &a in args.iter() {
                    borrow_drop(f, a, live_after, &mut drops);
                }
            } else {
                consume_args(f, args, live_after, &mut dups);
            }
            if is_owned(ret_ty) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::MutCall { dst, recv_in, recv_out, args, recv_ty, ret_ty, .. } => {
            let new_recv = dup_if_live(f, *recv_in, live_after, &mut dups);
            *recv_in = new_recv;
            consume_args(f, args, live_after, &mut dups);
            if is_owned(recv_ty) {
                drop_if_dead(f, *recv_out, live_after, &mut def_drops);
            }
            if is_owned(ret_ty) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::Print { arg, .. } => {
            borrow_drop(f, *arg, live_after, &mut drops);
        }
        Inst::LoadTag { obj, .. } => {
            borrow_drop(f, *obj, live_after, &mut drops);
        }
        Inst::LoadField { dst, obj, ty, .. } => {
            borrow_drop(f, *obj, live_after, &mut drops);
            if is_owned(ty) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::LoadIndex { dst, obj, elem_ty, .. } => {
            borrow_drop(f, *obj, live_after, &mut drops);
            if is_owned(elem_ty) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::StoreField { dst, obj, value, .. } => {
            let mut vals = [*obj, *value];
            consume_args(f, &mut vals, live_after, &mut dups);
            *obj = vals[0];
            *value = vals[1];
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::StoreIndex { dst, obj, value, .. } => {
            let mut vals = [*obj, *value];
            consume_args(f, &mut vals, live_after, &mut dups);
            *obj = vals[0];
            *value = vals[1];
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::MakeClosure { dst, capture_tys, captures, .. } => {
            for k in 0..captures.len() {
                let slot = captures[k];
                if is_owned(&f.slots[slot.idx()]) {
                    let repeated = captures[k + 1..].iter().any(|&s| s == slot);
                    if live_after.contains(&slot) || repeated {
                        let ty = f.slots[slot.idx()].clone();
                        let tmp = alloc_temp(f, ty);
                        dups.push(Inst::Dup { dst: tmp, src: slot });
                        captures[k] = tmp;
                    }
                }
            }
            let _ = capture_tys;
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::CallClosure { dst, closure, args, .. } => {
            consume_args(f, args, live_after, &mut dups);
            borrow_drop(f, *closure, live_after, &mut drops);
            if is_owned(&f.slots[dst.idx()]) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::MakeStruct { dst, args, .. } | Inst::MakeEnum { dst, args, .. } => {
            consume_args(f, args, live_after, &mut dups);
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::MakeArray { dst, elems, .. } => {
            consume_args(f, elems, live_after, &mut dups);
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::ArrayRepeat { dst, elem, .. } => {
            let new_elem = dup_if_live(f, *elem, live_after, &mut dups);
            *elem = new_elem;
            drop_if_dead(f, *dst, live_after, &mut def_drops);
        }
        Inst::Unary { src, operand_ty, .. } => {
            if is_owned(operand_ty) {
                borrow_drop(f, *src, live_after, &mut drops);
            }
        }
        Inst::Binary { dst, lhs, rhs, operand_ty, .. } => {
            if is_owned(operand_ty) {
                borrow_drop(f, *lhs, live_after, &mut drops);
                if rhs != lhs {
                    borrow_drop(f, *rhs, live_after, &mut drops);
                }
            }
            if is_owned(&f.slots[dst.idx()]) {
                drop_if_dead(f, *dst, live_after, &mut def_drops);
            }
        }
        Inst::UnpackStruct { dsts, .. } => {
            for d in dsts.iter() {
                drop_if_dead(f, *d, live_after, &mut def_drops);
            }
        }
        _ => {}
    }

    out.extend(dups);
    out.push(inst);
    out.extend(drops);
    out.extend(def_drops);
}

fn compute_liveness(
    f: &IrFunc,
) -> (
    Vec<HashSet<Slot>>,
    Vec<HashSet<Slot>>,
    Vec<Vec<HashSet<Slot>>>,
) {
    let n = f.blocks.len();
    let mut live_in = vec![HashSet::new(); n];
    let mut live_out = vec![HashSet::new(); n];

    loop {
        let mut changed = false;
        for bi in 0..n {
            let mut out = HashSet::new();
            if let Some(term) = &f.blocks[bi].terminator {
                for succ in successors(term) {
                    out.extend(live_in[succ].iter().copied());
                }
            }
            let mut live = out.clone();
            if let Some(term) = &f.blocks[bi].terminator {
                add_term_uses(f, term, &mut live);
            }
            for inst in f.blocks[bi].instructions.iter().rev() {
                let (uses, defs) = inst_use_def(f, inst);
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

    let mut after = Vec::with_capacity(n);
    for bi in 0..n {
        let mut live = live_out[bi].clone();
        if let Some(term) = &f.blocks[bi].terminator {
            add_term_uses(f, term, &mut live);
        }
        let insts = &f.blocks[bi].instructions;
        let mut block_after = vec![HashSet::new(); insts.len()];
        for i in (0..insts.len()).rev() {
            block_after[i] = live.clone();
            let (uses, defs) = inst_use_def(f, &insts[i]);
            for d in defs {
                live.remove(&d);
            }
            for u in uses {
                live.insert(u);
            }
        }
        after.push(block_after);
    }

    (live_in, live_out, after)
}

fn successors(term: &Terminator) -> Vec<BlockId> {
    match term {
        Terminator::Jmp(t) => vec![*t],
        Terminator::Br { then_block, else_block, .. } => vec![*then_block, *else_block],
        Terminator::Ret { .. } | Terminator::Unreachable => Vec::new(),
    }
}

fn add_term_uses(f: &IrFunc, term: &Terminator, live: &mut HashSet<Slot>) {
    if let Terminator::Ret { value: Some(v), .. } = term {
        if is_owned(&f.slots[v.idx()]) {
            live.insert(*v);
        }
    }
}

fn own_use(f: &IrFunc, slot: Slot, out: &mut Vec<Slot>) {
    if is_owned(&f.slots[slot.idx()]) {
        out.push(slot);
    }
}

fn inst_use_def(f: &IrFunc, inst: &Inst) -> (Vec<Slot>, Vec<Slot>) {
    let mut uses = Vec::new();
    let mut defs = Vec::new();
    match inst {
        Inst::ConstStr { dst, .. }
        | Inst::VecNew { dst, .. }
        | Inst::MapNew { dst, .. }
        | Inst::VecWithCapacity { dst, .. } => {
            if is_owned(&f.slots[dst.idx()]) {
                defs.push(*dst);
            }
        }
        Inst::Mov { dst, src } => {
            if is_owned(&f.slots[dst.idx()]) {
                if dst == src {
                    uses.push(*src);
                } else {
                    uses.push(*src);
                    defs.push(*dst);
                }
            }
        }
        Inst::Dup { dst, src } => {
            uses.push(*src);
            defs.push(*dst);
        }
        Inst::Call { dst, args, ret_ty, .. } => {
            for &a in args {
                own_use(f, a, &mut uses);
            }
            if is_owned(ret_ty) {
                defs.push(*dst);
            }
        }
        Inst::MutCall { dst, recv_in, recv_out, args, recv_ty, ret_ty, .. } => {
            own_use(f, *recv_in, &mut uses);
            for &a in args {
                own_use(f, a, &mut uses);
            }
            if is_owned(recv_ty) {
                defs.push(*recv_out);
            }
            if is_owned(ret_ty) {
                defs.push(*dst);
            }
        }
        Inst::Print { arg, .. } => {
            own_use(f, *arg, &mut uses);
        }
        Inst::LoadTag { obj, .. } => {
            own_use(f, *obj, &mut uses);
        }
        Inst::LoadField { dst, obj, ty, .. } => {
            own_use(f, *obj, &mut uses);
            if is_owned(ty) {
                defs.push(*dst);
            }
        }
        Inst::LoadIndex { dst, obj, elem_ty, .. } => {
            own_use(f, *obj, &mut uses);
            if is_owned(elem_ty) {
                defs.push(*dst);
            }
        }
        Inst::StoreField { dst, obj, value, .. } => {
            own_use(f, *obj, &mut uses);
            own_use(f, *value, &mut uses);
            defs.push(*dst);
        }
        Inst::StoreIndex { dst, obj, value, .. } => {
            own_use(f, *obj, &mut uses);
            own_use(f, *value, &mut uses);
            defs.push(*dst);
        }
        Inst::MakeClosure { dst, capture_tys, captures, .. } => {
            for (t, c) in capture_tys.iter().zip(captures.iter()) {
                if is_owned(t) {
                    uses.push(*c);
                }
            }
            defs.push(*dst);
        }
        Inst::CallClosure { dst, closure, args, ret_ty, .. } => {
            own_use(f, *closure, &mut uses);
            for &a in args {
                own_use(f, a, &mut uses);
            }
            if is_owned(ret_ty) {
                defs.push(*dst);
            }
        }
        Inst::MakeStruct { dst, args, .. } | Inst::MakeEnum { dst, args, .. } => {
            for &a in args {
                own_use(f, a, &mut uses);
            }
            defs.push(*dst);
        }
        Inst::MakeArray { dst, elems, .. } => {
            for &e in elems {
                own_use(f, e, &mut uses);
            }
            defs.push(*dst);
        }
        Inst::ArrayRepeat { dst, elem, .. } => {
            own_use(f, *elem, &mut uses);
            defs.push(*dst);
        }
        Inst::Unary { src, operand_ty, .. } => {
            if is_owned(operand_ty) {
                uses.push(*src);
            }
        }
        Inst::Binary { dst, lhs, rhs, operand_ty, .. } => {
            if is_owned(operand_ty) {
                uses.push(*lhs);
                uses.push(*rhs);
            }
            if is_owned(&f.slots[dst.idx()]) {
                defs.push(*dst);
            }
        }
        Inst::UnpackStruct { obj, dsts, .. } => {
            own_use(f, *obj, &mut uses);
            for &d in dsts {
                if is_owned(&f.slots[d.idx()]) {
                    defs.push(d);
                }
            }
        }
        _ => {}
    }
    (uses, defs)
}

struct Ctx<'a> {
    layouts: &'a Layouts,
    field_names: HashMap<String, Vec<String>>,
}

fn lower_func(
    f: &Func,
    ctx: &Ctx,
    lambda_counter: &mut u32,
    lambdas: &mut Vec<IrFunc>,
) -> IrFunc {
    let mut l = Lowerer {
        ctx,
        lambda_counter,
        lambdas,
        ret: f.ret.clone(),
        params: Vec::new(),
        slots: Vec::new(),
        blocks: Vec::new(),
        current: 0,
        scopes: Vec::new(),
    };
    let entry = l.new_block();
    l.current = entry;

    let mut param_scope = Vec::new();
    for (name, ty, _) in &f.params {
        let slot = l.alloc_slot(ty.clone());
        l.params.push(slot);
        param_scope.push((name.clone(), Binding { slot }));
    }
    l.scopes.push(param_scope);

    l.lower_block(&f.body);

    if !l.terminated() {
        l.terminate(Terminator::Ret { value: None, ty: f.ret.clone() });
    }

    IrFunc {
        name: f.name.clone(),
        params: l.params,
        ret: f.ret.clone(),
        slots: l.slots,
        blocks: l.blocks,
        entry,
    }
}

#[derive(Clone, Debug)]
enum Step {
    Field { offset: usize, ty: Ty },
    Index { index: Slot, elem_ty: Ty, is_vec: bool, span: Span },
}

struct Lowerer<'a, 'b, 'c> {
    ctx: &'a Ctx<'b>,
    lambda_counter: &'c mut u32,
    lambdas: &'c mut Vec<IrFunc>,
    ret: Ty,
    params: Vec<Slot>,
    slots: Vec<Ty>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
    scopes: Vec<Vec<(String, Binding)>>,
}

impl<'a, 'b, 'c> Lowerer<'a, 'b, 'c> {
    fn alloc_slot(&mut self, ty: Ty) -> Slot {
        let slot = Slot(self.slots.len() as u32);
        self.slots.push(ty);
        slot
    }

    fn slot_ty(&self, slot: Slot) -> Ty {
        self.slots[slot.idx()].clone()
    }

    fn new_block(&mut self) -> BlockId {
        self.blocks.push(BasicBlock::default());
        self.blocks.len() - 1
    }

    fn terminated(&self) -> bool {
        self.blocks[self.current].terminator.is_some()
    }

    fn emit(&mut self, inst: Inst) {
        debug_assert!(!self.terminated(), "instruction emitted after terminator");
        self.blocks[self.current].instructions.push(inst);
    }

    fn terminate(&mut self, term: Terminator) {
        debug_assert!(!self.terminated(), "block terminated twice");
        self.blocks[self.current].terminator = Some(term);
    }

    fn try_lookup(&self, name: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .find_map(|(n, binding)| if n == name { Some(*binding) } else { None })
    }

    fn lookup(&self, name: &str) -> Binding {
        self.try_lookup(name)
            .unwrap_or_else(|| panic!("IR lowering: unresolved variable `{name}`"))
    }

    fn lower_block(&mut self, b: &Block) {
        self.scopes.push(Vec::new());
        for stmt in &b.stmts {
            if self.terminated() {
                break;
            }
            self.lower_stmt(stmt);
        }
        self.scopes.pop();
    }

    fn bind(&mut self, name: &str, slot: Slot) {
        self.scopes.last_mut().unwrap().push((name.to_string(), Binding { slot }));
    }

    fn lower_stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { name, init, mutable, .. } => {
                let _ = mutable;
                let temp = self.lower_expr(init);
                let slot = self.alloc_slot(init.ty.clone());
                self.emit(Inst::Mov { dst: slot, src: temp });
                if self.scopes.is_empty() {
                    self.scopes.push(Vec::new());
                }
                self.bind(name, slot);
            }
            Stmt::Assign { target, value, .. } => {
                let mut steps = Vec::new();
                let root_slot = self.collect_place(target, &mut steps);
                let val = self.lower_expr(value);
                if steps.is_empty() {
                    self.emit(Inst::Mov { dst: root_slot, src: val });
                } else {
                    let updated = self.apply_update(root_slot, &steps, val);
                    self.emit(Inst::Mov { dst: root_slot, src: updated });
                }
            }
            Stmt::If { cond, then, els, .. } => {
                let cond_slot = self.lower_expr(cond);
                let then_b = self.new_block();
                let else_b = self.new_block();
                let end_b = self.new_block();
                self.terminate(Terminator::Br {
                    cond: cond_slot,
                    then_block: then_b,
                    else_block: else_b,
                });
                self.current = then_b;
                self.lower_block(then);
                let then_fell = !self.terminated();
                if then_fell {
                    self.terminate(Terminator::Jmp(end_b));
                }
                self.current = else_b;
                if let Some(els) = els {
                    self.lower_block(els);
                }
                let else_fell = !self.terminated();
                if else_fell {
                    self.terminate(Terminator::Jmp(end_b));
                }
                self.current = end_b;
                if !then_fell && !else_fell {
                    self.terminate(Terminator::Unreachable);
                }
            }
            Stmt::While { cond, body, .. } => {
                let loop_b = self.new_block();
                let body_b = self.new_block();
                let end_b = self.new_block();
                self.terminate(Terminator::Jmp(loop_b));
                self.current = loop_b;
                let cond_slot = self.lower_expr(cond);
                self.terminate(Terminator::Br {
                    cond: cond_slot,
                    then_block: body_b,
                    else_block: end_b,
                });
                self.current = body_b;
                self.lower_block(body);
                if !self.terminated() {
                    self.terminate(Terminator::Jmp(loop_b));
                }
                self.current = end_b;
            }
            Stmt::Match { scrutinee, arms, .. } => {
                let scrut = self.lower_expr(scrutinee);
                let sty = scrutinee.ty.clone();
                let sty_enum = matches!(sty, Ty::Enum(_, _));
                let mut shared_tag: Option<Slot> = None;
                if arms.len() > 1 {
                    let has_enum_pat = arms.iter().any(|a| matches!(a.pattern, Pattern::Enum { .. }));
                    if sty_enum && has_enum_pat {
                        let tag = self.alloc_slot(Ty::I64);
                        shared_tag = Some(tag);
                        self.emit(Inst::LoadTag { dst: tag, obj: scrut });
                    }
                }
                let mut skip_second_tag = false;
                if sty_enum && arms.len() == 2 {
                    if let Ty::Enum(enm, eargs) = &sty {
                        if let Some((unit_idx, payload_idx, _)) = self.ctx.layouts.enum_tagless_info(enm, eargs) {
                            if let (Pattern::Enum { variant: v0, subs: s0, .. }, Pattern::Enum { variant: v1, subs: s1, .. }) = (&arms[0].pattern, &arms[1].pattern) {
                                if pattern_subs_irrefutable(s0) && pattern_subs_irrefutable(s1) {
                                    let (i0, _) = self.enum_variant_index(enm, eargs, v0);
                                    let (i1, _) = self.enum_variant_index(enm, eargs, v1);
                                    if (i0 == unit_idx && i1 == payload_idx) || (i0 == payload_idx && i1 == unit_idx) {
                                        skip_second_tag = true;
                                    }
                                }
                            }
                        }
                    }
                }
                let end_b = self.new_block();
                let mut fell_through = false;
                let mut test_start = self.current;
                for (ai, arm) in arms.iter().enumerate() {
                    self.current = test_start;
                    if self.terminated() {
                        self.current = self.new_block();
                        self.terminate(Terminator::Unreachable);
                        break;
                    }
                    let body_b = self.new_block();
                    let next_b = self.new_block();
                    self.scopes.push(Vec::new());
                    let assume_tag = skip_second_tag && ai == 1;
                    self.lower_pattern_test(&arm.pattern, scrut, &sty, next_b, shared_tag, assume_tag);
                    if !self.terminated() {
                        self.terminate(Terminator::Jmp(body_b));
                    }
                    self.current = body_b;
                    self.lower_block(&arm.body);
                    let arm_fell = !self.terminated();
                    if arm_fell {
                        self.terminate(Terminator::Jmp(end_b));
                    }
                    fell_through |= arm_fell;
                    self.scopes.pop();
                    if ai + 1 == arms.len() {
                        self.current = next_b;
                        self.terminate(Terminator::Unreachable);
                    } else {
                        test_start = next_b;
                    }
                }
                if arms.is_empty() {
                    self.current = self.new_block();
                    self.terminate(Terminator::Unreachable);
                }
                self.current = end_b;
                if !fell_through {
                    self.terminate(Terminator::Unreachable);
                }
            }
            Stmt::Return { value, .. } => {
                let val = value.as_ref().map(|e| self.lower_expr(e));
                let ret_ty = self.ret.clone();
                self.terminate(Terminator::Ret { value: val, ty: ret_ty });
            }
            Stmt::Expr(e) => {
                let _ = self.lower_expr(e);
            }
        }
    }

    fn collect_place(&mut self, target: &Expr, steps: &mut Vec<Step>) -> Slot {
        match &target.kind {
            ExprKind::Var(name) => self.lookup(name).slot,
            ExprKind::Field { base, field } => {
                let root = self.collect_place(base, steps);
                let Ty::Struct(sname, _) = &base.ty else {
                    panic!("IR lowering: field on non-struct");
                };
                let fields = self.ctx.layouts.struct_fields(sname).expect("struct layout");
                let idx = fields
                    .iter()
                    .enumerate()
                    .find(|(i, _)| self.field_name_of(sname, *i) == *field)
                    .map(|(i, _)| i)
                    .unwrap_or_else(|| panic!("IR lowering: unknown field `{field}` on `{sname}`"));
                steps.push(Step::Field { offset: 16 + 8 * idx, ty: target.ty.clone() });
                root
            }
            ExprKind::Index { base, index } => {
                let root = self.collect_place(base, steps);
                let idx_slot = self.lower_expr(index);
                let is_vec = matches!(base.ty, Ty::Vec(_));
                steps.push(Step::Index {
                    index: idx_slot,
                    elem_ty: target.ty.clone(),
                    is_vec,
                    span: target.span,
                });
                root
            }
            _ => panic!("IR lowering: invalid assignment target"),
        }
    }

    fn field_name_of(&self, sname: &str, idx: usize) -> String {
        // Layouts store field types in declaration order, and struct literal lowering also
        // needs names. We reconstruct names from the current program's struct definitions
        // via a side table stored on the lowerer.
        self.struct_field_names(sname)[idx].clone()
    }

    fn struct_field_names(&self, sname: &str) -> Vec<String> {
        self.ctx.field_names.get(sname).cloned().unwrap_or_default()
    }

    fn apply_update(&mut self, obj: Slot, steps: &[Step], value: Slot) -> Slot {
        let step = &steps[0];
        if steps.len() == 1 {
            let obj_ty = self.slot_ty(obj);
            let dst = self.alloc_slot(obj_ty);
            match step {
                Step::Field { offset, ty } => {
                    self.emit(Inst::StoreField {
                        dst,
                        obj,
                        offset: *offset,
                        field_ty: ty.clone(),
                        value,
                    });
                }
                Step::Index { index, elem_ty, is_vec, span } => {
                    self.emit(Inst::StoreIndex {
                        dst,
                        obj,
                        index: *index,
                        elem_ty: elem_ty.clone(),
                        is_vec: *is_vec,
                        value,
                        span: *span,
                    });
                }
            }
            dst
        } else {
            let next = &steps[1];
            let child_ty = match step {
                Step::Field { ty, .. } => ty.clone(),
                Step::Index { elem_ty, .. } => elem_ty.clone(),
            };
            let child = self.alloc_slot(child_ty);
            match step {
                Step::Field { offset, ty } => {
                    self.emit(Inst::LoadField { dst: child, obj, offset: *offset, ty: ty.clone() });
                }
                Step::Index { index, elem_ty, is_vec, span } => {
                    self.emit(Inst::LoadIndex {
                        dst: child,
                        obj,
                        index: *index,
                        elem_ty: elem_ty.clone(),
                        is_vec: *is_vec,
                        span: *span,
                    });
                }
            }
            let updated_child = self.apply_update(child, &steps[1..], value);
            let obj_ty = self.slot_ty(obj);
            let dst = self.alloc_slot(obj_ty);
            match step {
                Step::Field { offset, ty } => {
                    self.emit(Inst::StoreField {
                        dst,
                        obj,
                        offset: *offset,
                        field_ty: ty.clone(),
                        value: updated_child,
                    });
                }
                Step::Index { index, elem_ty, is_vec, span } => {
                    self.emit(Inst::StoreIndex {
                        dst,
                        obj,
                        index: *index,
                        elem_ty: elem_ty.clone(),
                        is_vec: *is_vec,
                        value: updated_child,
                        span: *span,
                    });
                }
            }
            let _ = next;
            dst
        }
    }

    fn enum_variant_index(&self, ename: &str, args: &[Ty], variant: &str) -> (usize, Vec<Ty>) {
        let variants = self.ctx.layouts.enum_variants(ename, args).expect("enum layout");
        for (i, (v, fs)) in variants.into_iter().enumerate() {
            if v == variant {
                return (i, fs);
            }
        }
        panic!("IR lowering: unknown variant `{variant}` of `{ename}`");
    }

    fn lower_pattern_test(&mut self, pat: &Pattern, value: Slot, val_ty: &Ty, fail_b: BlockId, top_tag: Option<Slot>, assume_tag: bool) {
        match pat {
            Pattern::Wild(_) => {}
            Pattern::Binding(name, _) => {
                let slot = self.alloc_slot(val_ty.clone());
                self.emit(Inst::Mov { dst: slot, src: value });
                self.bind(name, slot);
            }
            Pattern::Int(v, _) => {
                let c = self.alloc_slot(Ty::I64);
                self.emit(Inst::ConstInt { dst: c, val: *v });
                self.branch_eq(value, c, Ty::I64, pat.span(), fail_b);
            }
            Pattern::Float(v, _) => {
                let c = self.alloc_slot(Ty::F64);
                self.emit(Inst::ConstFloat { dst: c, val: *v });
                self.branch_eq(value, c, Ty::F64, pat.span(), fail_b);
            }
            Pattern::Bool(v, _) => {
                let c = self.alloc_slot(Ty::Bool);
                self.emit(Inst::ConstBool { dst: c, val: *v });
                self.branch_eq(value, c, Ty::Bool, pat.span(), fail_b);
            }
            Pattern::Str(v, _) => {
                let c = self.alloc_slot(Ty::String);
                self.emit(Inst::ConstStr { dst: c, bytes: v.clone() });
                self.branch_eq(value, c, Ty::String, pat.span(), fail_b);
            }
            Pattern::Enum { enum_path, variant, subs, .. } => {
                let Ty::Enum(ename, args) = val_ty else {
                    panic!("IR lowering: enum pattern on non-enum");
                };
                let pat_enum = enum_path.join("::");
                if pat_enum != *ename {
                    panic!("IR lowering: enum pattern mismatch");
                }
                let (vidx, fields) = self.enum_variant_index(ename, args, variant);
                if !assume_tag {
                    let tag = match top_tag {
                        Some(t) => t,
                        None => {
                            let t = self.alloc_slot(Ty::I64);
                            self.emit(Inst::LoadTag { dst: t, obj: value });
                            t
                        }
                    };
                    let idx = self.alloc_slot(Ty::I64);
                    self.emit(Inst::ConstInt { dst: idx, val: vidx as i64 });
                    self.branch_eq(tag, idx, Ty::I64, pat.span(), fail_b);
                }
                let base_off = self.ctx.layouts.enum_payload_offset(ename, args, vidx);
                for (i, sub) in subs.iter().enumerate() {
                    let fty = fields[i].clone();
                    let ftemp = self.alloc_slot(fty.clone());
                    self.emit(Inst::LoadField {
                        dst: ftemp,
                        obj: value,
                        offset: base_off + 8 * i,
                        ty: fty.clone(),
                    });
                    self.lower_pattern_test(sub, ftemp, &fty, fail_b, None, false);
                }
            }
        }
    }

    fn branch_eq(&mut self, value: Slot, constant: Slot, ty: Ty, span: Span, fail_b: BlockId) {
        let cond = self.alloc_slot(Ty::Bool);
        self.emit(Inst::Binary {
            dst: cond,
            op: BinOp::Eq,
            lhs: value,
            rhs: constant,
            operand_ty: ty,
            span,
        });
        let cont = self.new_block();
        self.terminate(Terminator::Br {
            cond,
            then_block: cont,
            else_block: fail_b,
        });
        self.current = cont;
    }

    fn lower_lambda(
        &mut self,
        params: &[(String, Ty, Span)],
        ret: &Ty,
        body: &Block,
        captures: &[(String, Ty)],
    ) -> (u32, String) {
        let lid = *self.lambda_counter;
        *self.lambda_counter += 1;
        let lname = format!("__lambda_{lid}");
        let ctx = self.ctx;
        let mut irf = {
            let mut l = Lowerer {
                ctx,
                lambda_counter: &mut *self.lambda_counter,
                lambdas: &mut *self.lambdas,
                ret: ret.clone(),
                params: Vec::new(),
                slots: Vec::new(),
                blocks: Vec::new(),
                current: 0,
                scopes: Vec::new(),
            };
            let entry = l.new_block();
            l.current = entry;
            let hidden = l.alloc_slot(Ty::I64);
            l.params.push(hidden);
            let mut scope = Vec::new();
            for (pname, pty, _) in params {
                let slot = l.alloc_slot(pty.clone());
                l.params.push(slot);
                scope.push((pname.clone(), Binding { slot }));
            }
            for (i, (cname, cty)) in captures.iter().enumerate() {
                let slot = l.alloc_slot(cty.clone());
                l.emit(Inst::LoadField {
                    dst: slot,
                    obj: hidden,
                    offset: 24 + 8 * i,
                    ty: cty.clone(),
                });
                scope.push((cname.clone(), Binding { slot }));
            }
            l.scopes.push(scope);
            l.lower_block(body);
            if !l.terminated() {
                l.terminate(Terminator::Ret { value: None, ty: ret.clone() });
            }
            IrFunc {
                name: lname.clone(),
                params: l.params,
                ret: ret.clone(),
                slots: l.slots,
                blocks: l.blocks,
                entry,
            }
        };
        ownership_pass(&mut irf, self.ctx.layouts);
        self.lambdas.push(irf);
        (lid, lname)
    }

    fn lower_expr(&mut self, e: &Expr) -> Slot {
        match &e.kind {
            ExprKind::Int(v) => {
                let dst = self.alloc_slot(Ty::I64);
                self.emit(Inst::ConstInt { dst, val: *v });
                dst
            }
            ExprKind::Float(v) => {
                let dst = self.alloc_slot(Ty::F64);
                self.emit(Inst::ConstFloat { dst, val: *v });
                dst
            }
            ExprKind::Bool(v) => {
                let dst = self.alloc_slot(Ty::Bool);
                self.emit(Inst::ConstBool { dst, val: *v });
                dst
            }
            ExprKind::Str(s) => {
                let dst = self.alloc_slot(Ty::String);
                self.emit(Inst::ConstStr { dst, bytes: s.clone() });
                dst
            }
            ExprKind::Var(name) => self.lookup(name).slot,
            ExprKind::Path(path) => {
                let Ty::Enum(ename, args) = &e.ty else {
                    panic!("IR lowering: path expression is not an enum value");
                };
                let variant = path.last().unwrap();
                let (vidx, _) = self.enum_variant_index(ename, args, variant);
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::MakeEnum {
                    dst,
                    enum_name: ename.clone(),
                    type_args: args.clone(),
                    variant_idx: vidx,
                    args: Vec::new(),
                });
                dst
            }
            ExprKind::Unary(op, inner) => {
                let src = self.lower_expr(inner);
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::Unary {
                    dst,
                    op: *op,
                    src,
                    operand_ty: inner.ty.clone(),
                });
                dst
            }
            ExprKind::Binary(op, l, r) => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    return self.lower_short_circuit(*op, l, r);
                }
                let lhs = self.lower_expr(l);
                let rhs = self.lower_expr(r);
                let dst = self.alloc_slot(e.ty.clone());
                let operand_ty = l.ty.clone();
                self.emit(Inst::Binary {
                    dst,
                    op: *op,
                    lhs,
                    rhs,
                    operand_ty,
                    span: e.span,
                });
                dst
            }
            ExprKind::Call { path, args } => self.lower_call(path, args, &e.ty, e.span),
            ExprKind::Field { base, field } => {
                let obj = self.lower_expr(base);
                let Ty::Struct(sname, _) = &base.ty else {
                    panic!("IR lowering: field on non-struct");
                };
                let fields = self.ctx.layouts.struct_fields(sname).expect("struct layout");
                let idx = fields
                    .iter()
                    .enumerate()
                    .find(|(i, _)| self.field_name_of(sname, *i) == *field)
                    .map(|(i, _)| i)
                    .unwrap();
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::LoadField {
                    dst,
                    obj,
                    offset: 16 + 8 * idx,
                    ty: e.ty.clone(),
                });
                dst
            }
            ExprKind::Index { base, index } => {
                let obj = self.lower_expr(base);
                let idx = self.lower_expr(index);
                let is_vec = matches!(base.ty, Ty::Vec(_));
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::LoadIndex {
                    dst,
                    obj,
                    index: idx,
                    elem_ty: e.ty.clone(),
                    is_vec,
                    span: e.span,
                });
                dst
            }
            ExprKind::Try(inner) => {
                let r = self.lower_expr(inner);
                let Ty::Enum(_, rargs) = &inner.ty else {
                    panic!("IR lowering: ? on non-Result");
                };
                let ok_ty = rargs[0].clone();
                let err_ty = rargs[1].clone();
                let tag = self.alloc_slot(Ty::I64);
                self.emit(Inst::LoadTag { dst: tag, obj: r });
                let ok_idx = self.alloc_slot(Ty::I64);
                self.emit(Inst::ConstInt { dst: ok_idx, val: 0 });
                let is_ok = self.alloc_slot(Ty::Bool);
                self.emit(Inst::Binary {
                    dst: is_ok,
                    op: BinOp::Eq,
                    lhs: tag,
                    rhs: ok_idx,
                    operand_ty: Ty::I64,
                    span: e.span,
                });
                let ok_b = self.new_block();
                let err_b = self.new_block();
                let cont_b = self.new_block();
                self.terminate(Terminator::Br {
                    cond: is_ok,
                    then_block: ok_b,
                    else_block: err_b,
                });
                self.current = err_b;
                let err_val = self.alloc_slot(err_ty.clone());
                self.emit(Inst::LoadField {
                    dst: err_val,
                    obj: r,
                    offset: 24,
                    ty: err_ty.clone(),
                });
                let Ty::Enum(ret_name, ret_args) = self.ret.clone() else {
                    panic!("IR lowering: ? in non-Result function");
                };
                let ret_enum = self.alloc_slot(self.ret.clone());
                let (err_vidx, _) = self.enum_variant_index(&ret_name, &ret_args, "Err");
                self.emit(Inst::MakeEnum {
                    dst: ret_enum,
                    enum_name: ret_name,
                    type_args: ret_args,
                    variant_idx: err_vidx,
                    args: vec![err_val],
                });
                let ret_ty = self.ret.clone();
                self.terminate(Terminator::Ret { value: Some(ret_enum), ty: ret_ty });
                self.current = ok_b;
                let ok_val = self.alloc_slot(ok_ty.clone());
                self.emit(Inst::LoadField {
                    dst: ok_val,
                    obj: r,
                    offset: 24,
                    ty: ok_ty,
                });
                self.terminate(Terminator::Jmp(cont_b));
                self.current = cont_b;
                ok_val
            }
            ExprKind::StructLit { name, fields } => {
                let def_fields = self.ctx.layouts.struct_fields(name).expect("struct layout");
                let field_names = self.struct_field_names(name);
                let mut lowered: Vec<(String, Slot)> = Vec::new();
                for (fname, fexpr, _) in fields {
                    let s = self.lower_expr(fexpr);
                    lowered.push((fname.clone(), s));
                }
                let mut args = Vec::with_capacity(def_fields.len());
                for fnm in &field_names {
                    let s = lowered
                        .iter()
                        .find(|(n, _)| n == fnm)
                        .map(|(_, s)| *s)
                        .unwrap_or_else(|| panic!("IR lowering: missing field `{fnm}`"));
                    args.push(s);
                }
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::MakeStruct { dst, name: name.clone(), args });
                dst
            }
            ExprKind::ArrayLit(elems) => {
                let mut slots = Vec::with_capacity(elems.len());
                for el in elems {
                    slots.push(self.lower_expr(el));
                }
                let elem_ty = match &e.ty {
                    Ty::Array(t, _) => (**t).clone(),
                    _ => panic!("IR lowering: array literal type"),
                };
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::MakeArray { dst, elem_ty, elems: slots });
                dst
            }
            ExprKind::ArrayRepeat(elem, count) => {
                let el = self.lower_expr(elem);
                let elem_ty = match &e.ty {
                    Ty::Array(t, _) => (**t).clone(),
                    _ => panic!("IR lowering: array repeat type"),
                };
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::ArrayRepeat { dst, elem_ty, count: *count, elem: el });
                dst
            }
            ExprKind::Closure { params, ret, body, captures } => {
                let (lid, lname) = self.lower_lambda(params, ret, body, captures);
                let mut cap_slots = Vec::new();
                let mut cap_tys = Vec::new();
                for (cname, cty) in captures {
                    cap_slots.push(self.lookup(cname).slot);
                    cap_tys.push(cty.clone());
                }
                let dst = self.alloc_slot(e.ty.clone());
                self.emit(Inst::MakeClosure {
                    dst,
                    lambda_name: lname,
                    lambda_id: lid,
                    capture_tys: cap_tys,
                    captures: cap_slots,
                });
                dst
            }
        }
    }

    fn lower_short_circuit(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Slot {
        let lhs = self.lower_expr(l);
        let res = self.alloc_slot(Ty::Bool);
        let rhs_b = self.new_block();
        let short_b = self.new_block();
        let end_b = self.new_block();
        let (then_b, else_b) = if op == BinOp::And {
            (rhs_b, short_b)
        } else {
            (short_b, rhs_b)
        };
        self.terminate(Terminator::Br { cond: lhs, then_block: then_b, else_block: else_b });
        self.current = short_b;
        let c = self.alloc_slot(Ty::Bool);
        self.emit(Inst::ConstBool { dst: c, val: op == BinOp::Or });
        self.emit(Inst::Mov { dst: res, src: c });
        self.terminate(Terminator::Jmp(end_b));
        self.current = rhs_b;
        let rhs = self.lower_expr(r);
        self.emit(Inst::Mov { dst: res, src: rhs });
        if !self.terminated() {
            self.terminate(Terminator::Jmp(end_b));
        }
        self.current = end_b;
        res
    }

    fn lower_call(&mut self, path: &[String], args: &[Expr], ret_ty: &Ty, span: Span) -> Slot {
        if path.len() == 2 {
            let first = path[0].as_str();
            let second = path[1].as_str();
            match first {
                "Vec" if second == "new" => {
                    let Ty::Vec(elem) = ret_ty else { panic!("Vec::new type") };
                    let dst = self.alloc_slot(ret_ty.clone());
                    self.emit(Inst::VecNew { dst, elem_ty: (**elem).clone() });
                    return dst;
                }
                "Vec" if second == "with_capacity" => {
                    let Ty::Vec(elem) = ret_ty else { panic!("Vec::with_capacity type") };
                    let cap = self.lower_expr(&args[0]);
                    let dst = self.alloc_slot(ret_ty.clone());
                    self.emit(Inst::VecWithCapacity {
                        dst,
                        elem_ty: (**elem).clone(),
                        cap,
                        span,
                    });
                    return dst;
                }
                "Map" if second == "new" => {
                    let Ty::Map(k, v) = ret_ty else { panic!("Map::new type") };
                    let dst = self.alloc_slot(ret_ty.clone());
                    self.emit(Inst::MapNew {
                        dst,
                        key_ty: (**k).clone(),
                        val_ty: (**v).clone(),
                    });
                    return dst;
                }
                _ => {
                    let Ty::Enum(ename, type_args) = ret_ty else {
                        panic!("IR lowering: enum constructor type");
                    };
                    let mut slots = Vec::with_capacity(args.len());
                    for a in args {
                        slots.push(self.lower_expr(a));
                    }
                    let (vidx, _) = self.enum_variant_index(ename, type_args, second);
                    let dst = self.alloc_slot(ret_ty.clone());
                    self.emit(Inst::MakeEnum {
                        dst,
                        enum_name: ename.clone(),
                        type_args: type_args.clone(),
                        variant_idx: vidx,
                        args: slots,
                    });
                    return dst;
                }
            }
        }
        let name = path[0].as_str();
        if is_mutating_builtin(name) {
            let ExprKind::Var(recv_name) = &args[0].kind else {
                panic!("IR lowering: mutating call receiver must be variable");
            };
            let recv_in = self.lookup(recv_name).slot;
            let recv_ty = args[0].ty.clone();
            let mut arg_slots = Vec::new();
            for a in &args[1..] {
                arg_slots.push(self.lower_expr(a));
            }
            let dst = self.alloc_slot(ret_ty.clone());
            let recv_out = self.alloc_slot(recv_ty.clone());
            self.emit(Inst::MutCall {
                dst,
                recv_in,
                recv_out,
                op: name.to_string(),
                args: arg_slots,
                recv_ty,
                ret_ty: ret_ty.clone(),
                span,
            });
            self.emit(Inst::Mov { dst: recv_in, src: recv_out });
            return dst;
        }
        if name == "print" || name == "eprint" {
            let arg = self.lower_expr(&args[0]);
            let ty = args[0].ty.clone();
            self.emit(Inst::Print { arg, ty, stderr: name == "eprint" });
            let dst = self.alloc_slot(Ty::Unit);
            self.emit(Inst::ConstUnit { dst });
            return dst;
        }
        if let Some(binding) = self.try_lookup(name) {
            if matches!(self.slot_ty(binding.slot), Ty::Fn(_, _)) {
                let mut arg_slots = Vec::with_capacity(args.len());
                for a in args {
                    arg_slots.push(self.lower_expr(a));
                }
                let dst = self.alloc_slot(ret_ty.clone());
                self.emit(Inst::CallClosure {
                    dst,
                    closure: binding.slot,
                    args: arg_slots,
                    ret_ty: ret_ty.clone(),
                    span,
                });
                return dst;
            }
        }
        let mut arg_slots = Vec::with_capacity(args.len());
        for a in args {
            arg_slots.push(self.lower_expr(a));
        }
        let dst = self.alloc_slot(ret_ty.clone());
        self.emit(Inst::Call {
            dst,
            callee: name.to_string(),
            args: arg_slots,
            ret_ty: ret_ty.clone(),
            span,
        });
        dst
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn lower_src(src: &str) -> IrProgram {
        let toks = crate::lexer::lex(src).unwrap();
        let mut prog = crate::parser::parse(&toks).unwrap();
        crate::checker::check(&mut prog).unwrap();
        lower(&prog)
    }

    fn count(f: &IrFunc, pred: impl Fn(&Inst) -> bool) -> usize {
        f.blocks
            .iter()
            .flat_map(|b| b.instructions.iter())
            .filter(|i| pred(i))
            .count()
    }

    #[test]
    fn ownership_lowers_all_owned_types() {
        let ir = lower_src(
            r#"
            struct P { s: String, v: Vec<i64>, }
            enum E { A(String), B, }
            fn idv(v: Vec<i64>) -> Vec<i64> { return v; }
            fn main() {
                var v: Vec<i64> = Vec::new();
                push(v, 1);
                let w = v;
                push(v, 2);
                let arr: [String; 2] = ["a", "b"];
                let p = P { s: "x", v: w };
                let e = E::A("z");
                print(len(v));
                print(len(arr));
                print(p.s);
                match (e) { E::A(s) => { print(s); } E::B => { } }
            }
            "#,
        );
        let main = ir.funcs.iter().find(|f| f.name == "main").unwrap();
        assert!(count(main, |i| matches!(i, Inst::Dup { .. })) > 0);
        assert!(count(main, |i| matches!(i, Inst::Drop { .. })) > 0);
        assert!(ir.verify().is_ok());
    }

    #[test]
    fn borrowed_builtin_args_do_not_dup_or_drop_consuming() {
        let ir = lower_src(
            r#"
            fn f(v: Vec<i64>) -> i64 {
                let a = len(v);
                let b = len(v);
                return a + b;
            }
            fn main() { let v: Vec<i64> = Vec::new(); print(f(v)); }
            "#,
        );
        let f = ir.funcs.iter().find(|f| f.name == "f").unwrap();
        assert_eq!(count(f, |i| matches!(i, Inst::Dup { .. })), 0);
        assert_eq!(count(f, |i| matches!(i, Inst::Drop { .. })), 1);
        assert!(ir.verify().is_ok());
    }

    #[test]
    fn verifier_rejects_vec_leak_and_double_drop() {
        let v = Slot(0);
        let f = IrFunc {
            name: "f".into(),
            params: vec![],
            ret: Ty::Unit,
            slots: vec![Ty::Vec(Box::new(Ty::I64))],
            blocks: vec![BasicBlock {
                instructions: vec![Inst::VecNew { dst: v, elem_ty: Ty::I64 }],
                terminator: Some(Terminator::Ret { value: None, ty: Ty::Unit }),
            }],
            entry: 0,
        };
        assert!(IrProgram { funcs: vec![f], layouts: Layouts::default() }.verify().is_err());

        let f = IrFunc {
            name: "f".into(),
            params: vec![],
            ret: Ty::Unit,
            slots: vec![Ty::Vec(Box::new(Ty::I64))],
            blocks: vec![BasicBlock {
                instructions: vec![
                    Inst::VecNew { dst: v, elem_ty: Ty::I64 },
                    Inst::Drop { slot: v },
                    Inst::Drop { slot: v },
                ],
                terminator: Some(Terminator::Ret { value: None, ty: Ty::Unit }),
            }],
            entry: 0,
        };
        assert!(IrProgram { funcs: vec![f], layouts: Layouts::default() }.verify().is_err());
    }

    #[test]
    fn verifier_rejects_use_after_owned_drop() {
        let s = Slot(0);
        let u = Slot(1);
        let f = IrFunc {
            name: "f".into(),
            params: vec![],
            ret: Ty::Unit,
            slots: vec![Ty::String, Ty::Unit],
            blocks: vec![BasicBlock {
                instructions: vec![
                    Inst::ConstStr { dst: s, bytes: "x".into() },
                    Inst::Drop { slot: s },
                    Inst::Print { arg: s, ty: Ty::String, stderr: false },
                    Inst::ConstUnit { dst: u },
                ],
                terminator: Some(Terminator::Ret { value: None, ty: Ty::Unit }),
            }],
            entry: 0,
        };
        assert!(IrProgram { funcs: vec![f], layouts: Layouts::default() }.verify().is_err());
    }
}
