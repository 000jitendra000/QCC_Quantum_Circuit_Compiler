//! Phase 113 (`V4-S05.P113`) tests for causal-cone MCMR active qubit reuse (`ADR-0012`).

use std::collections::BTreeSet;
use std::process::Command;

use proptest::prelude::*;
use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::{BoxAnnotation, Circuit};
use qcc::optimizer::passes::{CausalConeAnalyzer, McmrQubitReusePass, McmrReuseConfig};

fn gate(name: &str, qubits: Vec<usize>) -> Operation {
    Operation::Gate {
        gate_name: name.to_string(),
        qubits: qubits.into_iter().map(QubitId).collect(),
        parameters: Vec::new(),
    }
}

/// Builds a 5-qubit Bernstein-Vazirani circuit for secret `s = [b0, b1, b2, b3]` (q4 = ancilla).
fn build_bv_5q(secret: [bool; 4]) -> Circuit {
    let mut c = Circuit::new("bv_5q");
    c.add_quantum_register("q", 5).unwrap();
    c.add_classical_register("c", 4).unwrap();
    // Prepare ancilla |->
    c.add_operation(gate("x", vec![4])).unwrap();
    c.add_operation(gate("h", vec![4])).unwrap();
    for (i, &bit) in secret.iter().enumerate() {
        c.add_operation(gate("h", vec![i])).unwrap();
        if bit {
            c.add_operation(gate("cx", vec![i, 4])).unwrap();
        }
        c.add_operation(gate("h", vec![i])).unwrap();
        c.add_operation(Operation::measure(QubitId(i), ClassicalBitId(i)))
            .unwrap();
    }
    c
}

/// Simulates a static circuit with terminal/mid-circuit Measure + Reset via deterministic Born probabilities.
fn exact_bitstring_distribution(circuit: &Circuit, num_clbits: usize) -> Vec<f64> {
    let n = circuit.num_qubits();
    let dim = 1usize << n;
    let ordered = circuit.graph.ordered_nodes().unwrap();

    // Exact branch enumeration over small circuits: (statevector, clbits, prob)
    let mut init_sv = vec![num_complex::Complex64::new(0.0, 0.0); dim];
    init_sv[0] = num_complex::Complex64::new(1.0, 0.0);
    let mut branches = vec![(init_sv, 0usize, 1.0f64)];

    for node in ordered {
        let mut next = Vec::new();
        for (sv, cbits, prob) in branches {
            match &node.operation {
                Operation::Gate {
                    gate_name, qubits, ..
                } => {
                    let mut new_sv = sv;
                    match gate_name.as_str() {
                        "x" => {
                            let bit = 1usize << qubits[0].0;
                            for i in 0..dim {
                                if i & bit == 0 {
                                    new_sv.swap(i, i | bit);
                                }
                            }
                        }
                        "h" => {
                            let bit = 1usize << qubits[0].0;
                            let inv = std::f64::consts::FRAC_1_SQRT_2;
                            for i in 0..dim {
                                if i & bit == 0 {
                                    let a = new_sv[i];
                                    let b = new_sv[i | bit];
                                    new_sv[i] = (a + b) * inv;
                                    new_sv[i | bit] = (a - b) * inv;
                                }
                            }
                        }
                        "cx" => {
                            let ctrl = 1usize << qubits[0].0;
                            let targ = 1usize << qubits[1].0;
                            for i in 0..dim {
                                if (i & ctrl) != 0 && (i & targ) == 0 {
                                    new_sv.swap(i, i | targ);
                                }
                            }
                        }
                        other => panic!("unsupported test gate {other}"),
                    }
                    next.push((new_sv, cbits, prob));
                }
                Operation::Measure { qubit, destination } => {
                    let bit = 1usize << qubit.0;
                    for outcome in 0..2 {
                        let mut p = 0.0;
                        for (i, amp) in sv.iter().enumerate() {
                            if ((i & bit) != 0) == (outcome == 1) {
                                p += amp.norm_sqr();
                            }
                        }
                        if p > 1e-12 {
                            let scale = 1.0 / p.sqrt();
                            let mut new_sv = vec![num_complex::Complex64::new(0.0, 0.0); dim];
                            for (i, &amp) in sv.iter().enumerate() {
                                if ((i & bit) != 0) == (outcome == 1) {
                                    new_sv[i] = amp * scale;
                                }
                            }
                            let new_c = if outcome == 1 {
                                cbits | (1usize << destination.0)
                            } else {
                                cbits & !(1usize << destination.0)
                            };
                            next.push((new_sv, new_c, prob * p));
                        }
                    }
                }
                Operation::Reset { qubit } => {
                    let bit = 1usize << qubit.0;
                    for outcome in 0..2 {
                        let mut p = 0.0;
                        for (i, amp) in sv.iter().enumerate() {
                            if ((i & bit) != 0) == (outcome == 1) {
                                p += amp.norm_sqr();
                            }
                        }
                        if p > 1e-12 {
                            let scale = 1.0 / p.sqrt();
                            let mut new_sv = vec![num_complex::Complex64::new(0.0, 0.0); dim];
                            for (i, &amp) in sv.iter().enumerate() {
                                if ((i & bit) != 0) == (outcome == 1) {
                                    let dst = if outcome == 1 { i & !bit } else { i };
                                    new_sv[dst] = amp * scale;
                                }
                            }
                            next.push((new_sv, cbits, prob * p));
                        }
                    }
                }
                _ => next.push((sv, cbits, prob)),
            }
        }
        branches = next;
    }

    let mut dist = vec![0.0; 1usize << num_clbits];
    for (_, cbits, prob) in branches {
        dist[cbits] += prob;
    }
    dist
}

#[test]
fn test_bv_5q_collapses_to_2q_exact_distribution() {
    let secret = [true, false, true, true];
    let orig = build_bv_5q(secret);
    let expected_dist = exact_bitstring_distribution(&orig, 4);

    let mut reused = orig.clone();
    let rep = McmrQubitReusePass::new()
        .run(&mut reused)
        .expect("BV MCMR reuse");

    assert_eq!(rep.stats.qubits_before, 5);
    assert_eq!(rep.stats.qubits_after, 2);
    assert_eq!(rep.stats.resets_inserted, 3);
    assert_eq!(reused.num_qubits(), 2);
    assert!(reused.validate().is_ok());

    let reused_dist = exact_bitstring_distribution(&reused, 4);
    for (i, (e, a)) in expected_dist.iter().zip(&reused_dist).enumerate() {
        assert!(
            (e - a).abs() < 1e-12,
            "BV bitstring {i} mismatch: expected {e}, got {a}"
        );
    }
    // Secret 1011 (LSB-first: bit0=1, bit1=0, bit2=1, bit3=1 -> 13)
    assert!((reused_dist[0b1101] - 1.0).abs() < 1e-12);
}

#[test]
fn test_cyclic_counterexample_rejected() {
    // Adversarial causal chain: H(1) -> CX(1, 2) -> CX(0, 2) -> M(0), so trying to reuse q0
    // for q1 creates the exact cycle H(1) -> CX(1,2) -> CX(0,2) -> M(0) -> Reset -> H(1).
    let mut c = Circuit::new("cyclic_mcmr");
    c.add_quantum_register("q", 3).unwrap();
    c.add_classical_register("c", 2).unwrap();
    c.add_operation(gate("h", vec![1])).unwrap();
    c.add_operation(gate("cx", vec![1, 2])).unwrap();
    c.add_operation(gate("h", vec![0])).unwrap();
    c.add_operation(gate("cx", vec![0, 2])).unwrap();
    c.add_operation(Operation::measure(QubitId(0), ClassicalBitId(0)))
        .unwrap();
    c.add_operation(Operation::measure(QubitId(1), ClassicalBitId(1)))
        .unwrap();

    // Reverse priority tries placing q1 first, then q0 cannot merge into q1 (or vice versa in forward).
    let rep = McmrQubitReusePass::new()
        .run(&mut c)
        .expect("must not panic or cycle");
    assert!(rep.stats.merges_rejected_cycle >= 1);
    assert!(c.validate().is_ok());
}

#[test]
fn test_dual_time_reversal_at_least_as_good_as_forward() {
    let orig = build_bv_5q([true, true, true, true]);
    let mut fwd_c = orig.clone();
    let fwd_rep = McmrQubitReusePass::with_config(McmrReuseConfig {
        dual_time_reversal: false,
    })
    .run(&mut fwd_c)
    .unwrap();

    let mut dual_c = orig;
    let dual_rep = McmrQubitReusePass::with_config(McmrReuseConfig {
        dual_time_reversal: true,
    })
    .run(&mut dual_c)
    .unwrap();

    assert!(dual_rep.stats.qubits_after <= fwd_rep.stats.qubits_after);
    if dual_rep.stats.qubits_after == fwd_rep.stats.qubits_after {
        assert!(dual_rep.stats.resets_inserted <= fwd_rep.stats.resets_inserted);
    }
    assert!(dual_c.validate().is_ok());
}

#[test]
fn test_box_boundary_and_control_flow_never_merged() {
    // 1. BoxBoundary excludes touched qubits
    let mut box_c = Circuit::new("box_excluded");
    box_c.add_quantum_register("q", 2).unwrap();
    box_c.add_classical_register("c", 2).unwrap();
    box_c
        .add_operation(Operation::BoxBoundary {
            annotation: BoxAnnotation::new("protected"),
            qubits: vec![QubitId(0)],
        })
        .unwrap();
    box_c
        .add_operation(Operation::measure(QubitId(0), ClassicalBitId(0)))
        .unwrap();
    box_c
        .add_operation(Operation::measure(QubitId(1), ClassicalBitId(1)))
        .unwrap();

    let lifetimes = CausalConeAnalyzer::analyze(&box_c).unwrap();
    assert!(lifetimes
        .iter()
        .any(|lt| lt.qubit == QubitId(0) && lt.excluded));
    let rep = McmrQubitReusePass::new().run(&mut box_c).unwrap();
    assert_eq!(rep.stats.qubits_after, 2);
    assert_eq!(rep.stats.resets_inserted, 0);

    // 2. ControlFlow circuit left completely unmodified
    let mut cf_c = Circuit::new("cf_excluded");
    cf_c.add_quantum_register("q", 2).unwrap();
    cf_c.add_classical_register("c", 2).unwrap();
    let mut body = Circuit::new("then");
    body.add_quantum_register("q", 2).unwrap();
    body.add_classical_register("c", 2).unwrap();
    body.add_operation(gate("x", vec![1])).unwrap();
    cf_c.add_operation(Operation::measure(QubitId(0), ClassicalBitId(0)))
        .unwrap();
    cf_c.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
        condition: ClassicalCondition::BitEquals {
            bit: ClassicalBitId(0),
            expected: true,
        },
        then_body: Box::new(body),
        else_body: None,
    }))
    .unwrap();
    let rep_cf = McmrQubitReusePass::new().run(&mut cf_c).unwrap();
    assert_eq!(rep_cf.stats.qubits_before, 2);
    assert_eq!(rep_cf.stats.qubits_after, 2);
    assert_eq!(rep_cf.stats.resets_inserted, 0);
}

#[test]
fn test_default_pipeline_mcmr_disabled_unchanged() {
    let cfg = CompilerConfig::default();
    assert!(!cfg.mcmr_reuse);
    let _ = CompilerPipeline::new(cfg);
}

#[test]
fn test_mcmr_cli_flag_reduces_bv_5q_to_2q() {
    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[4] c;
x q[4];
h q[4];
h q[0];
cx q[0], q[4];
h q[0];
c[0] = measure q[0];
h q[1];
h q[1];
c[1] = measure q[1];
h q[2];
cx q[2], q[4];
h q[2];
c[2] = measure q[2];
h q[3];
cx q[3], q[4];
h q[3];
c[3] = measure q[3];
"#;
    let tmp_path = std::env::temp_dir().join("qcc_mcmr_bv_test.qasm");
    std::fs::write(&tmp_path, qasm).unwrap();

    let bin = env!("CARGO_BIN_EXE_qcc");
    let out = Command::new(bin)
        .args(["compile", "--mcmr-reuse", "--stats"])
        .arg(&tmp_path)
        .output()
        .expect("run qcc compile --mcmr-reuse");
    let _ = std::fs::remove_file(&tmp_path);

    assert!(
        out.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("qubit[2] q;"),
        "expected 2q output, got:\n{stdout}"
    );
    assert!(
        stderr.contains("MCMR qubits | 5 | 2"),
        "expected stats, got:\n{stderr}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]
    #[test]
    fn prop_mcmr_reuse_acyclic_and_preserves_classical_bits(
        n_qubits in 2usize..=6,
        gates in prop::collection::vec((0usize..6, 0usize..6, any::<bool>()), 1..20),
        meas_mask in any::<u8>(),
    ) {
        let mut c = Circuit::new("prop_mcmr");
        c.add_quantum_register("q", n_qubits).unwrap();
        c.add_classical_register("c", n_qubits).unwrap();

        for (a, b, two_q) in gates {
            let qa = a % n_qubits;
            let qb = b % n_qubits;
            if two_q && qa != qb {
                c.add_operation(gate("cx", vec![qa, qb])).unwrap();
            } else {
                c.add_operation(gate("h", vec![qa])).unwrap();
            }
        }

        let mut expected_cbits = BTreeSet::new();
        for q in 0..n_qubits {
            if (meas_mask & (1u8 << q)) != 0 {
                c.add_operation(Operation::measure(QubitId(q), ClassicalBitId(q))).unwrap();
                expected_cbits.insert(ClassicalBitId(q));
            }
        }

        let rep = McmrQubitReusePass::new().run(&mut c).expect("MCMR must succeed acyclically");
        prop_assert!(rep.stats.qubits_after <= rep.stats.qubits_before);
        prop_assert!(c.validate().is_ok());

        let actual_cbits: BTreeSet<ClassicalBitId> = c
            .graph
            .nodes()
            .filter_map(|n| match n.operation {
                Operation::Measure { destination, .. } => Some(destination),
                _ => None,
            })
            .collect();
        prop_assert_eq!(actual_cbits, expected_cbits);
    }
}
