//! Targeted tests for `PMH`, `GraySynth`, and cost-gated `PhasePolynomialPass`
//! (`ADR-0011`, `V4-S04.P105`).

use std::f64::consts::PI;

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::opt::context::PassContext;
use qcc::opt::pass::CompilerPass;
use qcc::optimizer::nonlocal::{
    extract_convex_phase_poly_slices, is_slice_convex, simulate_cnot_matrix,
    synthesize_linear_cnot_best, synthesize_linear_cnot_pmh, synthesize_phase_polynomial,
    NonLocalError, PhasePolyExtractConfig, PhasePolynomial,
};
use qcc::optimizer::passes::phase_polynomial::PhasePolynomialPass;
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
        (0..max_q, -4.5 * PI..4.5 * PI).prop_map(|(q, a)| RandomGate::Rz(q, a)),
        (0..max_q).prop_map(RandomGate::Z),
        (0..max_q).prop_map(RandomGate::S),
        (0..max_q).prop_map(RandomGate::Sdg),
        (0..max_q).prop_map(RandomGate::T),
        (0..max_q).prop_map(RandomGate::Tdg),
        (0..max_q).prop_map(RandomGate::X),
    ]
}

fn build_circuit(num_qubits: usize, gates: &[RandomGate]) -> Circuit {
    let mut b = CircuitBuilder::new("pp_synth_test");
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

fn make_superposition_probe(num_qubits: usize) -> StateVector {
    let dim = 1usize << num_qubits;
    let norm = 1.0 / (dim as f64).sqrt();
    let amps: Vec<Complex64> = (0..dim)
        .map(|i| {
            let angle = (i as f64) * 0.419 + 0.27;
            Complex64::new(norm * angle.cos(), norm * angle.sin())
        })
        .collect();
    StateVector::from_amplitudes(num_qubits, amps).unwrap()
}

fn max_strict_diff(orig: &Circuit, opt: &Circuit, probe: &StateVector) -> f64 {
    let (sa, _) = execute_circuit_with_initial_state(orig, probe.clone()).unwrap();
    let (sb, _) = execute_circuit_with_initial_state(opt, probe.clone()).unwrap();
    sa.amplitudes()
        .iter()
        .zip(sb.amplitudes().iter())
        .map(|(a, b)| (*a - *b).norm())
        .fold(0.0_f64, f64::max)
}

fn count_cx(c: &Circuit) -> usize {
    c.graph
        .nodes()
        .filter(|n| n.operation.name().eq_ignore_ascii_case("cx"))
        .count()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn prop_phase_polynomial_pass_500_cases_non_increasing_cx_and_exact_phase(
        num_qubits in 2usize..=6,
        gates in prop::collection::vec(gate_strategy(6), 1..=30),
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

        let orig = build_circuit(num_qubits, &filtered);
        let mut opt = orig.clone();
        let mut pass = PhasePolynomialPass::new();
        let stats = pass.run_with_stats(&mut opt).expect("pass succeeds");

        opt.validate().expect("valid acyclic DAG after pass");
        prop_assert!(
            stats.cx_after <= stats.cx_before,
            "CNOT regression: {} -> {}",
            stats.cx_before,
            stats.cx_after
        );
        prop_assert_eq!(count_cx(&opt), stats.cx_after);

        let probe = make_superposition_probe(num_qubits);
        let diff = max_strict_diff(&orig, &opt, &probe);
        prop_assert!(diff < 1e-12, "strict state diff {diff:.3e} >= 1e-12");
    }
}

#[test]
fn report_500_case_phase_poly_pass_compression_and_error() {
    let mut seed = 0xD00D_F00D_CAFE_BABEu64;
    let mut next_u64 = || -> u64 {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    let mut worst_err = 0.0_f64;
    let mut total_cx_before = 0usize;
    let mut total_cx_after = 0usize;
    let mut total_rz_before = 0usize;
    let mut total_rz_after = 0usize;
    let mut total_accepted = 0usize;
    let mut total_rejected = 0usize;

    let mut pass = PhasePolynomialPass::new();
    for case_idx in 0..500usize {
        let n = 2 + (case_idx % 5);
        let len = 6 + (next_u64() as usize % 24);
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
                    gates.push(RandomGate::Rz(q0, (frac * 8.0 - 4.0) * PI));
                }
                2 => gates.push(RandomGate::Z(q0)),
                3 => gates.push(RandomGate::S(q0)),
                4 => gates.push(RandomGate::Sdg(q0)),
                5 => gates.push(RandomGate::T(q0)),
                6 => gates.push(RandomGate::Tdg(q0)),
                _ => gates.push(RandomGate::X(q0)),
            }
        }
        let orig = build_circuit(n, &gates);
        let mut opt = orig.clone();
        let st = pass.run_with_stats(&mut opt).unwrap();
        assert!(st.cx_after <= st.cx_before);
        total_cx_before += st.cx_before;
        total_cx_after += st.cx_after;
        total_rz_before += st.rz_before;
        total_rz_after += st.rz_after;
        total_accepted += st.slices_accepted;
        total_rejected += st.slices_rejected_by_cost;

        let probe = make_superposition_probe(n);
        worst_err = worst_err.max(max_strict_diff(&orig, &opt, &probe));
    }

    assert!(worst_err < 1e-12);
    eprintln!(
        "[P105 500-case] accepted={} rejected={} CX: {} -> {} ({:+.1}%) RZ: {} -> {} worst_err={worst_err:.3e}",
        total_accepted,
        total_rejected,
        total_cx_before,
        total_cx_after,
        100.0 * (total_cx_after as f64 - total_cx_before as f64) / total_cx_before.max(1) as f64,
        total_rz_before,
        total_rz_after,
    );
}

#[test]
fn pmh_linear_cnot_exactness_and_compression_2q_to_16q() {
    let mut seed = 0x1234_5678_9ABC_DEF0u64;
    let mut next_u64 = || -> u64 {
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    for &k in &[2usize, 4, 8, 12, 16] {
        let mut orig_total = 0usize;
        let mut pmh_total = 0usize;
        let mut m1_total = 0usize;

        for _ in 0..20usize {
            let num_cxs = match k {
                2 => 8,
                4 => 24,
                8 => 60,
                12 => 100,
                _ => 160,
            };
            let mut cxs = Vec::with_capacity(num_cxs);
            for _ in 0..num_cxs {
                let c = (next_u64() as usize) % k;
                let mut t = (next_u64() as usize) % k;
                if t == c {
                    t = (c + 1) % k;
                }
                cxs.push((c, t));
            }
            let target_mat = simulate_cnot_matrix(&cxs, k);
            let m1_ops = synthesize_linear_cnot_pmh(&target_mat, k, 1).unwrap();
            let best_ops = synthesize_linear_cnot_best(&target_mat, k).unwrap();

            assert_eq!(simulate_cnot_matrix(&m1_ops, k), target_mat);
            assert_eq!(simulate_cnot_matrix(&best_ops, k), target_mat);
            assert!(best_ops.len() <= m1_ops.len());

            orig_total += num_cxs;
            m1_total += m1_ops.len();
            pmh_total += best_ops.len();
        }

        eprintln!(
            "[P105 PMH k={k:2}] orig_avg={:.1} m1_avg={:.1} pmh_best_avg={:.1} (vs orig {:+.1}%)",
            orig_total as f64 / 20.0,
            m1_total as f64 / 20.0,
            pmh_total as f64 / 20.0,
            100.0 * (pmh_total as f64 - orig_total as f64) / orig_total as f64,
        );
        if k >= 8 {
            assert!(pmh_total < orig_total, "expected PMH compression at k={k}");
        }
    }

    // Identity requires 0 CNOTs.
    let id4: Vec<u64> = (0..4).map(|i| 1u64 << i).collect();
    assert!(synthesize_linear_cnot_best(&id4, 4).unwrap().is_empty());

    // Singular matrix fails closed.
    let singular = vec![0b0011u64, 0b0011, 0b0100, 0b1000];
    assert!(matches!(
        synthesize_linear_cnot_best(&singular, 4),
        Err(NonLocalError::SingularParityMatrix { num_qubits: 4 })
    ));
}

#[test]
fn parity_gadget_compression_and_barrier_isolation() {
    // 1. Overlapping QAOA/Hamiltonian parity gadgets + redundant CNOT ladder.
    let mut b = CircuitBuilder::new("parity_gadgets");
    let q = b.add_quantum_register("q", 4).unwrap();
    let (q0, q1, q2, q3) = (
        q.q(0).unwrap(),
        q.q(1).unwrap(),
        q.q(2).unwrap(),
        q.q(3).unwrap(),
    );
    // Gadget 1 on x0 ^ x1
    b.cx(q0, q1).unwrap();
    b.rz(q1, ParameterExpr::constant(0.3)).unwrap();
    b.cx(q0, q1).unwrap();
    // Redundant CNOT pair on (q1, q2)
    b.cx(q1, q2).unwrap();
    b.cx(q1, q2).unwrap();
    // Gadget 2 on x0 ^ x1 (merges with Gadget 1 -> single RZ(0.7))
    b.cx(q0, q1).unwrap();
    b.rz(q1, ParameterExpr::constant(0.4)).unwrap();
    b.cx(q0, q1).unwrap();
    // Gadget 3 on x0 ^ x1 ^ x2 ^ x3
    b.cx(q0, q1).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q2, q3).unwrap();
    b.rz(q3, ParameterExpr::constant(0.25)).unwrap();
    b.cx(q2, q3).unwrap();
    b.cx(q1, q2).unwrap();
    b.cx(q0, q1).unwrap();

    let orig = b.finish().unwrap();
    let mut opt = orig.clone();
    let mut pass = PhasePolynomialPass::new();
    let mut ctx = PassContext::new();
    let res = pass.run(&mut opt, &mut ctx).unwrap();
    assert!(res.modified);
    let st = pass.last_stats().unwrap();
    assert!(st.cx_after < st.cx_before);
    assert!(st.rz_after < st.rz_before);
    eprintln!(
        "[P105 parity_gadgets] CX: {} -> {}, RZ: {} -> {}",
        st.cx_before, st.cx_after, st.rz_before, st.rz_after
    );
    let probe = make_superposition_probe(4);
    assert!(max_strict_diff(&orig, &opt, &probe) < 1e-12);

    // 2. Verify GraySynth handles surrounding H, Barrier, and BoxBoundary untouched.
    let mut c = Circuit::new("guarded_pp");
    c.add_quantum_register("q", 3).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    // Redundant CNOT + RZ block before BoxBoundary
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(0.2)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(0.3)],
    ))
    .unwrap();
    let box_ann = BoxAnnotation::new("opaque_region")
        .with_duration(DurationSpec::fixed(100.0, IrDurationUnit::Ns));
    c.add_operation(Operation::box_boundary(
        vec![QubitId(0), QubitId(1)],
        box_ann.clone(),
    ))
    .unwrap();
    c.add_operation(Operation::barrier(vec![QubitId(0), QubitId(1), QubitId(2)]))
        .unwrap();
    // Another redundant block after barrier
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();

    let st2 = pass.run_with_stats(&mut c).unwrap();
    c.validate().expect("acyclic DAG");
    assert_eq!(st2.cx_before, 4);
    assert_eq!(st2.cx_after, 0);
    assert!(c.graph.nodes().any(|n| match &n.operation {
        Operation::BoxBoundary { annotation, .. } => annotation == &box_ann,
        _ => false,
    }));
    assert!(c
        .graph
        .nodes()
        .any(|n| matches!(n.operation, Operation::Barrier { .. })));

    // 3. Direct GraySynth check on empty terms matches PMH cleanly.
    let mut poly = PhasePolynomial::identity(3).unwrap();
    poly.parity_matrix = vec![0b001, 0b011, 0b111];
    poly.flip_mask = 0b101;
    let qs = vec![QubitId(0), QubitId(1), QubitId(2)];
    let (ops, ph) = synthesize_phase_polynomial(&poly, &qs).unwrap();
    assert!(ph.abs() < 1e-12);
    let mut c_lin = Circuit::new("lin_check");
    c_lin.add_quantum_register("q", 3).unwrap();
    for op in ops {
        c_lin.add_operation(op).unwrap();
    }
    let slices = extract_convex_phase_poly_slices(&c_lin, &PhasePolyExtractConfig::default());
    assert_eq!(slices.len(), 1);
    assert!(is_slice_convex(&c_lin, &slices[0].op_ids));
    assert_eq!(slices[0].polynomial.parity_matrix, poly.parity_matrix);
    assert_eq!(slices[0].polynomial.flip_mask, poly.flip_mask);

    // Silence unused import warning when only initial-state simulator is used.
    let _ = execute_circuit(&c_lin);
}

#[test]
fn regression_ci_proptest_12_gate_x_cx_tdg_sdg_exact_phase() {
    // Exact minimal failing input from CI run 51542022255 (job 159293002130).
    let gates = vec![
        RandomGate::X(0),
        RandomGate::X(3),
        RandomGate::X(3),
        RandomGate::Cx(4, 3),
        RandomGate::Cx(3, 1),
        RandomGate::X(5),
        RandomGate::Tdg(0),
        RandomGate::Sdg(4),
        RandomGate::Cx(3, 0),
        RandomGate::Cx(5, 1),
        RandomGate::S(3),
        RandomGate::Sdg(3),
    ];
    let orig = build_circuit(6, &gates);
    let mut opt = orig.clone();
    let mut pass = PhasePolynomialPass::new();
    let stats = pass.run_with_stats(&mut opt).expect("pass succeeds");
    opt.validate().expect("valid acyclic DAG after pass");
    assert!(
        stats.cx_after <= stats.cx_before,
        "CNOT regression: {} -> {}",
        stats.cx_before,
        stats.cx_after
    );
    let probe = make_superposition_probe(6);
    let diff = max_strict_diff(&orig, &opt, &probe);
    assert!(diff < 1e-12, "strict state diff {diff:.3e} >= 1e-12");
}
