//! Exact unitary equivalence and non-regression tests for commutation-aware SABRE routing
//! and `B=4+skak` multi-candidate config parity (Phase A2).

use std::f64::consts::PI;

use qcc::compiler::{CompilerConfig, CompilerPipeline, RouterChoice};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::optimizer::OptimizationLevel;
use qcc::routing::sabre::SabreBidirectionalRouter;
use qcc::routing::search::MultiCandidateRoutingConfig;
use qcc::target::{
    grid_target, heron_line_5_fractional, OperationConnectivity, PhysicalQubitId, Target,
    TargetBuilder, TargetOperationBuilder,
};
use qcc::verification::{LayoutEquivalenceChecker, VerificationTolerances};

fn make_linear_target(name: &str, n: usize) -> Target {
    let mut builder = TargetBuilder::new(name, n);
    let conn_1q = OperationConnectivity::all_single_qubits(n);
    for g in [
        "rz", "sx", "x", "rx", "ry", "h", "s", "sdg", "t", "tdg", "z",
    ] {
        let mut op = TargetOperationBuilder::new(g, 1).connectivity(conn_1q.clone());
        if matches!(g, "rz" | "rx" | "ry") {
            op = op.add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi);
        }
        builder = builder.add_operation(op.build());
    }
    let edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = (0..n - 1)
        .map(|i| {
            (
                PhysicalQubitId::new(i as u32),
                PhysicalQubitId::new((i + 1) as u32),
            )
        })
        .collect();
    let conn_2q = OperationConnectivity::undirected_two_qubit(edges);
    for g in ["cx", "cz"] {
        builder = builder.add_operation(
            TargetOperationBuilder::new(g, 2)
                .connectivity(conn_2q.clone())
                .build(),
        );
    }
    builder = builder.add_operation(
        TargetOperationBuilder::new("rzz", 2)
            .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
            .connectivity(conn_2q)
            .build(),
    );
    builder.build().expect("valid linear target")
}

fn make_grid_target_extended(rows: usize, cols: usize) -> Target {
    let base = grid_target(rows, cols).expect("valid grid");
    let n = base.num_qubits();
    let mut builder = TargetBuilder::new(format!("grid_ext_{rows}x{cols}"), n);
    let conn_1q = OperationConnectivity::all_single_qubits(n);
    for g in [
        "rz", "sx", "x", "rx", "ry", "h", "s", "sdg", "t", "tdg", "z",
    ] {
        let mut op = TargetOperationBuilder::new(g, 1).connectivity(conn_1q.clone());
        if matches!(g, "rz" | "rx" | "ry") {
            op = op.add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi);
        }
        builder = builder.add_operation(op.build());
    }
    let mut edges = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let u = r * cols + c;
            if c + 1 < cols {
                edges.push((
                    PhysicalQubitId::new(u as u32),
                    PhysicalQubitId::new((u + 1) as u32),
                ));
            }
            if r + 1 < rows {
                edges.push((
                    PhysicalQubitId::new(u as u32),
                    PhysicalQubitId::new((u + cols) as u32),
                ));
            }
        }
    }
    let conn_2q = OperationConnectivity::undirected_two_qubit(edges);
    for g in ["cx", "cz"] {
        builder = builder.add_operation(
            TargetOperationBuilder::new(g, 2)
                .connectivity(conn_2q.clone())
                .build(),
        );
    }
    builder = builder.add_operation(
        TargetOperationBuilder::new("rzz", 2)
            .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
            .connectivity(conn_2q)
            .build(),
    );
    builder.build().expect("valid extended grid target")
}

fn assert_routed_equiv(label: &str, circuit: &Circuit, target: &Target) {
    let router = SabreBidirectionalRouter::default();
    let (routed, report) = router
        .route_circuit(circuit, target, None)
        .unwrap_or_else(|e| panic!("{label}: routing failed: {e}"));
    let checker = LayoutEquivalenceChecker::default().with_tolerances(VerificationTolerances {
        state_tolerance: 1e-9,
        matrix_tolerance: 1e-9,
        phase_tolerance: 1e-9,
        ..VerificationTolerances::default()
    });
    let verdict = checker
        .check_layout_equivalence(circuit, &routed, &report.layout)
        .unwrap_or_else(|e| panic!("{label}: equivalence check error: {e}"));
    assert!(
        verdict.is_equivalent,
        "{label}: NOT equivalent (max_diff={:.3e})",
        verdict.max_amplitude_difference
    );
}

#[test]
fn test_commutation_aware_8q_star_dj_linear_and_grid() {
    let mut c = Circuit::new("dj_8q_star");
    c.add_quantum_register("q", 8).unwrap();
    for i in 0..7 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    c.add_operation(Operation::custom_gate("x", vec![QubitId(7)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(7)], vec![]))
        .unwrap();
    for i in 0..7 {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(i), QubitId(7)],
            vec![],
        ))
        .unwrap();
    }
    for i in 0..7 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    assert_routed_equiv("dj_8q_linear", &c, &make_linear_target("lin8", 8));
    assert_routed_equiv("dj_8q_grid", &c, &make_grid_target_extended(2, 4));
}

#[test]
fn test_commutation_aware_6q_qft_linear_and_grid() {
    let mut c = Circuit::new("qft_6q");
    c.add_quantum_register("q", 6).unwrap();
    for i in 0..6 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..6 {
            let ang = PI / (1usize << (j - i)) as f64;
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(i)],
                vec![ParameterExpr::constant(ang * 0.5)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(j), QubitId(i)],
                vec![],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(i)],
                vec![ParameterExpr::constant(-ang * 0.5)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(j), QubitId(i)],
                vec![],
            ))
            .unwrap();
        }
    }
    assert_routed_equiv("qft_6q_linear", &c, &make_linear_target("lin6", 6));
    assert_routed_equiv("qft_6q_grid", &c, &make_grid_target_extended(2, 3));
}

#[test]
fn test_commutation_aware_8q_qaoa_rzz_rx_linear_and_grid() {
    let mut c = Circuit::new("qaoa_8q");
    c.add_quantum_register("q", 8).unwrap();
    for i in 0..8 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    for rep in 0..2 {
        let gamma = 0.25 + 0.15 * rep as f64;
        let beta = 0.4 - 0.1 * rep as f64;
        for i in 0..8 {
            for j in (i + 1)..8 {
                if (i + j + rep) % 2 == 0 {
                    c.add_operation(Operation::custom_gate(
                        "rzz",
                        vec![QubitId(i), QubitId(j)],
                        vec![ParameterExpr::constant(gamma)],
                    ))
                    .unwrap();
                }
            }
        }
        for i in 0..8 {
            c.add_operation(Operation::custom_gate(
                "rx",
                vec![QubitId(i)],
                vec![ParameterExpr::constant(beta)],
            ))
            .unwrap();
        }
    }
    assert_routed_equiv("qaoa_8q_linear", &c, &make_linear_target("lin8", 8));
    assert_routed_equiv("qaoa_8q_grid", &c, &make_grid_target_extended(2, 4));
}

#[test]
fn test_commutation_non_commuting_traps() {
    let lin4 = make_linear_target("lin4", 4);

    // Trap 1: CX(a, b); CX(b, a) must NOT commute.
    let mut t1 = Circuit::new("trap_cx_flip");
    t1.add_quantum_register("q", 3).unwrap();
    t1.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    t1.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(2)],
        vec![],
    ))
    .unwrap();
    t1.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(2), QubitId(0)],
        vec![],
    ))
    .unwrap();
    assert_routed_equiv("trap_cx_flip", &t1, &lin4);

    // Trap 2: CX(0, 2); RZ(0.7, 2); CX(1, 2) — RZ breaks X-run on q[2].
    let mut t2 = Circuit::new("trap_rz_breaks_x");
    t2.add_quantum_register("q", 3).unwrap();
    for q in 0..3 {
        t2.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    t2.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(2)],
        vec![],
    ))
    .unwrap();
    t2.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(0.7)],
    ))
    .unwrap();
    t2.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(1), QubitId(2)],
        vec![],
    ))
    .unwrap();
    assert_routed_equiv("trap_rz_breaks_x", &t2, &lin4);

    // Trap 3: RZZ(0.3, 0, 2); RX(0.7, 2); RZZ(0.5, 1, 2) — RX breaks Z-run on q[2].
    let mut t3 = Circuit::new("trap_rx_breaks_z");
    t3.add_quantum_register("q", 3).unwrap();
    for q in 0..3 {
        t3.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    t3.add_operation(Operation::custom_gate(
        "rzz",
        vec![QubitId(0), QubitId(2)],
        vec![ParameterExpr::constant(0.3)],
    ))
    .unwrap();
    t3.add_operation(Operation::custom_gate(
        "rx",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(0.7)],
    ))
    .unwrap();
    t3.add_operation(Operation::custom_gate(
        "rzz",
        vec![QubitId(1), QubitId(2)],
        vec![ParameterExpr::constant(0.5)],
    ))
    .unwrap();
    assert_routed_equiv("trap_rx_breaks_z", &t3, &lin4);

    // Trap 4: RZZ(0.3, 0, 2); RZ(0.7, 2); RZZ(0.5, 1, 2) — RZ inside Z-run preserves unitary.
    let mut t4 = Circuit::new("trap_rz_inside_z");
    t4.add_quantum_register("q", 3).unwrap();
    for q in 0..3 {
        t4.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    t4.add_operation(Operation::custom_gate(
        "rzz",
        vec![QubitId(0), QubitId(2)],
        vec![ParameterExpr::constant(0.3)],
    ))
    .unwrap();
    t4.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(2)],
        vec![ParameterExpr::constant(0.7)],
    ))
    .unwrap();
    t4.add_operation(Operation::custom_gate(
        "rzz",
        vec![QubitId(1), QubitId(2)],
        vec![ParameterExpr::constant(0.5)],
    ))
    .unwrap();
    assert_routed_equiv("trap_rz_inside_z", &t4, &lin4);
}

#[test]
fn test_commutation_20_random_mixed_6q_circuits() {
    let lin6 = make_linear_target("lin6", 6);
    for seed in 0u64..20 {
        let mut s = seed
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(0xD1B5_4A32_D192_ED03);
        let mut next = || -> u64 {
            s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut c = Circuit::new(format!("rand_mixed_6q_{seed}"));
        c.add_quantum_register("q", 6).unwrap();
        for _ in 0..32 {
            let pick = next() % 7;
            let q0 = (next() % 6) as usize;
            let mut q1 = (next() % 5) as usize;
            if q1 >= q0 {
                q1 += 1;
            }
            let ang = ((next() % 1000) as f64 / 1000.0) * 2.0 * PI - PI;
            match pick {
                0 => c
                    .add_operation(Operation::custom_gate("h", vec![QubitId(q0)], vec![]))
                    .unwrap(),
                1 => c
                    .add_operation(Operation::custom_gate(
                        "rz",
                        vec![QubitId(q0)],
                        vec![ParameterExpr::constant(ang)],
                    ))
                    .unwrap(),
                2 => c
                    .add_operation(Operation::custom_gate(
                        "rx",
                        vec![QubitId(q0)],
                        vec![ParameterExpr::constant(ang)],
                    ))
                    .unwrap(),
                3 => c
                    .add_operation(Operation::custom_gate(
                        "cx",
                        vec![QubitId(q0), QubitId(q1)],
                        vec![],
                    ))
                    .unwrap(),
                4 => c
                    .add_operation(Operation::custom_gate(
                        "cz",
                        vec![QubitId(q0), QubitId(q1)],
                        vec![],
                    ))
                    .unwrap(),
                5 => c
                    .add_operation(Operation::custom_gate(
                        "rzz",
                        vec![QubitId(q0), QubitId(q1)],
                        vec![ParameterExpr::constant(ang.abs().clamp(0.05, 1.5))],
                    ))
                    .unwrap(),
                _ => c
                    .add_operation(Operation::custom_gate(
                        "rz",
                        vec![QubitId(q0)],
                        vec![ParameterExpr::constant(ang * 0.5)],
                    ))
                    .unwrap(),
            };
        }
        assert_routed_equiv(&format!("rand_mixed_6q_{seed}"), &c, &lin6);
    }
}

#[test]
fn test_b4_skak_config_parity_on_non_vf2_circuit() {
    // K_5 clique on 5-qubit linear target cannot embed with 0 SWAPs (forces non-VF2 path).
    let mut c = Circuit::new("k5_non_vf2");
    c.add_quantum_register("q", 5).unwrap();
    for i in 0..5 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    for i in 0..5 {
        for j in (i + 1)..5 {
            c.add_operation(Operation::custom_gate(
                "rzz",
                vec![QubitId(i), QubitId(j)],
                vec![ParameterExpr::constant(0.35)],
            ))
            .unwrap();
        }
    }
    let target = heron_line_5_fractional();

    let count_2q = |circ: &Circuit| -> usize {
        circ.graph
            .nodes()
            .filter(|n| n.operation.qubits().len() == 2)
            .count()
    };

    let cfg_b1 = CompilerConfig::for_level(OptimizationLevel::O2);
    let res_b1 = CompilerPipeline::new(cfg_b1)
        .compile(&c, &target)
        .expect("B=1 compile");

    let mut cfg_b4 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_b4.router = RouterChoice::MultiCandidate(Box::new(
        MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .score_after_kak(true)
            .build()
            .expect("search cfg"),
    ));
    cfg_b4.score_after_kak = true;
    cfg_b4.post_kak_top_k = 4;
    let res_b4 = CompilerPipeline::new(cfg_b4)
        .compile(&c, &target)
        .expect("B=4+skak compile");

    assert!(res_b1.legality_report.is_valid());
    assert!(res_b4.legality_report.is_valid());
    assert!(
        count_2q(&res_b4.physical_circuit) <= count_2q(&res_b1.physical_circuit),
        "B=4+skak ({}) must not regress vs B=1 ({}) on non-VF2 circuit",
        count_2q(&res_b4.physical_circuit),
        count_2q(&res_b1.physical_circuit)
    );
}

fn make_eagle_target(name: &str, n: usize, edges: Vec<(usize, usize)>, directed: bool) -> Target {
    let mut builder = TargetBuilder::new(name, n);
    let conn_1q = OperationConnectivity::all_single_qubits(n);
    builder = builder.add_operation(
        TargetOperationBuilder::new("rz", 1)
            .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
            .connectivity(conn_1q.clone())
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("sx", 1)
            .connectivity(conn_1q.clone())
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("x", 1)
            .connectivity(conn_1q)
            .build(),
    );
    let phys_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
        .into_iter()
        .map(|(u, v)| {
            (
                PhysicalQubitId::new(u as u32),
                PhysicalQubitId::new(v as u32),
            )
        })
        .collect();
    let conn_2q = if directed {
        OperationConnectivity::directed_two_qubit(phys_edges)
    } else {
        OperationConnectivity::undirected_two_qubit(phys_edges)
    };
    builder = builder.add_operation(
        TargetOperationBuilder::new("cx", 2)
            .connectivity(conn_2q)
            .build(),
    );
    builder.build().expect("valid eagle target")
}

fn make_heron_target(name: &str, n: usize, edges: Vec<(usize, usize)>) -> Target {
    let mut builder = TargetBuilder::new(name, n);
    let conn_1q = OperationConnectivity::all_single_qubits(n);
    for g in ["rz", "rx"] {
        builder = builder.add_operation(
            TargetOperationBuilder::new(g, 1)
                .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
                .connectivity(conn_1q.clone())
                .build(),
        );
    }
    for g in ["sx", "x"] {
        builder = builder.add_operation(
            TargetOperationBuilder::new(g, 1)
                .connectivity(conn_1q.clone())
                .build(),
        );
    }
    let phys_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
        .into_iter()
        .map(|(u, v)| {
            (
                PhysicalQubitId::new(u as u32),
                PhysicalQubitId::new(v as u32),
            )
        })
        .collect();
    let conn_2q = OperationConnectivity::undirected_two_qubit(phys_edges);
    builder = builder.add_operation(
        TargetOperationBuilder::new("cz", 2)
            .connectivity(conn_2q.clone())
            .build(),
    );
    builder = builder.add_operation(
        TargetOperationBuilder::new("rzz", 2)
            .add_parameter_domain(qcc::gate_signature::ParameterDomain::heron_rzz())
            .connectivity(conn_2q)
            .build(),
    );
    builder.build().expect("valid heron target")
}

fn assert_compiled_equiv_levels(label: &str, circuit: &Circuit, target: &Target) {
    let checker = LayoutEquivalenceChecker::default().with_tolerances(VerificationTolerances {
        state_tolerance: 1e-9,
        matrix_tolerance: 1e-9,
        phase_tolerance: 1e-9,
        ..VerificationTolerances::default()
    });
    for level in [
        OptimizationLevel::O0,
        OptimizationLevel::O2,
        OptimizationLevel::O3,
    ] {
        let cfg = CompilerConfig::for_level(level);
        let res = CompilerPipeline::new(cfg)
            .compile(circuit, target)
            .unwrap_or_else(|e| panic!("{label} [{level:?}]: compile failed: {e}"));
        assert!(
            res.legality_report.is_valid(),
            "{label} [{level:?}]: target legality violations: {}",
            res.legality_report.summary()
        );
        for node in res.physical_circuit.graph.nodes() {
            let nm = node.operation.name();
            assert!(
                target.is_operation_supported(nm),
                "{label} [{level:?}]: non-native gate '{nm}' leaked past Stage 4"
            );
        }
        let verdict = checker
            .check_layout_equivalence(circuit, &res.physical_circuit, &res.layout)
            .unwrap_or_else(|e| panic!("{label} [{level:?}]: equivalence check error: {e}"));
        assert!(
            verdict.is_equivalent,
            "{label} [{level:?}]: NOT equivalent (max_diff={:.3e})",
            verdict.max_amplitude_difference
        );
    }
}

#[test]
fn test_atomic_cp_6q_qft_eagle_linear_and_grid_o0_o2_o3() {
    let mut c = Circuit::new("qft_6q_cp");
    c.add_quantum_register("q", 6).unwrap();
    for i in 0..6 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..6 {
            let ang = PI / (1usize << (j - i)) as f64;
            c.add_operation(Operation::custom_gate(
                "cp",
                vec![QubitId(j), QubitId(i)],
                vec![ParameterExpr::constant(ang)],
            ))
            .unwrap();
        }
    }
    let linear_edges: Vec<(usize, usize)> = (0..5).map(|i| (i, i + 1)).collect();
    let grid_edges = vec![(0, 1), (1, 2), (3, 4), (4, 5), (0, 3), (1, 4), (2, 5)];
    assert_compiled_equiv_levels(
        "qft6_cp_eagle_linear",
        &c,
        &make_eagle_target("eagle_lin6", 6, linear_edges.clone(), false),
    );
    assert_compiled_equiv_levels(
        "qft6_cp_eagle_linear_directed",
        &c,
        &make_eagle_target("eagle_lin6_dir", 6, linear_edges, true),
    );
    assert_compiled_equiv_levels(
        "qft6_cp_eagle_grid",
        &c,
        &make_eagle_target("eagle_grid2x3", 6, grid_edges, false),
    );
}

#[test]
fn test_atomic_rzz_6q_qaoa_eagle_and_heron_o0_o2_o3() {
    let mut c = Circuit::new("qaoa_6q_rzz");
    c.add_quantum_register("q", 6).unwrap();
    for i in 0..6 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    let pairs = [
        (0, 3),
        (1, 4),
        (2, 5),
        (0, 5),
        (1, 3),
        (2, 4),
        (0, 2),
        (3, 5),
    ];
    for (k, &(u, v)) in pairs.iter().enumerate() {
        // Include both in-domain and out-of-domain angles for Heron (0, pi/2] folding.
        let ang = 0.4 + 0.35 * (k as f64);
        c.add_operation(Operation::custom_gate(
            "rzz",
            vec![QubitId(u), QubitId(v)],
            vec![ParameterExpr::constant(ang)],
        ))
        .unwrap();
    }
    for i in 0..6 {
        c.add_operation(Operation::custom_gate(
            "rx",
            vec![QubitId(i)],
            vec![ParameterExpr::constant(0.65)],
        ))
        .unwrap();
    }
    let linear_edges: Vec<(usize, usize)> = (0..5).map(|i| (i, i + 1)).collect();
    assert_compiled_equiv_levels(
        "qaoa6_rzz_eagle_linear",
        &c,
        &make_eagle_target("eagle_lin6_rzz", 6, linear_edges.clone(), false),
    );
    assert_compiled_equiv_levels(
        "qaoa6_rzz_heron_linear",
        &c,
        &make_heron_target("heron_lin6_rzz", 6, linear_edges),
    );
}

#[test]
fn test_atomic_crz_5q_mixed_eagle_linear_o0_o2_o3() {
    let mut c = Circuit::new("crz_5q_mixed");
    c.add_quantum_register("q", 5).unwrap();
    for i in 0..5 {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    for &(u, v, ang) in &[
        (0usize, 4usize, 0.73),
        (4, 1, -1.12),
        (1, 3, 2.05),
        (3, 0, -0.49),
        (2, 4, 1.37),
    ] {
        c.add_operation(Operation::custom_gate(
            "crz",
            vec![QubitId(u), QubitId(v)],
            vec![ParameterExpr::constant(ang)],
        ))
        .unwrap();
    }
    c.add_operation(Operation::custom_gate("h", vec![QubitId(2)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(2), QubitId(0)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "crz",
        vec![QubitId(0), QubitId(3)],
        vec![ParameterExpr::constant(0.91)],
    ))
    .unwrap();

    let linear_edges: Vec<(usize, usize)> = (0..4).map(|i| (i, i + 1)).collect();
    assert_compiled_equiv_levels(
        "crz5_eagle_linear",
        &c,
        &make_eagle_target("eagle_lin5_crz", 5, linear_edges.clone(), false),
    );
    assert_compiled_equiv_levels(
        "crz5_eagle_linear_directed",
        &c,
        &make_eagle_target("eagle_lin5_crz_dir", 5, linear_edges, true),
    );
}
