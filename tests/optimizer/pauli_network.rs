//! Targeted tests for symplectic `PauliString` conjugation, `PauliNetwork` simplification,
//! and cost-gated `PauliNetworkPass` (`ADR-0011`, `V4-S04.P106`).

use std::f64::consts::PI;

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::nonlocal::{
    extract_convex_pauli_slices, CliffordOp, PauliExtractConfig, PauliGadget, PauliNetwork,
    PauliString,
};
use qcc::optimizer::passes::pauli_network::PauliNetworkPass;
use qcc::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cz, matrix_h, matrix_s, matrix_sdg, matrix_swap, matrix_sx,
    matrix_x, matrix_y, matrix_z, Matrix2x2, Matrix4x4,
};
use qcc::simulator::{execute_circuit_with_initial_state, StateVector};
use qcc::CircuitBuilder;

const TOL: f64 = 1e-12;

fn pauli_1q_matrix(x: bool, z: bool) -> Matrix2x2 {
    match (x, z) {
        (false, false) => Matrix2x2::identity(),
        (true, false) => matrix_x(),
        (false, true) => matrix_z(),
        (true, true) => matrix_y(),
    }
}

fn pauli_2q_matrix(p: PauliString) -> Matrix4x4 {
    let p0 = pauli_1q_matrix((p.x_mask & 1) != 0, (p.z_mask & 1) != 0);
    let p1 = pauli_1q_matrix((p.x_mask & 2) != 0, (p.z_mask & 2) != 0);
    let mut m = kron_2x2(&p1, &p0);
    if p.neg {
        m = m.scale(Complex64::new(-1.0, 0.0));
    }
    m
}

fn clifford_2q_matrix(op: CliffordOp) -> Matrix4x4 {
    let i2 = Matrix2x2::identity();
    match op {
        CliffordOp::H(0) => kron_2x2(&i2, &matrix_h()),
        CliffordOp::H(1) => kron_2x2(&matrix_h(), &i2),
        CliffordOp::S(0) => kron_2x2(&i2, &matrix_s()),
        CliffordOp::S(1) => kron_2x2(&matrix_s(), &i2),
        CliffordOp::Sdg(0) => kron_2x2(&i2, &matrix_sdg()),
        CliffordOp::Sdg(1) => kron_2x2(&matrix_sdg(), &i2),
        CliffordOp::Sx(0) => kron_2x2(&i2, &matrix_sx()),
        CliffordOp::Sx(1) => kron_2x2(&matrix_sx(), &i2),
        CliffordOp::Sxdg(0) => kron_2x2(&i2, &matrix_sx().adjoint()),
        CliffordOp::Sxdg(1) => kron_2x2(&matrix_sx().adjoint(), &i2),
        CliffordOp::X(0) => kron_2x2(&i2, &matrix_x()),
        CliffordOp::X(1) => kron_2x2(&matrix_x(), &i2),
        CliffordOp::Y(0) => kron_2x2(&i2, &matrix_y()),
        CliffordOp::Y(1) => kron_2x2(&matrix_y(), &i2),
        CliffordOp::Z(0) => kron_2x2(&i2, &matrix_z()),
        CliffordOp::Z(1) => kron_2x2(&matrix_z(), &i2),
        CliffordOp::Cx(0, 1) => matrix_cx_c0_t1(),
        CliffordOp::Cz(0, 1) | CliffordOp::Cz(1, 0) => matrix_cz(),
        CliffordOp::Swap(0, 1) | CliffordOp::Swap(1, 0) => matrix_swap(),
        _ => panic!("unexpected clifford generator: {op:?}"),
    }
}

fn mat4_sub_max(a: &Matrix4x4, b: &Matrix4x4) -> f64 {
    a.max_difference(b)
}

#[test]
fn test_all_11_clifford_conjugations_match_exact_matrices() {
    let generators = [
        CliffordOp::H(0),
        CliffordOp::H(1),
        CliffordOp::S(0),
        CliffordOp::S(1),
        CliffordOp::Sdg(0),
        CliffordOp::Sdg(1),
        CliffordOp::Sx(0),
        CliffordOp::Sx(1),
        CliffordOp::Sxdg(0),
        CliffordOp::Sxdg(1),
        CliffordOp::X(0),
        CliffordOp::X(1),
        CliffordOp::Y(0),
        CliffordOp::Y(1),
        CliffordOp::Z(0),
        CliffordOp::Z(1),
        CliffordOp::Cx(0, 1),
        CliffordOp::Cz(0, 1),
        CliffordOp::Swap(0, 1),
    ];

    for g in generators {
        let c = clifford_2q_matrix(g);
        let c_dag = c.adjoint();
        for x_mask in 0u64..4 {
            for z_mask in 0u64..4 {
                for neg in [false, true] {
                    let p = PauliString {
                        x_mask,
                        z_mask,
                        neg,
                    };
                    let mut symp = p;
                    symp.conjugate_by_clifford(&g);

                    let expected_mat = c_dag.matmul(&pauli_2q_matrix(p)).matmul(&c);
                    let actual_mat = pauli_2q_matrix(symp);
                    let diff = mat4_sub_max(&expected_mat, &actual_mat);
                    assert!(
                        diff < TOL,
                        "conjugation mismatch for {g:?} on {p:?}: got {symp:?}, diff={diff:.3e}"
                    );
                }
            }
        }
    }
}

#[test]
fn test_symplectic_commutation_all_256_two_qubit_pauli_pairs() {
    for x1 in 0u64..4 {
        for z1 in 0u64..4 {
            let p1 = PauliString {
                x_mask: x1,
                z_mask: z1,
                neg: false,
            };
            let m1 = pauli_2q_matrix(p1);
            for x2 in 0u64..4 {
                for z2 in 0u64..4 {
                    let p2 = PauliString {
                        x_mask: x2,
                        z_mask: z2,
                        neg: false,
                    };
                    let m2 = pauli_2q_matrix(p2);
                    let comm_diff = m1.matmul(&m2).max_difference(&m2.matmul(&m1));
                    let mat_commutes = comm_diff < TOL;
                    assert_eq!(
                        p1.commutes_with(p2),
                        mat_commutes,
                        "commutation mismatch for {p1:?} vs {p2:?}"
                    );
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum RandomGate {
    H(usize),
    S(usize),
    Sdg(usize),
    Sx(usize),
    X(usize),
    Y(usize),
    Z(usize),
    T(usize),
    Tdg(usize),
    Rz(usize, f64),
    Rx(usize, f64),
    Ry(usize, f64),
    Cx(usize, usize),
    Cz(usize, usize),
    Swap(usize, usize),
    Rzz(usize, usize, f64),
}

fn gate_strategy(max_q: usize) -> impl Strategy<Value = RandomGate> {
    prop_oneof![
        (0..max_q).prop_map(RandomGate::H),
        (0..max_q).prop_map(RandomGate::S),
        (0..max_q).prop_map(RandomGate::Sdg),
        (0..max_q).prop_map(RandomGate::Sx),
        (0..max_q).prop_map(RandomGate::X),
        (0..max_q).prop_map(RandomGate::Y),
        (0..max_q).prop_map(RandomGate::Z),
        (0..max_q).prop_map(RandomGate::T),
        (0..max_q).prop_map(RandomGate::Tdg),
        (0..max_q, -4.5 * PI..4.5 * PI).prop_map(|(q, a)| RandomGate::Rz(q, a)),
        (0..max_q, -4.5 * PI..4.5 * PI).prop_map(|(q, a)| RandomGate::Rx(q, a)),
        (0..max_q, -4.5 * PI..4.5 * PI).prop_map(|(q, a)| RandomGate::Ry(q, a)),
        (0..max_q, 0..max_q).prop_filter_map("distinct cx", |(a, b)| {
            (a != b).then_some(RandomGate::Cx(a, b))
        }),
        (0..max_q, 0..max_q).prop_filter_map("distinct cz", |(a, b)| {
            (a != b).then_some(RandomGate::Cz(a, b))
        }),
        (0..max_q, 0..max_q).prop_filter_map("distinct swap", |(a, b)| {
            (a != b).then_some(RandomGate::Swap(a, b))
        }),
        (0..max_q, 0..max_q, -3.5 * PI..3.5 * PI).prop_filter_map("distinct rzz", |(a, b, t)| {
            (a != b).then_some(RandomGate::Rzz(a, b, t))
        }),
    ]
}

fn build_circuit(num_qubits: usize, gates: &[RandomGate]) -> Circuit {
    let mut c = Circuit::new("pauli_net_test");
    c.add_quantum_register("q", num_qubits).unwrap();
    for g in gates {
        let op = match *g {
            RandomGate::H(i) => Operation::custom_gate("h", vec![QubitId(i)], vec![]),
            RandomGate::S(i) => Operation::custom_gate("s", vec![QubitId(i)], vec![]),
            RandomGate::Sdg(i) => Operation::custom_gate("sdg", vec![QubitId(i)], vec![]),
            RandomGate::Sx(i) => Operation::custom_gate("sx", vec![QubitId(i)], vec![]),
            RandomGate::X(i) => Operation::custom_gate("x", vec![QubitId(i)], vec![]),
            RandomGate::Y(i) => Operation::custom_gate("y", vec![QubitId(i)], vec![]),
            RandomGate::Z(i) => Operation::custom_gate("z", vec![QubitId(i)], vec![]),
            RandomGate::T(i) => Operation::custom_gate("t", vec![QubitId(i)], vec![]),
            RandomGate::Tdg(i) => Operation::custom_gate("tdg", vec![QubitId(i)], vec![]),
            RandomGate::Rz(i, a) => {
                Operation::custom_gate("rz", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Rx(i, a) => {
                Operation::custom_gate("rx", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Ry(i, a) => {
                Operation::custom_gate("ry", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Cx(a, b) => {
                Operation::custom_gate("cx", vec![QubitId(a), QubitId(b)], vec![])
            }
            RandomGate::Cz(a, b) => {
                Operation::custom_gate("cz", vec![QubitId(a), QubitId(b)], vec![])
            }
            RandomGate::Swap(a, b) => {
                Operation::custom_gate("swap", vec![QubitId(a), QubitId(b)], vec![])
            }
            RandomGate::Rzz(a, b, t) => Operation::custom_gate(
                "rzz",
                vec![QubitId(a), QubitId(b)],
                vec![ParameterExpr::constant(t)],
            ),
        };
        c.add_operation(op).unwrap();
    }
    c
}

fn make_probe(num_qubits: usize) -> StateVector {
    let dim = 1usize << num_qubits;
    let norm = 1.0 / (dim as f64).sqrt();
    let amps: Vec<Complex64> = (0..dim)
        .map(|i| {
            let angle = (i as f64) * 0.517 + 0.19;
            Complex64::new(norm * angle.cos(), norm * angle.sin())
        })
        .collect();
    StateVector::from_amplitudes(num_qubits, amps).unwrap()
}

fn strict_state_diff(orig: &Circuit, opt: &Circuit, probe: &StateVector) -> f64 {
    let (sa, _) = execute_circuit_with_initial_state(orig, probe.clone()).unwrap();
    let (sb, _) = execute_circuit_with_initial_state(opt, probe.clone()).unwrap();
    sa.amplitudes()
        .iter()
        .zip(sb.amplitudes().iter())
        .map(|(a, b)| (*a - *b).norm())
        .fold(0.0_f64, f64::max)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, .. ProptestConfig::default() })]
    #[test]
    fn prop_pauli_network_pass_500_cases_non_increasing_2q_and_exact_phase(
        num_qubits in 2usize..=5,
        gates in prop::collection::vec(gate_strategy(5), 4..=24),
    ) {
        let filtered: Vec<RandomGate> = gates
            .into_iter()
            .filter(|g| match *g {
                RandomGate::H(a)
                | RandomGate::S(a)
                | RandomGate::Sdg(a)
                | RandomGate::Sx(a)
                | RandomGate::X(a)
                | RandomGate::Y(a)
                | RandomGate::Z(a)
                | RandomGate::T(a)
                | RandomGate::Tdg(a)
                | RandomGate::Rz(a, _)
                | RandomGate::Rx(a, _)
                | RandomGate::Ry(a, _) => a < num_qubits,
                RandomGate::Cx(a, b)
                | RandomGate::Cz(a, b)
                | RandomGate::Swap(a, b)
                | RandomGate::Rzz(a, b, _) => a < num_qubits && b < num_qubits,
            })
            .collect();
        prop_assume!(!filtered.is_empty());

        let orig = build_circuit(num_qubits, &filtered);
        let mut opt = orig.clone();
        let mut pass = PauliNetworkPass::new();
        let stats = pass.run_with_stats(&mut opt).unwrap();

        opt.validate().unwrap();
        prop_assert!(
            stats.two_q_after <= stats.two_q_before,
            "2Q regression: {} -> {}",
            stats.two_q_before,
            stats.two_q_after
        );

        let probe = make_probe(num_qubits);
        let diff = strict_state_diff(&orig, &opt, &probe);
        prop_assert!(
            diff < TOL,
            "strict statevector mismatch: diff={diff:.3e} (accepted={}, merged={})",
            stats.slices_accepted,
            stats.gadgets_merged
        );
    }
}

#[test]
fn report_500_case_pauli_network_compression_and_error() {
    let mut seed: u64 = 0x5EED_CAFE_1060_BEEF;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut total_acc = 0usize;
    let mut total_rej = 0usize;
    let mut total_merged = 0usize;
    let mut total_2q_before = 0usize;
    let mut total_2q_after = 0usize;
    let mut worst_err = 0.0_f64;

    for _case in 0..500 {
        let num_qubits = 2 + (next_u64() as usize % 4); // 2..=5
        let len = 8 + (next_u64() as usize % 19); // 8..=26
        let mut gates = Vec::with_capacity(len);
        for _ in 0..len {
            let pick = next_u64() % 16;
            let a = next_u64() as usize % num_qubits;
            let b = (a + 1 + (next_u64() as usize % (num_qubits - 1))) % num_qubits;
            let angle = ((next_u64() as f64) / (u64::MAX as f64) * 6.0 - 3.0) * PI;
            let g = match pick {
                0 => RandomGate::H(a),
                1 => RandomGate::S(a),
                2 => RandomGate::Sdg(a),
                3 => RandomGate::Sx(a),
                4 => RandomGate::X(a),
                5 => RandomGate::Y(a),
                6 => RandomGate::Z(a),
                7 => RandomGate::T(a),
                8 => RandomGate::Tdg(a),
                9 => RandomGate::Rz(a, angle),
                10 => RandomGate::Rx(a, angle),
                11 => RandomGate::Ry(a, angle),
                12 => RandomGate::Cx(a, b),
                13 => RandomGate::Cz(a, b),
                14 => RandomGate::Swap(a, b),
                _ => RandomGate::Rzz(a, b, angle),
            };
            gates.push(g);
        }

        let orig = build_circuit(num_qubits, &gates);
        let mut opt = orig.clone();
        let mut pass = PauliNetworkPass::new();
        let stats = pass.run_with_stats(&mut opt).unwrap();
        opt.validate().unwrap();
        assert!(stats.two_q_after <= stats.two_q_before);

        total_acc += stats.slices_accepted;
        total_rej += stats.slices_rejected_by_cost;
        total_merged += stats.gadgets_merged;
        total_2q_before += stats.two_q_before;
        total_2q_after += stats.two_q_after;

        let err = strict_state_diff(&orig, &opt, &make_probe(num_qubits));
        if err > worst_err {
            worst_err = err;
        }
        assert!(err < TOL, "500-case err={err:.3e}");
    }

    let pct = if total_2q_before > 0 {
        100.0 * (total_2q_after as f64 - total_2q_before as f64) / (total_2q_before as f64)
    } else {
        0.0
    };
    println!(
        "[P106 500-case] accepted={total_acc} rejected={total_rej} merged={total_merged} 2Q: {total_2q_before} -> {total_2q_after} ({pct:+.1}%) worst_err={worst_err:.3e}"
    );
}

#[test]
fn test_hamiltonian_qaoa_uccsd_pauli_gadget_compression() {
    // 1. Overlapping XX, ZZ, XYZ Trotter layers that commute and merge (2Q >= 40% reduction).
    let mut b = CircuitBuilder::new("hamiltonian_commuting");
    let q = b.add_quantum_register("q", 3).unwrap();
    let (q0, q1, q2) = (q.q(0).unwrap(), q.q(1).unwrap(), q.q(2).unwrap());

    // Gadget 1: XX(q0, q1, 0.3) -> 2 CX
    b.h(q0).unwrap();
    b.h(q1).unwrap();
    b.cx(q1, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(0.3)).unwrap();
    b.cx(q1, q0).unwrap();
    b.h(q0).unwrap();
    b.h(q1).unwrap();

    // Gadget 2: ZZ(q0, q1, 0.5) (commutes with XX!) -> 2 CX
    b.cx(q1, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(0.5)).unwrap();
    b.cx(q1, q0).unwrap();

    // Gadget 3: XX(q0, q1, 0.7) (commutes past ZZ and merges with Gadget 1!) -> 2 CX
    b.h(q0).unwrap();
    b.h(q1).unwrap();
    b.cx(q1, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(0.7)).unwrap();
    b.cx(q1, q0).unwrap();
    b.h(q0).unwrap();
    b.h(q1).unwrap();

    // Gadget 4: ZZ(q0, q1, -0.5) (cancels Gadget 2 completely!) -> 2 CX
    b.cx(q1, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(-0.5)).unwrap();
    b.cx(q1, q0).unwrap();

    // Gadget 5: XYZ(q0, q1, q2, 0.4) -> 4 CX
    b.h(q0).unwrap();
    b.sdg(q1).unwrap();
    b.h(q1).unwrap();
    b.cx(q1, q0).unwrap();
    b.cx(q2, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(0.4)).unwrap();
    b.cx(q2, q0).unwrap();
    b.cx(q1, q0).unwrap();
    b.h(q1).unwrap();
    b.s(q1).unwrap();
    b.h(q0).unwrap();

    // Gadget 6: XYZ(q0, q1, q2, 0.9) (merges with Gadget 5!) -> 4 CX
    b.h(q0).unwrap();
    b.sdg(q1).unwrap();
    b.h(q1).unwrap();
    b.cx(q1, q0).unwrap();
    b.cx(q2, q0).unwrap();
    b.rz(q0, ParameterExpr::constant(0.9)).unwrap();
    b.cx(q2, q0).unwrap();
    b.cx(q1, q0).unwrap();
    b.h(q1).unwrap();
    b.s(q1).unwrap();
    b.h(q0).unwrap();

    let orig = b.finish().unwrap();
    let mut opt = orig.clone();
    let mut pass = PauliNetworkPass::new();
    let stats = pass.run_with_stats(&mut opt).unwrap();
    opt.validate().unwrap();

    let err = strict_state_diff(&orig, &opt, &make_probe(3));
    assert!(err < TOL, "Hamiltonian fixture err={err:.3e}");
    println!(
        "[P106 Hamiltonian] 2Q: {} -> {} (merged={}, err={:.3e})",
        stats.two_q_before, stats.two_q_after, stats.gadgets_merged, err
    );
    // 16 CX -> 6 CX (2 for merged XX, 0 for cancelled ZZ, 4 for merged XYZ) = -62.5%!
    assert!(
        stats.two_q_after * 10 <= stats.two_q_before * 6,
        "expected >=40% 2Q reduction, got {} -> {}",
        stats.two_q_before,
        stats.two_q_after
    );

    // 2. Commuting RZZ(θ) ... RZZ(-θ) + 2π spinor phase test.
    let mut orig2 = Circuit::new("qaoa_rzz_spinor");
    orig2.add_quantum_register("q", 3).unwrap();
    orig2
        .add_operation(Operation::custom_gate(
            "rzz",
            vec![QubitId(0), QubitId(1)],
            vec![ParameterExpr::constant(0.75)],
        ))
        .unwrap();
    orig2
        .add_operation(Operation::custom_gate(
            "rzz",
            vec![QubitId(1), QubitId(2)],
            vec![ParameterExpr::constant(1.1)],
        ))
        .unwrap();
    // +2π - 0.75 gives net 2π spinor sign (-I) on ZZ(q0, q1)!
    orig2
        .add_operation(Operation::custom_gate(
            "rzz",
            vec![QubitId(0), QubitId(1)],
            vec![ParameterExpr::constant(2.0 * PI - 0.75)],
        ))
        .unwrap();
    let mut opt2 = orig2.clone();
    let stats2 = PauliNetworkPass::new().run_with_stats(&mut opt2).unwrap();
    let err2 = strict_state_diff(&orig2, &opt2, &make_probe(3));
    assert!(err2 < TOL, "RZZ 2π spinor err={err2:.3e}");
    assert_eq!(stats2.two_q_before, 3);
    assert_eq!(stats2.two_q_after, 1);
    println!(
        "[P106 QAOA RZZ+2pi] 2Q: {} -> {} (merged={}, err={:.3e})",
        stats2.two_q_before, stats2.two_q_after, stats2.gadgets_merged, err2
    );

    // 3. Anti-commuting obstacle must prevent merging.
    let mut net = PauliNetwork {
        num_qubits: 2,
        gadgets: vec![
            PauliGadget::normalized(PauliString::single_z(0), 0.5, TOL)
                .0
                .unwrap(),
            PauliGadget::normalized(PauliString::single_x(0), 0.8, TOL)
                .0
                .unwrap(),
            PauliGadget::normalized(PauliString::single_z(0), -0.5, TOL)
                .0
                .unwrap(),
        ],
        clifford_frame: Vec::new(),
        global_phase: 0.0,
        orig_has_rzz: false,
        orig_has_rx_ry: true,
    };
    let s = net.simplify(TOL);
    assert_eq!(
        s.gadgets_merged, 0,
        "must not merge across anti-commuting X"
    );
    assert_eq!(net.gadgets.len(), 3);
}

#[test]
fn test_boundary_isolation_box_barrier_measure_symbolic() {
    let mut circuit = Circuit::new("pauli_boundaries");
    circuit.add_quantum_register("q", 2).unwrap();
    circuit.add_classical_register("c", 1).unwrap();
    let (q0, q1) = (QubitId(0), QubitId(1));

    // Pre-boundary cancellable ZZ pair.
    circuit
        .add_operation(Operation::custom_gate("cx", vec![q1, q0], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate(
            "rz",
            vec![q0],
            vec![ParameterExpr::constant(0.4)],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate("cx", vec![q1, q0], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::box_boundary(
            vec![q0, q1],
            BoxAnnotation::new("protected")
                .with_duration(DurationSpec::fixed(40.0, IrDurationUnit::Ns)),
        ))
        .unwrap();
    // Opposite rotation on the other side of BoxBoundary must NOT merge across it.
    circuit
        .add_operation(Operation::custom_gate("cx", vec![q1, q0], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate(
            "rz",
            vec![q0],
            vec![ParameterExpr::constant(-0.4)],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::custom_gate("cx", vec![q1, q0], vec![]))
        .unwrap();
    circuit
        .add_operation(Operation::barrier(vec![q0, q1]))
        .unwrap();
    // Symbolic rotation stays untouched.
    circuit
        .add_operation(Operation::custom_gate(
            "rz",
            vec![q0],
            vec![ParameterExpr::symbol("theta")],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::measure(q0, ClassicalBitId(0)))
        .unwrap();
    let slices = extract_convex_pauli_slices(&circuit, &PauliExtractConfig::default());
    // Every slice must contain strictly eligible concrete gates (never BoxBoundary/Barrier/Measure/symbol).
    for s in &slices {
        for &id in &s.op_ids {
            let op = circuit.graph.get_operation(id).unwrap();
            assert!(matches!(op, Operation::Gate { .. }));
            assert!(!op.parameters().iter().any(|p| p.as_constant().is_none()));
        }
    }

    let mut opt = circuit.clone();
    let stats = PauliNetworkPass::new().run_with_stats(&mut opt).unwrap();
    opt.validate().unwrap();
    assert_eq!(stats.slices_accepted, 0);
    assert_eq!(stats.two_q_before, 4);
    assert_eq!(stats.two_q_after, 4);
}
