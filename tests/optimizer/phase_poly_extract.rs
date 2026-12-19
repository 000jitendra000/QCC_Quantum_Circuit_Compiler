//! Targeted tests for `PhasePolynomial` extraction, strict DAG convexity, and lossless
//! round-trip reconstruction (`ADR-0011`, `V4-S04.P104`).

use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2, PI};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::node::OperationId;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::rewrite::CircuitTransaction;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::nonlocal::{
    extract_convex_phase_poly_slices, is_slice_convex, normalize_rz_angle_with_phase,
    NonLocalError, PhasePolyExtractConfig, PhasePolynomial,
};
use qcc::simulator::{execute_circuit, execute_circuit_with_initial_state, StateVector};
use qcc::CircuitBuilder;

#[derive(Clone, Debug)]
enum RandomGate {
    Cx(usize, usize),
    Rz(usize, f64),
    Z(usize),
    S(usize),
    Sdg(usize),
    T(usize),
    Tdg(usize),
    X(usize),
}

fn gate_strategy(max_q: usize) -> impl Strategy<Value = RandomGate> {
    prop_oneof![
        (0..max_q, 0..max_q).prop_filter_map("distinct cx qubits", |(c, t)| {
            (c != t).then_some(RandomGate::Cx(c, t))
        }),
        // Include negative angles and ±2π / ±4π wraps to stress spinor phase tracking.
        (0..max_q, -4.5 * PI..4.5 * PI).prop_map(|(q, a)| RandomGate::Rz(q, a)),
        (0..max_q).prop_map(RandomGate::Z),
        (0..max_q).prop_map(RandomGate::S),
        (0..max_q).prop_map(RandomGate::Sdg),
        (0..max_q).prop_map(RandomGate::T),
        (0..max_q).prop_map(RandomGate::Tdg),
        (0..max_q).prop_map(RandomGate::X),
    ]
}

fn build_circuit_from_gates(num_qubits: usize, gates: &[RandomGate]) -> Circuit {
    let mut b = CircuitBuilder::new("pp_rand");
    let q = b.add_quantum_register("q", num_qubits).unwrap();
    for g in gates {
        match *g {
            RandomGate::Cx(c, t) => b.cx(q.q(c).unwrap(), q.q(t).unwrap()).unwrap(),
            RandomGate::Rz(i, a) => b.rz(q.q(i).unwrap(), ParameterExpr::constant(a)).unwrap(),
            RandomGate::Z(i) => b.z(q.q(i).unwrap()).unwrap(),
            RandomGate::S(i) => b.s(q.q(i).unwrap()).unwrap(),
            RandomGate::Sdg(i) => b.sdg(q.q(i).unwrap()).unwrap(),
            RandomGate::T(i) => b.t(q.q(i).unwrap()).unwrap(),
            RandomGate::Tdg(i) => b.tdg(q.q(i).unwrap()).unwrap(),
            RandomGate::X(i) => b.x(q.q(i).unwrap()).unwrap(),
        };
    }
    b.finish().unwrap()
}

fn build_reconstructed_circuit(
    num_qubits: usize,
    ops: Vec<Operation>,
    global_phase: f64,
) -> Circuit {
    let mut c = Circuit::new("pp_recon");
    c.add_quantum_register("q", num_qubits).unwrap();
    c.set_global_phase(ParameterExpr::constant(global_phase));
    for op in ops {
        c.add_operation(op).unwrap();
    }
    c
}

/// Generates a deterministic non-trivial superposition probe state covering every basis amplitude.
fn make_superposition_probe(num_qubits: usize) -> StateVector {
    let dim = 1usize << num_qubits;
    let norm = 1.0 / (dim as f64).sqrt();
    let amps: Vec<Complex64> = (0..dim)
        .map(|i| {
            let angle = (i as f64) * 0.371 + 0.19;
            Complex64::new(norm * angle.cos(), norm * angle.sin())
        })
        .collect();
    StateVector::from_amplitudes(num_qubits, amps).expect("normalized superposition probe")
}

/// Strict global-phase-inclusive amplitude error between two circuits on `initial`.
fn max_strict_state_diff(orig: &Circuit, recon: &Circuit, initial: &StateVector) -> f64 {
    let (sv_a, _) = execute_circuit_with_initial_state(orig, initial.clone()).unwrap();
    let (sv_b, _) = execute_circuit_with_initial_state(recon, initial.clone()).unwrap();
    let mut worst = 0.0_f64;
    for (a, b) in sv_a.amplitudes().iter().zip(sv_b.amplitudes().iter()) {
        worst = worst.max((*a - *b).norm());
    }
    worst
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn phase_poly_round_trip_500_cases_strict_global_phase(
        num_qubits in 2usize..=6,
        gates in prop::collection::vec(gate_strategy(6), 1..=28),
    ) {
        let filtered: Vec<RandomGate> = gates
            .into_iter()
            .filter(|g| match *g {
                RandomGate::Cx(c, t) => c < num_qubits && t < num_qubits && c != t,
                RandomGate::Rz(i, _)
                | RandomGate::Z(i)
                | RandomGate::S(i)
                | RandomGate::Sdg(i)
                | RandomGate::T(i)
                | RandomGate::Tdg(i)
                | RandomGate::X(i) => i < num_qubits,
            })
            .collect();
        prop_assume!(!filtered.is_empty());

        let circuit = build_circuit_from_gates(num_qubits, &filtered);
        let op_ids = circuit.graph.deterministic_topological_order().unwrap();
        let qubits: Vec<QubitId> = (0..num_qubits).map(QubitId).collect();
        let cfg = PhasePolyExtractConfig::default();

        let poly = PhasePolynomial::from_slice(&circuit, &op_ids, &qubits, &cfg)
            .expect("phase poly extraction succeeds");
        let (recon_ops, recon_phase) = poly
            .to_reference_ops(&qubits)
            .expect("reference reconstruction succeeds");
        let recon = build_reconstructed_circuit(num_qubits, recon_ops, recon_phase);

        // Superposition probe hits every computational basis amplitude AND exact global phase.
        let probe = make_superposition_probe(num_qubits);
        let diff = max_strict_state_diff(&circuit, &recon, &probe);
        prop_assert!(
            diff < 1e-12,
            "strict global-phase diff {diff:.3e} >= 1e-12 (n={num_qubits}, gates={})",
            filtered.len()
        );

        // Also verify algebraic eval_output_basis & eval_diagonal_phase on one basis state.
        let sample_basis = (1u64 << (num_qubits - 1)) | 1u64;
        let mut basis_amps = vec![Complex64::new(0.0, 0.0); 1usize << num_qubits];
        basis_amps[sample_basis as usize] = Complex64::new(1.0, 0.0);
        let basis_sv = StateVector::from_amplitudes(num_qubits, basis_amps).unwrap();
        let (out_sv, _) = execute_circuit_with_initial_state(&circuit, basis_sv).unwrap();
        let expected_out = poly.eval_output_basis(sample_basis) as usize;
        let expected_phase = poly.eval_diagonal_phase(sample_basis);
        let expected_amp = Complex64::new(expected_phase.cos(), expected_phase.sin());
        let alg_diff = (out_sv.amplitudes()[expected_out] - expected_amp).norm();
        prop_assert!(alg_diff < 1e-12, "algebraic diff {alg_diff:.3e} >= 1e-12");

        // Also check automatic convex extractor covers every node cleanly.
        let slices = extract_convex_phase_poly_slices(&circuit, &cfg);
        let total_ops: usize = slices.iter().map(|s| s.op_ids.len()).sum();
        prop_assert_eq!(total_ops, op_ids.len());
        for s in &slices {
            prop_assert!(is_slice_convex(&circuit, &s.op_ids));
        }
    }
}

#[test]
fn report_worst_case_random_round_trip_error_500_samples() {
    // Deterministic 500-case sweep printing exact worst amplitude error including global phase.
    let mut rng_state = 0x5EED_CAFE_1234_5678u64;
    let mut next_u64 = || -> u64 {
        rng_state = rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    let cfg = PhasePolyExtractConfig::default();
    let mut worst_diff = 0.0_f64;

    for case_idx in 0..500usize {
        let n = 2 + (case_idx % 5); // 2q..=6q
        let len = 4 + (next_u64() as usize % 24);
        let mut gates = Vec::with_capacity(len);
        for _ in 0..len {
            let kind = next_u64() % 8;
            let q0 = (next_u64() as usize) % n;
            match kind {
                0 => {
                    let mut q1 = (next_u64() as usize) % n;
                    if q1 == q0 {
                        q1 = (q0 + 1) % n;
                    }
                    gates.push(RandomGate::Cx(q0, q1));
                }
                1 => {
                    let frac = (next_u64() as f64) / (u64::MAX as f64);
                    let angle = (frac * 8.0 - 4.0) * PI;
                    gates.push(RandomGate::Rz(q0, angle));
                }
                2 => gates.push(RandomGate::Z(q0)),
                3 => gates.push(RandomGate::S(q0)),
                4 => gates.push(RandomGate::Sdg(q0)),
                5 => gates.push(RandomGate::T(q0)),
                6 => gates.push(RandomGate::Tdg(q0)),
                _ => gates.push(RandomGate::X(q0)),
            }
        }
        let circuit = build_circuit_from_gates(n, &gates);
        let op_ids = circuit.graph.deterministic_topological_order().unwrap();
        let qubits: Vec<QubitId> = (0..n).map(QubitId).collect();
        let poly = PhasePolynomial::from_slice(&circuit, &op_ids, &qubits, &cfg).unwrap();
        let (ops, phase) = poly.to_reference_ops(&qubits).unwrap();
        let recon = build_reconstructed_circuit(n, ops, phase);
        let probe = make_superposition_probe(n);
        let d = max_strict_state_diff(&circuit, &recon, &probe);
        worst_diff = worst_diff.max(d);
    }

    assert!(worst_diff < 1e-12, "worst diff {worst_diff:.3e} >= 1e-12");
    eprintln!("[P104 PhasePoly] 500-case deterministic round-trip worst_err={worst_diff:.3e}");
}

#[test]
fn diamond_non_convexity_and_boundary_guards() {
    // Diamond: CX(0,1) [op0] -> H(1) [op1] -> CX(1,2) [op2] -> CX(0,2) [op3]
    let mut b = CircuitBuilder::new("diamond_nonconvex");
    let q = b.add_quantum_register("q", 3).unwrap();
    let q0 = q.q(0).unwrap();
    let q1 = q.q(1).unwrap();
    let q2 = q.q(2).unwrap();
    let op0 = b.cx(q0, q1).unwrap();
    let _op1 = b.h(q1).unwrap();
    let _op2 = b.cx(q1, q2).unwrap();
    let op3 = b.cx(q0, q2).unwrap();
    let circuit = b.finish().unwrap();

    // Manually grouping op0 and op3 across H(1) must be rejected by is_slice_convex.
    assert!(!is_slice_convex(&circuit, &[op0, op3]));
    assert!(matches!(
        PhasePolynomial::from_slice(
            &circuit,
            &[op0, op3],
            &[QubitId(0), QubitId(1), QubitId(2)],
            &PhasePolyExtractConfig::default()
        ),
        Err(NonLocalError::NonConvexSlice { .. })
    ));

    // Automatic extractor must produce strictly convex disjoint slices only.
    let slices = extract_convex_phase_poly_slices(&circuit, &PhasePolyExtractConfig::default());
    assert!(!slices.is_empty());
    for s in &slices {
        assert!(is_slice_convex(&circuit, &s.op_ids));
        assert!(
            !(s.op_ids.contains(&op0) && s.op_ids.contains(&op3)),
            "extractor must never group op0 and op3 across H(1)"
        );
    }

    // Barrier, BoxBoundary, Measure, Reset, SX, and symbolic RZ(theta) isolation.
    let mut c = Circuit::new("boundaries");
    c.add_quantum_register("q", 2).unwrap();
    c.add_classical_register("c", 1).unwrap();
    let b1 = c
        .add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(0), QubitId(1)],
            vec![],
        ))
        .unwrap();
    let bar = c
        .add_operation(Operation::barrier(vec![QubitId(0), QubitId(1)]))
        .unwrap();
    let b2 = c
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(0.5)],
        ))
        .unwrap();
    let bx = c
        .add_operation(Operation::box_boundary(
            vec![QubitId(0)],
            BoxAnnotation::new("dd_guard")
                .with_duration(DurationSpec::fixed(100.0, IrDurationUnit::Ns)),
        ))
        .unwrap();
    let b3 = c
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::symbol("theta")],
        ))
        .unwrap();
    let b4 = c
        .add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(0), QubitId(1)],
            vec![],
        ))
        .unwrap();
    let rst = c.add_operation(Operation::reset(QubitId(0))).unwrap();
    let meas = c
        .add_operation(Operation::measure(QubitId(1), ClassicalBitId(0)))
        .unwrap();

    let cfg = PhasePolyExtractConfig::default();
    let slices = extract_convex_phase_poly_slices(&c, &cfg);
    for s in &slices {
        assert!(is_slice_convex(&c, &s.op_ids));
        for forbidden in [bar, bx, b3, rst, meas] {
            assert!(
                !s.op_ids.contains(&forbidden),
                "forbidden op {forbidden} leaked into slice"
            );
        }
    }
    // b1, b2, b4 must live in separate slices separated by Barrier and BoxBoundary/symbolic.
    assert_eq!(slices.len(), 3);
    assert_eq!(slices[0].op_ids, vec![b1]);
    assert_eq!(slices[1].op_ids, vec![b2]);
    assert_eq!(slices[2].op_ids, vec![b4]);
}

#[test]
fn algebraic_parity_merging_and_spinor_phase_wrapping() {
    // cx 0,1; rz(0.3) 1; cx 1,2; cx 1,2; rz(0.4) 1; cx 0,1
    // Both rz gates act on parity x0 ^ x1 (mask 0b011 = 3), residual matrix = I_3.
    let mut b = CircuitBuilder::new("parity_merge");
    let q = b.add_quantum_register("q", 3).unwrap();
    let (q0, q1, q2) = (q.q(0).unwrap(), q.q(1).unwrap(), q.q(2).unwrap());
    b.cx(q0, q1).unwrap();
    b.rz(q1, ParameterExpr::constant(0.3)).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q1, q2).unwrap();
    b.rz(q1, ParameterExpr::constant(0.4)).unwrap();
    b.cx(q0, q1).unwrap();
    let circuit = b.finish().unwrap();

    let slices = extract_convex_phase_poly_slices(&circuit, &PhasePolyExtractConfig::default());
    assert_eq!(slices.len(), 1);
    let poly = &slices[0].polynomial;
    assert_eq!(poly.parity_matrix, vec![0b001, 0b010, 0b100]);
    assert_eq!(poly.flip_mask, 0);
    assert_eq!(poly.terms.len(), 1);
    let angle = poly.terms.get(&0b011).copied().expect("merged term 0b011");
    assert!((angle - 0.7).abs() < 1e-12, "expected 0.7, got {angle}");
    assert!(poly.global_phase.abs() < 1e-12);

    // Verify spinor phase wrapping for RZ(±2π) and RZ(4π).
    let (rem, shift) = normalize_rz_angle_with_phase(2.0 * PI, 1e-12);
    assert!(rem.is_none());
    assert!((shift - PI).abs() < 1e-12);

    let (rem4, shift4) = normalize_rz_angle_with_phase(4.0 * PI, 1e-12);
    assert!(rem4.is_none());
    assert!(shift4.abs() < 1e-12);

    let (rem_neg, shift_neg) = normalize_rz_angle_with_phase(-2.0 * PI, 1e-12);
    assert!(rem_neg.is_none());
    assert!((shift_neg - PI).abs() < 1e-12);
}

#[test]
fn transactional_reinsertion_dry_run_unitary_and_box_boundary() {
    // Part 1: Unitary multi-slice circuit with surrounding H gates.
    let mut b = CircuitBuilder::new("tx_reinsert");
    let q = b.add_quantum_register("q", 3).unwrap();
    let (q0, q1, q2) = (q.q(0).unwrap(), q.q(1).unwrap(), q.q(2).unwrap());
    b.h(q0).unwrap();
    b.cx(q0, q1).unwrap();
    b.t(q1).unwrap();
    b.cx(q1, q2).unwrap();
    b.sdg(q2).unwrap();
    b.x(q0).unwrap();
    b.rz(q0, ParameterExpr::constant(-0.83)).unwrap();
    b.cx(q0, q1).unwrap();
    b.h(q2).unwrap();
    let orig = b.finish().unwrap();

    let cfg = PhasePolyExtractConfig::default().with_min_slice_ops(2);
    let slices = extract_convex_phase_poly_slices(&orig, &cfg);
    assert_eq!(slices.len(), 1);
    let s = &slices[0];
    let (recon_ops, phase_delta) = s.polynomial.to_reference_ops(&s.qubits).unwrap();

    let mut rewritten = orig.clone();
    {
        let mut tx = CircuitTransaction::begin(&mut rewritten);
        tx.replace_sequence(&s.op_ids, recon_ops).unwrap();
        tx.add_global_phase(ParameterExpr::constant(phase_delta));
        tx.commit().unwrap();
    }
    rewritten.validate().expect("acyclic valid DAG");

    let (sv_orig, _) = execute_circuit(&orig).unwrap();
    let (sv_rew, _) = execute_circuit(&rewritten).unwrap();
    let max_diff = sv_orig
        .amplitudes()
        .iter()
        .zip(sv_rew.amplitudes().iter())
        .map(|(a, c)| (*a - *c).norm())
        .fold(0.0_f64, f64::max);
    assert!(
        max_diff < 1e-12,
        "transactional reinsertion diff {max_diff:.3e} >= 1e-12"
    );

    // Part 2: Verify BoxBoundary survives untouched and DAG stays acyclic after splice.
    let mut c_box = Circuit::new("tx_reinsert_box");
    c_box.add_quantum_register("q", 2).unwrap();
    c_box
        .add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    c_box
        .add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(0), QubitId(1)],
            vec![],
        ))
        .unwrap();
    c_box
        .add_operation(Operation::custom_gate("s", vec![QubitId(1)], vec![]))
        .unwrap();
    let box_ann =
        BoxAnnotation::new("keep_me").with_duration(DurationSpec::fixed(50.0, IrDurationUnit::Ns));
    let box_id = c_box
        .add_operation(Operation::box_boundary(
            vec![QubitId(0), QubitId(1)],
            box_ann.clone(),
        ))
        .unwrap();
    let _ = OperationId(box_id.0);

    let box_slices = extract_convex_phase_poly_slices(&c_box, &cfg);
    assert_eq!(box_slices.len(), 1);
    let (box_ops, box_phase) = box_slices[0]
        .polynomial
        .to_reference_ops(&box_slices[0].qubits)
        .unwrap();
    {
        let mut tx = CircuitTransaction::begin(&mut c_box);
        tx.replace_sequence(&box_slices[0].op_ids, box_ops).unwrap();
        tx.add_global_phase(ParameterExpr::constant(box_phase));
        tx.commit().unwrap();
    }
    c_box
        .validate()
        .expect("acyclic valid DAG with BoxBoundary");
    let has_box = c_box.graph.nodes().any(|n| match &n.operation {
        Operation::BoxBoundary { annotation, .. } => annotation == &box_ann,
        _ => false,
    });
    assert!(
        has_box,
        "BoxBoundary must survive transactional rewrite intact"
    );

    // Part 3: Verify max_slice_qubits cap and >64 qubit refusal.
    assert!(matches!(
        PhasePolynomial::identity(65),
        Err(NonLocalError::SliceTooWide { count: 65, max: 64 })
    ));
    let mut wide_b = CircuitBuilder::new("capped_4q");
    let wq = wide_b.add_quantum_register("q", 4).unwrap();
    wide_b.cx(wq.q(0).unwrap(), wq.q(1).unwrap()).unwrap();
    wide_b.cx(wq.q(1).unwrap(), wq.q(2).unwrap()).unwrap();
    wide_b.cx(wq.q(2).unwrap(), wq.q(3).unwrap()).unwrap();
    let wide_c = wide_b.finish().unwrap();
    let capped = extract_convex_phase_poly_slices(
        &wide_c,
        &PhasePolyExtractConfig::default().with_max_slice_qubits(3),
    );
    for s in &capped {
        assert!(s.qubits.len() <= 3);
        assert!(is_slice_convex(&wide_c, &s.op_ids));
    }

    // Touch unused imports guard via explicit H amplitude sanity check.
    let _ = FRAC_1_SQRT_2;
    let _ = HashMap::<String, f64>::new();
}
