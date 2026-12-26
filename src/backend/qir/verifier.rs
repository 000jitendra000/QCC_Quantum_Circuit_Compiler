//! Independent pure-Rust structural QIR 2.0 `.ll` verifier (`ADR-0014`).
//!
//! Checks emitted textual LLVM IR directly without trusting emitter memory:
//! - Zero legacy typed pointers (`%Qubit*`, `%Result*`, `i8*`)
//! - Required QIR 2.0 `!llvm.module.flags` and entry-point attributes
//! - Matching `declare` signatures for every `@__quantum__*` call
//! - Valid LLVM basic-block structure, SSA single-assignment uniqueness, and label targets
//! - Strict Base Profile ordering (no `br`/`switch`/`reset`/`read_result`, no gate after `mz`)

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::backend::qir::QirProfile;

/// Summary metrics reported by [`verify_qir_module`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QirVerificationReport {
    /// Profile parsed from `"qir_profiles"` attribute.
    pub profile: QirProfile,
    /// Value parsed from `"required_num_qubits"`.
    pub required_num_qubits: usize,
    /// Value parsed from `"required_num_results"`.
    pub required_num_results: usize,
    /// Number of `declare` lines verified.
    pub num_declarations: usize,
    /// Total `@__quantum__*` calls verified.
    pub num_calls: usize,
    /// Total basic blocks inside the entry function.
    pub num_basic_blocks: usize,
    /// Sorted gate/intrinsic call counts (`__quantum__qis__*`).
    pub qis_call_counts: BTreeMap<String, usize>,
}

/// Errors reported by [`verify_qir_module`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QirVerifyError {
    /// Legacy QIR 1.0 typed pointer detected (`%Qubit*`, `%Result*`, `i8*`).
    #[error("line {line}: forbidden legacy typed pointer '{token}' (QIR 2.0 requires opaque ptr)")]
    TypedPointerForbidden {
        /// 1-based line number.
        line: usize,
        /// Forbidden token matched.
        token: &'static str,
    },

    /// Missing or invalid QIR 2.0 module flag or entry-point attribute.
    #[error("missing or invalid QIR 2.0 metadata: {0}")]
    MissingMetadata(String),

    /// Call target was not declared or arity/return type mismatched.
    #[error("line {line}: intrinsic call mismatch for '@{name}': {detail}")]
    DeclarationMismatch {
        /// 1-based line number.
        line: usize,
        /// Intrinsic symbol name.
        name: String,
        /// Specific mismatch reason.
        detail: String,
    },

    /// Duplicate SSA value definition violating Single Static Assignment.
    #[error("line {line}: duplicate SSA definition '{name}'")]
    DuplicateSsaDef {
        /// 1-based line number.
        line: usize,
        /// Conflicting SSA identifier.
        name: String,
    },

    /// Duplicate or dangling basic-block label.
    #[error("CFG label error: {0}")]
    InvalidLabel(String),

    /// Unterminated basic block or unreachable instruction after terminator.
    #[error("line {line}: basic block structure error: {detail}")]
    MalformedBlock {
        /// 1-based line number.
        line: usize,
        /// Specific error detail.
        detail: String,
    },

    /// QIR Base Profile rule violated.
    #[error("line {line}: QIR Base Profile violation: {detail}")]
    BaseProfileViolation {
        /// 1-based line number.
        line: usize,
        /// Specific rule violated.
        detail: String,
    },

    /// CFG reachability error (unreachable dead basic block).
    #[error("unreachable basic block '{block}'")]
    UnreachableBlock {
        /// Unreachable block label.
        block: String,
    },

    /// SSA dominance violation (`%ssa` used without being dominated by its definition).
    #[error("line {line}: SSA dominance violation for '{ssa}' in block '{block}'")]
    DominanceViolation {
        /// 1-based line number of offending use.
        line: usize,
        /// Offending SSA identifier.
        ssa: String,
        /// Block containing the offending use.
        block: String,
    },

    /// Static qubit or result pointer index exceeds declared `required_num_*` bound.
    #[error("line {line}: {kind} index {index} exceeds declared required_num_{kind}s={limit}")]
    StaticResourceOverflow {
        /// 1-based line number.
        line: usize,
        /// `"qubit"` or `"result"`.
        kind: &'static str,
        /// Referenced static handle index.
        index: usize,
        /// Declared attribute bound.
        limit: usize,
    },
}

#[derive(Clone, Debug)]
struct DeclInfo {
    ret_ty: String,
    arg_count: usize,
}

/// Validates a QIR 2.0 `.ll` module string (alias for [`verify_qir_module`]).
pub fn validate_qir_module(text: &str) -> Result<QirVerificationReport, QirVerifyError> {
    verify_qir_module(text)
}

/// Independently parses and verifies a QIR 2.0 textual LLVM IR (`.ll`) module.
pub fn verify_qir_module(text: &str) -> Result<QirVerificationReport, QirVerifyError> {
    let lines: Vec<&str> = text.lines().collect();

    // Pass 1: check opaque-ptr rule, collect declarations, flags, and entry attributes.
    let mut decls: BTreeMap<String, DeclInfo> = BTreeMap::new();
    let mut has_module_flags = false;
    let mut found_major_v2 = false;
    let mut found_minor_v0 = false;
    let mut found_dyn_q_false = false;
    let mut found_dyn_r_false = false;
    let mut attr_line: Option<&str> = None;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let line = strip_llvm_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        for bad in ["%Qubit*", "%Result*", "i8*"] {
            if line.contains(bad) {
                return Err(QirVerifyError::TypedPointerForbidden {
                    line: line_no,
                    token: bad,
                });
            }
        }
        if let Some(rest) = line.strip_prefix("declare ") {
            if let Some((name, info)) = parse_declare(rest) {
                decls.insert(name, info);
            }
        } else if line.starts_with("!llvm.module.flags") {
            has_module_flags = true;
        } else if line.contains("\"qir_major_version\"") && line.contains("i32 2") {
            found_major_v2 = true;
        } else if line.contains("\"qir_minor_version\"") && line.contains("i32 0") {
            found_minor_v0 = true;
        } else if line.contains("\"dynamic_qubit_management\"") && line.contains("i1 false") {
            found_dyn_q_false = true;
        } else if line.contains("\"dynamic_result_management\"") && line.contains("i1 false") {
            found_dyn_r_false = true;
        } else if line.starts_with("attributes #0 =") {
            attr_line = Some(line);
        }
    }

    if !has_module_flags
        || !found_major_v2
        || !found_minor_v0
        || !found_dyn_q_false
        || !found_dyn_r_false
    {
        return Err(QirVerifyError::MissingMetadata(
            "required !llvm.module.flags (qir_major_version=2, qir_minor_version=0, dynamic_qubit_management=false, dynamic_result_management=false)".to_string(),
        ));
    }

    let Some(attrs) = attr_line else {
        return Err(QirVerifyError::MissingMetadata(
            "missing attributes #0 entry-point attribute group".to_string(),
        ));
    };
    for req in ["\"entry_point\"", "\"output_labeling_schema\""] {
        if !attrs.contains(req) {
            return Err(QirVerifyError::MissingMetadata(format!(
                "missing required attribute {req}"
            )));
        }
    }
    let profile = if attrs.contains("\"qir_profiles\"=\"base_profile\"") {
        QirProfile::Base
    } else if attrs.contains("\"qir_profiles\"=\"adaptive_profile\"") {
        QirProfile::Adaptive
    } else {
        return Err(QirVerifyError::MissingMetadata(
            "missing or unsupported \"qir_profiles\" attribute".to_string(),
        ));
    };
    let required_num_qubits = parse_quoted_usize_attr(attrs, "required_num_qubits")?;
    let required_num_results = parse_quoted_usize_attr(attrs, "required_num_results")?;

    // Pass 2: verify function body basic blocks, terminators, SSA defs, declarations, and Base Profile.
    let mut in_func = false;
    let mut seen_entry_func = false;
    let mut current_block: Option<(String, bool)> = None;
    let mut defined_labels: BTreeSet<String> = BTreeSet::new();
    let mut block_order: Vec<String> = Vec::new();
    let mut block_succs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut block_instrs: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    let mut ssa_def_loc: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut referenced_labels: Vec<(usize, String)> = Vec::new();
    let mut ssa_defs: BTreeSet<String> = BTreeSet::new();
    let mut num_calls = 0usize;
    let mut qis_call_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut base_seen_mz = false;
    let mut in_switch = false;
    let mut switch_block: Option<String> = None;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let line = strip_llvm_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if !in_func {
            if line.starts_with("define ") && line.ends_with('{') {
                in_func = true;
                seen_entry_func = true;
            }
            continue;
        }
        if line == "}" {
            if let Some((lbl, terminated)) = current_block.take() {
                if !terminated {
                    return Err(QirVerifyError::MalformedBlock {
                        line: line_no,
                        detail: format!("basic block '{lbl}' missing terminator"),
                    });
                }
            }
            in_func = false;
            continue;
        }

        // Handle multi-line `switch i64 ..., label %def [ ... ]`.
        if in_switch {
            if let Some(lbl) = extract_label_after(line, "label %") {
                referenced_labels.push((line_no, lbl.clone()));
                if let Some(ref sb) = switch_block {
                    block_succs.entry(sb.clone()).or_default().push(lbl);
                }
            }
            if line.contains(']') {
                in_switch = false;
                switch_block = None;
            }
            continue;
        }

        // Label header `entry:`, `then_0:`, etc.
        if line.ends_with(':') && !line.contains(' ') {
            if let Some((lbl, terminated)) = current_block.take() {
                if !terminated {
                    return Err(QirVerifyError::MalformedBlock {
                        line: line_no,
                        detail: format!("basic block '{lbl}' fell through without terminator"),
                    });
                }
            }
            let lbl = line.trim_end_matches(':').to_string();
            if !defined_labels.insert(lbl.clone()) {
                return Err(QirVerifyError::InvalidLabel(format!(
                    "line {line_no}: duplicate basic block label '{lbl}'"
                )));
            }
            block_order.push(lbl.clone());
            block_succs.entry(lbl.clone()).or_default();
            block_instrs.entry(lbl.clone()).or_default();
            current_block = Some((lbl, false));
            continue;
        }

        let Some((cur_lbl, terminated)) = current_block.as_mut() else {
            return Err(QirVerifyError::MalformedBlock {
                line: line_no,
                detail: format!("instruction outside basic block: '{line}'"),
            });
        };
        if *terminated {
            return Err(QirVerifyError::MalformedBlock {
                line: line_no,
                detail: format!("instruction after terminator in block '{cur_lbl}': '{line}'"),
            });
        }

        let instr_idx = {
            let list = block_instrs.entry(cur_lbl.clone()).or_default();
            let pos = list.len();
            list.push((line_no, line.to_string()));
            pos
        };

        // SSA single-assignment check.
        if let Some((lhs, _)) = line.split_once(" = ") {
            let lhs = lhs.trim();
            if lhs.starts_with('%') {
                if !ssa_defs.insert(lhs.to_string()) {
                    return Err(QirVerifyError::DuplicateSsaDef {
                        line: line_no,
                        name: lhs.to_string(),
                    });
                }
                ssa_def_loc.insert(lhs.to_string(), (cur_lbl.clone(), instr_idx));
            }
        }

        // Terminator checks.
        if line.starts_with("ret ") {
            *terminated = true;
            continue;
        }
        if line.starts_with("br ") {
            if profile == QirProfile::Base {
                return Err(QirVerifyError::BaseProfileViolation {
                    line: line_no,
                    detail: "branch instruction 'br' forbidden in Base Profile".to_string(),
                });
            }
            let mut local_labels = Vec::new();
            collect_all_labels(line, line_no, &mut local_labels);
            for (ln, lbl) in local_labels {
                block_succs
                    .entry(cur_lbl.clone())
                    .or_default()
                    .push(lbl.clone());
                referenced_labels.push((ln, lbl));
            }
            *terminated = true;
            continue;
        }
        if line.starts_with("switch ") {
            if profile == QirProfile::Base {
                return Err(QirVerifyError::BaseProfileViolation {
                    line: line_no,
                    detail: "switch instruction forbidden in Base Profile".to_string(),
                });
            }
            let mut local_labels = Vec::new();
            collect_all_labels(line, line_no, &mut local_labels);
            for (ln, lbl) in local_labels {
                block_succs
                    .entry(cur_lbl.clone())
                    .or_default()
                    .push(lbl.clone());
                referenced_labels.push((ln, lbl));
            }
            if !line.contains(']') {
                in_switch = true;
                switch_block = Some(cur_lbl.clone());
            }
            *terminated = true;
            continue;
        }

        // Intrinsic call checks.
        if let Some(call_idx) = line.find("call ") {
            let call_part = &line[call_idx + 5..];
            if let Some((ret_ty, callee, arg_count)) = parse_call(call_part) {
                if callee.starts_with("__quantum__") {
                    let Some(decl) = decls.get(&callee) else {
                        return Err(QirVerifyError::DeclarationMismatch {
                            line: line_no,
                            name: callee,
                            detail: "called without matching 'declare'".to_string(),
                        });
                    };
                    if decl.ret_ty != ret_ty {
                        return Err(QirVerifyError::DeclarationMismatch {
                            line: line_no,
                            name: callee,
                            detail: format!("return type '{ret_ty}' != declared '{}'", decl.ret_ty),
                        });
                    }
                    if decl.arg_count != arg_count {
                        return Err(QirVerifyError::DeclarationMismatch {
                            line: line_no,
                            name: callee,
                            detail: format!("arity {arg_count} != declared {}", decl.arg_count),
                        });
                    }
                    num_calls += 1;
                    if callee.starts_with("__quantum__qis__") {
                        *qis_call_counts.entry(callee.clone()).or_default() += 1;
                    }
                    // Adaptive/Base static qubit & result pointer bound checks.
                    check_static_resource_bounds(
                        line,
                        line_no,
                        &callee,
                        required_num_qubits,
                        required_num_results,
                    )?;
                    if profile == QirProfile::Base {
                        if callee == "__quantum__qis__reset__body" {
                            return Err(QirVerifyError::BaseProfileViolation {
                                line: line_no,
                                detail: "active reset forbidden in Base Profile".to_string(),
                            });
                        }
                        if callee == "__quantum__rt__read_result" {
                            return Err(QirVerifyError::BaseProfileViolation {
                                line: line_no,
                                detail: "read_result forbidden in Base Profile".to_string(),
                            });
                        }
                        if callee == "__quantum__qis__mz__body" {
                            base_seen_mz = true;
                        } else if callee.starts_with("__quantum__qis__") && base_seen_mz {
                            return Err(QirVerifyError::BaseProfileViolation {
                                line: line_no,
                                detail: format!("reversible QIS call '{callee}' after mz"),
                            });
                        }
                    }
                }
            }
        }
    }

    if !seen_entry_func {
        return Err(QirVerifyError::MissingMetadata(
            "missing entry function definition 'define ... {'".to_string(),
        ));
    }
    if in_func {
        return Err(QirVerifyError::MalformedBlock {
            line: lines.len(),
            detail: "unclosed function body".to_string(),
        });
    }

    for (line_no, target) in referenced_labels {
        if !defined_labels.contains(&target) {
            return Err(QirVerifyError::InvalidLabel(format!(
                "line {line_no}: dangling branch target '%{target}'"
            )));
        }
    }

    // Pass 3: CFG reachability from entry block.
    if let Some(entry_lbl) = block_order.first() {
        let mut reachable: BTreeSet<String> = BTreeSet::new();
        let mut work = vec![entry_lbl.clone()];
        reachable.insert(entry_lbl.clone());
        while let Some(b) = work.pop() {
            if let Some(succs) = block_succs.get(&b) {
                for s in succs {
                    if reachable.insert(s.clone()) {
                        work.push(s.clone());
                    }
                }
            }
        }
        for lbl in &block_order {
            if !reachable.contains(lbl) {
                return Err(QirVerifyError::UnreachableBlock { block: lbl.clone() });
            }
        }

        // Pass 4: Exact iterative fixed-point dominator sets & strict SSA dominance verification.
        let mut preds: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for lbl in &block_order {
            preds.entry(lbl.clone()).or_default();
        }
        for (src, succs) in &block_succs {
            for dst in succs {
                preds.entry(dst.clone()).or_default().push(src.clone());
            }
        }

        let all_blocks: BTreeSet<String> = block_order.iter().cloned().collect();
        let mut dom: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for lbl in &block_order {
            if lbl == entry_lbl {
                let mut s = BTreeSet::new();
                s.insert(entry_lbl.clone());
                dom.insert(lbl.clone(), s);
            } else {
                dom.insert(lbl.clone(), all_blocks.clone());
            }
        }

        let mut changed = true;
        while changed {
            changed = false;
            for lbl in &block_order {
                if lbl == entry_lbl {
                    continue;
                }
                let p_list = &preds[lbl];
                let mut new_dom = if let Some(first_p) = p_list.first() {
                    let mut inter = dom[first_p].clone();
                    for other_p in p_list.iter().skip(1) {
                        inter.retain(|x| dom[other_p].contains(x));
                    }
                    inter
                } else {
                    BTreeSet::new()
                };
                new_dom.insert(lbl.clone());
                if new_dom != dom[lbl] {
                    dom.insert(lbl.clone(), new_dom);
                    changed = true;
                }
            }
        }

        for lbl in &block_order {
            let Some(instrs) = block_instrs.get(lbl) else {
                continue;
            };
            let dom_set = &dom[lbl];
            for (instr_idx, (line_no, instr)) in instrs.iter().enumerate() {
                let rhs = match instr.split_once(" = ") {
                    Some((_, r)) => r,
                    None => instr.as_str(),
                };
                if rhs.trim_start().starts_with("phi ") {
                    // For `phi ty [ %v, %pred ], ...`, verify `%v` is dominated by `%pred`.
                    for (val, pred_lbl) in extract_phi_incoming(rhs) {
                        if let Some((def_blk, _)) = ssa_def_loc.get(&val) {
                            let pred_dom = dom.get(&pred_lbl);
                            if !pred_dom.is_some_and(|ds| ds.contains(def_blk)) {
                                return Err(QirVerifyError::DominanceViolation {
                                    line: *line_no,
                                    ssa: val,
                                    block: lbl.clone(),
                                });
                            }
                        }
                    }
                    continue;
                }
                for used in extract_ssa_uses(rhs) {
                    if let Some((def_blk, def_idx)) = ssa_def_loc.get(&used) {
                        let dominated = if def_blk == lbl {
                            *def_idx < instr_idx
                        } else {
                            dom_set.contains(def_blk)
                        };
                        if !dominated {
                            return Err(QirVerifyError::DominanceViolation {
                                line: *line_no,
                                ssa: used,
                                block: lbl.clone(),
                            });
                        }
                    }
                }
            }
        }
    }

    Ok(QirVerificationReport {
        profile,
        required_num_qubits,
        required_num_results,
        num_declarations: decls.len(),
        num_calls,
        num_basic_blocks: defined_labels.len(),
        qis_call_counts,
    })
}

fn strip_llvm_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, b) in line.bytes().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
        } else if b == b';' {
            return &line[..i];
        }
    }
    line
}

fn parse_declare(rest: &str) -> Option<(String, DeclInfo)> {
    let at_idx = rest.find('@')?;
    let ret_ty = rest[..at_idx].trim().to_string();
    let after_at = &rest[at_idx + 1..];
    let lparen = after_at.find('(')?;
    let rparen = after_at.rfind(')')?;
    let name = after_at[..lparen].trim().to_string();
    let params = after_at[lparen + 1..rparen].trim();
    let arg_count = if params.is_empty() {
        0
    } else {
        params.split(',').count()
    };
    Some((name, DeclInfo { ret_ty, arg_count }))
}

fn parse_call(call_part: &str) -> Option<(String, String, usize)> {
    let at_idx = call_part.find('@')?;
    let ret_ty = call_part[..at_idx].trim().to_string();
    let after_at = &call_part[at_idx + 1..];
    let lparen = after_at.find('(')?;
    let rparen = after_at.rfind(')')?;
    let name = after_at[..lparen].trim().to_string();
    let args = after_at[lparen + 1..rparen].trim();
    let arg_count = if args.is_empty() {
        0
    } else {
        split_top_level_commas(args)
    };
    Some((ret_ty, name, arg_count))
}

fn split_top_level_commas(s: &str) -> usize {
    let mut depth = 0usize;
    let mut count = 1usize;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

fn parse_quoted_usize_attr(attrs: &str, key: &str) -> Result<usize, QirVerifyError> {
    let needle = format!("\"{key}\"=\"");
    let start = attrs
        .find(&needle)
        .ok_or_else(|| QirVerifyError::MissingMetadata(format!("missing attribute \"{key}\"")))?
        + needle.len();
    let end = attrs[start..]
        .find('"')
        .ok_or_else(|| QirVerifyError::MissingMetadata(format!("unclosed attribute \"{key}\"")))?
        + start;
    attrs[start..end].parse::<usize>().map_err(|_| {
        QirVerifyError::MissingMetadata(format!(
            "attribute \"{key}\" has non-integer value '{}'",
            &attrs[start..end]
        ))
    })
}

fn extract_label_after(s: &str, prefix: &str) -> Option<String> {
    let start = s.find(prefix)? + prefix.len();
    let ident: String = s[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
        .collect();
    if ident.is_empty() {
        None
    } else {
        Some(ident)
    }
}

fn collect_all_labels(line: &str, line_no: usize, out: &mut Vec<(usize, String)>) {
    let mut rest = line;
    while let Some(idx) = rest.find("label %") {
        let after = &rest[idx + "label %".len()..];
        let ident: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        if !ident.is_empty() {
            out.push((line_no, ident));
        }
        rest = after;
    }
}

/// Checks that static `inttoptr (i64 N to ptr)` qubit/result handles stay within
/// `required_num_qubits` / `required_num_results`.
fn check_static_resource_bounds(
    line: &str,
    line_no: usize,
    callee: &str,
    req_qubits: usize,
    req_results: usize,
) -> Result<(), QirVerifyError> {
    let lparen = match line.find('(') {
        Some(i) => i,
        None => return Ok(()),
    };
    let rparen = match line.rfind(')') {
        Some(i) => i,
        None => return Ok(()),
    };
    if rparen <= lparen {
        return Ok(());
    }
    let raw_args = &line[lparen + 1..rparen];
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, ch) in raw_args.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                args.push(raw_args[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = raw_args[start..].trim();
    if !tail.is_empty() {
        args.push(tail);
    }

    let parse_ptr_idx = |arg: &str| -> Option<usize> {
        let s = arg.strip_prefix("ptr ")?.trim();
        let inner = s.strip_prefix("inttoptr")?.trim();
        let inner = inner.strip_prefix('(')?.strip_suffix(')')?.trim();
        let inner = inner.strip_prefix("i64 ")?.trim();
        let num = inner.strip_suffix("to ptr")?.trim();
        num.parse::<usize>().ok()
    };

    let check = |kind: &'static str, idx: usize, limit: usize| -> Result<(), QirVerifyError> {
        if idx >= limit {
            Err(QirVerifyError::StaticResourceOverflow {
                line: line_no,
                kind,
                index: idx,
                limit,
            })
        } else {
            Ok(())
        }
    };

    match callee {
        "__quantum__qis__mz__body" => {
            if let Some(q) = args.first().and_then(|a| parse_ptr_idx(a)) {
                check("qubit", q, req_qubits)?;
            }
            if let Some(r) = args.get(1).and_then(|a| parse_ptr_idx(a)) {
                check("result", r, req_results)?;
            }
        }
        "__quantum__rt__read_result" | "__quantum__rt__result_record_output" => {
            if let Some(r) = args.first().and_then(|a| parse_ptr_idx(a)) {
                check("result", r, req_results)?;
            }
        }
        c if c.starts_with("__quantum__qis__") => {
            for a in &args {
                if let Some(q) = parse_ptr_idx(a) {
                    check("qubit", q, req_qubits)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Extracts SSA value references (`%foo`) from an instruction RHS, excluding `label %blk`.
fn extract_ssa_uses(rhs: &str) -> Vec<String> {
    let mut uses = Vec::new();
    let bytes = rhs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            // Skip basic-block labels preceded by `label `.
            let prefix = rhs[..i].trim_end();
            let is_label = prefix.ends_with("label");
            let start = i;
            i += 1;
            while i < bytes.len() {
                let c = bytes[i] as char;
                if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                    i += 1;
                } else {
                    break;
                }
            }
            if !is_label && i > start + 1 {
                uses.push(rhs[start..i].to_string());
            }
        } else {
            i += 1;
        }
    }
    uses
}

/// Extracts `(%val, pred_label)` pairs from an LLVM `phi` instruction RHS.
fn extract_phi_incoming(rhs: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut rest = rhs;
    while let Some(lb) = rest.find('[') {
        let after = &rest[lb + 1..];
        let Some(rb) = after.find(']') else {
            break;
        };
        let chunk = &after[..rb];
        if let Some((v_part, p_part)) = chunk.split_once(',') {
            let val = v_part.trim();
            let pred = p_part.trim().trim_start_matches('%');
            if val.starts_with('%') && !pred.is_empty() {
                pairs.push((val.to_string(), pred.to_string()));
            }
        }
        rest = &after[rb + 1..];
    }
    pairs
}
