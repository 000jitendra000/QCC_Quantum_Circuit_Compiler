//! Tests for structured classical conditionals (`if`, `else`) introduced in Phase 111.

use qcc::frontend::{AstStatement, Frontend, OpenQasmFrontend, SourceBuffer};

#[test]
fn test_parse_if_with_block() {
    let src = r#"OPENQASM 3.0;
qubit[2] q;
bit[2] c;
if (c[0] == 1) {
    x q[0];
}
"#;
    let buffer = SourceBuffer::new("if_block.qasm", src);
    let frontend = OpenQasmFrontend::new();

    let res = frontend.parse(&buffer);
    assert!(
        res.is_ok(),
        "expected valid parse, got {:?}",
        res.diagnostics
    );
    let program = res.output.expect("program");
    let stmts = program.statements();
    assert_eq!(stmts.len(), 3);
    assert!(matches!(&stmts[2], AstStatement::IfElse(stmt) if stmt.else_body.is_none()));
}

#[test]
fn test_parse_if_else_with_blocks() {
    let src = r#"OPENQASM 3.0;
qubit[1] q;
bit[1] c;
if (c[0] == 1) {
    x q[0];
} else {
    y q[0];
}
"#;
    let buffer = SourceBuffer::new("if_else.qasm", src);
    let frontend = OpenQasmFrontend::new();

    let res = frontend.parse(&buffer);
    assert!(
        res.is_ok(),
        "expected valid parse, got {:?}",
        res.diagnostics
    );
    let program = res.output.expect("program");
    let stmts = program.statements();
    assert_eq!(stmts.len(), 3);
    assert!(matches!(&stmts[2], AstStatement::IfElse(stmt) if stmt.else_body.is_some()));
}

#[test]
fn test_parse_if_single_statement() {
    let src = r#"OPENQASM 3.0;
qubit[1] q;
bit[1] c;
if (c[0] == 1) x q[0];
"#;
    let buffer = SourceBuffer::new("if_single.qasm", src);
    let frontend = OpenQasmFrontend::new();

    let res = frontend.parse(&buffer);
    assert!(
        res.is_ok(),
        "expected valid parse, got {:?}",
        res.diagnostics
    );
    let program = res.output.expect("program");
    let stmts = program.statements();
    assert_eq!(stmts.len(), 3);
    assert!(matches!(&stmts[2], AstStatement::IfElse(stmt) if stmt.then_body.len() == 1));
}

#[test]
fn test_reject_lone_else() {
    let src = r#"OPENQASM 3.0;
qubit[1] q;
else {
    x q[0];
}
"#;
    let buffer = SourceBuffer::new("lone_else.qasm", src);
    let frontend = OpenQasmFrontend::new();

    let res = frontend.parse(&buffer);
    assert!(!res.is_ok());

    let diags: Vec<_> = res.errors().collect();
    assert!(!diags.is_empty());
    assert_eq!(diags[0].code.as_deref(), Some("E0001"));
}
