//! End-to-end Track C Phase C3 verification & benchmark suite:
//! - Litinski magic-state factory catalog monotonicity, fail-closed bounds, Explicit Unknown.
//! - Joint `(d, factory, num_factories)` rotated surface-code spacetime estimator.
//! - `compress_pbc` exact `< 1e-12` equivalence & VDP schedule cycle reduction.
//! - Multi-factory contention analysis (`min_factories_for_zero_stall`).
//! - Optional `TOptConfig::max_cnot_increase_per_t_saved` guard on `QFT-4`.
//! - Full end-to-end FTQC pipeline benchmark across 5 representative circuits.

use std::f64::consts::PI;

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::simulator::{execute_circuit, execute_circuit_with_initial_state, StateVector};

use qcc_ftqc::{
    analyze_schedule_factory_contention, compress_pbc, decompose_circuit_gridsynth,
    estimate_ftqc_resources, estimate_surface_code_resources, extract_pbc, optimize_clifford_t,
    pbc_to_verification_circuit, route_pbc_vdp, synthesize_mcx, validate_lattice_surgery_schedule,
    CodeFamily, FtqcErrorBudgetSplit, FtqcOptimizationObjective, GridsynthConfig, LatticeFloorplan,
    LatticeSurgeryConfig, MagicStateFactoryPreset, McxAncillaMode, McxConfig, McxSpec, PbcOp,
    SurfaceCodeHardwareParams, TOptConfig,
};

fn add_g(c: &mut Circuit, name: &str, qubits: &[usize]) {
    c.add_operation(Operation::custom_gate(
        name,
        qubits.iter().map(|&q| QubitId(q)).collect(),
        vec![],
    ))
    .unwrap();
}

fn add_rz(c: &mut Circuit, q: usize, angle: f64) {
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(q)],
        vec![ParameterExpr::Constant(angle)],
    ))
    .unwrap();
}

fn add_cp(c: &mut Circuit, ctrl: usize, targ: usize, angle: f64) {
    add_rz(c, ctrl, angle * 0.5);
    add_rz(c, targ, angle * 0.5);
    add_g(c, "cx", &[ctrl, targ]);
    add_rz(c, targ, -angle * 0.5);
    add_g(c, "cx", &[ctrl, targ]);
}

fn add_ccx_7t(c: &mut Circuit, c0: usize, c1: usize, tgt: usize) {
    add_g(c, "h", &[tgt]);
    add_g(c, "cx", &[c1, tgt]);
    add_g(c, "tdg", &[tgt]);
    add_g(c, "cx", &[c0, tgt]);
    add_g(c, "t", &[tgt]);
    add_g(c, "cx", &[c1, tgt]);
    add_g(c, "tdg", &[tgt]);
    add_g(c, "cx", &[c0, tgt]);
    add_g(c, "t", &[c1]);
    add_g(c, "t", &[tgt]);
    add_g(c, "h", &[tgt]);
    add_g(c, "cx", &[c0, c1]);
    add_g(c, "t", &[c0]);
    add_g(c, "tdg", &[c1]);
    add_g(c, "cx", &[c0, c1]);
}

fn state_error_up_to_global_phase(a: &StateVector, b: &StateVector) -> f64 {
    let aa = a.amplitudes();
    let bb = b.amplitudes();
    let (mut ir, mut ii) = (0.0f64, 0.0f64);
    for (u, v) in aa.iter().zip(bb.iter()) {
        ir += u.re * v.re + u.im * v.im;
        ii += u.re * v.im - u.im * v.re;
    }
    let mag = (ir * ir + ii * ii).sqrt().max(1e-30);
    let (pr, pi) = (ir / mag, ii / mag);
    let mut err_sq = 0.0f64;
    for (u, v) in aa.iter().zip(bb.iter()) {
        let er = v.re - (pr * u.re - pi * u.im);
        let ei = v.im - (pr * u.im + pi * u.re);
        err_sq += er * er + ei * ei;
    }
    err_sq.sqrt()
}

fn entangled_state(n: usize, seed: u64) -> StateVector {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut next_f = || {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64 / ((1u64 << 53) as f64)) * 2.0 - 1.0
    };
    let mut zc = Circuit::new("z");
    zc.add_quantum_register("q", n).unwrap();
    let mut amps = execute_circuit(&zc).unwrap().0.amplitudes().to_vec();
    let mut norm_sq = 0.0f64;
    for a in &mut amps {
        a.re = next_f();
        a.im = next_f();
        norm_sq += a.re * a.re + a.im * a.im;
    }
    let inv = norm_sq.sqrt();
    for a in &mut amps {
        a.re /= inv;
        a.im /= inv;
    }
    StateVector::from_amplitudes(n, amps).unwrap()
}

fn verify_sv_equiv(a: &Circuit, b: &Circuit, tol: f64, label: &str) -> f64 {
    let n = a.num_qubits();
    let mut max_err = 0.0f64;
    for seed in [7u64, 99u64] {
        let psi = entangled_state(n, seed + n as u64 * 13);
        let sa = execute_circuit_with_initial_state(a, psi.clone())
            .unwrap()
            .0;
        let sb = execute_circuit_with_initial_state(b, psi).unwrap().0;
        max_err = max_err.max(state_error_up_to_global_phase(&sa, &sb));
    }
    assert!(
        max_err < tol,
        "{label}: statevector error {max_err:.3e} >= {tol:.3e}"
    );
    max_err
}

fn build_adder_4q() -> Circuit {
    let mut c = Circuit::new("adder_4q");
    c.add_quantum_register("q", 4).unwrap();
    add_g(&mut c, "cx", &[2, 1]);
    add_g(&mut c, "cx", &[2, 0]);
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[2, 3]);
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[2, 0]);
    add_g(&mut c, "cx", &[0, 1]);
    c
}

fn build_adder_6q() -> Circuit {
    let mut c = Circuit::new("adder_6q");
    c.add_quantum_register("q", 6).unwrap();
    add_g(&mut c, "cx", &[2, 1]);
    add_g(&mut c, "cx", &[2, 0]);
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[4, 3]);
    add_g(&mut c, "cx", &[4, 2]);
    add_ccx_7t(&mut c, 2, 3, 4);
    add_g(&mut c, "cx", &[4, 5]);
    add_ccx_7t(&mut c, 2, 3, 4);
    add_g(&mut c, "cx", &[4, 2]);
    add_g(&mut c, "cx", &[2, 3]);
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[2, 0]);
    add_g(&mut c, "cx", &[0, 1]);
    c
}

fn build_qft4() -> Circuit {
    let mut c = Circuit::new("qft_4");
    c.add_quantum_register("q", 4).unwrap();
    for i in 0..4 {
        add_g(&mut c, "h", &[i]);
        for j in (i + 1)..4 {
            add_cp(&mut c, j, i, PI / (1usize << (j - i)) as f64);
        }
    }
    add_g(&mut c, "swap", &[0, 3]);
    add_g(&mut c, "swap", &[1, 2]);
    c
}

#[test]
fn test_factory_catalog_monotonicity_and_explicit_unknown() {
    let presets = MagicStateFactoryPreset::all();
    assert_eq!(presets.len(), 5);

    for p in [1e-4, 5e-4, 1e-3, 2e-3] {
        let mut prev_err = f64::INFINITY;
        for preset in presets {
            let model = preset.model();
            let err = model.output_error_rate(p).unwrap();
            assert!(
                err > 0.0 && err < prev_err,
                "expected strict error decrease at p={p} for {:?}: {err:.3e} vs prev {prev_err:.3e}",
                preset
            );
            prev_err = err;
            assert!(model.footprint_physical_qubits() > 0);
            assert!(model.distillation_cycles() > 0);
            assert!(model.output_t_states_per_round() >= 1);

            // Explicit Unknown: None cycle duration stays strictly None.
            let spec_unknown = model.to_distillation_factory_spec(p, None).unwrap();
            assert!(spec_unknown.cycle_time_ns.is_none());
            assert_eq!(
                spec_unknown.footprint_qubits,
                Some(model.footprint_physical_qubits())
            );

            // Provided cycle duration scales linearly by distillation_cycles.
            let spec_known = model.to_distillation_factory_spec(p, Some(1000.0)).unwrap();
            assert_eq!(
                spec_known.cycle_time_ns,
                Some(1000.0 * model.distillation_cycles() as f64)
            );
        }
    }

    // Two-level factory hits <= 1e-15 at p = 1e-3.
    let two_lvl = MagicStateFactoryPreset::Litinski15To1TwoLevel
        .model()
        .output_error_rate(1e-3)
        .unwrap();
    assert!(
        two_lvl <= 1e-15,
        "expected two-level output error <= 1e-15 at p=1e-3, got {two_lvl:.3e}"
    );

    // Fail-closed validation on invalid p.
    let m = MagicStateFactoryPreset::Litinski15To1Compact.model();
    for bad_p in [0.0, -1e-4, 0.01, 0.05, f64::NAN, f64::INFINITY] {
        assert!(m.output_error_rate(bad_p).is_err());
        assert!(m.to_distillation_factory_spec(bad_p, Some(1000.0)).is_err());
    }
    assert!(m.to_distillation_factory_spec(1e-3, Some(0.0)).is_err());
    assert!(m.to_distillation_factory_spec(1e-3, Some(-10.0)).is_err());
}

#[test]
fn test_joint_estimator_objectives_zero_t_and_infeasible_guards() {
    let hw = SurfaceCodeHardwareParams::new(1e-3, Some(1000.0));
    let budget = FtqcErrorBudgetSplit::balanced(1e-2);

    // 1. Pure-Clifford 0-T circuit selects strictly 0 factories.
    let mut cliff = Circuit::new("pure_cliff");
    cliff.add_quantum_register("q", 4).unwrap();
    add_g(&mut cliff, "h", &[0]);
    add_g(&mut cliff, "cx", &[0, 1]);
    add_g(&mut cliff, "cz", &[1, 2]);
    let res_c = estimate_ftqc_resources(&cliff).unwrap();
    let est_c = estimate_surface_code_resources(
        &res_c,
        Some(10),
        &hw,
        &budget,
        FtqcOptimizationObjective::MinPhysicalQubits,
    )
    .unwrap();
    assert_eq!(est_c.num_factories, 0);
    assert_eq!(est_c.factory_preset, None);
    assert_eq!(est_c.factory_physical_qubits, 0);
    assert_eq!(est_c.magic_state_stall_cycles, 0);
    assert!(est_c.total_estimated_error <= budget.total_error_budget);

    // 2. MinPhysicalQubits vs MinSpacetimeVolume trade-off on a large T-count circuit.
    let mut big = res_c.clone();
    big.logical_qubits = 20;
    big.t_count = 4_000;
    big.t_depth = 1_500;
    let min_q = estimate_surface_code_resources(
        &big,
        Some(2_000),
        &hw,
        &budget,
        FtqcOptimizationObjective::MinPhysicalQubits,
    )
    .unwrap();
    let min_v = estimate_surface_code_resources(
        &big,
        Some(2_000),
        &hw,
        &budget,
        FtqcOptimizationObjective::MinSpacetimeVolume,
    )
    .unwrap();
    assert!(min_q.total_physical_qubits <= min_v.total_physical_qubits);
    assert!(min_v.spacetime_volume_qubit_cycles <= min_q.spacetime_volume_qubit_cycles);
    assert!(min_q.total_estimated_error <= budget.total_error_budget);
    assert!(min_v.total_estimated_error <= budget.total_error_budget);
    println!("\n=== Joint Estimator Objective Trade-off (20q, 4,000 T, 2,000 logical cycles, p=1e-3, P_fail=1e-2) ===");
    println!(
        "MinPhysicalQubits : d={:<2} factory={:<24} x {:<2} phys_q={:<6} stalls={:<6} total_cycles={:<6} vol={:<12} err={:.3e} runtime={:.4}s",
        min_q.code_distance,
        min_q.factory_preset.unwrap().model().name,
        min_q.num_factories,
        min_q.total_physical_qubits,
        min_q.magic_state_stall_cycles,
        min_q.total_surface_code_cycles,
        min_q.spacetime_volume_qubit_cycles,
        min_q.total_estimated_error,
        min_q.estimated_runtime_seconds.unwrap()
    );
    println!(
        "MinSpacetimeVolume: d={:<2} factory={:<24} x {:<2} phys_q={:<6} stalls={:<6} total_cycles={:<6} vol={:<12} err={:.3e} runtime={:.4}s",
        min_v.code_distance,
        min_v.factory_preset.unwrap().model().name,
        min_v.num_factories,
        min_v.total_physical_qubits,
        min_v.magic_state_stall_cycles,
        min_v.total_surface_code_cycles,
        min_v.spacetime_volume_qubit_cycles,
        min_v.total_estimated_error,
        min_v.estimated_runtime_seconds.unwrap()
    );

    // 3. Explicit Unknown runtime stays None when code_cycle_ns is None.
    let hw_no_time = SurfaceCodeHardwareParams::new(1e-3, None);
    let est_no_t = estimate_surface_code_resources(
        &big,
        Some(2_000),
        &hw_no_time,
        &budget,
        FtqcOptimizationObjective::MinPhysicalQubits,
    )
    .unwrap();
    assert!(est_no_t.estimated_runtime_seconds.is_none());

    // 4. Infeasible budget fails closed.
    let impossible = FtqcErrorBudgetSplit::balanced(1e-30);
    assert!(estimate_surface_code_resources(
        &big,
        Some(2_000),
        &hw,
        &impossible,
        FtqcOptimizationObjective::MinPhysicalQubits
    )
    .is_err());

    // 5. Invalid fraction sum fails closed.
    let bad_split = FtqcErrorBudgetSplit {
        total_error_budget: 1e-2,
        memory_fraction: 0.6,
        magic_state_fraction: 0.5,
        synthesis_fraction: 0.1,
    };
    assert!(bad_split.validate().is_err());
}

#[test]
fn test_pbc_compression_vdp_contention_and_cnot_guard() {
    // 1. compress_pbc exact equivalence and cycle reduction on shared-control Toffoli pair.
    let mut tof_sc = Circuit::new("tof_shared");
    tof_sc.add_quantum_register("q", 4).unwrap();
    add_ccx_7t(&mut tof_sc, 0, 1, 2);
    add_ccx_7t(&mut tof_sc, 0, 1, 3);

    let raw_pbc = extract_pbc(&tof_sc).unwrap();
    let comp_pbc = compress_pbc(&raw_pbc);
    let raw_rots = raw_pbc
        .ops
        .iter()
        .filter(|o| matches!(o, PbcOp::MagicRotation { .. }))
        .count();
    let comp_rots = comp_pbc
        .ops
        .iter()
        .filter(|o| matches!(o, PbcOp::MagicRotation { .. }))
        .count();
    assert_eq!(raw_rots, 14);
    assert!(comp_rots < raw_rots, "expected compression 14 -> <14");

    let c_raw = pbc_to_verification_circuit(&raw_pbc).unwrap();
    let c_comp = pbc_to_verification_circuit(&comp_pbc).unwrap();
    verify_sv_equiv(&c_raw, &c_comp, 1e-12, "compress_pbc_tof_shared");

    let fp = LatticeFloorplan::standard(4, CodeFamily::Surface).unwrap();
    let ls_cfg = LatticeSurgeryConfig::default();
    let sch_raw = route_pbc_vdp(&raw_pbc, &fp, &ls_cfg).unwrap();
    let sch_comp = route_pbc_vdp(&comp_pbc, &fp, &ls_cfg).unwrap();
    validate_lattice_surgery_schedule(&sch_raw, &fp).unwrap();
    validate_lattice_surgery_schedule(&sch_comp, &fp).unwrap();
    assert!(sch_comp.logical_cycles <= sch_raw.logical_cycles);

    // 2. Multi-factory contention analysis drops stalls to 0 at min_factories_for_zero_stall
    // (when vdp_logical_cycles >= distillation_cycles).
    let mut dummy_sch = sch_comp.clone();
    dummy_sch.t_rotations = 40;
    dummy_sch.logical_cycles = 180;
    let rep1 = analyze_schedule_factory_contention(
        &dummy_sch,
        11,
        MagicStateFactoryPreset::Litinski15To1Compact,
        1,
    )
    .unwrap();
    assert!(rep1.magic_state_stall_cycles > 0);
    let rep_opt = analyze_schedule_factory_contention(
        &dummy_sch,
        11,
        MagicStateFactoryPreset::Litinski15To1Compact,
        rep1.min_factories_for_zero_stall,
    )
    .unwrap();
    assert_eq!(rep_opt.magic_state_stall_cycles, 0);
    assert_eq!(
        rep_opt.effective_total_code_cycles,
        dummy_sch.logical_cycles
    );

    // 3. Optional CNOT guard Some(8) prevents QFT-4's 18 -> 318 CNOT explosion.
    let gs_cfg = GridsynthConfig {
        epsilon: 1e-4,
        ..GridsynthConfig::default()
    };
    let qft4 = decompose_circuit_gridsynth(&build_qft4(), &gs_cfg)
        .unwrap()
        .circuit;
    let res_before = estimate_ftqc_resources(&qft4).unwrap();
    let unguarded = optimize_clifford_t(&qft4, &TOptConfig::default()).unwrap();
    let guarded_cfg = TOptConfig {
        max_cnot_increase_per_t_saved: Some(8),
        ..TOptConfig::default()
    };
    let guarded = optimize_clifford_t(&qft4, &guarded_cfg).unwrap();
    println!(
        "\n=== QFT-4 CNOT Guard Check ===\nraw:     T={} CNOT={}\nnone:    T={} CNOT={}\nSome(8): T={} CNOT={}",
        res_before.t_count,
        res_before.cnot_count,
        unguarded.report.t_count_after,
        unguarded.report.cnot_count_after,
        guarded.report.t_count_after,
        guarded.report.cnot_count_after
    );
    assert!(
        guarded.report.cnot_count_after
            <= res_before.cnot_count + 8 * (res_before.t_count - guarded.report.t_count_after),
        "CNOT guard invariant violated"
    );
    assert!(
        guarded.report.cnot_count_after < unguarded.report.cnot_count_after,
        "expected Some(8) to block QFT-4 CNOT blowup ({} vs {})",
        guarded.report.cnot_count_after,
        unguarded.report.cnot_count_after
    );
    verify_sv_equiv(&qft4, &guarded.circuit, 1e-11, "qft4_guarded");

    // Adder 4q still optimizes cleanly under Some(8)? Note: Adder 4q saves 6 T (+29 CX = 4.83 CX/T!).
    let add4 = build_adder_4q();
    let add4_guarded = optimize_clifford_t(&add4, &guarded_cfg).unwrap();
    assert_eq!(add4_guarded.report.t_count_after, 8);
    verify_sv_equiv(&add4, &add4_guarded.circuit, 1e-11, "add4_guarded");
}

#[test]
fn test_end_to_end_ftqc_pipeline_benchmark() {
    let hw = SurfaceCodeHardwareParams::new(1e-3, Some(1000.0));
    let budget = FtqcErrorBudgetSplit::balanced(1e-2);
    let ls_cfg = LatticeSurgeryConfig::default();
    let gs_cfg = GridsynthConfig {
        epsilon: 1e-4,
        ..GridsynthConfig::default()
    };
    let mcx_cfg = McxConfig {
        expand_toffoli: true,
    };

    let mut tof_sc = Circuit::new("tof_shared");
    tof_sc.add_quantum_register("q", 4).unwrap();
    add_ccx_7t(&mut tof_sc, 0, 1, 2);
    add_ccx_7t(&mut tof_sc, 0, 1, 3);

    let add4 = build_adder_4q();
    let add6 = build_adder_6q();
    let mcx4 = synthesize_mcx(
        &McxSpec {
            num_qubits: 7,
            controls: (0..4).map(QubitId).collect(),
            target: QubitId(4),
            ancillas: vec![QubitId(5), QubitId(6)],
            mode: McxAncillaMode::VChainClean,
        },
        &mcx_cfg,
    )
    .unwrap()
    .circuit;
    let qft4 = decompose_circuit_gridsynth(&build_qft4(), &gs_cfg)
        .unwrap()
        .circuit;

    let cases: Vec<(&str, Circuit)> = vec![
        ("Toffoli pair (shared)", tof_sc),
        ("Adder 4q (MAJ/UMA)", add4),
        ("Adder 6q (MAJ/UMA)", add6),
        ("MCX(4) VChainClean", mcx4),
        ("QFT-4 (GS 1e-4)", qft4),
    ];

    println!("\n=== End-to-End FTQC Pipeline Benchmark (p=1e-3, P_fail=1e-2, cycle=1us) ===");
    println!(
        "{:<22} {:>2} {:>10} {:>11} {:>11} {:>2} {:>28} {:>7} {:>11} {:>10}",
        "Circuit",
        "Q",
        "T (r->o)",
        "PBC (r->c)",
        "VDP (r->c)",
        "d",
        "Factory x N",
        "PhysQ",
        "Vol",
        "MaxErr"
    );
    println!("{}", "-".repeat(118));

    for (name, circuit) in &cases {
        let opt_cfg = TOptConfig {
            max_cnot_increase_per_t_saved: Some(8),
            ..TOptConfig::default()
        };
        let opt = optimize_clifford_t(circuit, &opt_cfg).unwrap();
        let raw_pbc = extract_pbc(circuit).unwrap();
        let opt_pbc = extract_pbc(&opt.circuit).unwrap();
        let comp_pbc = compress_pbc(&opt_pbc);

        let raw_rots = raw_pbc
            .ops
            .iter()
            .filter(|o| matches!(o, PbcOp::MagicRotation { .. }))
            .count();
        let comp_rots = comp_pbc
            .ops
            .iter()
            .filter(|o| matches!(o, PbcOp::MagicRotation { .. }))
            .count();

        // Exact `< 1e-12` verification of PBC compression vs. source circuit.
        let v_orig = pbc_to_verification_circuit(&opt_pbc).unwrap();
        let v_comp = pbc_to_verification_circuit(&comp_pbc).unwrap();
        let max_err = verify_sv_equiv(&v_orig, &v_comp, 1e-12, name);

        let fp = LatticeFloorplan::standard(circuit.num_qubits(), CodeFamily::Surface).unwrap();
        let sch_raw = route_pbc_vdp(&raw_pbc, &fp, &ls_cfg).unwrap();
        let sch_comp = route_pbc_vdp(&comp_pbc, &fp, &ls_cfg).unwrap();
        validate_lattice_surgery_schedule(&sch_raw, &fp).unwrap();
        validate_lattice_surgery_schedule(&sch_comp, &fp).unwrap();

        let res_comp = estimate_ftqc_resources(&v_comp).unwrap();
        let est = estimate_surface_code_resources(
            &res_comp,
            Some(sch_comp.logical_cycles),
            &hw,
            &budget,
            FtqcOptimizationObjective::MinPhysicalQubits,
        )
        .unwrap();
        assert!(est.total_estimated_error <= budget.total_error_budget);

        let fac_label = match est.factory_preset {
            Some(p) => format!("{} x {}", p.model().name, est.num_factories),
            None => "none x 0".to_string(),
        };
        println!(
            "{:<22} {:>2} {:>4}->{:<4} {:>4}->{:<4} {:>4}->{:<4} {:>2} {:>28} {:>7} {:>11} {:.3e}",
            name,
            circuit.num_qubits(),
            opt.report.t_count_before,
            opt.report.t_count_after,
            raw_rots,
            comp_rots,
            sch_raw.logical_cycles,
            sch_comp.logical_cycles,
            est.code_distance,
            fac_label,
            est.total_physical_qubits,
            est.spacetime_volume_qubit_cycles,
            max_err
        );
    }
}
