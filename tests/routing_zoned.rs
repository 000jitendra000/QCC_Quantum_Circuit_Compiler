//! Phase 120 (`V4-S06.P120`) tests for `ReconfigurableMapper`, `AtomShuttlingPlanner`,
//! `LayeredShuttlingPlanner`, automatic AOD conflict splitting, and adversarial AOD
//! non-crossing fault injections (`ADR-0013`).

use std::collections::BTreeMap;

use qcc::gate_signature::ParameterDomain;
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::{Circuit, ParameterExpr};
use qcc::routing::{
    split_into_non_crossing_batches, validate_aod_batch, validate_shuttling_plan, AodMoveBatch,
    AodViolation, AtomMove, AtomShuttlingPlanner, GreedyZonedMapper, LayeredShuttlingPlanner,
    ReconfigurableMapper, ShuttlingPlan, ShuttlingStageKind, ZonedRoutingError,
};
use qcc::target::{
    zoned_neutral_atom_target, AodConstraints, OperationConnectivity, PhysicalQubitId,
    SiteCoordinate, Target, TargetBuilder, TargetOperationBuilder, ZoneId,
};

struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
}

fn make_ghz(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("ghz_{n}"));
    c.add_quantum_register("q", n).unwrap();
    c.add_classical_register("c", n).unwrap();
    c.add_operation(Operation::custom_gate("sx", vec![QubitId(0)], vec![]))
        .unwrap();
    for i in 0..n - 1 {
        c.add_operation(Operation::custom_gate(
            "cz",
            vec![QubitId(i), QubitId(i + 1)],
            vec![],
        ))
        .unwrap();
    }
    for i in 0..n {
        c.add_operation(Operation::measure(QubitId(i), ClassicalBitId(i)))
            .unwrap();
    }
    c
}

fn make_qft(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("qft_{n}"));
    c.add_quantum_register("q", n).unwrap();
    c.add_classical_register("c", n).unwrap();
    for i in 0..n {
        c.add_operation(Operation::custom_gate("sx", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..n {
            c.add_operation(Operation::custom_gate(
                "cz",
                vec![QubitId(j), QubitId(i)],
                vec![],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(i)],
                vec![ParameterExpr::constant(0.25)],
            ))
            .unwrap();
        }
    }
    for i in 0..n {
        c.add_operation(Operation::measure(QubitId(i), ClassicalBitId(i)))
            .unwrap();
    }
    c
}

fn make_qaoa(n: usize, layers: usize) -> Circuit {
    let mut c = Circuit::new(format!("qaoa_{n}_{layers}"));
    c.add_quantum_register("q", n).unwrap();
    c.add_classical_register("c", n).unwrap();
    for _ in 0..layers {
        for q in 0..n {
            let next = (q + 1) % n;
            c.add_operation(Operation::custom_gate(
                "cz",
                vec![QubitId(q), QubitId(next)],
                vec![],
            ))
            .unwrap();
        }
        for q in 0..n {
            c.add_operation(Operation::custom_gate("sx", vec![QubitId(q)], vec![]))
                .unwrap();
        }
    }
    for q in 0..n {
        c.add_operation(Operation::measure(QubitId(q), ClassicalBitId(q)))
            .unwrap();
    }
    c
}

fn make_random_layered(n: usize, layers: usize, seed: u64) -> Circuit {
    let mut rng = Rng(seed);
    let mut c = Circuit::new(format!("rand_{n}_{layers}_{seed}"));
    c.add_quantum_register("q", n).unwrap();
    for _ in 0..layers {
        let mut perm: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = rng.range(i + 1);
            perm.swap(i, j);
        }
        for pair in perm.chunks_exact(2) {
            c.add_operation(Operation::custom_gate(
                "cz",
                vec![QubitId(pair[0]), QubitId(pair[1])],
                vec![],
            ))
            .unwrap();
        }
    }
    c
}

fn mv(
    atom: usize,
    from_site: u32,
    to_site: u32,
    start: (f64, f64),
    end: (f64, f64),
    from_zone: u32,
    to_zone: u32,
) -> AtomMove {
    AtomMove {
        atom: QubitId(atom),
        from_site: PhysicalQubitId::new(from_site),
        to_site: PhysicalQubitId::new(to_site),
        start: SiteCoordinate::new(start.0, start.1),
        end: SiteCoordinate::new(end.0, end.1),
        from_zone: ZoneId::new(from_zone),
        to_zone: ZoneId::new(to_zone),
    }
}

#[test]
fn test_reference_planner_ghz_qft_qaoa_random_and_explicit_unknown_duration() {
    let target = zoned_neutral_atom_target(8, 6, 4).unwrap();
    let ent_sites = target.zoned_architecture().unwrap().entangling_sites();
    let mapper = GreedyZonedMapper;
    let planner = LayeredShuttlingPlanner::new();

    let workloads = [
        ("ghz_6", make_ghz(6)),
        ("qft_6", make_qft(6)),
        ("qaoa_6", make_qaoa(6, 2)),
        ("rand_8", make_random_layered(8, 5, 2026)),
    ];

    for (label, circuit) in workloads {
        // Check trait ReconfigurableMapper directly.
        let stage_map = mapper.map_to_zones(&circuit, &target).unwrap();
        assert!(!stage_map.is_empty());

        // Check trait AtomShuttlingPlanner directly & determinism.
        let plan1 = planner.plan_shuttling(&circuit, &target).unwrap();
        let plan2 = planner.plan_shuttling(&circuit, &target).unwrap();
        assert_eq!(plan1, plan2, "{label} must be deterministic");

        // Independent validation passes with zero violations.
        validate_shuttling_plan(&plan1, &target).unwrap();

        // Explicit Unknown Principle: uncalibrated target keeps durations strictly None.
        assert_eq!(plan1.total_duration_ns, None);
        for st in &plan1.stages {
            for b in &st.batches {
                assert_eq!(b.duration_ns, None);
            }
            if st.kind == ShuttlingStageKind::Entangling {
                for &(_, _, s0, s1) in &st.entangling_pairs {
                    assert!(ent_sites.contains(&s0));
                    assert!(ent_sites.contains(&s1));
                    assert_ne!(s0, s1);
                }
            }
        }

        // Deterministic serialization check: two independent runs produce byte-identical JSON.
        let json = serde_json::to_string(&plan1).unwrap();
        let json_repeat = serde_json::to_string(&plan2).unwrap();
        assert_eq!(json, json_repeat);

        // JSON serde round-trip preserves exact structure (and f64 distance within 1e-12).
        let rt: ShuttlingPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(plan1.target_name, rt.target_name);
        assert_eq!(plan1.initial_placement, rt.initial_placement);
        assert_eq!(plan1.final_placement, rt.final_placement);
        assert_eq!(plan1.stages, rt.stages);
        assert_eq!(plan1.total_moves, rt.total_moves);
        assert_eq!(plan1.total_batches, rt.total_batches);
        assert_eq!(plan1.total_duration_ns, rt.total_duration_ns);
        assert_eq!(plan1.max_parallel_moves, rt.max_parallel_moves);
        assert!((plan1.total_distance_um - rt.total_distance_um).abs() < 1e-12);

        eprintln!(
            "[P120 Plan] {label:7}: stages={:2} batches={:2} moves={:3} max_par={} dist={:7.1}um dur=None",
            plan1.stages.len(),
            plan1.total_batches,
            plan1.total_moves,
            plan1.max_parallel_moves,
            plan1.total_distance_um
        );
    }

    // Calibrated speed produces explicit finite durations that pass AOD speed check.
    let mut speed_target = zoned_neutral_atom_target(6, 4, 2).unwrap();
    speed_target
        .zoned_architecture
        .as_mut()
        .unwrap()
        .aod
        .as_mut()
        .unwrap()
        .max_shuttling_speed_um_per_us = Some(0.5);
    let plan_timed = planner.plan_shuttling(&make_ghz(4), &speed_target).unwrap();
    assert!(plan_timed.total_duration_ns.unwrap() > 0.0);
    validate_shuttling_plan(&plan_timed, &speed_target).unwrap();
}

#[test]
fn test_automatic_crossing_conflict_splitting_and_random_property() {
    let aod = AodConstraints::strict_non_crossing(4, 4).with_min_spacing_um(2.0);
    let empty_pos = BTreeMap::new();

    // Feed 3 moves whose simultaneous execution crosses columns (x: 5->25 vs 15->5).
    let crossing_moves = vec![
        mv(0, 0, 10, (5.0, 5.0), (25.0, 25.0), 0, 1),
        mv(1, 1, 8, (15.0, 5.0), (5.0, 25.0), 0, 1),
        mv(2, 2, 9, (25.0, 5.0), (15.0, 25.0), 0, 1),
    ];

    let raw_batch = AodMoveBatch {
        step_index: 0,
        moves: crossing_moves.clone(),
        duration_ns: None,
    };
    assert!(validate_aod_batch(&raw_batch, &aod, &empty_pos).is_err());

    let split_batches = split_into_non_crossing_batches(crossing_moves, &aod, 0, None).unwrap();
    assert!(
        split_batches.len() >= 2,
        "expected crossing moves to split into >= 2 batches"
    );
    for b in &split_batches {
        validate_aod_batch(b, &aod, &empty_pos).unwrap();
    }

    // Randomized 20-circuit stress test: 0 invalid batches emitted.
    let target = zoned_neutral_atom_target(8, 6, 4).unwrap();
    let planner = LayeredShuttlingPlanner::new();
    for seed in 1..=20u64 {
        let circ = make_random_layered(8, 4, seed * 7919);
        let plan = planner.plan_shuttling(&circ, &target).unwrap();
        validate_shuttling_plan(&plan, &target).unwrap();
    }
    eprintln!(
        "[P120 Split] 3 crossing moves -> {} conflict-free batches; 20/20 random plans valid",
        split_batches.len()
    );
}

#[test]
fn test_adversarial_aod_validator_fault_injections() {
    let aod = AodConstraints::strict_non_crossing(2, 2)
        .with_min_spacing_um(5.0)
        .with_max_shuttling_speed_um_per_us(1.0);
    let empty_pos = BTreeMap::new();

    // 1. Valid parallel rectangular translation passes.
    let valid_batch = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 5.0), (15.0, 25.0), 0, 1),
        ],
        duration_ns: Some(25_000.0), // 20um / 25us = 0.8 um/us <= 1.0
    };
    validate_aod_batch(&valid_batch, &aod, &empty_pos).unwrap();

    // Fault 1: Row crossing (y: 5->25 vs 15->5).
    let f_row_cross = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 15.0), (15.0, 5.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e1 = validate_aod_batch(&f_row_cross, &aod, &empty_pos).unwrap_err();
    assert!(e1
        .iter()
        .any(|v| matches!(v, AodViolation::RowCrossing { .. })));

    // Fault 2: Column crossing (x: 5->25 vs 15->5).
    let f_col_cross = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (25.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 5.0), (5.0, 25.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e2 = validate_aod_batch(&f_col_cross, &aod, &empty_pos).unwrap_err();
    assert!(e2
        .iter()
        .any(|v| matches!(v, AodViolation::ColumnCrossing { .. })));

    // Fault 3: Row split violation (both start at y=5, end at y=25 and y=35).
    let f_row_split = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 5.0), (15.0, 35.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e3 = validate_aod_batch(&f_row_split, &aod, &empty_pos).unwrap_err();
    assert!(e3
        .iter()
        .any(|v| matches!(v, AodViolation::RowMergeOrSplit { .. })));

    // Fault 4: Column split violation (both start at x=5, end at x=5 and x=15).
    let f_col_split = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1),
            mv(1, 1, 5, (5.0, 15.0), (15.0, 35.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e4 = validate_aod_batch(&f_col_split, &aod, &empty_pos).unwrap_err();
    assert!(e4
        .iter()
        .any(|v| matches!(v, AodViolation::ColumnMergeOrSplit { .. })));

    // Fault 5: Destination site collision.
    let f_collision = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (10.0, 25.0), 0, 1),
            mv(1, 1, 4, (15.0, 5.0), (10.0, 25.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e5 = validate_aod_batch(&f_collision, &aod, &empty_pos).unwrap_err();
    assert!(e5
        .iter()
        .any(|v| matches!(v, AodViolation::DestinationCollision { .. })));

    // Fault 6: Minimum spacing violation (end distance 2.0 < 5.0).
    let f_spacing = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (10.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 5.0), (12.0, 25.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e6 = validate_aod_batch(&f_spacing, &aod, &empty_pos).unwrap_err();
    assert!(e6
        .iter()
        .any(|v| matches!(v, AodViolation::MinSpacingViolated { .. })));

    // Fault 7: AOD row & column capacity exceeded (3 distinct cols/rows > 2).
    let f_cap = AodMoveBatch {
        step_index: 0,
        moves: vec![
            mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1),
            mv(1, 1, 5, (15.0, 15.0), (15.0, 35.0), 0, 1),
            mv(2, 2, 6, (25.0, 25.0), (25.0, 45.0), 0, 1),
        ],
        duration_ns: None,
    };
    let e7 = validate_aod_batch(&f_cap, &aod, &empty_pos).unwrap_err();
    assert!(e7
        .iter()
        .any(|v| matches!(v, AodViolation::AodRowCapacityExceeded { .. })));
    assert!(e7
        .iter()
        .any(|v| matches!(v, AodViolation::AodColCapacityExceeded { .. })));

    // Fault 8: Speed exceeded when BOTH speed and duration are Some (20um / 5us = 4 > 1).
    let f_speed = AodMoveBatch {
        step_index: 0,
        moves: vec![mv(0, 0, 4, (5.0, 5.0), (5.0, 25.0), 0, 1)],
        duration_ns: Some(5_000.0),
    };
    let e8 = validate_aod_batch(&f_speed, &aod, &empty_pos).unwrap_err();
    assert!(e8
        .iter()
        .any(|v| matches!(v, AodViolation::SpeedExceeded { .. })));

    // Speed check skipped cleanly when duration_ns is None (Explicit Unknown Principle).
    let mut f_no_dur = f_speed.clone();
    f_no_dur.duration_ns = None;
    validate_aod_batch(&f_no_dur, &aod, &empty_pos).unwrap();

    // Fault 9: Trajectory discontinuity & out-of-zone bounds in full plan validation.
    let target = zoned_neutral_atom_target(4, 2, 2).unwrap();
    let planner = LayeredShuttlingPlanner::new();
    let mut bad_plan = planner.plan_shuttling(&make_ghz(2), &target).unwrap();
    bad_plan.stages[0].batches[0].moves[0].start = SiteCoordinate::new(99.0, 99.0);
    let e9 = validate_shuttling_plan(&bad_plan, &target).unwrap_err();
    assert!(e9
        .iter()
        .any(|v| matches!(v, AodViolation::TrajectoryDiscontinuity { .. })));
    assert!(e9
        .iter()
        .any(|v| matches!(v, AodViolation::ZoneBoundsViolated { .. })));

    // Fault 10: Non-zoned (monolithic) target rejected cleanly.
    let mono: Target = TargetBuilder::new("mono", 2)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(2))
                .build(),
        )
        .build()
        .unwrap();
    assert!(matches!(
        planner.plan_shuttling(&make_ghz(2), &mono),
        Err(ZonedRoutingError::NotZonedTarget { .. })
    ));
    let e10 = validate_shuttling_plan(&bad_plan, &mono).unwrap_err();
    assert!(e10
        .iter()
        .any(|v| matches!(v, AodViolation::NotZonedTarget { .. })));

    eprintln!("[P120 Faults] Caught 10/10 adversarial AOD/zoned fault injections");
}
