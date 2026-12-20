//! Independent pure-Rust structural, dominance, and linear no-cloning MLIR verifier.
//!
//! Parses emitted textual MLIR directly without inspecting emitter memory, checking:
//! - Balanced braces and well-formed region nesting
//! - Valid SSA identifier syntax and single-assignment uniqueness
//! - Strict def-before-use dominance across enclosing lexical scopes
//! - Exact-once linear consumption of `!qcc.val_qubit` values (catching both cloning and leaks)
//! - Matching `scf.yield` result arity/types across `scf.if`/`else` and `scf.index_switch` arms

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::backend::mlir::MlirDialect;

/// Summary metrics reported by [`verify_mlir_module`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MlirVerificationReport {
    /// Dialect detected from module header attributes.
    pub dialect: MlirDialect,
    /// Total SSA definitions verified.
    pub num_ssa_defs: usize,
    /// Total MLIR regions opened/closed.
    pub num_regions: usize,
    /// Maximum nested region depth observed.
    pub max_region_depth: usize,
    /// Number of `qcc.val_alloc` operations observed (value-semantic mode).
    pub num_linear_qubits_allocated: usize,
    /// Number of `qcc.val_dealloc` operations observed (value-semantic mode).
    pub num_linear_qubits_deallocated: usize,
}

/// Errors reported by [`verify_mlir_module`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MlirVerifyError {
    /// Unbalanced `{` / `}` or unclosed region.
    #[error("line {line}: unbalanced braces/region: {detail}")]
    UnbalancedBraces {
        /// 1-based line number (or last line for unclosed brace).
        line: usize,
        /// Description of mismatch.
        detail: String,
    },

    /// Malformed line or invalid SSA identifier syntax.
    #[error("line {line}: malformed MLIR syntax: {detail}")]
    MalformedSyntax {
        /// 1-based line number.
        line: usize,
        /// Description of syntax issue.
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

    /// Operand referenced before definition in a dominating scope.
    #[error("line {line}: SSA value '{name}' used before definition or out of dominating scope")]
    UseBeforeDef {
        /// 1-based line number.
        line: usize,
        /// Undefined or non-dominating SSA identifier.
        name: String,
    },

    /// Linear `!qcc.val_qubit` consumed more than once (quantum cloning violation).
    #[error("line {line}: linear qubit '{name}' consumed more than once (cloning violation)")]
    QubitCloned {
        /// 1-based line number.
        line: usize,
        /// Cloned SSA qubit value.
        name: String,
    },

    /// Linear `!qcc.val_qubit` dropped/leaked without consumption or `qcc.val_dealloc`.
    #[error("line {line}: linear qubit '{name}' leaked without consumption or deallocation")]
    LeakedQubit {
        /// 1-based line number where scope closed.
        line: usize,
        /// Unconsumed SSA qubit value.
        name: String,
    },

    /// Branch arms yielded mismatched `scf.yield` result arity or types.
    #[error("line {line}: scf.yield mismatch: expected ({expected}), got ({actual})")]
    YieldMismatch {
        /// 1-based line number.
        line: usize,
        /// Expected result type list.
        expected: String,
        /// Observed result type list.
        actual: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RegionKind {
    Module,
    Func,
    IfThen,
    IfElse,
    WhileBefore,
    WhileDo,
    SwitchCase,
    SwitchDefault,
    Generic,
}

struct ScopeFrame {
    kind: RegionKind,
    /// All SSA defs visible inside this scope (inherited definitions remain in parent scopes).
    defs: BTreeMap<String, String>,
    /// Linear `!qcc.val_qubit` values defined directly in this scope and not yet consumed.
    local_live_linear: BTreeSet<String>,
    /// Expected `scf.yield` types for branching regions (`None` if void or unrestricted).
    expected_yield_types: Option<Vec<String>>,
    /// Observed `scf.yield` types in this region.
    seen_yield_types: Option<Vec<String>>,
    /// Outer linear qubits consumed inside this branch arm.
    consumed_outer_linear: BTreeSet<String>,
}

impl ScopeFrame {
    fn new(kind: RegionKind, expected_yield_types: Option<Vec<String>>) -> Self {
        Self {
            kind,
            defs: BTreeMap::new(),
            local_live_linear: BTreeSet::new(),
            expected_yield_types,
            seen_yield_types: None,
            consumed_outer_linear: BTreeSet::new(),
        }
    }
}

struct BranchGroup {
    kind: BranchGroupKind,
    expected_yield_types: Vec<String>,
    arm_consumed_outer: Vec<BTreeSet<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BranchGroupKind {
    If,
    Switch,
}

/// Parses and independently verifies a textual MLIR module string.
pub fn verify_mlir_module(text: &str) -> Result<MlirVerificationReport, MlirVerifyError> {
    let mut dialect = MlirDialect::ImperativeRef;
    let mut scopes: Vec<ScopeFrame> = Vec::new();
    let mut branch_groups: Vec<(usize, BranchGroup)> = Vec::new();
    let mut all_seen_defs: BTreeSet<String> = BTreeSet::new();
    let mut pending_switch_types: Option<(usize, Vec<String>)> = None;

    let mut num_ssa_defs = 0usize;
    let mut num_regions = 0usize;
    let mut max_region_depth = 0usize;
    let mut num_linear_alloc = 0usize;
    let mut num_linear_dealloc = 0usize;

    let lines: Vec<&str> = text.lines().collect();
    for (idx, raw_line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        if line.starts_with("module ") {
            if line.contains("qcc.dialect = \"ssa_value\"") {
                dialect = MlirDialect::SsaValue;
            } else if line.contains("qcc.dialect = \"imperative_ref\"") {
                dialect = MlirDialect::ImperativeRef;
            }
        }
        if line.contains("!qcc.val_qubit") {
            dialect = MlirDialect::SsaValue;
        }

        // Flush any completed switch branch group once we leave `case`/`default`.
        if let Some((parent_depth, _)) = branch_groups.last() {
            let group_kind = branch_groups.last().unwrap().1.kind;
            if group_kind == BranchGroupKind::Switch
                && scopes.len() == *parent_depth
                && !line.starts_with("case ")
                && !line.starts_with("default ")
                && !line.starts_with("default{")
            {
                finalize_branch_group(&mut branch_groups, &mut scopes, line_no)?;
            }
        }

        // Closing brace (possibly followed by `else {` or `do {`).
        if let Some(after_brace) = line.strip_prefix('}') {
            let Some(closed) = scopes.pop() else {
                return Err(MlirVerifyError::UnbalancedBraces {
                    line: line_no,
                    detail: "unexpected '}' with no matching '{'".to_string(),
                });
            };
            close_scope_checks(&closed, dialect, line_no)?;

            // Record branch arm consumption and yield arity.
            let is_branch_arm = matches!(
                closed.kind,
                RegionKind::IfThen
                    | RegionKind::IfElse
                    | RegionKind::SwitchCase
                    | RegionKind::SwitchDefault
            );
            if is_branch_arm {
                if let Some((_, group)) = branch_groups.last_mut() {
                    let actual_yield = closed.seen_yield_types.clone().unwrap_or_default();
                    if actual_yield != group.expected_yield_types {
                        return Err(MlirVerifyError::YieldMismatch {
                            line: line_no,
                            expected: group.expected_yield_types.join(", "),
                            actual: actual_yield.join(", "),
                        });
                    }
                    group.arm_consumed_outer.push(closed.consumed_outer_linear);
                }
            }

            let rest = after_brace.trim();
            if rest.is_empty() {
                // Closing an `scf.if` (with or without `else`), or closing a `case`/`default`/`func`/`module`.
                if matches!(closed.kind, RegionKind::IfThen | RegionKind::IfElse) {
                    finalize_branch_group(&mut branch_groups, &mut scopes, line_no)?;
                }
                continue;
            }
            if rest.starts_with("else") && rest.ends_with('{') {
                if closed.kind != RegionKind::IfThen {
                    return Err(MlirVerifyError::MalformedSyntax {
                        line: line_no,
                        detail: "'else {' without preceding scf.if region".to_string(),
                    });
                }
                let expected = branch_groups
                    .last()
                    .map(|(_, g)| g.expected_yield_types.clone());
                scopes.push(ScopeFrame::new(RegionKind::IfElse, expected));
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            if rest.starts_with("do") && rest.contains('{') {
                if closed.kind != RegionKind::WhileBefore {
                    return Err(MlirVerifyError::MalformedSyntax {
                        line: line_no,
                        detail: "'do {' without preceding scf.while before region".to_string(),
                    });
                }
                scopes.push(ScopeFrame::new(RegionKind::WhileDo, None));
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            return Err(MlirVerifyError::MalformedSyntax {
                line: line_no,
                detail: format!("unexpected trailing text after '}}': '{rest}'"),
            });
        }

        // Block header inside `scf.while do { ^bb0(%q0_1: !qcc.val_qubit, ...): }`.
        if line.starts_with("^bb") && line.ends_with(':') {
            let args = extract_paren_group(line).unwrap_or("");
            for item in args.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                let (name, ty) =
                    item.split_once(':')
                        .ok_or_else(|| MlirVerifyError::MalformedSyntax {
                            line: line_no,
                            detail: format!("malformed block argument '{item}'"),
                        })?;
                let name = name.trim();
                let ty = ty.trim();
                validate_ssa_ident(name, line_no)?;
                insert_def(
                    name,
                    ty,
                    &mut scopes,
                    &mut all_seen_defs,
                    line_no,
                    &mut num_ssa_defs,
                )?;
            }
            continue;
        }

        // Special header line `scf.index_switch %idx -> (types)` (arms open on subsequent lines).
        if line.contains("scf.index_switch") {
            let (lhs_defs, rhs) = split_assignment(line);
            let idx_tok = extract_after_keyword(rhs, "scf.index_switch")
                .and_then(|s| s.split_whitespace().next())
                .ok_or_else(|| MlirVerifyError::MalformedSyntax {
                    line: line_no,
                    detail: "missing index operand in scf.index_switch".to_string(),
                })?;
            check_operand_use(idx_tok, &mut scopes, dialect, line_no)?;
            let res_types = extract_arrow_result_types(rhs);
            define_lhs_results(
                &lhs_defs,
                &res_types,
                &mut scopes,
                &mut all_seen_defs,
                line_no,
                &mut num_ssa_defs,
            )?;
            pending_switch_types = Some((scopes.len(), res_types));
            continue;
        }

        // Handle `case N {` and `default {` arms following `scf.index_switch`.
        if (line.starts_with("case ") || line.starts_with("default ")) && line.ends_with('{') {
            let is_default = line.starts_with("default ");
            if let Some((parent_depth, types)) = pending_switch_types.take() {
                branch_groups.push((
                    parent_depth,
                    BranchGroup {
                        kind: BranchGroupKind::Switch,
                        expected_yield_types: types,
                        arm_consumed_outer: Vec::new(),
                    },
                ));
            }
            let expected = branch_groups
                .last()
                .map(|(_, g)| g.expected_yield_types.clone());
            scopes.push(ScopeFrame::new(
                if is_default {
                    RegionKind::SwitchDefault
                } else {
                    RegionKind::SwitchCase
                },
                expected,
            ));
            num_regions += 1;
            max_region_depth = max_region_depth.max(scopes.len());
            continue;
        }

        // Region-opening lines ending in `{`.
        if line.ends_with('{') {
            let (lhs_defs, rhs) = split_assignment(line);
            if line.starts_with("module ") {
                scopes.push(ScopeFrame::new(RegionKind::Module, None));
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            if line.starts_with("func.func ") {
                scopes.push(ScopeFrame::new(RegionKind::Func, None));
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            if let Some(after_if) = rhs.strip_prefix("scf.if ") {
                let cond_tok = after_if.split_whitespace().next().ok_or_else(|| {
                    MlirVerifyError::MalformedSyntax {
                        line: line_no,
                        detail: "missing condition in scf.if".to_string(),
                    }
                })?;
                check_operand_use(cond_tok, &mut scopes, dialect, line_no)?;
                let res_types = extract_arrow_result_types(rhs);
                define_lhs_results(
                    &lhs_defs,
                    &res_types,
                    &mut scopes,
                    &mut all_seen_defs,
                    line_no,
                    &mut num_ssa_defs,
                )?;
                branch_groups.push((
                    scopes.len(),
                    BranchGroup {
                        kind: BranchGroupKind::If,
                        expected_yield_types: res_types.clone(),
                        arm_consumed_outer: Vec::new(),
                    },
                ));
                scopes.push(ScopeFrame::new(RegionKind::IfThen, Some(res_types)));
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            if rhs.starts_with("scf.while") {
                let res_types = extract_arrow_result_types(rhs);
                if let Some(bindings) = extract_paren_group(rhs) {
                    for b in bindings
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        if let Some((arg, init)) = b.split_once('=') {
                            let arg = arg.trim();
                            let init = init.trim();
                            validate_ssa_ident(arg, line_no)?;
                            check_operand_use(init, &mut scopes, dialect, line_no)?;
                        }
                    }
                }
                define_lhs_results(
                    &lhs_defs,
                    &res_types,
                    &mut scopes,
                    &mut all_seen_defs,
                    line_no,
                    &mut num_ssa_defs,
                )?;
                scopes.push(ScopeFrame::new(RegionKind::WhileBefore, None));
                if let Some(bindings) = extract_paren_group(rhs) {
                    for b in bindings
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        if let Some((arg, _)) = b.split_once('=') {
                            insert_def(
                                arg.trim(),
                                "!qcc.val_qubit",
                                &mut scopes,
                                &mut all_seen_defs,
                                line_no,
                                &mut num_ssa_defs,
                            )?;
                        }
                    }
                }
                num_regions += 1;
                max_region_depth = max_region_depth.max(scopes.len());
                continue;
            }
            scopes.push(ScopeFrame::new(RegionKind::Generic, None));
            num_regions += 1;
            max_region_depth = max_region_depth.max(scopes.len());
            continue;
        }

        // Verify inline attribute dictionaries `{...}` inside single-line statements are balanced.
        if !has_balanced_inline_braces(line) {
            return Err(MlirVerifyError::UnbalancedBraces {
                line: line_no,
                detail: format!("unbalanced brace inside statement: '{line}'"),
            });
        }

        // Ordinary statement: validate operand uses first (strict dominance + linearity), then LHS defs.
        if let Some(after_yield) = line.strip_prefix("scf.yield") {
            let yield_rhs = after_yield.trim();
            let (ops_part, types_part) = match yield_rhs.split_once(':') {
                Some((a, b)) => (a.trim(), b.trim()),
                None => (yield_rhs, ""),
            };
            let yielded_operands: Vec<&str> = ops_part
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let yielded_types: Vec<String> = types_part
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            for opnd in &yielded_operands {
                check_operand_use(opnd, &mut scopes, dialect, line_no)?;
            }
            if let Some(frame) = scopes.last_mut() {
                if let Some(exp) = &frame.expected_yield_types {
                    if yielded_types != *exp {
                        return Err(MlirVerifyError::YieldMismatch {
                            line: line_no,
                            expected: exp.join(", "),
                            actual: yielded_types.join(", "),
                        });
                    }
                }
                frame.seen_yield_types = Some(yielded_types);
            }
            continue;
        }

        if line == "return" {
            continue;
        }

        let (lhs_defs, rhs) = split_assignment(line);
        if rhs.starts_with("qcc.val_alloc") {
            num_linear_alloc += 1;
        } else if rhs.starts_with("qcc.val_dealloc") {
            num_linear_dealloc += 1;
        }

        // Parse RHS operand uses (skip string literals and `{attr = ...}`).
        let operands = extract_rhs_ssa_operands(rhs);
        for opnd in operands {
            check_operand_use(&opnd, &mut scopes, dialect, line_no)?;
        }

        let res_types = extract_statement_result_types(rhs, lhs_defs.len());
        define_lhs_results(
            &lhs_defs,
            &res_types,
            &mut scopes,
            &mut all_seen_defs,
            line_no,
            &mut num_ssa_defs,
        )?;
    }

    if let Some((parent_depth, _)) = branch_groups.last() {
        if scopes.len() == *parent_depth {
            finalize_branch_group(&mut branch_groups, &mut scopes, lines.len())?;
        }
    }

    if !scopes.is_empty() {
        return Err(MlirVerifyError::UnbalancedBraces {
            line: lines.len(),
            detail: format!("{} unclosed region(s) at end of module", scopes.len()),
        });
    }

    Ok(MlirVerificationReport {
        dialect,
        num_ssa_defs,
        num_regions,
        max_region_depth,
        num_linear_qubits_allocated: num_linear_alloc,
        num_linear_qubits_deallocated: num_linear_dealloc,
    })
}

fn finalize_branch_group(
    branch_groups: &mut Vec<(usize, BranchGroup)>,
    scopes: &mut [ScopeFrame],
    line_no: usize,
) -> Result<(), MlirVerifyError> {
    let Some((_, group)) = branch_groups.pop() else {
        return Ok(());
    };
    if group.arm_consumed_outer.is_empty() {
        return Ok(());
    }
    let first = &group.arm_consumed_outer[0];
    for arm in group.arm_consumed_outer.iter().skip(1) {
        if arm != first {
            let diff = first
                .symmetric_difference(arm)
                .next()
                .cloned()
                .unwrap_or_default();
            return Err(MlirVerifyError::LeakedQubit {
                line: line_no,
                name: diff,
            });
        }
    }
    // Mark all outer linear qubits consumed consistently across every arm in the parent scope:
    // remove directly if owned by parent, otherwise record into parent's `consumed_outer_linear`
    // so nested branch arms stay completely isolated from sibling outer arms.
    let parent_idx = scopes.len().saturating_sub(1);
    for q in first {
        if scopes[parent_idx].local_live_linear.remove(q) {
            continue;
        }
        // Propagate consumption up as a branch-arm consumption on parent, checking for cloning.
        let mut owned_in_ancestor = false;
        for anc in scopes[..parent_idx].iter().rev() {
            if anc.local_live_linear.contains(q) {
                owned_in_ancestor = true;
                break;
            }
        }
        if !owned_in_ancestor {
            return Err(MlirVerifyError::QubitCloned {
                line: line_no,
                name: q.clone(),
            });
        }
        if !scopes[parent_idx].consumed_outer_linear.insert(q.clone()) {
            return Err(MlirVerifyError::QubitCloned {
                line: line_no,
                name: q.clone(),
            });
        }
    }
    Ok(())
}

fn close_scope_checks(
    closed: &ScopeFrame,
    dialect: MlirDialect,
    line_no: usize,
) -> Result<(), MlirVerifyError> {
    if dialect == MlirDialect::SsaValue {
        if let Some(leaked) = closed.local_live_linear.iter().next() {
            return Err(MlirVerifyError::LeakedQubit {
                line: line_no,
                name: leaked.clone(),
            });
        }
    }
    Ok(())
}

fn has_balanced_inline_braces(line: &str) -> bool {
    let mut in_str = false;
    let mut escaped = false;
    let mut depth = 0i32;
    for ch in line.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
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
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn split_assignment(line: &str) -> (Vec<String>, &str) {
    // Only split on ` = ` outside strings/braces/parens.
    let mut in_str = false;
    let mut escaped = false;
    let mut depth_paren = 0usize;
    let mut depth_brace = 0usize;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let b = bytes[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'(' => depth_paren += 1,
            b')' => depth_paren = depth_paren.saturating_sub(1),
            b'{' => depth_brace += 1,
            b'}' => depth_brace = depth_brace.saturating_sub(1),
            b'=' if depth_paren == 0 && depth_brace == 0 => {
                let prev_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();
                let next_ws = i + 1 < bytes.len() && bytes[i + 1].is_ascii_whitespace();
                if prev_ws && next_ws {
                    let lhs = line[..i].trim();
                    let rhs = line[i + 1..].trim();
                    let defs = lhs
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    return (defs, rhs);
                }
            }
            _ => {}
        }
    }
    (Vec::new(), line)
}

fn validate_ssa_ident(name: &str, line_no: usize) -> Result<(), MlirVerifyError> {
    if !name.starts_with('%') || name.len() < 2 {
        return Err(MlirVerifyError::MalformedSyntax {
            line: line_no,
            detail: format!("invalid SSA identifier '{name}'"),
        });
    }
    if !name[1..]
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(MlirVerifyError::MalformedSyntax {
            line: line_no,
            detail: format!("invalid character in SSA identifier '{name}'"),
        });
    }
    Ok(())
}

fn insert_def(
    name: &str,
    ty: &str,
    scopes: &mut [ScopeFrame],
    all_seen_defs: &mut BTreeSet<String>,
    line_no: usize,
    num_ssa_defs: &mut usize,
) -> Result<(), MlirVerifyError> {
    validate_ssa_ident(name, line_no)?;
    if !all_seen_defs.insert(name.to_string()) {
        return Err(MlirVerifyError::DuplicateSsaDef {
            line: line_no,
            name: name.to_string(),
        });
    }
    let frame = scopes
        .last_mut()
        .ok_or_else(|| MlirVerifyError::MalformedSyntax {
            line: line_no,
            detail: format!("SSA definition '{name}' outside any region"),
        })?;
    frame.defs.insert(name.to_string(), ty.to_string());
    if ty == "!qcc.val_qubit" {
        frame.local_live_linear.insert(name.to_string());
    }
    *num_ssa_defs += 1;
    Ok(())
}

fn define_lhs_results(
    lhs_defs: &[String],
    res_types: &[String],
    scopes: &mut [ScopeFrame],
    all_seen_defs: &mut BTreeSet<String>,
    line_no: usize,
    num_ssa_defs: &mut usize,
) -> Result<(), MlirVerifyError> {
    for (i, name) in lhs_defs.iter().enumerate() {
        let ty = res_types.get(i).map(String::as_str).unwrap_or("unknown");
        insert_def(name, ty, scopes, all_seen_defs, line_no, num_ssa_defs)?;
    }
    Ok(())
}

fn check_operand_use(
    name: &str,
    scopes: &mut [ScopeFrame],
    dialect: MlirDialect,
    line_no: usize,
) -> Result<(), MlirVerifyError> {
    validate_ssa_ident(name, line_no)?;
    let mut found_idx: Option<usize> = None;
    let mut found_type = String::new();
    for (idx, frame) in scopes.iter().enumerate().rev() {
        if let Some(ty) = frame.defs.get(name) {
            found_idx = Some(idx);
            found_type = ty.clone();
            break;
        }
    }
    let Some(def_scope_idx) = found_idx else {
        return Err(MlirVerifyError::UseBeforeDef {
            line: line_no,
            name: name.to_string(),
        });
    };

    if dialect == MlirDialect::SsaValue && found_type == "!qcc.val_qubit" {
        let cur_idx = scopes.len() - 1;
        if def_scope_idx == cur_idx {
            if !scopes[cur_idx].local_live_linear.remove(name) {
                return Err(MlirVerifyError::QubitCloned {
                    line: line_no,
                    name: name.to_string(),
                });
            }
        } else {
            // Check whether this outer linear value was already consumed in the enclosing path
            // or already consumed inside this branch arm.
            if !scopes[def_scope_idx].local_live_linear.contains(name) {
                return Err(MlirVerifyError::QubitCloned {
                    line: line_no,
                    name: name.to_string(),
                });
            }
            if !scopes[cur_idx]
                .consumed_outer_linear
                .insert(name.to_string())
            {
                return Err(MlirVerifyError::QubitCloned {
                    line: line_no,
                    name: name.to_string(),
                });
            }
        }
    }
    Ok(())
}

fn extract_paren_group(s: &str) -> Option<&str> {
    let start = s.find('(')?;
    let end = s[start + 1..].find(')')?;
    Some(&s[start + 1..start + 1 + end])
}

fn extract_after_keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    s.find(kw).map(|idx| s[idx + kw.len()..].trim())
}

fn extract_arrow_result_types(rhs: &str) -> Vec<String> {
    let Some(arrow_idx) = rhs.rfind("->") else {
        return Vec::new();
    };
    let tail = rhs[arrow_idx + 2..].trim().trim_end_matches('{').trim();
    let tail = tail.split("attributes").next().unwrap_or(tail).trim();
    let inner = if tail.starts_with('(') {
        match tail.find(')') {
            Some(end) => &tail[1..end],
            None => tail,
        }
    } else {
        tail
    };
    inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn extract_statement_result_types(rhs: &str, lhs_count: usize) -> Vec<String> {
    if lhs_count == 0 {
        return Vec::new();
    }
    if let Some(arrow_idx) = rhs.rfind("->") {
        let _ = arrow_idx;
        return extract_arrow_result_types(rhs);
    }
    if let Some((_, ty_tail)) = rhs.rfind(':').map(|i| rhs.split_at(i)) {
        let ty = ty_tail[1..].trim();
        return vec![ty.to_string(); lhs_count];
    }
    vec!["unknown".to_string(); lhs_count]
}

fn extract_rhs_ssa_operands(rhs: &str) -> Vec<String> {
    // Strip trailing type signature after ` : `.
    let body = rhs.split(" : ").next().unwrap_or(rhs);
    let mut out = Vec::new();
    let mut in_str = false;
    let mut escaped = false;
    let mut depth_brace = 0usize;
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        match ch {
            '"' => {
                in_str = true;
                i += 1;
            }
            '{' => {
                depth_brace += 1;
                i += 1;
            }
            '}' => {
                depth_brace = depth_brace.saturating_sub(1);
                i += 1;
            }
            '%' if depth_brace == 0 => {
                let start = i;
                i += 1;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                out.push(ident);
            }
            _ => i += 1,
        }
    }
    out
}
