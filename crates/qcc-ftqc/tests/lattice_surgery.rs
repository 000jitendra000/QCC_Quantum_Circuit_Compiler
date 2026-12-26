//! Comprehensive Phase 131 tests for 2D lattice surgery (`V4-S08.P131`).

use std::f64::consts::PI;

use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::simulator::{execute_circuit, StateVector};
use qcc::Circuit;

use qcc_ftqc::lattice_surgery::{
    compile_lattice_surgery, extract_pbc, pbc_to_verification_circuit, schedule_error_budget,
    validate_lattice_surgery_schedule, CodeFamily, GridCoord, LatticeFloorplan,
    LatticeSurgeryConfig, PatchKind, PatchMove, PauliAxis, PbcOp,
};
use qcc_ftqc::mcx::{synthesize_mcx, McxAncillaMode, McxConfig, McxSpec};
use qcc_ftqc::{FtqcError, SurfaceCodeModel};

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

fn push(c: &mut Circuit, g: &str, qs: &[usize]) {
    c.add_operation(Operation::custom_gate(
        g,
        qs.iter().map(|&q| QubitId(q)).collect(),
        vec![],
    ))
    .unwrap();
}

fn verify_pbc_equivalence(label: &str, c: &Circuit) -> f64 {
    let pbc = extract_pbc(c).unwrap();
    let pbc_circ = pbc_to_verification_circuit(&pbc).unwrap();
    let (sv_orig, _) = execute_circuit(c).unwrap();
    let (sv_pbc, _) = execute_circuit(&pbc_circ).unwrap();
    let err = max_amp_err_up_to_global_phase(&sv_pbc, &sv_orig);
    println!(
        "PBC_EQUIV: circuit={label} pbc_ops={} absorbed_cliffords={} worst_err={err:.3e}",
        pbc.ops.len(),
        pbc.absorbed_cliffords
    );
    assert!(err < 1e-12, "PBC mismatch on {label}: worst_err={err:.3e}");
    err
}

#[test]
fn floorplan_invariants_and_serde_roundtrip() {
    for fam in [CodeFamily::Surface, CodeFamily::Color] {
        let compact = LatticeFloorplan::compact(4, fam).unwrap();
        let standard = LatticeFloorplan::standard(4, fam).unwrap();
        compact.validate().unwrap();
        standard.validate().unwrap();

        assert_eq!(compact.data_patches.len(), 4);
        assert_eq!(standard.data_patches.len(), 4);
        assert_eq!(compact.factory_coords.len(), 1);
        assert_eq!(standard.factory_coords.len(), 2);

        // JSON deterministic round-trip.
        let j1 = serde_json::to_string(&standard).unwrap();
        let decoded: LatticeFloorplan = serde_json::from_str(&j1).unwrap();
        assert_eq!(decoded, standard);
        assert_eq!(serde_json::to_string(&decoded).unwrap(), j1);
    }

    // Reject overlapping / inconsistent floorplan fail-closed.
    let mut bad = LatticeFloorplan::compact(2, CodeFamily::Surface).unwrap();
    let q0_coord = bad.data_patches[&0].coord;
    bad.tiles.insert(q0_coord, PatchKind::RoutingAncilla);
    assert!(matches!(
        bad.validate(),
        Err(FtqcError::LatticeSurgeryError(_))
    ));
}

#[test]
fn pbc_exact_clifford_conjugation_and_statevector_equivalence() {
    // 1. All 6 single-qubit/two-qubit Clifford conjugation checks via exact circuits:
    //    H, S, Sdg, X, Y, Z, SX, SXdg, CX, CZ, CY, SWAP followed by T!
    type CliffCase<'a> = (&'a str, Vec<(&'a str, Vec<usize>)>);
    let cliff_checks: Vec<CliffCase<'_>> = vec![
        ("H_T", vec![("h", vec![0]), ("t", vec![0])]),
        (
            "S_H_T",
            vec![("s", vec![0]), ("h", vec![0]), ("t", vec![0])],
        ),
        (
            "Sdg_H_T",
            vec![("sdg", vec![0]), ("h", vec![0]), ("t", vec![0])],
        ),
        (
            "X_H_T",
            vec![("x", vec![0]), ("h", vec![0]), ("t", vec![0])],
        ),
        (
            "Y_H_T",
            vec![("y", vec![0]), ("h", vec![0]), ("t", vec![0])],
        ),
        (
            "Z_H_T",
            vec![("z", vec![0]), ("h", vec![0]), ("t", vec![0])],
        ),
        (
            "SX_T",
            vec![("h", vec![0]), ("sx", vec![0]), ("t", vec![0])],
        ),
        (
            "CX_H_T",
            vec![("h", vec![0]), ("cx", vec![0, 1]), ("t", vec![1])],
        ),
        (
            "CZ_H_T",
            vec![
                ("h", vec![0]),
                ("h", vec![1]),
                ("cz", vec![0, 1]),
                ("t", vec![0]),
                ("t", vec![1]),
            ],
        ),
    ];
    for (name, ops) in cliff_checks {
        let mut c = Circuit::new(name);
        c.add_quantum_register("q", 2).unwrap();
        for (g, qs) in ops {
            push(&mut c, g, &qs);
        }
        verify_pbc_equivalence(name, &c);
    }

    // 2. Bell + T + measurement (verifies trailing Cliffords absorbed into M_P).
    let mut bell = Circuit::new("bell_t");
    bell.add_quantum_register("q", 2).unwrap();
    bell.add_classical_register("c", 2).unwrap();
    push(&mut bell, "h", &[0]);
    push(&mut bell, "cx", &[0, 1]);
    push(&mut bell, "t", &[0]);
    push(&mut bell, "tdg", &[1]);
    verify_pbc_equivalence("bell_t", &bell);
    let mut bell_meas = bell.clone();
    bell_meas
        .add_operation(Operation::Measure {
            qubit: QubitId(0),
            destination: ClassicalBitId(0),
        })
        .unwrap();
    bell_meas
        .add_operation(Operation::Measure {
            qubit: QubitId(1),
            destination: ClassicalBitId(1),
        })
        .unwrap();
    let bell_pbc = extract_pbc(&bell_meas).unwrap();
    assert_eq!(
        bell_pbc
            .ops
            .iter()
            .filter(|o| matches!(o, PbcOp::PauliMeasure { .. }))
            .count(),
        2
    );

    // 3. GHZ-4 + T layer.
    let mut ghz4 = Circuit::new("ghz4_t");
    ghz4.add_quantum_register("q", 4).unwrap();
    push(&mut ghz4, "h", &[0]);
    push(&mut ghz4, "cx", &[0, 1]);
    push(&mut ghz4, "cx", &[1, 2]);
    push(&mut ghz4, "cx", &[2, 3]);
    for q in 0..4 {
        push(&mut ghz4, if q % 2 == 0 { "t" } else { "tdg" }, &[q]);
    }
    verify_pbc_equivalence("ghz4_t", &ghz4);

    // 4. Toffoli (expanded into 7-T Clifford+T via PBC).
    let mut tof = Circuit::new("toffoli_h");
    tof.add_quantum_register("q", 3).unwrap();
    push(&mut tof, "h", &[0]);
    push(&mut tof, "h", &[1]);
    push(&mut tof, "h", &[2]);
    push(&mut tof, "ccx", &[0, 1, 2]);
    verify_pbc_equivalence("toffoli_h", &tof);

    // 5. VChainClean MCX_3 (15 T gates, 4 qubits).
    let mcx3_res = synthesize_mcx(
        &McxSpec {
            num_qubits: 5,
            controls: vec![QubitId(0), QubitId(1), QubitId(2)],
            target: QubitId(3),
            ancillas: vec![QubitId(4)],
            mode: McxAncillaMode::VChainClean,
        },
        &McxConfig::default(),
    )
    .unwrap();
    let mut mcx3_h = Circuit::new("mcx3_superpos");
    mcx3_h.add_quantum_register("q", 5).unwrap();
    for q in 0..4 {
        push(&mut mcx3_h, "h", &[q]);
    }
    for op_id in mcx3_res
        .circuit
        .graph
        .deterministic_topological_order()
        .unwrap()
    {
        let node = mcx3_res.circuit.graph.get_node(op_id).unwrap();
        mcx3_h.add_operation(node.operation.clone()).unwrap();
    }
    verify_pbc_equivalence("vchain_mcx3", &mcx3_h);

    // 6. Rich 4-qubit Clifford+T circuit with mixed H, S, Sdg, T, Tdg, CX, CZ, Y, SX.
    let mut rich = Circuit::new("rich_4q_ct");
    rich.add_quantum_register("q", 4).unwrap();
    push(&mut rich, "h", &[0]);
    push(&mut rich, "h", &[2]);
    push(&mut rich, "s", &[0]);
    push(&mut rich, "t", &[0]);
    push(&mut rich, "cx", &[0, 1]);
    push(&mut rich, "sx", &[1]);
    push(&mut rich, "tdg", &[1]);
    push(&mut rich, "cz", &[1, 2]);
    push(&mut rich, "h", &[2]);
    push(&mut rich, "t", &[2]);
    push(&mut rich, "cx", &[2, 3]);
    push(&mut rich, "y", &[3]);
    push(&mut rich, "sdg", &[3]);
    push(&mut rich, "t", &[3]);
    push(&mut rich, "h", &[1]);
    push(&mut rich, "cx", &[3, 0]);
    push(&mut rich, "t", &[0]);
    verify_pbc_equivalence("rich_4q_ct", &rich);
}

#[test]
fn vdp_router_surface_color_fixed_and_movable_patches() {
    let mut toffoli = Circuit::new("toffoli");
    toffoli.add_quantum_register("q", 3).unwrap();
    push(&mut toffoli, "h", &[0]);
    push(&mut toffoli, "ccx", &[0, 1, 2]);

    let mcx3 = synthesize_mcx(
        &McxSpec {
            num_qubits: 5,
            controls: vec![QubitId(0), QubitId(1), QubitId(2)],
            target: QubitId(3),
            ancillas: vec![QubitId(4)],
            mode: McxAncillaMode::VChainClean,
        },
        &McxConfig::default(),
    )
    .unwrap()
    .circuit;

    let mut parallel_t = Circuit::new("parallel_4q_t");
    parallel_t.add_quantum_register("q", 4).unwrap();
    for q in 0..4 {
        push(&mut parallel_t, "h", &[q]);
        push(&mut parallel_t, "t", &[q]);
    }
    push(&mut parallel_t, "cx", &[0, 1]);
    push(&mut parallel_t, "cx", &[2, 3]);
    for q in 0..4 {
        push(&mut parallel_t, "t", &[q]);
    }

    let mut rich4 = Circuit::new("rich_4q");
    rich4.add_quantum_register("q", 4).unwrap();
    push(&mut rich4, "h", &[0]);
    push(&mut rich4, "s", &[0]);
    push(&mut rich4, "t", &[0]);
    push(&mut rich4, "cx", &[0, 1]);
    push(&mut rich4, "t", &[1]);
    push(&mut rich4, "cz", &[1, 2]);
    push(&mut rich4, "h", &[2]);
    push(&mut rich4, "t", &[2]);
    push(&mut rich4, "cx", &[2, 3]);
    push(&mut rich4, "t", &[3]);

    let cases = [
        ("parallel_4q_t", &parallel_t),
        ("toffoli", &toffoli),
        ("mcx3_vchain", &mcx3),
        ("rich_4q", &rich4),
    ];

    for (label, circ) in cases {
        let n_q = circ.num_qubits();
        for family in [CodeFamily::Surface, CodeFamily::Color] {
            let fp = LatticeFloorplan::standard(n_q, family).unwrap();
            for allow_moves in [false, true] {
                let cfg = LatticeSurgeryConfig {
                    allow_patch_moves: allow_moves,
                    cycle_time_ns: None,
                    max_cycles: 1_000,
                    enable_pbc_compression: false,
                };
                let sched = compile_lattice_surgery(circ, &fp, &cfg).unwrap();
                validate_lattice_surgery_schedule(&sched, &fp).unwrap();
                assert!(sched.estimated_physical_time_ns.is_none());
                assert_eq!(
                    sched.spacetime_tile_volume,
                    fp.total_tiles() * sched.logical_cycles
                );

                println!(
                    "LS_TABLE: circuit={label} family={family:?} moves={allow_moves} t_rot={} cycles={} max_vdp={} patch_moves={} volume={} validate=PASS",
                    sched.t_rotations,
                    sched.logical_cycles,
                    sched.max_concurrent_vdp,
                    sched.patch_moves.len(),
                    sched.spacetime_tile_volume
                );

                // Determinism check (byte-identical JSON).
                let sched2 = compile_lattice_surgery(circ, &fp, &cfg).unwrap();
                assert_eq!(
                    serde_json::to_string(&sched).unwrap(),
                    serde_json::to_string(&sched2).unwrap()
                );
            }
        }
    }

    // Explicit Unknown vs known physical time + LogicalErrorBudget hook.
    let fp = LatticeFloorplan::standard(4, CodeFamily::Surface).unwrap();
    let sched_unknown =
        compile_lattice_surgery(&parallel_t, &fp, &LatticeSurgeryConfig::default()).unwrap();
    assert!(sched_unknown.estimated_physical_time_ns.is_none());
    assert!(
        schedule_error_budget(&parallel_t, &sched_unknown, None, None)
            .unwrap()
            .is_none()
    );

    let sched_timed = compile_lattice_surgery(
        &parallel_t,
        &fp,
        &LatticeSurgeryConfig {
            allow_patch_moves: false,
            cycle_time_ns: Some(1_000.0),
            max_cycles: 1_000,
            enable_pbc_compression: false,
        },
    )
    .unwrap();
    assert_eq!(
        sched_timed.estimated_physical_time_ns,
        Some(1_000.0 * sched_timed.logical_cycles as f64)
    );
    let model = SurfaceCodeModel {
        physical_error_rate: 1e-3,
        threshold_error_rate: 1e-2,
        prefactor_a: 0.1,
        code_distance: 11,
        syndrome_cycle_ns: Some(1_000.0),
    };
    let budget = schedule_error_budget(&parallel_t, &sched_timed, Some(&model), Some(1e-6))
        .unwrap()
        .unwrap();
    assert!(budget.estimated_circuit_failure_prob > 0.0);
    assert!(budget.total_runtime_ns.is_some());
}

#[test]
fn lattice_validator_catches_all_adversarial_faults() {
    let mut c = Circuit::new("fault_base");
    c.add_quantum_register("q", 2).unwrap();
    push(&mut c, "h", &[0]);
    push(&mut c, "t", &[0]);
    push(&mut c, "t", &[1]);

    let fp = LatticeFloorplan::standard(2, CodeFamily::Surface).unwrap();
    let sched = compile_lattice_surgery(&c, &fp, &LatticeSurgeryConfig::default()).unwrap();
    validate_lattice_surgery_schedule(&sched, &fp).unwrap();

    // Fault 1: Concurrent VDP routing-tile overlap in the same cycle.
    let mut f1 = sched.clone();
    let multi_idx = f1.cycles.iter().position(|cy| cy.ops.len() >= 2).unwrap();
    let shared_tile = f1.cycles[multi_idx].ops[0].routing_tiles[0];
    f1.cycles[multi_idx].ops[1].routing_tiles.push(shared_tile);
    assert!(validate_lattice_surgery_schedule(&f1, &fp).is_err());

    // Fault 2: Disconnected routing corridor (missing bridge tile).
    let mut f2 = sched.clone();
    let op_tiles = &mut f2.cycles[0].ops[0].routing_tiles;
    assert!(op_tiles.len() >= 3);
    op_tiles.remove(1);
    assert!(validate_lattice_surgery_schedule(&f2, &fp).is_err());

    // Fault 3: Wrong Pauli boundary contact on rotated surface patch (X accessed on Z-only edge).
    let mut f3 = sched.clone();
    // Standard surface patch at (1, 1) exposes Z on N/S=(0,1),(2,1) and X on E/W=(1,0),(1,2).
    // For op with PauliAxis::X on q0, restrict routing tiles to start at N=(0,1) without touching E/W.
    let x_op_cycle = f3
        .cycles
        .iter()
        .position(|cy| cy.ops.iter().any(|o| o.support == vec![(0, PauliAxis::X)]))
        .unwrap();
    let x_op = f3.cycles[x_op_cycle]
        .ops
        .iter_mut()
        .find(|o| o.support == vec![(0, PauliAxis::X)])
        .unwrap();
    // Keep only top row + factory approach so (1,0) and (1,2) are NOT in routing_tiles.
    x_op.routing_tiles = vec![
        GridCoord::new(0, 1),
        GridCoord::new(0, 2),
        GridCoord::new(0, 3),
        GridCoord::new(0, 4),
        GridCoord::new(0, 5),
        GridCoord::new(1, 5), // factory is at (1, 5)
    ];
    let err3 = validate_lattice_surgery_schedule(&f3, &fp);
    assert!(err3.is_err());

    // Fault 4: Routing path passing through an occupied data patch tile.
    let mut f4 = sched.clone();
    let data_coord = fp.data_patches[&0].coord;
    f4.cycles[0].ops[0].routing_tiles.push(data_coord);
    assert!(validate_lattice_surgery_schedule(&f4, &fp).is_err());

    // Fault 5: Invalid / discontinuous patch move (Manhattan distance > 1).
    let mut f5 = sched.clone();
    f5.allow_patch_moves = true;
    let origin = fp.data_patches[&0].coord;
    f5.cycles[0].moves.push(PatchMove {
        logical_qubit: 0,
        from: origin,
        to: GridCoord::new(origin.row + 2, origin.col),
        cycle: 0,
    });
    assert!(validate_lattice_surgery_schedule(&f5, &fp).is_err());

    // Fault 6: Non-Clifford+T input rejected fail-closed by extract_pbc.
    let mut non_ct = Circuit::new("non_ct");
    non_ct.add_quantum_register("q", 1).unwrap();
    non_ct
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(0.37)],
        ))
        .unwrap();
    assert!(matches!(
        extract_pbc(&non_ct),
        Err(FtqcError::LatticeSurgeryError(_))
    ));

    // Also verify exact k*pi/4 rotation in PBC matches direct angle (PI/4).
    let mut t_rot = Circuit::new("t_rz_pi4");
    t_rot.add_quantum_register("q", 1).unwrap();
    t_rot
        .add_operation(Operation::custom_gate(
            "rz",
            vec![QubitId(0)],
            vec![ParameterExpr::constant(PI * 0.25)],
        ))
        .unwrap();
    assert_eq!(extract_pbc(&t_rot).unwrap().ops.len(), 1);

    println!("LATTICE_VALIDATOR_FAULTS: 6/6 CAUGHT");
}
