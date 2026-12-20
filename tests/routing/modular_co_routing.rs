//! Phase 118 (`V4-S06.P118`) tests for `FgpRoeePartitioner`, `ModularRouter` intra-core
//! `FastTargetCache`/SABRE co-routing, strict link/legality checks, and `< 1e-12` full
//! statevector equivalence (`ADR-0013`).

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

use qcc::gate_signature::ParameterDomain;
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::{Circuit, ParameterExpr};
use qcc::routing::{
    verify_modular_equivalence, verify_modular_routing_invariants, FgpRoeeConfig,
    FgpRoeePartitioner, HqaConfig, HqaPartitioner, ModularPartitionPlan, ModularRouter,
    ModularRoutingConfig, ModularRoutingError, ModularRoutingReport,
};
use qcc::target::{
    modular_multi_core_target, CoreDescriptor, CoreId, ModularTopology, OperationConnectivity,
    PhysicalQubitId, Target, TargetBuilder, TargetOperationBuilder,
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

/// Emits native-basis `H = e^{i*pi/4} Rz(pi/2) SX Rz(pi/2)` on `q`.
fn push_native_h(c: &mut Circuit, q: usize) {
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(q)],
        vec![ParameterExpr::constant(PI / 2.0)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate("sx", vec![QubitId(q)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(q)],
        vec![ParameterExpr::constant(PI / 2.0)],
    ))
    .unwrap();
    c.add_global_phase(ParameterExpr::constant(PI / 4.0));
}

fn push_native_cp(c: &mut Circuit, ctrl: usize, targ: usize, theta: f64) {
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(ctrl)],
        vec![ParameterExpr::constant(theta / 2.0)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(ctrl), QubitId(targ)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(targ)],
        vec![ParameterExpr::constant(-theta / 2.0)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(ctrl), QubitId(targ)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(targ)],
        vec![ParameterExpr::constant(theta / 2.0)],
    ))
    .unwrap();
}

fn push_native_rzz(c: &mut Circuit, q0: usize, q1: usize, theta: f64) {
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(q0), QubitId(q1)],
        vec![],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(q1)],
        vec![ParameterExpr::constant(theta)],
    ))
    .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(q0), QubitId(q1)],
        vec![],
    ))
    .unwrap();
}

fn make_native_ghz(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("ghz_{n}"));
    c.add_quantum_register("q", n).unwrap();
    push_native_h(&mut c, 0);
    for i in 0..n - 1 {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(i), QubitId(i + 1)],
            vec![],
        ))
        .unwrap();
    }
    c
}

fn make_native_qft(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("qft_{n}"));
    c.add_quantum_register("q", n).unwrap();
    for i in 0..n {
        push_native_h(&mut c, i);
        for j in (i + 1)..n {
            push_native_cp(&mut c, j, i, PI / (1usize << (j - i)) as f64);
        }
    }
    c
}

fn make_native_qaoa_ring(n: usize, layers: usize) -> Circuit {
    let mut c = Circuit::new(format!("qaoa_{n}_{layers}"));
    c.add_quantum_register("q", n).unwrap();
    for q in 0..n {
        push_native_h(&mut c, q);
    }
    for l in 0..layers {
        let gamma = 0.2 + 0.1 * l as f64;
        for q in 0..n {
            push_native_rzz(&mut c, q, (q + 1) % n, gamma);
        }
        if n >= 4 {
            for q in 0..(n / 2) {
                c.add_operation(Operation::custom_gate(
                    "cx",
                    vec![QubitId(q), QubitId(q + n / 2)],
                    vec![],
                ))
                .unwrap();
            }
        }
        for q in 0..n {
            c.add_operation(Operation::custom_gate("sx", vec![QubitId(q)], vec![]))
                .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(q)],
                vec![ParameterExpr::constant(0.35)],
            ))
            .unwrap();
        }
    }
    c
}

fn make_native_random_layered(n: usize, layers: usize, seed: u64) -> Circuit {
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
                "rz",
                vec![QubitId(pair[0])],
                vec![ParameterExpr::constant(
                    (rng.next_u64() % 100) as f64 * 0.03,
                )],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate("sx", vec![QubitId(pair[1])], vec![]))
                .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(pair[0]), QubitId(pair[1])],
                vec![],
            ))
            .unwrap();
        }
    }
    c
}

fn verify_plan_invariants(circuit: &Circuit, target: &Target, plan: &ModularPartitionPlan) {
    let modular = target.modular_topology().unwrap();
    let n = circuit.num_qubits();
    assert_eq!(plan.slices.len(), plan.slices_ir.len());
    assert_eq!(plan.initial_assignment, plan.slices[0].assignment);

    let mut total_epr = 0usize;
    for (t, sa) in plan.slices.iter().enumerate() {
        assert_eq!(sa.assignment.len(), n);
        let mut counts: BTreeMap<CoreId, usize> = BTreeMap::new();
        for q in 0..n {
            *counts.entry(sa.assignment[&QubitId(q)]).or_insert(0) += 1;
        }
        for (&cid, &cnt) in &counts {
            assert!(cnt <= modular.cores[&cid].compute_qubits.len());
        }
        for &(_, q0, q1) in &plan.slices_ir[t].two_qubit_gates {
            assert_eq!(sa.assignment[&q0], sa.assignment[&q1]);
        }
        if t == 0 {
            assert!(sa.transitions.is_empty());
        } else {
            let prev = &plan.slices[t - 1].assignment;
            let moved_exp: BTreeSet<_> = (0..n)
                .map(QubitId)
                .filter(|q| prev[q] != sa.assignment[q])
                .collect();
            let moved_got: BTreeSet<_> = sa.transitions.iter().map(|tr| tr.qubit).collect();
            assert_eq!(moved_exp, moved_got);
            for tr in &sa.transitions {
                total_epr += tr.hops;
            }
        }
    }
    assert_eq!(plan.total_epr_pairs, total_epr);
}

#[test]
fn test_fgp_roee_vs_hqa_2_4_8_core_comparison() {
    let cases = [
        (2usize, 4usize, "ghz", make_native_ghz(8)),
        (2, 4, "qft", make_native_qft(8)),
        (2, 4, "qaoa", make_native_qaoa_ring(8, 2)),
        (2, 4, "rand", make_native_random_layered(8, 6, 42)),
        (4, 3, "ghz", make_native_ghz(12)),
        (4, 3, "qft", make_native_qft(12)),
        (4, 3, "qaoa", make_native_qaoa_ring(12, 2)),
        (4, 3, "rand", make_native_random_layered(12, 6, 99)),
        (8, 2, "ghz", make_native_ghz(16)),
        (8, 2, "qft", make_native_qft(16)),
        (8, 2, "qaoa", make_native_qaoa_ring(16, 2)),
        (8, 2, "rand", make_native_random_layered(16, 5, 123)),
    ];

    let hqa_cfg = HqaConfig::hop_count();
    let fgp_cfg = FgpRoeeConfig::hop_count();
    let mut hqa_sum = 0usize;
    let mut fgp_sum = 0usize;

    for (cores, compute_per_core, label, circuit) in cases {
        let target = modular_multi_core_target(cores, compute_per_core, 1, 1).unwrap();
        let hqa_plan = HqaPartitioner::partition(&circuit, &target, &hqa_cfg).unwrap();
        let fgp_plan1 = FgpRoeePartitioner::partition(&circuit, &target, &fgp_cfg).unwrap();
        let fgp_plan2 = FgpRoeePartitioner::partition(&circuit, &target, &fgp_cfg).unwrap();
        assert_eq!(fgp_plan1, fgp_plan2, "FGP-rOEE must be deterministic");

        verify_plan_invariants(&circuit, &target, &hqa_plan);
        verify_plan_invariants(&circuit, &target, &fgp_plan1);

        eprintln!(
            "[P118 CMP] {cores}c {label:4}: hqa_epr={:3} fgp_roee_epr={:3} (delta={:+})",
            hqa_plan.total_epr_pairs,
            fgp_plan1.total_epr_pairs,
            fgp_plan1.total_epr_pairs as isize - hqa_plan.total_epr_pairs as isize
        );
        hqa_sum += hqa_plan.total_epr_pairs;
        fgp_sum += fgp_plan1.total_epr_pairs;
    }
    eprintln!("[P118 CMP] TOTAL (12 workloads): hqa={hqa_sum} fgp_roee={fgp_sum}");
}

#[test]
fn test_modular_co_routing_exact_statevector_equivalence_2c_and_4c() {
    // Physical qubit counts <= 12 (2-core 6q/8q, 4-core 8q/12q -> wait, keep <= 12q;
    // 2^10 = 1024 amplitudes, super fast and exact!).
    let target_2c_6q = modular_multi_core_target(2, 2, 1, 1).unwrap(); // 6 phys, 4 compute
    let target_2c_8q = modular_multi_core_target(2, 3, 1, 1).unwrap(); // 8 phys, 6 compute
    let target_4c_12q = modular_multi_core_target(4, 2, 1, 1).unwrap(); // 12 phys, 8 compute

    let tests: Vec<(&str, &Target, Circuit)> = vec![
        ("2c6q_ghz4", &target_2c_6q, make_native_ghz(4)),
        ("2c6q_qft4", &target_2c_6q, make_native_qft(4)),
        ("2c6q_qaoa4", &target_2c_6q, make_native_qaoa_ring(4, 2)),
        (
            "2c6q_rand4",
            &target_2c_6q,
            make_native_random_layered(4, 5, 7),
        ),
        ("2c8q_ghz6", &target_2c_8q, make_native_ghz(6)),
        ("2c8q_qft6", &target_2c_8q, make_native_qft(6)),
        ("2c8q_qaoa6", &target_2c_8q, make_native_qaoa_ring(6, 1)),
        (
            "2c8q_rand6",
            &target_2c_8q,
            make_native_random_layered(6, 4, 19),
        ),
        ("4c12q_ghz6", &target_4c_12q, make_native_ghz(6)),
        (
            "4c12q_rand6",
            &target_4c_12q,
            make_native_random_layered(6, 3, 31),
        ),
    ];

    let mut worst_err = 0.0_f64;
    let mut verified_runs = 0usize;

    for (label, target, circuit) in tests {
        for (pname, cfg) in [
            ("hqa", ModularRoutingConfig::hqa(HqaConfig::hop_count())),
            (
                "fgp_roee",
                ModularRoutingConfig::fgp_roee(FgpRoeeConfig::hop_count()),
            ),
        ] {
            let routed1 = ModularRouter::route(&circuit, target, &cfg).unwrap();
            let routed2 = ModularRouter::route(&circuit, target, &cfg).unwrap();

            assert_eq!(routed1.report, routed2.report);
            assert_eq!(routed1.initial_layout, routed2.initial_layout);
            assert_eq!(routed1.final_layout, routed2.final_layout);
            assert_eq!(routed1.transfers.len(), routed1.report.inter_core_transfers);
            assert_eq!(routed1.transfers.len(), routed1.report.epr_pairs_consumed);
            assert_eq!(routed1.report.partitioner, pname);

            // Report JSON round-trip check.
            let r_json = serde_json::to_string(&routed1.report).unwrap();
            let r_rt: ModularRoutingReport = serde_json::from_str(&r_json).unwrap();
            assert_eq!(routed1.report, r_rt);

            // Strict intra-core target legality & link communication endpoint check.
            verify_modular_routing_invariants(&routed1, target).unwrap();

            // Full 2^n_phys statevector equivalence including ADR-0001 clean ancillas.
            let eq = verify_modular_equivalence(&circuit, &routed1, 1e-12).unwrap();
            assert!(
                eq.verdict.is_equivalent
                    && eq.logical_equivalence_passed
                    && eq.ancilla_zero_state_passed,
                "{label} ({pname}) failed equivalence: {eq:?}"
            );
            let err = eq.verdict.max_amplitude_difference;
            if err > worst_err {
                worst_err = err;
            }
            verified_runs += 1;

            eprintln!(
                "[P118 EQ] {label:11} {pname:8}: intra_sw={} comm_sw={} xfers={} err={:.3e} anc_ok={}",
                routed1.report.intra_core_swaps,
                routed1.report.comm_positioning_swaps,
                routed1.report.inter_core_transfers,
                err,
                eq.ancilla_zero_state_passed
            );
        }
    }

    assert_eq!(verified_runs, 20);
    assert!(worst_err < 1e-12, "worst_err={worst_err:e}");
    eprintln!(
        "[P118 EQ] VERIFIED {verified_runs}/20 modular co-routing runs, worst_err={worst_err:.3e}"
    );
}

#[test]
fn test_modular_corrupted_transfer_endpoint_and_fail_closed_guards() {
    let target = modular_multi_core_target(2, 2, 1, 1).unwrap();
    let circuit = make_native_ghz(4);
    let cfg = ModularRoutingConfig::fgp_roee(FgpRoeeConfig::hop_count());
    let mut routed = ModularRouter::route(&circuit, &target, &cfg).unwrap();

    // Corrupt a transfer endpoint to a compute qubit (0) if any transfer exists.
    if let Some(tr) = routed.transfers.first_mut() {
        tr.comm_src = PhysicalQubitId::new(0);
        assert!(verify_modular_routing_invariants(&routed, &target).is_err());
    }

    // 1. Non-modular target fails closed.
    let mono = TargetBuilder::new("mono", 4)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(4))
                .build(),
        )
        .build()
        .unwrap();
    assert!(matches!(
        ModularRouter::route(&circuit, &mono, &cfg),
        Err(ModularRoutingError::NotModularTarget { .. })
    ));

    // 2. Dynamic ControlFlow fails closed.
    let mut dyn_c = Circuit::new("dyn");
    dyn_c.add_quantum_register("q", 2).unwrap();
    dyn_c.add_classical_register("c", 1).unwrap();
    let mut body = Circuit::new("body");
    body.add_quantum_register("q", 2).unwrap();
    body.add_classical_register("c", 1).unwrap();
    dyn_c
        .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            then_body: Box::new(body),
            else_body: None,
        }))
        .unwrap();
    assert!(matches!(
        ModularRouter::route(&dyn_c, &target, &cfg),
        Err(ModularRoutingError::UnsupportedControlFlow)
    ));

    // 3. Disconnected modular cores fail closed.
    let mut disc_topo = ModularTopology::new();
    disc_topo.add_core(CoreDescriptor::new(
        CoreId::new(0),
        "c0",
        [PhysicalQubitId::new(0), PhysicalQubitId::new(1)],
        [PhysicalQubitId::new(2)],
    ));
    disc_topo.add_core(CoreDescriptor::new(
        CoreId::new(1),
        "c1",
        [PhysicalQubitId::new(3), PhysicalQubitId::new(4)],
        [PhysicalQubitId::new(5)],
    ));
    let disc_target = TargetBuilder::new("disc_2c", 6)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(6))
                .build(),
        )
        .modular_topology(disc_topo)
        .build()
        .unwrap();
    assert!(matches!(
        ModularRouter::route(&circuit, &disc_target, &cfg),
        Err(ModularRoutingError::DisconnectedCoreTopology { .. })
    ));

    // 4. Invalid FgpRoeeConfig fails closed.
    let bad_fgp = FgpRoeeConfig {
        max_oee_iterations: 0,
        ..FgpRoeeConfig::hop_count()
    };
    assert!(matches!(
        FgpRoeePartitioner::partition(&circuit, &target, &bad_fgp),
        Err(ModularRoutingError::InvalidConfig { .. })
    ));
    let bad_decay = FgpRoeeConfig {
        lookahead_decay: -0.2,
        ..FgpRoeeConfig::hop_count()
    };
    assert!(matches!(
        FgpRoeePartitioner::partition(&circuit, &target, &bad_decay),
        Err(ModularRoutingError::InvalidConfig { .. })
    ));
}
