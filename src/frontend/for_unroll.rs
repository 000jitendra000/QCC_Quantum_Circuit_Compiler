//! Bounded compile-time OpenQASM 3 `for`-loop unroller (Track D Phase D1).
//!
//! Operates directly on the lexed [`Token`] stream before AST parsing so existing parser,
//! register-bounds, and semantic checks run unchanged on the unrolled program.
//!
//! Supported standard OpenQASM 3 typed `for` loop forms:
//! - `for int i in [start:end] { ... }` (inclusive `end`, default step `+1`; empty if `start > end`)
//! - `for int i in [start:step:end] { ... }` (non-zero signed integer `step`; inclusive `end`)
//! - `for int i in {v0, v1, ...} { ... }` (explicit signed integer set)
//! - Optional width/unsigned modifiers: `int`, `int[N]`, `uint`, `uint[N]`.
//!
//! Semantics & fail-closed guards:
//! - Enforces [`MAX_FOR_UNROLL_ITERATIONS`] cumulatively across nested loops.
//! - Rejects `step == 0`, division by zero, negative qubit/clbit indices, and unclosed braces.
//! - Leaves untyped `for i in ...`, `break`, `continue`, and standalone `int` declarations
//!   untouched so `unsupported.rs` continues emitting `E0005` cleanly.

use std::collections::BTreeMap;

use crate::diagnostics::{Diagnostic, SourceSpan};
use crate::frontend::source::SourceBuffer;
use crate::frontend::token::{Token, TokenKind};

/// Hard cumulative unrolling cap for bounded OpenQASM 3 `for` loops.
pub const MAX_FOR_UNROLL_ITERATIONS: usize = 4096;

/// Unrolls all typed bounded OpenQASM 3 `for` loops in `tokens`.
///
/// Returns `Ok(expanded_tokens)` when all encountered typed `for` loops are valid and within
/// [`MAX_FOR_UNROLL_ITERATIONS`], or `Err(diagnostics)` on any malformed loop / limit breach.
pub fn unroll_for_loops(
    tokens: Vec<Token>,
    buffer: &SourceBuffer,
) -> Result<Vec<Token>, Vec<Diagnostic>> {
    // Fast path: skip immediately if no `for` token exists.
    if !tokens.iter().any(|t| t.kind == TokenKind::For) {
        return Ok(tokens);
    }
    let env = BTreeMap::new();
    let mut total_iters = 0usize;
    let mut diags = Vec::new();
    let out = expand_slice(&tokens, &env, buffer, &mut total_iters, &mut diags);
    if diags.is_empty() {
        Ok(out)
    } else {
        Err(diags)
    }
}

fn push_err(
    diags: &mut Vec<Diagnostic>,
    buffer: &SourceBuffer,
    span: SourceSpan,
    code: &str,
    msg: impl Into<String>,
) {
    diags.push(
        Diagnostic::error(msg)
            .with_code(code)
            .with_span(span)
            .with_file_path(buffer.name()),
    );
}

/// Recursive-descent signed integer expression evaluator over a token slice.
struct IntExprEval<'a> {
    tokens: &'a [Token],
    pos: usize,
    env: &'a BTreeMap<String, i64>,
}

impl<'a> IntExprEval<'a> {
    fn eval_all(
        tokens: &'a [Token],
        env: &'a BTreeMap<String, i64>,
    ) -> Result<i64, (SourceSpan, String)> {
        if tokens.is_empty() {
            return Err((
                SourceSpan::point(0, 1, 1).unwrap(),
                "empty integer expression".to_string(),
            ));
        }
        let mut parser = Self {
            tokens,
            pos: 0,
            env,
        };
        let val = parser.parse_add()?;
        if parser.pos < parser.tokens.len() {
            let t = &parser.tokens[parser.pos];
            return Err((
                t.span,
                format!("unexpected token {} in integer expression", t.kind),
            ));
        }
        Ok(val)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn parse_add(&mut self) -> Result<i64, (SourceSpan, String)> {
        let mut left = self.parse_mul()?;
        while let Some(tok) = self.peek() {
            match tok.kind {
                TokenKind::Plus => {
                    let sp = tok.span;
                    self.pos += 1;
                    let right = self.parse_mul()?;
                    left = left
                        .checked_add(right)
                        .ok_or_else(|| (sp, "integer overflow in addition".to_string()))?;
                }
                TokenKind::Minus => {
                    let sp = tok.span;
                    self.pos += 1;
                    let right = self.parse_mul()?;
                    left = left
                        .checked_sub(right)
                        .ok_or_else(|| (sp, "integer overflow in subtraction".to_string()))?;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<i64, (SourceSpan, String)> {
        let mut left = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok.kind {
                TokenKind::Star => {
                    let sp = tok.span;
                    self.pos += 1;
                    let right = self.parse_unary()?;
                    left = left
                        .checked_mul(right)
                        .ok_or_else(|| (sp, "integer overflow in multiplication".to_string()))?;
                }
                TokenKind::Slash => {
                    let sp = tok.span;
                    self.pos += 1;
                    let right = self.parse_unary()?;
                    if right == 0 {
                        return Err((sp, "division by zero in integer expression".to_string()));
                    }
                    left = left
                        .checked_div(right)
                        .ok_or_else(|| (sp, "integer overflow in division".to_string()))?;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<i64, (SourceSpan, String)> {
        let Some(tok) = self.peek().cloned() else {
            return Err((
                self.tokens
                    .last()
                    .map(|t| t.span)
                    .unwrap_or_else(|| SourceSpan::point(0, 1, 1).unwrap()),
                "unexpected end of integer expression".to_string(),
            ));
        };
        match tok.kind {
            TokenKind::Minus => {
                self.pos += 1;
                let v = self.parse_unary()?;
                v.checked_neg()
                    .ok_or_else(|| (tok.span, "integer overflow in negation".to_string()))
            }
            TokenKind::Plus => {
                self.pos += 1;
                self.parse_unary()
            }
            TokenKind::LParen => {
                self.pos += 1;
                let v = self.parse_add()?;
                match self.peek() {
                    Some(t) if t.kind == TokenKind::RParen => {
                        self.pos += 1;
                        Ok(v)
                    }
                    _ => Err((tok.span, "unclosed '(' in integer expression".to_string())),
                }
            }
            TokenKind::IntLiteral(u) => {
                self.pos += 1;
                i64::try_from(u)
                    .map_err(|_| (tok.span, format!("integer literal {u} overflows i64")))
            }
            TokenKind::Ident(ref name) => {
                self.pos += 1;
                self.env.get(name).copied().ok_or_else(|| {
                    (
                        tok.span,
                        format!("unknown loop variable '{name}' in integer expression"),
                    )
                })
            }
            _ => Err((
                tok.span,
                format!("unexpected token {} in integer expression", tok.kind),
            )),
        }
    }
}

/// Checks whether `tokens[idx..]` starts a typed OpenQASM 3 `for` loop header:
/// `for int [ '[' N ']' ] <ident> in ...` or `for uint [ '[' N ']' ] <ident> in ...`.
fn is_typed_for_header(tokens: &[Token], idx: usize) -> bool {
    if tokens.get(idx).map(|t| &t.kind) != Some(&TokenKind::For) {
        return false;
    }
    matches!(
        tokens.get(idx + 1).map(|t| &t.kind),
        Some(TokenKind::Int | TokenKind::Uint)
    )
}

/// Finds the matching closing delimiter (`]`, `}`, `)`) starting at `open_idx`.
fn find_matching(
    tokens: &[Token],
    open_idx: usize,
    open: TokenKind,
    close: TokenKind,
) -> Option<usize> {
    let mut depth = 0usize;
    for (i, tok) in tokens.iter().enumerate().skip(open_idx) {
        if tok.kind == open {
            depth += 1;
        } else if tok.kind == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Substitutes a bound integer variable value inside a parenthesized parameter expression `(...)`.
fn emit_subst_int(out: &mut Vec<Token>, val: i64, template: &Token) {
    if val >= 0 {
        out.push(Token::new(
            TokenKind::IntLiteral(val as u64),
            val.to_string(),
            template.byte_start,
            template.byte_end,
            template.span,
        ));
    } else {
        out.push(Token::new(
            TokenKind::LParen,
            "(",
            template.byte_start,
            template.byte_end,
            template.span,
        ));
        out.push(Token::new(
            TokenKind::Minus,
            "-",
            template.byte_start,
            template.byte_end,
            template.span,
        ));
        let abs = val.unsigned_abs();
        out.push(Token::new(
            TokenKind::IntLiteral(abs),
            abs.to_string(),
            template.byte_start,
            template.byte_end,
            template.span,
        ));
        out.push(Token::new(
            TokenKind::RParen,
            ")",
            template.byte_start,
            template.byte_end,
            template.span,
        ));
    }
}

/// Expands `[expr]` index brackets when any loop variable is active in `env`.
fn expand_bracket_index(
    inner: &[Token],
    env: &BTreeMap<String, i64>,
    buffer: &SourceBuffer,
    bracket_tok: &Token,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Token> {
    let refs_var = inner
        .iter()
        .any(|t| matches!(&t.kind, TokenKind::Ident(id) if env.contains_key(id)));
    if !refs_var {
        return inner.to_vec();
    }
    match IntExprEval::eval_all(inner, env) {
        Ok(val) if val >= 0 => {
            vec![Token::new(
                TokenKind::IntLiteral(val as u64),
                val.to_string(),
                bracket_tok.byte_start,
                bracket_tok.byte_end,
                bracket_tok.span,
            )]
        }
        Ok(val) => {
            push_err(
                diags,
                buffer,
                bracket_tok.span,
                "E0005",
                format!("negative register index {val} from unrolled for-loop expression"),
            );
            inner.to_vec()
        }
        Err((sp, msg)) => {
            push_err(diags, buffer, sp, "E0005", msg);
            inner.to_vec()
        }
    }
}

/// Parses and expands one typed `for` loop starting at `idx`.
/// Returns the next token index immediately after the loop body.
fn parse_and_expand_for(
    tokens: &[Token],
    idx: usize,
    outer_env: &BTreeMap<String, i64>,
    buffer: &SourceBuffer,
    total_iters: &mut usize,
    diags: &mut Vec<Diagnostic>,
    out: &mut Vec<Token>,
) -> usize {
    let for_span = tokens[idx].span;
    let mut cur = idx + 2; // skip `for` and `int`/`uint`

    // Optional width specifier `[32]`
    if tokens.get(cur).map(|t| &t.kind) == Some(&TokenKind::LBracket) {
        let Some(end_w) = find_matching(tokens, cur, TokenKind::LBracket, TokenKind::RBracket)
        else {
            push_err(
                diags,
                buffer,
                tokens[cur].span,
                "E0001",
                "unclosed '[' in for-loop integer type",
            );
            return tokens.len();
        };
        cur = end_w + 1;
    }

    // Loop variable identifier
    let var_name = match tokens.get(cur).map(|t| &t.kind) {
        Some(TokenKind::Ident(name)) => name.clone(),
        _ => {
            let sp = tokens.get(cur).map(|t| t.span).unwrap_or(for_span);
            push_err(
                diags,
                buffer,
                sp,
                "E0001",
                "expected loop variable identifier in 'for' header",
            );
            return cur.min(tokens.len());
        }
    };
    cur += 1;

    // `in` keyword
    if tokens.get(cur).map(|t| &t.kind) != Some(&TokenKind::In) {
        let sp = tokens.get(cur).map(|t| t.span).unwrap_or(for_span);
        push_err(
            diags,
            buffer,
            sp,
            "E0001",
            "expected 'in' in 'for' loop header",
        );
        return cur.min(tokens.len());
    }
    cur += 1;

    // Range `[start:end]`, `[start:step:end]`, or explicit set `{v0, v1, ...}`
    let values: Vec<i64> = match tokens.get(cur).map(|t| &t.kind) {
        Some(TokenKind::LBracket) => {
            let Some(end_r) = find_matching(tokens, cur, TokenKind::LBracket, TokenKind::RBracket)
            else {
                push_err(
                    diags,
                    buffer,
                    tokens[cur].span,
                    "E0001",
                    "unclosed '[' in for-loop range",
                );
                return tokens.len();
            };
            let range_span = tokens[cur].span;
            let slice = &tokens[(cur + 1)..end_r];
            cur = end_r + 1;

            // Split slice on top-level `:` tokens.
            let mut parts: Vec<&[Token]> = Vec::new();
            let mut start = 0usize;
            let mut depth = 0usize;
            for (k, t) in slice.iter().enumerate() {
                match t.kind {
                    TokenKind::LParen => depth += 1,
                    TokenKind::RParen => depth = depth.saturating_sub(1),
                    TokenKind::Colon if depth == 0 => {
                        parts.push(&slice[start..k]);
                        start = k + 1;
                    }
                    _ => {}
                }
            }
            parts.push(&slice[start..]);

            let (start_val, step_val, end_val) = match parts.len() {
                2 => {
                    let s = match IntExprEval::eval_all(parts[0], outer_env) {
                        Ok(v) => v,
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    };
                    let e = match IntExprEval::eval_all(parts[1], outer_env) {
                        Ok(v) => v,
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    };
                    (s, 1i64, e)
                }
                3 => {
                    let s = match IntExprEval::eval_all(parts[0], outer_env) {
                        Ok(v) => v,
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    };
                    let st = match IntExprEval::eval_all(parts[1], outer_env) {
                        Ok(v) => v,
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    };
                    let e = match IntExprEval::eval_all(parts[2], outer_env) {
                        Ok(v) => v,
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    };
                    (s, st, e)
                }
                _ => {
                    push_err(
                        diags,
                        buffer,
                        range_span,
                        "E0005",
                        "for-loop range must have form [start:end] or [start:step:end]",
                    );
                    return skip_body_after(tokens, cur);
                }
            };

            if step_val == 0 {
                push_err(
                    diags,
                    buffer,
                    range_span,
                    "E0005",
                    "for-loop step cannot be zero",
                );
                return skip_body_after(tokens, cur);
            }

            let mut vals = Vec::new();
            let mut v = start_val;
            while (step_val > 0 && v <= end_val) || (step_val < 0 && v >= end_val) {
                if *total_iters + vals.len() + 1 > MAX_FOR_UNROLL_ITERATIONS {
                    push_err(
                        diags,
                        buffer,
                        for_span,
                        "E0005",
                        format!(
                            "for-loop unrolling exceeded MAX_FOR_UNROLL_ITERATIONS ({MAX_FOR_UNROLL_ITERATIONS})"
                        ),
                    );
                    return skip_body_after(tokens, cur);
                }
                vals.push(v);
                match v.checked_add(step_val) {
                    Some(next) => v = next,
                    None => break,
                }
            }
            vals
        }
        Some(TokenKind::LBrace) => {
            let Some(end_s) = find_matching(tokens, cur, TokenKind::LBrace, TokenKind::RBrace)
            else {
                push_err(
                    diags,
                    buffer,
                    tokens[cur].span,
                    "E0001",
                    "unclosed '{' in for-loop set",
                );
                return tokens.len();
            };
            let slice = &tokens[(cur + 1)..end_s];
            cur = end_s + 1;
            let mut vals = Vec::new();
            if !slice.is_empty() {
                let mut start = 0usize;
                for (k, t) in slice.iter().enumerate() {
                    if t.kind == TokenKind::Comma {
                        match IntExprEval::eval_all(&slice[start..k], outer_env) {
                            Ok(v) => vals.push(v),
                            Err((sp, m)) => {
                                push_err(diags, buffer, sp, "E0005", m);
                                return skip_body_after(tokens, cur);
                            }
                        }
                        start = k + 1;
                    }
                }
                if start < slice.len() {
                    match IntExprEval::eval_all(&slice[start..], outer_env) {
                        Ok(v) => vals.push(v),
                        Err((sp, m)) => {
                            push_err(diags, buffer, sp, "E0005", m);
                            return skip_body_after(tokens, cur);
                        }
                    }
                }
            }
            if *total_iters + vals.len() > MAX_FOR_UNROLL_ITERATIONS {
                push_err(
                    diags,
                    buffer,
                    for_span,
                    "E0005",
                    format!(
                        "for-loop unrolling exceeded MAX_FOR_UNROLL_ITERATIONS ({MAX_FOR_UNROLL_ITERATIONS})"
                    ),
                );
                return skip_body_after(tokens, cur);
            }
            vals
        }
        _ => {
            let sp = tokens.get(cur).map(|t| t.span).unwrap_or(for_span);
            push_err(
                diags,
                buffer,
                sp,
                "E0005",
                "expected bounded range '[start:end]' or set '{...}' in 'for' loop",
            );
            return skip_body_after(tokens, cur);
        }
    };

    // Parse body `{ ... }` (required brace block).
    if tokens.get(cur).map(|t| &t.kind) != Some(&TokenKind::LBrace) {
        let sp = tokens.get(cur).map(|t| t.span).unwrap_or(for_span);
        push_err(
            diags,
            buffer,
            sp,
            "E0001",
            "expected '{' to begin 'for' loop body",
        );
        return cur.min(tokens.len());
    }
    let Some(end_b) = find_matching(tokens, cur, TokenKind::LBrace, TokenKind::RBrace) else {
        push_err(
            diags,
            buffer,
            tokens[cur].span,
            "E0001",
            "unclosed '{' in 'for' loop body",
        );
        return tokens.len();
    };
    let body = &tokens[(cur + 1)..end_b];

    for val in values {
        *total_iters += 1;
        if *total_iters > MAX_FOR_UNROLL_ITERATIONS {
            push_err(
                diags,
                buffer,
                for_span,
                "E0005",
                format!(
                    "for-loop unrolling exceeded MAX_FOR_UNROLL_ITERATIONS ({MAX_FOR_UNROLL_ITERATIONS})"
                ),
            );
            return end_b + 1;
        }
        let mut inner_env = outer_env.clone();
        inner_env.insert(var_name.clone(), val);
        let expanded = expand_slice(body, &inner_env, buffer, total_iters, diags);
        out.extend(expanded);
    }

    end_b + 1
}

fn skip_body_after(tokens: &[Token], cur: usize) -> usize {
    if tokens.get(cur).map(|t| &t.kind) == Some(&TokenKind::LBrace) {
        if let Some(end_b) = find_matching(tokens, cur, TokenKind::LBrace, TokenKind::RBrace) {
            return end_b + 1;
        }
        return tokens.len();
    }
    cur.min(tokens.len())
}

fn expand_slice(
    tokens: &[Token],
    env: &BTreeMap<String, i64>,
    buffer: &SourceBuffer,
    total_iters: &mut usize,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    let mut paren_depth = 0usize;

    while i < tokens.len() {
        if is_typed_for_header(tokens, i) {
            i = parse_and_expand_for(tokens, i, env, buffer, total_iters, diags, &mut out);
            continue;
        }

        let tok = &tokens[i];
        match &tok.kind {
            TokenKind::LBracket if !env.is_empty() => {
                if let Some(close_idx) =
                    find_matching(tokens, i, TokenKind::LBracket, TokenKind::RBracket)
                {
                    out.push(tok.clone());
                    let inner =
                        expand_bracket_index(&tokens[(i + 1)..close_idx], env, buffer, tok, diags);
                    out.extend(inner);
                    out.push(tokens[close_idx].clone());
                    i = close_idx + 1;
                    continue;
                }
            }
            TokenKind::LParen => {
                paren_depth += 1;
            }
            TokenKind::RParen => {
                paren_depth = paren_depth.saturating_sub(1);
            }
            TokenKind::Ident(name) if paren_depth > 0 && !env.is_empty() => {
                // Only substitute bound loop vars when not immediately followed by `(` (function call).
                let followed_by_lparen =
                    tokens.get(i + 1).map(|t| &t.kind) == Some(&TokenKind::LParen);
                if !followed_by_lparen {
                    if let Some(&val) = env.get(name) {
                        emit_subst_int(&mut out, val, tok);
                        i += 1;
                        continue;
                    }
                }
            }
            TokenKind::Case if !env.is_empty() => {
                out.push(tok.clone());
                i += 1;
                // Substitute integer labels up to `{`.
                while i < tokens.len() && tokens[i].kind != TokenKind::LBrace {
                    if let TokenKind::Ident(ref name) = tokens[i].kind {
                        if let Some(&val) = env.get(name) {
                            emit_subst_int(&mut out, val, &tokens[i]);
                            i += 1;
                            continue;
                        }
                    }
                    out.push(tokens[i].clone());
                    i += 1;
                }
                continue;
            }
            _ => {}
        }

        out.push(tok.clone());
        i += 1;
    }

    out
}
