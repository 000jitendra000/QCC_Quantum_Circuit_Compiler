//! Targeted Phase 129 tests for pure-Rust `SolovayKitaevDecomposition` (`V4-S08.P129`).

use std::f64::consts::PI;
use std::time::Instant;

use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::quantum::gate_matrix::{
    matrix_h, matrix_rx, matrix_ry, matrix_rz, matrix_s, matrix_sdg, matrix_sx, matrix_t,
    matrix_tdg, matrix_u3, matrix_x, matrix_y, matrix_z, Matrix2x2,
};
use qcc::quantum::parameter::Angle;
use qcc::simulator::execute_circuit;
use qcc::Circuit;

use qcc_ftqc::solovay_kitaev::{
    count_t_gates, evaluate_sequence_matrix, generate_clifford_group_24, generate_single_t_coset,
    group_commutator_decompose, peephole_simplify, phase_invariant_distance, spectral_norm_2x2,
    try_exact_rx, try_exact_ry, try_exact_rz, CliffordTGate, SolovayKitaevConfig,
    SolovayKitaevDecomposition, Su2Quat,
};
use qcc_ftqc::FtqcError;

fn state_fidelity(a: &qcc::simulator::StateVector, b: &qcc::simulator::StateVector) -> f64 {
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for (&x, &y) in a.amplitudes().iter().zip(b.amplitudes().iter()) {
        let p = x.conj() * y;
        re += p.re;
        im += p.im;
    }
    (re * re + im * im).sqrt()
}

fn is_valid_hst_alphabet(gates: &[CliffordTGate]) -> bool {
    gates.iter().all(|g| {
        matches!(
            g,
            CliffordTGate::H
                | CliffordTGate::S
                | CliffordTGate::Sdg
                | CliffordTGate::T
                | CliffordTGate::Tdg
        )
    })
}

#[test]
fn solovay_kitaev_clifford_group_and_net_determinism() {
    let c1 = generate_clifford_group_24();
    let c2 = generate_clifford_group_24();
    assert_eq!(c1.len(), 24);
    assert_eq!(c1, c2);

    // Zero pairwise duplicates modulo global phase.
    for i in 0..c1.len() {
        for j in (i + 1)..c1.len() {
            assert!(
                c1[i].quat.phase_invariant_dist(c1[j].quat) > 1e-6,
                "duplicate cliffords at {i} and {j}"
            );
        }
        assert_eq!(c1[i].t_count, 0);
        assert!(is_valid_hst_alphabet(&c1[i].gates));
    }

    let st = generate_single_t_coset(&c1);
    assert_eq!(st.len(), 72);
    for entry in &st {
        assert_eq!(entry.t_count, 1);
        assert!(is_valid_hst_alphabet(&entry.gates));
    }

    // Build small deterministic nets twice and assert byte-identical sequences.
    let sk_a = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 8,
        max_base_entries: 1_024,
        ..Default::default()
    })
    .unwrap();
    let sk_b = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 8,
        max_base_entries: 1_024,
        ..Default::default()
    })
    .unwrap();
    assert_eq!(sk_a.net().len(), sk_b.net().len());
    for (ea, eb) in sk_a.net().entries().iter().zip(sk_b.net().entries().iter()) {
        assert_eq!(ea.gates, eb.gates);
    }
    println!(
        "NET_STATS: cliffords={} single_t={} total_net={}",
        sk_a.net().cliffords().len(),
        sk_a.net().single_t_coset().len(),
        sk_a.net().len()
    );
}

#[test]
fn group_commutator_accuracy_and_contraction() {
    let axes = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [
            1.0 / 3.0f64.sqrt(),
            1.0 / 3.0f64.sqrt(),
            1.0 / 3.0f64.sqrt(),
        ],
        [0.6, -0.8, 0.0],
        [
            -0.267_261_241_912_424_4,
            0.534_522_483_824_848_8,
            -0.801_783_725_737_273_2,
        ],
    ];
    let angles = [1e-6, 1e-4, 1e-2, 0.1, 0.37, 0.9, PI * 0.5];

    let id = Matrix2x2::identity();
    let mut max_residual = 0.0f64;

    // Identity and near-zero angles return exact (I, I) with zero NaN.
    for &tiny in &[0.0, 1e-16] {
        let m = matrix_rz(Angle::from_radians(tiny));
        let (v, w) = group_commutator_decompose(&m).unwrap();
        assert_eq!(v, id);
        assert_eq!(w, id);
    }

    for &axis in &axes {
        for &theta in &angles {
            let delta = Su2Quat::from_axis_angle(axis, theta).to_matrix();
            let (v, w) = group_commutator_decompose(&delta).unwrap();

            assert!(v.unitarity_residual() < 1e-13);
            assert!(w.unitarity_residual() < 1e-13);

            let recon = v.matmul(&w).matmul(&v.adjoint()).matmul(&w.adjoint());
            let residual = spectral_norm_2x2(&delta.sub(&recon));
            max_residual = max_residual.max(residual);
            assert!(
                residual < 1e-12,
                "GC residual {residual:.3e} >= 1e-12 for axis={axis:?}, theta={theta}"
            );

            // Balanced contraction: ||V - I||_2, ||W - I||_2 = O(sqrt(||delta - I||_2)).
            let d_norm = spectral_norm_2x2(&delta.sub(&id));
            let v_norm = spectral_norm_2x2(&v.sub(&id));
            let w_norm = spectral_norm_2x2(&w.sub(&id));
            let bound = 1.15 * d_norm.sqrt();
            assert!(
                v_norm <= bound && w_norm <= bound,
                "norms too large: d={d_norm:.3e}, v={v_norm:.3e}, w={w_norm:.3e}, bound={bound:.3e}"
            );
        }
    }
    println!("GROUP_COMMUTATOR_MAX_RESIDUAL: {max_residual:.3e}");
}

#[test]
fn exact_fast_path_cliffords_and_k_pi_4_rotations() {
    let sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 6,
        max_base_entries: 512,
        ..Default::default()
    })
    .unwrap();

    // All 24 Cliffords: exact fast path, 0 T, error < 1e-12.
    let mut max_c_err = 0.0f64;
    for entry in sk.net().cliffords() {
        let m = evaluate_sequence_matrix(&entry.gates);
        let res = sk.decompose_unitary(&m).unwrap();
        assert!(res.exact_fast_path);
        assert_eq!(res.t_count, 0);
        assert_eq!(res.recursion_depth_used, 0);
        assert!(res.error < 1e-12);
        assert!(is_valid_hst_alphabet(&res.gates));
        max_c_err = max_c_err.max(res.error);
    }

    // Named gates including -I, X, Y, Z, SX, SX†, T, T†.
    let named = [
        ("id", Matrix2x2::identity(), 0),
        (
            "neg_id",
            Matrix2x2::identity().scale(matrix_z().get(1, 1)),
            0,
        ),
        ("h", matrix_h(), 0),
        ("s", matrix_s(), 0),
        ("sdg", matrix_sdg(), 0),
        ("x", matrix_x(), 0),
        ("y", matrix_y(), 0),
        ("z", matrix_z(), 0),
        ("sx", matrix_sx(), 0),
        ("sxdg", matrix_sx().adjoint(), 0),
        ("t", matrix_t(), 1),
        ("tdg", matrix_tdg(), 1),
    ];
    for (name, mat, expected_t) in named {
        let res = sk.decompose_unitary(&mat).unwrap();
        assert!(res.exact_fast_path, "{name} missed exact fast path");
        assert_eq!(res.t_count, expected_t, "{name} wrong T-count");
        assert!(res.error < 1e-12, "{name} error {}", res.error);
    }

    // Exact k*pi/4 rotations across RZ, RX, RY.
    let mut max_k_err = 0.0f64;
    for k in 0..8 {
        let theta = (k as f64) * PI * 0.25;
        let expected_t = usize::from(k % 2 == 1);

        let rzs = try_exact_rz(theta, 1e-12).unwrap();
        let rxs = try_exact_rx(theta, 1e-12).unwrap();
        let rys = try_exact_ry(theta, 1e-12).unwrap();

        for (label, seq, target) in [
            ("rz", rzs, matrix_rz(Angle::from_radians(theta))),
            ("rx", rxs, matrix_rx(Angle::from_radians(theta))),
            ("ry", rys, matrix_ry(Angle::from_radians(theta))),
        ] {
            let err = phase_invariant_distance(&target, &evaluate_sequence_matrix(&seq));
            max_k_err = max_k_err.max(err);
            assert!(err < 1e-14, "{label}({k}*pi/4) error {err:.3e}");
            assert_eq!(count_t_gates(&seq), expected_t);

            let res = sk.decompose_unitary(&target).unwrap();
            assert!(res.exact_fast_path, "{label}({k}*pi/4) triggered recursion");
            assert_eq!(res.t_count, expected_t);
            assert!(res.error < 1e-12);
        }
    }

    println!(
        "EXACT_FAST_PATH: cliffords=24/24 max_c_err={max_c_err:.3e} k_pi_4=24/24 max_k_err={max_k_err:.3e}"
    );
}

#[test]
fn sk_convergence_and_peephole_simplification() {
    let t_build = Instant::now();
    let sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 12,
        max_base_entries: 8_192,
        recursion_depth: 3,
        epsilon: None,
        exact_tolerance: 1e-12,
        max_gates: 200_000,
    })
    .unwrap();
    let build_ms = t_build.elapsed().as_secs_f64() * 1000.0;
    println!(
        "SK_NET_BUILD: entries={} time_ms={build_ms:.2}",
        sk.net().len()
    );

    let targets = [
        ("rz(0.12345)", matrix_rz(Angle::from_radians(0.12345))),
        ("ry(1.23456)", matrix_ry(Angle::from_radians(1.23456))),
        ("rx(1.1)", matrix_rx(Angle::from_radians(1.1))),
        (
            "u3(0.7,1.1,2.3)",
            matrix_u3(
                Angle::from_radians(0.7),
                Angle::from_radians(1.1),
                Angle::from_radians(2.3),
            ),
        ),
    ];

    for (label, mat) in targets {
        let mut prev_err = f64::INFINITY;
        for d in 0..=3 {
            let t0 = Instant::now();
            let res = sk.decompose_unitary_at_depth(&mat, d).unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(!res.exact_fast_path);
            assert!(is_valid_hst_alphabet(&res.gates));
            assert!(
                res.error <= prev_err + 1e-12,
                "{label} did not converge at d={d}: {:.3e} > {:.3e}",
                res.error,
                prev_err
            );
            // Determinism check on d <= 2
            if d <= 2 {
                let res2 = sk.decompose_unitary_at_depth(&mat, d).unwrap();
                assert_eq!(res.gates, res2.gates);
            }
            println!(
                "SK_CONV: target={label} d={d} error={:.3e} gates={} t_count={} ms={ms:.2}",
                res.error,
                res.gates.len(),
                res.t_count
            );
            prev_err = res.error;
        }
        assert!(
            prev_err < 1e-2,
            "{label} final d=3 error {prev_err:.3e} unexpectedly large"
        );
    }

    // Peephole simplification strictly reduces count while preserving unitary < 1e-13.
    let raw = vec![
        CliffordTGate::H,
        CliffordTGate::H,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::S,
        CliffordTGate::Sdg,
        CliffordTGate::T,
        CliffordTGate::T,
        CliffordTGate::H,
        CliffordTGate::S,
        CliffordTGate::T,
        CliffordTGate::Tdg,
        CliffordTGate::H,
    ];
    let simp = peephole_simplify(&raw);
    assert!(simp.len() < raw.len());
    let err = phase_invariant_distance(
        &evaluate_sequence_matrix(&raw),
        &evaluate_sequence_matrix(&simp),
    );
    assert!(err < 1e-13, "peephole drift {err:.3e}");
}

#[test]
fn compile_to_clifford_t_end_to_end_and_qft4() {
    let sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 12,
        max_base_entries: 8_192,
        recursion_depth: 3,
        epsilon: None,
        exact_tolerance: 1e-12,
        max_gates: 200_000,
    })
    .unwrap();

    // 1. Multi-qubit circuit with arbitrary rotations + exact Clifford + CX.
    let mut c = Circuit::new("mixed_3q");
    c.add_quantum_register("q", 3).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(0)],
        vec![ParameterExpr::constant(0.3)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "ry",
        vec![QubitId(1)],
        vec![ParameterExpr::constant(0.7)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rx",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(1.1)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();

    let (compiled, report) = sk.compile_to_clifford_t(&c).unwrap();
    assert!(report.resources.is_exact_clifford_t);
    assert!(report.resources.non_clifford_t_angles.is_empty());
    assert_eq!(report.total_rotations_lowered, 3);
    assert_eq!(report.recursive_syntheses, 3);

    let orig_sv = execute_circuit(&c).unwrap().0;
    let comp_sv = execute_circuit(&compiled).unwrap().0;
    let fid = state_fidelity(&orig_sv, &comp_sv);
    println!(
        "E2E_MIXED_3Q: exact={} fidelity={fid:.8} worst_gate_err={:.3e} bound={:.3e} t_count={} t_depth={}",
        report.resources.is_exact_clifford_t,
        report.worst_gate_error,
        report.accumulated_error_bound,
        report.resources.t_count,
        report.resources.t_depth
    );
    assert!(fid > 0.999, "statevector fidelity too low: {fid}");

    // 2. QFT-4 (including cp(pi/8) non-Clifford+T angles) -> is_exact_clifford_t == true.
    //    Also build an independent simulator reference circuit (`cp` lowered via `rz`/`cx`).
    let mut qft4 = Circuit::new("qft4");
    qft4.add_quantum_register("q", 4).unwrap();
    let mut qft4_ref = Circuit::new("qft4_ref");
    qft4_ref.add_quantum_register("q", 4).unwrap();
    for j in 0..4 {
        qft4.add_operation(Operation::custom_gate("h", vec![QubitId(j)], vec![]))
            .unwrap();
        qft4_ref
            .add_operation(Operation::custom_gate("h", vec![QubitId(j)], vec![]))
            .unwrap();
        for k in (j + 1)..4 {
            let angle = PI / (1u32 << (k - j)) as f64;
            qft4.add_operation(Operation::custom_gate(
                "cp",
                vec![QubitId(k), QubitId(j)],
                vec![ParameterExpr::constant(angle)],
            ))
            .unwrap();
            let half = 0.5 * angle;
            qft4_ref
                .add_operation(Operation::custom_gate(
                    "rz",
                    vec![QubitId(k)],
                    vec![ParameterExpr::constant(half)],
                ))
                .unwrap();
            qft4_ref
                .add_operation(Operation::custom_gate(
                    "rz",
                    vec![QubitId(j)],
                    vec![ParameterExpr::constant(half)],
                ))
                .unwrap();
            qft4_ref
                .add_operation(Operation::custom_gate(
                    "cx",
                    vec![QubitId(k), QubitId(j)],
                    vec![],
                ))
                .unwrap();
            qft4_ref
                .add_operation(Operation::custom_gate(
                    "rz",
                    vec![QubitId(j)],
                    vec![ParameterExpr::constant(-half)],
                ))
                .unwrap();
            qft4_ref
                .add_operation(Operation::custom_gate(
                    "cx",
                    vec![QubitId(k), QubitId(j)],
                    vec![],
                ))
                .unwrap();
        }
    }
    let (qft_ct, qft_rep) = sk.compile_to_clifford_t(&qft4).unwrap();
    assert!(qft_rep.resources.is_exact_clifford_t);
    assert!(qft_rep.resources.non_clifford_t_angles.is_empty());
    let qft_orig_sv = execute_circuit(&qft4_ref).unwrap().0;
    let qft_comp_sv = execute_circuit(&qft_ct).unwrap().0;
    let qft_fid = state_fidelity(&qft_orig_sv, &qft_comp_sv);
    println!(
        "E2E_QFT4: exact={} fidelity={qft_fid:.8} worst_gate_err={:.3e} exact_hits={} rec_hits={} t_count={} t_depth={}",
        qft_rep.resources.is_exact_clifford_t,
        qft_rep.worst_gate_error,
        qft_rep.exact_fast_path_hits,
        qft_rep.recursive_syntheses,
        qft_rep.resources.t_count,
        qft_rep.resources.t_depth
    );
    assert!(qft_fid > 0.999, "QFT-4 fidelity too low: {qft_fid}");

    // Determinism across repeated compilations.
    let (qft_ct2, qft_rep2) = sk.compile_to_clifford_t(&qft4).unwrap();
    assert_eq!(qft_rep, qft_rep2);
    assert_eq!(qft_ct.num_operations(), qft_ct2.num_operations());
}

#[test]
fn fail_closed_guards_for_invalid_inputs() {
    // Invalid configs
    assert!(matches!(
        SolovayKitaevDecomposition::new(SolovayKitaevConfig {
            base_depth: 99,
            ..Default::default()
        }),
        Err(FtqcError::InvalidSolovayKitaevConfig(_))
    ));
    assert!(matches!(
        SolovayKitaevDecomposition::new(SolovayKitaevConfig {
            max_base_entries: 10,
            ..Default::default()
        }),
        Err(FtqcError::InvalidSolovayKitaevConfig(_))
    ));
    assert!(matches!(
        SolovayKitaevDecomposition::new(SolovayKitaevConfig {
            recursion_depth: 20,
            ..Default::default()
        }),
        Err(FtqcError::InvalidSolovayKitaevConfig(_))
    ));
    assert!(matches!(
        SolovayKitaevDecomposition::new(SolovayKitaevConfig {
            epsilon: Some(-1e-3),
            ..Default::default()
        }),
        Err(FtqcError::InvalidSolovayKitaevConfig(_))
    ));
    assert!(matches!(
        SolovayKitaevDecomposition::new(SolovayKitaevConfig {
            max_gates: 0,
            ..Default::default()
        }),
        Err(FtqcError::InvalidSolovayKitaevConfig(_))
    ));

    // Unachievable epsilon fails closed with ApproximationNotConverged.
    let strict_sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig {
        base_depth: 6,
        max_base_entries: 256,
        recursion_depth: 0,
        epsilon: Some(1e-10),
        exact_tolerance: 1e-12,
        max_gates: 10_000,
    })
    .unwrap();
    assert!(matches!(
        strict_sk.decompose_unitary(&matrix_rz(Angle::from_radians(0.12345))),
        Err(FtqcError::ApproximationNotConverged { .. })
    ));

    // Non-unitary and NaN matrices rejected.
    let zero_mat = Matrix2x2::identity().scale(matrix_z().get(0, 1));
    assert!(matches!(
        strict_sk.decompose_unitary(&zero_mat),
        Err(FtqcError::NonUnitaryMatrix { .. })
    ));
    let nan_mat = Matrix2x2::identity().scale(matrix_z().get(0, 0) * f64::NAN);
    assert!(matches!(
        strict_sk.decompose_unitary(&nan_mat),
        Err(FtqcError::NonUnitaryMatrix { .. })
    ));

    // Symbolic parameter in circuit fails closed.
    let mut sym = Circuit::new("sym");
    sym.add_quantum_register("q", 1).unwrap();
    sym.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(0)],
        vec![ParameterExpr::symbol("theta")],
    ))
    .unwrap();
    assert!(matches!(
        strict_sk.compile_to_clifford_t(&sym),
        Err(FtqcError::SymbolicParameter { .. })
    ));
}
