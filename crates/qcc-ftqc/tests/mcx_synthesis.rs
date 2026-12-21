//! Exhaustive Phase 130 verification tests for `MCX` synthesis (`V4-S08.P130`).

use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;
use qcc::optimizer::compute_circuit_depth;
use qcc::simulator::{execute_circuit, execute_circuit_with_initial_state, StateVector};
use qcc::Circuit;

use qcc_ftqc::mcx::{synthesize_mcx, validate_mcx_spec, McxAncillaMode, McxConfig, McxSpec};
use qcc_ftqc::FtqcError;

/// Computes `max_i |actual[i] - expected[i]|` up to a single common global phase across the state.
fn max_amp_err_up_to_global_phase(actual: &StateVector, expected: &StateVector) -> f64 {
    let mut dot_re = 0.0f64;
    let mut dot_im = 0.0f64;
    for (&e, &a) in expected.amplitudes().iter().zip(actual.amplitudes().iter()) {
        let p = e.conj() * a;
        dot_re += p.re;
        dot_im += p.im;
    }
    let norm = (dot_re * dot_re + dot_im * dot_im).sqrt();
    if norm < 1e-15 {
        return 1.0;
    }
    let ph_re = dot_re / norm;
    let ph_im = dot_im / norm;
    let mut worst = 0.0f64;
    for (&e, &a) in expected.amplitudes().iter().zip(actual.amplitudes().iter()) {
        let diff_re = a.re - (ph_re * e.re - ph_im * e.im);
        let diff_im = a.im - (ph_re * e.im + ph_im * e.re);
        let d = (diff_re * diff_re + diff_im * diff_im).sqrt();
        if d > worst {
            worst = d;
        }
    }
    worst
}

/// Checks full computational-basis equivalence (`MCX` action + clean/dirty ancilla restoration)
/// AND non-trivial superposition check (catching any unwanted relative phases!).
fn verify_mcx_exhaustive(
    n_ctrl: usize,
    mode: McxAncillaMode,
    expand_toffoli: bool,
) -> (f64, usize, usize, usize) {
    let n_anc = mode.required_ancillas(n_ctrl);
    let total_qubits = n_ctrl + 1 + n_anc;
    let controls: Vec<QubitId> = (0..n_ctrl).map(QubitId).collect();
    let target = QubitId(n_ctrl);
    let ancillas: Vec<QubitId> = (0..n_anc).map(|i| QubitId(n_ctrl + 1 + i)).collect();

    let spec = McxSpec {
        num_qubits: total_qubits,
        controls: controls.clone(),
        target,
        ancillas: ancillas.clone(),
        mode,
    };
    let res = synthesize_mcx(&spec, &McxConfig { expand_toffoli }).unwrap();
    if mode != McxAncillaMode::NoAncilla || n_ctrl <= 2 {
        assert!(
            res.resources.is_exact_clifford_t,
            "mode={mode:?} n={n_ctrl} not exact Clifford+T: {:?}",
            res.resources.non_clifford_t_angles
        );
        assert!(res.resources.non_clifford_t_angles.is_empty());
    }

    let dim = 1usize << total_qubits;
    let ctrl_mask = if n_ctrl == 0 {
        0
    } else {
        (1usize << n_ctrl) - 1
    };
    let anc_mask = ((1usize << n_anc) - 1) << (n_ctrl + 1);
    let tgt_bit = 1usize << n_ctrl;

    // 1. Exhaustive computational basis check (clean ancillas initialized strictly to |0>,
    //    dirty ancillas swept across ALL 2^{n_anc} bitstrings!).
    let mut worst_err = 0.0f64;
    let mut max_anc_leak = 0.0f64;
    let one = StateVector::from_basis_state(1, 0).unwrap().amplitudes()[0];
    let zero = StateVector::from_basis_state(1, 1).unwrap().amplitudes()[0];

    for basis_in in 0..dim {
        if mode.uses_clean_ancillas() && (basis_in & anc_mask) != 0 {
            continue;
        }
        let init = StateVector::from_basis_state(total_qubits, basis_in).unwrap();
        let (actual, _) = execute_circuit_with_initial_state(&res.circuit, init).unwrap();

        let should_flip = (basis_in & ctrl_mask) == ctrl_mask;
        let expected_idx = if should_flip {
            basis_in ^ tgt_bit
        } else {
            basis_in
        };
        let expected = StateVector::from_basis_state(total_qubits, expected_idx).unwrap();
        let err = max_amp_err_up_to_global_phase(&actual, &expected);
        if err > worst_err {
            worst_err = err;
        }
        // Check explicit ancilla restoration (`ADR-0001` for clean, unchanged for dirty).
        let in_anc_bits = basis_in & anc_mask;
        for (idx, amp) in actual.amplitudes().iter().enumerate() {
            if (idx & anc_mask) != in_anc_bits {
                let p = amp.norm();
                if p > max_anc_leak {
                    max_anc_leak = p;
                }
            }
        }
    }
    assert!(
        max_anc_leak < 1e-12,
        "ancilla leak {max_anc_leak:.3e} for mode={mode:?} n={n_ctrl}"
    );

    // 2. Superposition relative-phase check (uniform superposition over all controls, target,
    //    and any dirty ancillas; clean ancillas fixed to |0>).
    let mut sup_amps = vec![zero; dim];
    let active_states = if mode.uses_clean_ancillas() {
        1usize << (n_ctrl + 1)
    } else {
        dim
    };
    let scale = 1.0 / (active_states as f64).sqrt();
    let mut exp_amps = vec![zero; dim];
    for (idx, amp) in sup_amps.iter_mut().enumerate().take(active_states) {
        *amp = one * scale;
        let out_idx = if (idx & ctrl_mask) == ctrl_mask {
            idx ^ tgt_bit
        } else {
            idx
        };
        exp_amps[out_idx] = one * scale;
    }
    let sup_init = StateVector::from_amplitudes(total_qubits, sup_amps).unwrap();
    let sup_exp = StateVector::from_amplitudes(total_qubits, exp_amps).unwrap();
    let (sup_act, _) = execute_circuit_with_initial_state(&res.circuit, sup_init).unwrap();
    let sup_err = max_amp_err_up_to_global_phase(&sup_act, &sup_exp);
    worst_err = worst_err.max(sup_err);

    assert!(
        worst_err < 1e-12,
        "MCX mismatch for mode={mode:?} n={n_ctrl} expand={expand_toffoli}: worst_err={worst_err:.3e}"
    );

    (
        worst_err,
        res.resources.t_count,
        res.resources.t_depth,
        res.resources.cnot_count,
    )
}

#[test]
fn mcx_base_cases_0_1_2_and_expanded_toffoli() {
    let modes = [
        McxAncillaMode::NoAncilla,
        McxAncillaMode::VChainClean,
        McxAncillaMode::OneClean,
        McxAncillaMode::TwoClean,
        McxAncillaMode::OneDirty,
        McxAncillaMode::TwoDirty,
    ];
    for mode in modes {
        for n in 0..=2 {
            let (err, _, _, _) = verify_mcx_exhaustive(n, mode, false);
            assert!(err < 1e-12);
        }
    }
    // Verify expanded 7-T Clifford+T Toffoli matches exact CCX < 1e-12.
    let (err, t_cnt, _, _) = verify_mcx_exhaustive(2, McxAncillaMode::NoAncilla, true);
    assert!(err < 1e-12);
    assert_eq!(t_cnt, 7);
}

#[test]
fn vchain_clean_equivalence_and_adr0001_restoration() {
    for n in 3..=5 {
        let (err, t_cnt, t_depth, cx) =
            verify_mcx_exhaustive(n, McxAncillaMode::VChainClean, false);
        assert_eq!(t_cnt, 8 * n - 9);
        println!(
            "VERIFY_VCHAIN: n={n} anc={} worst_err={err:.3e} t_count={t_cnt} t_depth={t_depth} cx={cx}",
            n - 2
        );
    }
    // Also verify expanded-Toffoli VChain emits strictly elementary `{h, t, tdg, cx}`.
    let (err_exp, t_exp, _, _) = verify_mcx_exhaustive(3, McxAncillaMode::VChainClean, true);
    assert!(err_exp < 1e-12);
    assert_eq!(t_exp, 15);
}

#[test]
fn kg24_clean_and_dirty_equivalence_and_phase_freedom() {
    let modes = [
        McxAncillaMode::OneClean,
        McxAncillaMode::TwoClean,
        McxAncillaMode::OneDirty,
        McxAncillaMode::TwoDirty,
    ];
    for mode in modes {
        for n in 3..=6 {
            let (err, t_cnt, t_depth, cx) = verify_mcx_exhaustive(n, mode, false);
            println!(
                "VERIFY_KG24: mode={mode:?} n={n} anc={} worst_err={err:.3e} t_count={t_cnt} t_depth={t_depth} cx={cx}",
                mode.required_ancillas(n)
            );
        }
    }
}

#[test]
fn no_ancilla_mcx_equivalence_and_determinism() {
    for n in 3..=6 {
        let (err, t_cnt, t_depth, cx) = verify_mcx_exhaustive(n, McxAncillaMode::NoAncilla, false);
        println!(
            "VERIFY_NOANC: n={n} anc=0 worst_err={err:.3e} t_count={t_cnt} t_depth={t_depth} cx={cx}"
        );
    }

    // Determinism across repeated runs.
    let spec = McxSpec {
        num_qubits: 6,
        controls: (0..5).map(QubitId).collect(),
        target: QubitId(5),
        ancillas: vec![],
        mode: McxAncillaMode::NoAncilla,
    };
    let r1 = synthesize_mcx(&spec, &McxConfig::default()).unwrap();
    let r2 = synthesize_mcx(&spec, &McxConfig::default()).unwrap();
    assert_eq!(r1.resources, r2.resources);
    assert_eq!(r1.circuit.num_operations(), r2.circuit.num_operations());
}

#[test]
fn mcx_scaling_table_and_linear_t_count() {
    let modes = [
        McxAncillaMode::VChainClean,
        McxAncillaMode::OneClean,
        McxAncillaMode::TwoClean,
        McxAncillaMode::OneDirty,
        McxAncillaMode::TwoDirty,
        McxAncillaMode::NoAncilla,
    ];
    let ns = [3, 4, 5, 6, 8, 12, 16, 20];

    for mode in modes {
        for &n in &ns {
            if mode == McxAncillaMode::NoAncilla && n > 12 {
                continue;
            }
            let n_anc = mode.required_ancillas(n);
            let spec = McxSpec {
                num_qubits: n + 1 + n_anc,
                controls: (0..n).map(QubitId).collect(),
                target: QubitId(n),
                ancillas: (0..n_anc).map(|i| QubitId(n + 1 + i)).collect(),
                mode,
            };
            let res = synthesize_mcx(&spec, &McxConfig::default()).unwrap();
            let depth = compute_circuit_depth(&res.circuit);
            println!(
                "MCX_TABLE: mode={mode:?} n={n} anc={n_anc} t={} t_depth={} cx={} depth={} exact={}",
                res.resources.t_count,
                res.resources.t_depth,
                res.resources.cnot_count,
                depth,
                res.resources.is_exact_clifford_t
            );
            if mode != McxAncillaMode::NoAncilla {
                assert!(res.resources.is_exact_clifford_t);
                assert!(res.resources.non_clifford_t_angles.is_empty());
                // Verify strict linear upper bound (`<= 40 * n`) for all 5 ancilla modes.
                assert!(
                    res.resources.t_count <= 40 * n,
                    "super-linear T-count {} for mode={mode:?} n={n}",
                    res.resources.t_count
                );
            }
        }
    }
}

#[test]
fn mcx_fail_closed_and_dropped_uncomputation_fault_injection() {
    // 1. Duplicate control qubit.
    assert!(matches!(
        validate_mcx_spec(&McxSpec {
            num_qubits: 5,
            controls: vec![QubitId(0), QubitId(0), QubitId(1)],
            target: QubitId(2),
            ancillas: vec![QubitId(3)],
            mode: McxAncillaMode::OneClean,
        }),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 2. Control == target.
    assert!(matches!(
        validate_mcx_spec(&McxSpec {
            num_qubits: 5,
            controls: vec![QubitId(0), QubitId(2), QubitId(1)],
            target: QubitId(2),
            ancillas: vec![QubitId(3)],
            mode: McxAncillaMode::OneClean,
        }),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 3. Ancilla overlapping control.
    assert!(matches!(
        validate_mcx_spec(&McxSpec {
            num_qubits: 5,
            controls: vec![QubitId(0), QubitId(1), QubitId(2)],
            target: QubitId(3),
            ancillas: vec![QubitId(1)],
            mode: McxAncillaMode::OneClean,
        }),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 4. Insufficient ancillas for VChainClean (n=5 requires 3).
    assert!(matches!(
        validate_mcx_spec(&McxSpec {
            num_qubits: 8,
            controls: (0..5).map(QubitId).collect(),
            target: QubitId(5),
            ancillas: vec![QubitId(6), QubitId(7)],
            mode: McxAncillaMode::VChainClean,
        }),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 5. Out-of-bounds wire.
    assert!(matches!(
        validate_mcx_spec(&McxSpec {
            num_qubits: 4,
            controls: vec![QubitId(0), QubitId(1), QubitId(2)],
            target: QubitId(3),
            ancillas: vec![QubitId(4)],
            mode: McxAncillaMode::OneClean,
        }),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 6. NoAncilla cap > 12 fails closed.
    assert!(matches!(
        synthesize_mcx(
            &McxSpec {
                num_qubits: 14,
                controls: (0..13).map(QubitId).collect(),
                target: QubitId(13),
                ancillas: vec![],
                mode: McxAncillaMode::NoAncilla,
            },
            &McxConfig::default(),
        ),
        Err(FtqcError::InvalidMcxSpec(_))
    ));

    // 7. Fault injection: dropped uncomputation on VChainClean(n=3) MUST leak ancilla!
    let mut broken = Circuit::new("broken_mcx_no_uncompute");
    broken.add_quantum_register("q", 5).unwrap();
    broken
        .add_operation(Operation::custom_gate("x", vec![QubitId(0)], vec![]))
        .unwrap();
    broken
        .add_operation(Operation::custom_gate("x", vec![QubitId(1)], vec![]))
        .unwrap();
    broken
        .add_operation(Operation::custom_gate("x", vec![QubitId(2)], vec![]))
        .unwrap();
    broken
        .add_operation(Operation::custom_gate(
            "ccx",
            vec![QubitId(0), QubitId(1), QubitId(4)],
            vec![],
        ))
        .unwrap();
    broken
        .add_operation(Operation::custom_gate(
            "ccx",
            vec![QubitId(4), QubitId(2), QubitId(3)],
            vec![],
        ))
        .unwrap();
    // Uncomputation intentionally dropped: ancilla q4 remains |1> instead of |0>!
    let (sv, _) = execute_circuit(&broken).unwrap();
    let anc_bit = 1usize << 4;
    let leaked_prob: f64 = sv
        .amplitudes()
        .iter()
        .enumerate()
        .filter(|(idx, _)| (idx & anc_bit) != 0)
        .map(|(_, a)| a.norm_sqr())
        .sum();
    assert!(
        leaked_prob > 0.99,
        "expected dropped uncomputation to leak ancilla population, got {leaked_prob}"
    );
    println!("FAULT_INJECTION_DROPPED_UNCOMPUTE: leaked_prob={leaked_prob:.6} (CAUGHT)");
}
