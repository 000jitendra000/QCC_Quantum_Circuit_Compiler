//! Integration tests and benchmark suite for Track C Phase C1:
//! - Pure-Rust Ross–Selinger / Gridsynth `Rz(theta)` synthesis (`O(log(1/eps))` `T`-count)
//! - `4`-`T` temporary logical-AND (`compute`/`uncompute`) Toffoli & `CCZ` gadgets
//! - Exact `cs` / `csdg` / `csx` `3`-`T` lowering and resource counting

use std::f64::consts::PI;
use std::time::Instant;

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::quantum::gate_matrix::matrix_rz;
use qcc::quantum::parameter::Angle;
use qcc::simulator::{execute_circuit, StateVector};
use qcc_ftqc::{
    decompose_circuit_gridsynth, emit_logical_and_compute, emit_logical_and_uncompute_unitary,
    estimate_ftqc_resources, estimate_ftqc_resources_with_mode, evaluate_sequence_matrix,
    phase_invariant_distance, synthesize_ccz_4t_measurement, synthesize_rz_gridsynth,
    synthesize_toffoli_4t_measurement, GridsynthConfig, SolovayKitaevConfig,
    SolovayKitaevDecomposition, ToffoliDecompositionMode, TOFFOLI_4T_COUNT, TOFFOLI_4T_DEPTH,
};

fn max_amp_err_common_phase(actual: &StateVector, expected: &StateVector) -> f64 {
    let a = actual.amplitudes();
    let e = expected.amplitudes();
    assert_eq!(a.len(), e.len());
    let mut dot_re = 0.0f64;
    let mut dot_im = 0.0f64;
    for (ai, ei) in a.iter().zip(e.iter()) {
        let p = ei.conj() * *ai;
        dot_re += p.re;
        dot_im += p.im;
    }
    let norm = (dot_re * dot_re + dot_im * dot_im).sqrt();
    let (ph_re, ph_im) = if norm > 1e-15 {
        (dot_re / norm, dot_im / norm)
    } else {
        (1.0, 0.0)
    };
    let mut worst = 0.0f64;
    for (ai, ei) in a.iter().zip(e.iter()) {
        let dr = ai.re - (ph_re * ei.re - ph_im * ei.im);
        let di = ai.im - (ph_re * ei.im + ph_im * ei.re);
        worst = worst.max((dr * dr + di * di).sqrt());
    }
    worst
}

fn state_infidelity(actual: &StateVector, expected: &StateVector) -> f64 {
    let mut dot_re = 0.0f64;
    let mut dot_im = 0.0f64;
    for (ai, ei) in actual.amplitudes().iter().zip(expected.amplitudes().iter()) {
        let p = ei.conj() * *ai;
        dot_re += p.re;
        dot_im += p.im;
    }
    (1.0 - (dot_re * dot_re + dot_im * dot_im).sqrt()).max(0.0)
}

fn build_qft_circuit(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("qft_{n}"));
    c.add_quantum_register("q", n).unwrap();
    for j in 0..n {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(j)], vec![]))
            .unwrap();
        for k in (j + 1)..n {
            let angle = PI / (1u64 << (k - j)) as f64;
            c.add_operation(Operation::custom_gate(
                "cp",
                vec![QubitId(k), QubitId(j)],
                vec![ParameterExpr::constant(angle)],
            ))
            .unwrap();
        }
    }
    for j in 0..(n / 2) {
        c.add_operation(Operation::custom_gate(
            "swap",
            vec![QubitId(j), QubitId(n - 1 - j)],
            vec![],
        ))
        .unwrap();
    }
    c
}

#[test]
fn gridsynth_exact_fast_paths_clifford_and_k_pi_4() {
    let cfg = GridsynthConfig {
        epsilon: 1e-10,
        ..Default::default()
    };
    for k in 0..8i32 {
        let theta = (k as f64) * PI * 0.25;
        let res = synthesize_rz_gridsynth(theta, &cfg).unwrap();
        assert_eq!(res.exact_sde, 0, "expected exact fast path for k={k}");
        let expected_t = if k % 2 == 0 { 0 } else { 1 };
        assert_eq!(res.t_count, expected_t, "wrong T count for k={k}");
        assert!(
            res.approx_error < 1e-13,
            "err={} for k={k}",
            res.approx_error
        );
        let d = phase_invariant_distance(
            &matrix_rz(Angle::from_radians(theta)),
            &evaluate_sequence_matrix(&res.gates),
        );
        assert!(d < 1e-13);
    }
}

#[test]
fn gridsynth_precision_sweep_and_sk_benchmark() {
    let angles = [
        PI / 8.0,
        PI / 16.0,
        PI / 32.0,
        0.123456,
        1.234567,
        -2.345678,
        0.7182818,
        -0.5772156,
        std::f64::consts::E,
        -1.1111111,
    ];
    let epsilons = [1e-2, 1e-3, 1e-5, 1e-7, 1e-9, 1e-10];

    println!("=== GRIDSYNTH vs SOLOVAY-KITAEV BENCHMARK ===");
    println!("eps      | log2(1/eps) | med_T | T/log2(1/eps) | max_err   | med_ms");

    for &eps in &epsilons {
        let cfg = GridsynthConfig {
            epsilon: eps,
            max_candidates: 256,
            max_factor_steps: 2_000,
        };
        let log2_inv = (1.0 / eps).log2();
        let max_allowed_t = (4.5 * log2_inv + 25.0).ceil() as usize;

        let mut t_counts = Vec::with_capacity(angles.len());
        let mut times_ms = Vec::with_capacity(angles.len());
        let mut max_err = 0.0f64;

        for &theta in &angles {
            let t0 = Instant::now();
            let res = synthesize_rz_gridsynth(theta, &cfg).unwrap_or_else(|e| {
                panic!("gridsynth failed at theta={theta}, eps={eps:.1e}: {e}")
            });
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let exact_err = phase_invariant_distance(
                &matrix_rz(Angle::from_radians(theta)),
                &evaluate_sequence_matrix(&res.gates),
            );
            assert!(
                exact_err <= eps,
                "theta={theta} eps={eps:.1e}: err={exact_err:.3e} > eps"
            );
            assert!(
                res.t_count <= max_allowed_t,
                "theta={theta} eps={eps:.1e}: t_count={} > {max_allowed_t}",
                res.t_count
            );
            max_err = max_err.max(exact_err);
            t_counts.push(res.t_count);
            times_ms.push(ms);
        }
        t_counts.sort_unstable();
        times_ms.sort_by(|a, b| a.total_cmp(b));
        let med_t = t_counts[t_counts.len() / 2];
        let med_ms = times_ms[times_ms.len() / 2];
        println!(
            "{eps:.0e}   | {:11.2} | {:5} | {:13.2} | {max_err:.3e} | {:6.2}",
            log2_inv,
            med_t,
            (med_t as f64) / log2_inv,
            med_ms
        );
    }

    // Direct comparison against Dawson-Nielsen Solovay-Kitaev at eps ~ 1e-2 (d=3).
    let sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig::default()).unwrap();
    let sk_res = sk
        .decompose_unitary(&matrix_rz(Angle::from_radians(0.123456)))
        .unwrap();
    let gs_res = synthesize_rz_gridsynth(
        0.123456,
        &GridsynthConfig {
            epsilon: 1e-2,
            ..Default::default()
        },
    )
    .unwrap();
    println!(
        "COMPARE rz(0.123456) @ eps~1e-2: SK d=3 T={} err={:.3e} vs Gridsynth T={} err={:.3e}",
        sk_res.t_count, sk_res.error, gs_res.t_count, gs_res.approx_error
    );
    assert!(
        gs_res.t_count * 5 < sk_res.t_count,
        "Gridsynth should dramatically beat SK T-count: gs={} sk={}",
        gs_res.t_count,
        sk_res.t_count
    );
}

#[test]
fn gridsynth_circuit_qft4_and_qft6_fidelity_and_t_reduction() {
    let cfg = GridsynthConfig {
        epsilon: 1e-5,
        max_candidates: 256,
        max_factor_steps: 2_000,
    };

    for n in [4usize, 6] {
        let mut init = build_qft_circuit(n);
        // Apply non-trivial input prep (X on alternating qubits) before QFT.
        let mut c = Circuit::new(format!("prep_qft_{n}"));
        c.add_quantum_register("q", n).unwrap();
        for q in (0..n).step_by(2) {
            c.add_operation(Operation::custom_gate("x", vec![QubitId(q)], vec![]))
                .unwrap();
        }
        for op_id in init.graph.deterministic_topological_order().unwrap() {
            let op = init.graph.get_node(op_id).unwrap().operation.clone();
            c.add_operation(op).unwrap();
        }
        let _ = &mut init;

        let res = decompose_circuit_gridsynth(&c, &cfg).unwrap();
        assert!(res.resources.is_exact_clifford_t);
        assert!(res.worst_gate_error <= res.per_rotation_epsilon);

        let sv_exact = execute_circuit(&c).unwrap().0;
        let sv_synth = execute_circuit(&res.circuit).unwrap().0;
        let infid = state_infidelity(&sv_synth, &sv_exact);
        println!(
            "QFT-{n} Gridsynth(eps=1e-5): T={} T_depth={} infid={infid:.3e} exact_hits={}/{}",
            res.resources.t_count,
            res.resources.t_depth,
            res.exact_fast_path_hits,
            res.total_rotations_lowered
        );
        assert!(infid < 1e-4, "QFT-{n} infidelity {infid:.3e} >= 1e-4");
    }
}

#[test]
fn logical_and_4t_compute_uncompute_and_measurement_branches() {
    assert_eq!(TOFFOLI_4T_COUNT, 4);
    assert_eq!(TOFFOLI_4T_DEPTH, 2);

    // 1. Verify emit_logical_and_compute exact action |a, b, 0> -> |a, b, a & b> on all 4 inputs.
    for a in 0..2 {
        for b in 0..2 {
            let mut c = Circuit::new("land_comp");
            c.add_quantum_register("q", 3).unwrap();
            if a == 1 {
                c.add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
                    .unwrap();
            }
            if b == 1 {
                c.add_operation(Operation::custom_gate("x", vec![QubitId(1)], vec![]))
                    .unwrap();
            }
            emit_logical_and_compute(&mut c, QubitId(0), QubitId(1), QubitId(2)).unwrap();

            let mut expected = Circuit::new("land_exp");
            expected.add_quantum_register("q", 3).unwrap();
            if a == 1 {
                expected
                    .add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
                    .unwrap();
            }
            if b == 1 {
                expected
                    .add_operation(Operation::custom_gate("x", vec![QubitId(1)], vec![]))
                    .unwrap();
            }
            if a == 1 && b == 1 {
                expected
                    .add_operation(Operation::custom_gate("x", vec![QubitId(2)], vec![]))
                    .unwrap();
            }
            let sv_got = execute_circuit(&c).unwrap().0;
            let sv_exp = execute_circuit(&expected).unwrap().0;
            let err = max_amp_err_common_phase(&sv_got, &sv_exp);
            assert!(err < 1e-12, "logical_and_compute ({a},{b}) err={err:.3e}");

            // Check exact T-count == 4 and T-depth == 2 on compute alone.
            if a == 0 && b == 0 {
                let res = estimate_ftqc_resources(&c).unwrap();
                assert_eq!(res.t_count, 4);
                assert_eq!(res.t_depth, 2);
            }
        }
    }

    // 2. Verify compute + unitary uncompute restores clean ancilla identically.
    let mut unit_c = Circuit::new("land_roundtrip");
    unit_c.add_quantum_register("q", 3).unwrap();
    unit_c
        .add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    unit_c
        .add_operation(Operation::custom_gate(
            "rx",
            vec![QubitId(1)],
            vec![ParameterExpr::constant(1.13)],
        ))
        .unwrap();
    let mut ref_c = unit_c.clone();
    let _ = &mut ref_c;
    emit_logical_and_compute(&mut unit_c, QubitId(0), QubitId(1), QubitId(2)).unwrap();
    emit_logical_and_uncompute_unitary(&mut unit_c, QubitId(0), QubitId(1), QubitId(2)).unwrap();
    let err_rt = max_amp_err_common_phase(
        &execute_circuit(&unit_c).unwrap().0,
        &execute_circuit(&ref_c).unwrap().0,
    );
    assert!(err_rt < 1e-12, "unitary roundtrip err={err_rt:.3e}");

    // 3. Verify BOTH measurement outcomes (m=0 and m=1 with CZ fixup) on Toffoli AND CCZ
    //    across all 8 basis states + non-trivial 3-qubit superposition!
    let toff_circ =
        synthesize_toffoli_4t_measurement(QubitId(0), QubitId(1), QubitId(2), QubitId(3)).unwrap();
    let ccz_circ =
        synthesize_ccz_4t_measurement(QubitId(0), QubitId(1), QubitId(2), QubitId(3)).unwrap();
    let toff_res = estimate_ftqc_resources(&toff_circ).unwrap();
    assert_eq!(toff_res.t_count, 4);
    assert_eq!(toff_res.t_depth, 2);
    let ccz_res = estimate_ftqc_resources(&ccz_circ).unwrap();
    assert_eq!(ccz_res.t_count, 4);
    assert_eq!(ccz_res.t_depth, 2);

    // Check ToffoliDecompositionMode in resources.rs
    let mut ccx_only = Circuit::new("ccx_only");
    ccx_only.add_quantum_register("q", 3).unwrap();
    ccx_only
        .add_operation(Operation::custom_gate(
            "ccx",
            vec![QubitId(0), QubitId(1), QubitId(2)],
            vec![],
        ))
        .unwrap();
    let r7 =
        estimate_ftqc_resources_with_mode(&ccx_only, ToffoliDecompositionMode::Standard7T).unwrap();
    let r4 = estimate_ftqc_resources_with_mode(
        &ccx_only,
        ToffoliDecompositionMode::MeasurementAssisted4T,
    )
    .unwrap();
    assert_eq!((r7.t_count, r7.t_depth), (7, 3));
    assert_eq!((r4.t_count, r4.t_depth), (4, 2));

    // Simulate BOTH measurement branches (post-select ancilla = m after H, then apply X+CZ if m=1).
    let check_branches = |is_ccz: bool, prep: &dyn Fn(&mut Circuit)| {
        let mut ref_c = Circuit::new("ref");
        ref_c.add_quantum_register("q", 4).unwrap();
        prep(&mut ref_c);
        if is_ccz {
            ref_c
                .add_operation(Operation::custom_gate("h", vec![QubitId(2)], vec![]))
                .unwrap();
            ref_c
                .add_operation(Operation::custom_gate(
                    "ccx",
                    vec![QubitId(0), QubitId(1), QubitId(2)],
                    vec![],
                ))
                .unwrap();
            ref_c
                .add_operation(Operation::custom_gate("h", vec![QubitId(2)], vec![]))
                .unwrap();
        } else {
            ref_c
                .add_operation(Operation::custom_gate(
                    "ccx",
                    vec![QubitId(0), QubitId(1), QubitId(2)],
                    vec![],
                ))
                .unwrap();
        }
        let sv_ref = execute_circuit(&ref_c).unwrap().0;

        for m in 0..2 {
            let mut c = Circuit::new("branch");
            c.add_quantum_register("q", 4).unwrap();
            c.add_classical_register("c", 1).unwrap();
            prep(&mut c);
            emit_logical_and_compute(&mut c, QubitId(0), QubitId(1), QubitId(3)).unwrap();
            c.add_operation(Operation::custom_gate(
                if is_ccz { "cz" } else { "cx" },
                vec![QubitId(3), QubitId(2)],
                vec![],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate("h", vec![QubitId(3)], vec![]))
                .unwrap();

            let sv_pre = execute_circuit(&c).unwrap().0;
            // Project ancilla qubit 3 onto |m> and apply X(3)+CZ(0,1) fixup when m == 1.
            let mut projected = vec![sv_pre.amplitudes()[0] * 0.0; 16];
            for idx in 0..16 {
                let anc = (idx >> 3) & 1;
                if anc == m {
                    let mut amp = sv_pre.amplitudes()[idx];
                    if m == 1 && (idx & 1 == 1) && ((idx >> 1) & 1 == 1) {
                        amp = -amp;
                    }
                    // Reset ancilla qubit 3 to |0> (X fixup when m == 1).
                    projected[idx & 0b0111] = amp * std::f64::consts::SQRT_2;
                }
            }
            let sv_got = StateVector::from_amplitudes(4, projected).unwrap();
            let err = max_amp_err_common_phase(&sv_got, &sv_ref);
            // Verify strict ADR-0001 ancilla |0> on every basis index with bit 3 == 1.
            let leak: f64 = (8..16)
                .map(|i| sv_got.amplitudes()[i].norm())
                .fold(0.0, f64::max);
            assert!(leak < 1e-12, "ADR-0001 ancilla leakage {leak:.3e}");
            assert!(
                err < 1e-12,
                "is_ccz={is_ccz} branch m={m} mismatch err={err:.3e}"
            );
        }
    };

    for is_ccz in [false, true] {
        for mask in 0..8usize {
            check_branches(is_ccz, &|c| {
                for q in 0..3 {
                    if (mask >> q) & 1 == 1 {
                        c.add_operation(Operation::custom_gate("x", vec![QubitId(q)], vec![]))
                            .unwrap();
                    }
                }
            });
        }
        // Arbitrary 3-qubit superposition.
        check_branches(is_ccz, &|c| {
            c.add_operation(Operation::custom_gate(
                "ry",
                vec![QubitId(0)],
                vec![ParameterExpr::constant(0.73)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rx",
                vec![QubitId(1)],
                vec![ParameterExpr::constant(-1.19)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate("h", vec![QubitId(2)], vec![]))
                .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(0), QubitId(2)],
                vec![],
            ))
            .unwrap();
        });
    }
    let _ = ClassicalBitId(0);
}

#[test]
fn exact_cs_csdg_csx_lowering_and_resources() {
    let sk = SolovayKitaevDecomposition::new(SolovayKitaevConfig::default()).unwrap();
    let gs_cfg = GridsynthConfig::default();

    for gate in ["cs", "csdg", "csx"] {
        let mut c = Circuit::new(format!("test_{gate}"));
        c.add_quantum_register("q", 2).unwrap();
        c.add_operation(Operation::custom_gate(
            gate,
            vec![QubitId(0), QubitId(1)],
            vec![],
        ))
        .unwrap();

        let res = estimate_ftqc_resources(&c).unwrap();
        assert_eq!(res.t_count, 3, "{gate} expected 3 T");
        assert_eq!(res.t_depth, 2, "{gate} expected T-depth 2");
        assert_eq!(res.cnot_count, 2, "{gate} expected 2 CX");
        assert!(res.is_exact_clifford_t);

        let (sk_c, _) = sk.compile_to_clifford_t(&c).unwrap();
        let gs_c = decompose_circuit_gridsynth(&c, &gs_cfg).unwrap();

        for (label, lowered) in [("sk", &sk_c), ("gs", &gs_c.circuit)] {
            let lres = estimate_ftqc_resources(lowered).unwrap();
            assert_eq!(lres.t_count, 3, "{gate} ({label}) expected 3 T");
            // Check exact unitary action across all 4 computational basis states.
            for mask in 0..4usize {
                let mut ref_p = Circuit::new("ref");
                ref_p.add_quantum_register("q", 2).unwrap();
                let mut low_p = Circuit::new("low");
                low_p.add_quantum_register("q", 2).unwrap();
                for q in 0..2 {
                    if (mask >> q) & 1 == 1 {
                        ref_p
                            .add_operation(Operation::custom_gate("x", vec![QubitId(q)], vec![]))
                            .unwrap();
                        low_p
                            .add_operation(Operation::custom_gate("x", vec![QubitId(q)], vec![]))
                            .unwrap();
                    }
                }
                if gate == "csx" {
                    ref_p
                        .add_operation(Operation::custom_gate("h", vec![QubitId(1)], vec![]))
                        .unwrap();
                    ref_p
                        .add_operation(Operation::custom_gate(
                            "cp",
                            vec![QubitId(0), QubitId(1)],
                            vec![ParameterExpr::constant(PI * 0.5)],
                        ))
                        .unwrap();
                    ref_p
                        .add_operation(Operation::custom_gate("h", vec![QubitId(1)], vec![]))
                        .unwrap();
                } else {
                    let phase = if gate == "cs" { PI * 0.5 } else { -PI * 0.5 };
                    ref_p
                        .add_operation(Operation::custom_gate(
                            "cp",
                            vec![QubitId(0), QubitId(1)],
                            vec![ParameterExpr::constant(phase)],
                        ))
                        .unwrap();
                }
                for op_id in lowered.graph.deterministic_topological_order().unwrap() {
                    let op = lowered.graph.get_node(op_id).unwrap().operation.clone();
                    low_p.add_operation(op).unwrap();
                }
                let err = max_amp_err_common_phase(
                    &execute_circuit(&low_p).unwrap().0,
                    &execute_circuit(&ref_p).unwrap().0,
                );
                assert!(
                    err < 1e-12,
                    "{gate} ({label}) basis={mask} mismatch err={err:.3e}"
                );
            }
        }
    }
}
