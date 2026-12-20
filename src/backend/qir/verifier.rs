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
    let mut referenced_labels: Vec<(usize, String)> = Vec::new();
    let mut ssa_defs: BTreeSet<String> = BTreeSet::new();
    let mut num_calls = 0usize;
    let mut qis_call_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut base_seen_mz = false;
    let mut in_switch = false;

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
                referenced_labels.push((line_no, lbl));
            }
            if line.contains(']') {
                in_switch = false;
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

        // SSA single-assignment check.
        if let Some((lhs, _)) = line.split_once(" = ") {
            let lhs = lhs.trim();
            if lhs.starts_with('%') && !ssa_defs.insert(lhs.to_string()) {
                return Err(QirVerifyError::DuplicateSsaDef {
                    line: line_no,
                    name: lhs.to_string(),
                });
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
            collect_all_labels(line, line_no, &mut referenced_labels);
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
            collect_all_labels(line, line_no, &mut referenced_labels);
            if !line.contains(']') {
                in_switch = true;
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
