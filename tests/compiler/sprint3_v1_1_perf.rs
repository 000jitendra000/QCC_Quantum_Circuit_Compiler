//! Track 3 (`v1.1.0`) Sprint 3 performance & correctness regression tests:
//! - (a) Symmetric-target direction fast-bypass parity vs. strictly directed 3q linear CX target
//! - (b) KAK resynthesis dirty-qubit eviction & exact `< 1e-12` equivalence on Eagle CX and Heron
//!   fractional `{cz, rzz}` multi-block circuits with nested 0-2Q collapse holes
//! - (c) Quantum Volume (`6q` equivalence + `11q` legality at `O2`/`O3`) & `QFT` (`O2`/`O3`
//!   `t=1 == t=4` bit-identical OpenQASM determinism and `qft_20 O3` non-regression)

use std::f64::consts::PI;

use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::optimizer::passes::kak_resynthesis::KakResynthesisPass;
use qcc::optimizer::OptimizationLevel;
use qcc::target::model::Target;
use qcc::target::operation::{PhysicalQubitId, TargetOperationDescriptor};
use qcc::target::{grid_target, heavy_hex_27, heron_line_5_fractional, OperationConnectivity};
use qcc::translation::direction::TwoQubitDirectionCorrector;
use qcc::translation::engine::BasisTranslationEngine;
use qcc::verification::check_equivalence;
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;
use qcc::{emit_openqasm, Circuit, CircuitBuilder, CompilerConfig, CompilerPipeline};

fn count_2q(circuit: &Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
        .count()
}

fn assert_heron_rzz_in_domain(circuit: &Circuit) {
    let dom = ParameterDomain::heron_rzz();
    for node in circuit.graph.nodes() {
        if let Operation::Gate {
            gate_name,
            parameters,
            ..
        } = &node.operation
        {
            if gate_name == "rzz" {
                let theta = parameters[0].as_constant().expect("constant rzz angle");
                assert!(
                    dom.contains(theta),
                    "emitted rzz({theta}) outside Heron domain (0, pi/2]"
                );
            }
        }
    }
}

fn make_directed_linear_3q_cx_target() -> Target {
    let mut target = Target::new("directed_linear_3q_cx", 3);
    target.add_operation(
        TargetOperationDescriptor::builder("h", 1)
            .connectivity(OperationConnectivity::all_single_qubits(3))
            .build(),
    );
    target.add_operation(
        TargetOperationDescriptor::builder("cx", 2)
            .connectivity(OperationConnectivity::directed_two_qubit([
                (PhysicalQubitId(0), PhysicalQubitId(1)),
                (PhysicalQubitId(1), PhysicalQubitId(2)),
            ]))
            .build(),
    );
    target.validate().unwrap();
    target
}

fn build_qft(n: usize) -> Circuit {
    let mut b = CircuitBuilder::new(format!("qft_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    for i in (0..n).rev() {
        b.h(q[i]).unwrap();
        for j in (0..i).rev() {
            let angle = PI / (1u64 << (i - j)) as f64;
            let half = angle * 0.5;
            b.rz(q[j], ParameterExpr::constant(half)).unwrap();
            b.rz(q[i], ParameterExpr::constant(half)).unwrap();
            b.cx(q[j], q[i]).unwrap();
            b.rz(q[i], ParameterExpr::constant(-half)).unwrap();
            b.cx(q[j], q[i]).unwrap();
        }
    }
    for i in 0..(n / 2) {
        b.swap(q[i], q[n - 1 - i]).unwrap();
    }
    b.finish().unwrap()
}

fn build_qv(n: usize, depth: usize, seed: u64) -> Circuit {
    let mut b = CircuitBuilder::new(format!("qv_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    let mut s = seed;
    let mut next_u64 = || -> u64 {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut perm: Vec<usize> = (0..n).collect();
    for _ in 0..depth {
        for i in (1..n).rev() {
            let j = (next_u64() as usize) % (i + 1);
            perm.swap(i, j);
        }
        for pair in 0..(n / 2) {
            let a = q[perm[2 * pair]];
            let c = q[perm[2 * pair + 1]];
            let a0 = ((next_u64() % 1000) as f64 / 1000.0) * 2.0 * PI;
            let a1 = ((next_u64() % 1000) as f64 / 1000.0) * 2.0 * PI;
            let a2 = ((next_u64() % 1000) as f64 / 1000.0) * 2.0 * PI;
            b.rz(a, ParameterExpr::constant(a0)).unwrap();
            b.custom_gate("sx", &[a], vec![]).unwrap();
            b.rz(a, ParameterExpr::constant(a1)).unwrap();
            b.cx(a, c).unwrap();
            b.rz(c, ParameterExpr::constant(a2)).unwrap();
            b.custom_gate("sx", &[c], vec![]).unwrap();
            b.cx(c, a).unwrap();
            b.rz(a, ParameterExpr::constant(0.31)).unwrap();
        }
    }
    b.finish().unwrap()
}

#[test]
fn symmetric_direction_and_translate_fast_bypass_match_directed_parity() {
    // 1. Symmetric Heron 5q fractional target: all legal ops bypass with 0 corrections/decompositions.
    let sym_target = heron_line_5_fractional();
    let mut bs = CircuitBuilder::new("sym_heron_legal");
    let qs = bs.add_quantum_register("q", 5).unwrap();
    bs.rz(qs[0], ParameterExpr::constant(0.3)).unwrap();
    bs.custom_gate("sx", &[qs[0]], vec![]).unwrap();
    bs.cz(qs[0], qs[1]).unwrap();
    bs.cz(qs[1], qs[0]).unwrap();
    bs.custom_gate("rzz", &[qs[2], qs[3]], vec![ParameterExpr::constant(0.45)])
        .unwrap();
    bs.custom_gate(
        "rzz",
        &[qs[4], qs[3]],
        vec![ParameterExpr::constant(PI / 2.0)],
    )
    .unwrap();
    let mut sym_circ = bs.finish().unwrap();
    let sym_before = emit_openqasm(&sym_circ).unwrap();

    let dir_sym = TwoQubitDirectionCorrector::new(sym_target.clone());
    let dir_report = dir_sym.correct_circuit_in_place(&mut sym_circ).unwrap();
    assert_eq!(dir_report.operations_corrected, 0);
    assert_eq!(dir_report.operations_examined, 6);

    let trans_sym = BasisTranslationEngine::new(sym_target);
    let trans_report = trans_sym.translate_circuit_in_place(&mut sym_circ).unwrap();
    assert_eq!(trans_report.operations_decomposed, 0);
    assert_eq!(trans_report.operations_preserved, 6);
    assert_eq!(emit_openqasm(&sym_circ).unwrap(), sym_before);

    // 2. Strictly directed linear 3q CX target: reversed CX edges MUST be corrected & equivalent.
    let dir_target = make_directed_linear_3q_cx_target();
    let mut bd = CircuitBuilder::new("directed_cx");
    let qd = bd.add_quantum_register("q", 3).unwrap();
    bd.h(qd[0]).unwrap();
    bd.cx(qd[1], qd[0]).unwrap(); // reversed
    bd.cx(qd[2], qd[1]).unwrap(); // reversed
    let orig = bd.finish().unwrap();
    let mut corrected = orig.clone();

    let dir_report = TwoQubitDirectionCorrector::new(dir_target)
        .correct_circuit_in_place(&mut corrected)
        .unwrap();
    assert_eq!(dir_report.operations_corrected, 2);
    let eq = check_equivalence(&orig, &corrected).unwrap();
    assert!(
        eq.is_equivalent && eq.max_amplitude_difference < 1e-12,
        "max_diff={}",
        eq.max_amplitude_difference
    );
}

#[test]
fn kak_dirty_qubit_eviction_collapses_nested_holes_and_preserves_equivalence() {
    // Eagle CX multi-block circuit with a central 0-2Q collapse hole (CX(q1,q2)*CX(q1,q2) = I)
    // nested between two outer CX(q0,q1) blocks that can only merge once the hole collapses,
    // plus an independent bystander block on (q3,q4) that tests selective dirty-qubit eviction.
    let eagle = heavy_hex_27();
    let mut be = CircuitBuilder::new("kak_nested_eagle");
    let qe = be.add_quantum_register("q", 5).unwrap();
    be.rz(qe[0], ParameterExpr::constant(0.2)).unwrap();
    be.cx(qe[0], qe[1]).unwrap();
    // Nested identity hole on (q1, q2)
    be.cx(qe[1], qe[2]).unwrap();
    be.cx(qe[1], qe[2]).unwrap();
    // Outer mate on (q0, q1)
    be.cx(qe[0], qe[1]).unwrap();
    // Independent bystander block on (q3, q4)
    be.cx(qe[3], qe[4]).unwrap();
    be.rz(qe[3], ParameterExpr::constant(0.37)).unwrap();
    be.custom_gate("sx", &[qe[4]], vec![]).unwrap();
    be.cx(qe[3], qe[4]).unwrap();
    be.rz(qe[4], ParameterExpr::constant(-0.19)).unwrap();
    be.cx(qe[3], qe[4]).unwrap();
    let orig_eagle = be.finish().unwrap();
    let mut opt_eagle = orig_eagle.clone();

    let kak = KakResynthesisPass::new();
    let _ = kak.run(&mut opt_eagle, &eagle).unwrap();
    let eagle_2q = count_2q(&opt_eagle);
    assert!(
        eagle_2q <= 3,
        "nested Eagle CX hole must collapse outer (q0,q1) pair, got {eagle_2q} 2Q gates"
    );
    let eq_eagle = check_equivalence(&orig_eagle, &opt_eagle).unwrap();
    assert!(
        eq_eagle.is_equivalent && eq_eagle.max_amplitude_difference < 1e-12,
        "eagle max_diff={}",
        eq_eagle.max_amplitude_difference
    );

    // Heron fractional {cz, rzz} multi-block circuit with nested hole + domain enforcement.
    let heron = heron_line_5_fractional();
    let mut bh = CircuitBuilder::new("kak_nested_heron");
    let qh = bh.add_quantum_register("q", 5).unwrap();
    bh.rz(qh[0], ParameterExpr::constant(0.41)).unwrap();
    bh.custom_gate("sx", &[qh[0]], vec![]).unwrap();
    bh.cz(qh[0], qh[1]).unwrap();
    bh.cz(qh[1], qh[2]).unwrap();
    bh.cz(qh[1], qh[2]).unwrap();
    bh.cz(qh[0], qh[1]).unwrap();
    bh.custom_gate("rzz", &[qh[3], qh[4]], vec![ParameterExpr::constant(0.33)])
        .unwrap();
    bh.rz(qh[3], ParameterExpr::constant(0.19)).unwrap();
    bh.custom_gate("rzz", &[qh[3], qh[4]], vec![ParameterExpr::constant(0.51)])
        .unwrap();
    bh.custom_gate("sx", &[qh[4]], vec![]).unwrap();
    bh.cz(qh[3], qh[4]).unwrap();
    let orig_heron = bh.finish().unwrap();
    let mut opt_heron = orig_heron.clone();

    let _ = kak.run(&mut opt_heron, &heron).unwrap();
    assert_heron_rzz_in_domain(&opt_heron);
    let eq_heron = check_equivalence(&orig_heron, &opt_heron).unwrap();
    assert!(
        eq_heron.is_equivalent && eq_heron.max_amplitude_difference < 1e-12,
        "heron max_diff={}",
        eq_heron.max_amplitude_difference
    );
}

#[test]
fn qv6_and_qv11_o2_o3_equivalence_and_legality() {
    let equiv_target = grid_target(2, 3).unwrap();
    let qv6 = build_qv(6, 6, 0x0000_0006_CAFE_BABEu64);
    for level in [OptimizationLevel::O2, OptimizationLevel::O3] {
        let mut cfg = CompilerConfig::for_level(level);
        cfg.verification.enabled = false;
        let res = CompilerPipeline::new(cfg)
            .compile(&qv6, &equiv_target)
            .expect("qv6 compile");
        assert!(res.report.legality.is_legal, "qv6 {level:?} must be legal");
        let eq = LayoutEquivalenceChecker::default()
            .check_layout_equivalence(&qv6, res.circuit(), &res.layout)
            .expect("qv6 equiv");
        assert!(
            eq.is_equivalent && eq.max_amplitude_difference < 1e-12,
            "qv6 {level:?} max_diff={}",
            eq.max_amplitude_difference
        );
    }

    let hh27 = heavy_hex_27();
    let qv11 = build_qv(11, 11, 0x0000_0011_DEAD_BEEFu64);
    for level in [OptimizationLevel::O2, OptimizationLevel::O3] {
        let mut cfg = CompilerConfig::for_level(level);
        cfg.verification.enabled = false;
        let res = CompilerPipeline::new(cfg)
            .compile(&qv11, &hh27)
            .expect("qv11 compile");
        assert!(res.report.legality.is_legal, "qv11 {level:?} must be legal");
    }
}

#[test]
fn qft16_determinism_t1_vs_t4_and_qft20_o3_no_phase_poly_locality_blowup() {
    let target = heavy_hex_27();
    let qft16 = build_qft(16);
    for level in [OptimizationLevel::O2, OptimizationLevel::O3] {
        let mut cfg1 = CompilerConfig::for_level(level);
        cfg1.verification.enabled = false;
        cfg1.threads = Some(1);
        let r1 = CompilerPipeline::new(cfg1)
            .compile(&qft16, &target)
            .expect("qft16 t=1");

        let mut cfg4 = CompilerConfig::for_level(level);
        cfg4.verification.enabled = false;
        cfg4.threads = Some(4);
        let r4 = CompilerPipeline::new(cfg4)
            .compile(&qft16, &target)
            .expect("qft16 t=4");

        assert!(r1.report.legality.is_legal);
        assert_eq!(
            emit_openqasm(r1.circuit()).unwrap(),
            emit_openqasm(r4.circuit()).unwrap(),
            "qft16 {level:?} t=1 and t=4 must be byte-identical"
        );
    }

    let qft20 = build_qft(20);
    let mut cfg_o3 = CompilerConfig::for_level(OptimizationLevel::O3);
    cfg_o3.verification.enabled = false;
    let r_o3 = CompilerPipeline::new(cfg_o3)
        .compile(&qft20, &target)
        .expect("qft20 O3");
    assert!(r_o3.report.legality.is_legal);
    let o3_2q = count_2q(r_o3.circuit());
    assert!(
        o3_2q < 1000,
        "qft20 O3 2Q={o3_2q} must not regress to pre-Sprint-3 phase-poly blowup (1089)"
    );
}
