//! Phase 119 (`V4-S06.P119`) tests for `ResourceId::InterCoreLink`, inter-core EPR
//! link-contention scheduling, Explicit Unknown `None`-latency refusal, and independent
//! `ScheduleValidator` sweep-line verification (`ADR-0013`).

use std::f64::consts::PI;

use qcc::gate_signature::ParameterDomain;
use qcc::ir::node::OperationId;
use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;
use qcc::ir::{Circuit, ParameterExpr};
use qcc::routing::{FgpRoeeConfig, HqaConfig, ModularRouter, ModularRoutingConfig};
use qcc::scheduler::{
    schedule_modular_routed_circuit, schedule_modular_transfers, ScheduleError,
    ScheduleValidationError, ScheduleValidator, TimelineLaneKind, TransferRequest,
};
use qcc::target::{
    CoreDescriptor, CoreId, CouplingGraph, Directionality, InterCoreLink, InterCoreLinkKind,
    LinkId, ModularTopology, OperationConnectivity, PhysicalQubitId, ResourceId, ResourceModel,
    Target, TargetBuilder, TargetError, TargetOperationBuilder,
};

fn p(i: u32) -> PhysicalQubitId {
    PhysicalQubitId::new(i)
}

/// Builds a 2-core modular target with `comm_per_core` communication qubits per core,
/// calibrated `{rz, sx, cx}` durations, and configurable link capacity/latency.
fn build_2core_calibrated(
    compute_per_core: usize,
    comm_per_core: usize,
    link_capacity: usize,
    latency_ns: Option<f64>,
    with_gate_durations: bool,
) -> Target {
    let per_core = compute_per_core + comm_per_core;
    let total = 2 * per_core;
    let mut coupling = CouplingGraph::new(total, Directionality::Undirected);
    let mut topo = ModularTopology::new();
    let mut comms = Vec::new();

    for c in 0..2usize {
        let base = c * per_core;
        for o in 0..(per_core - 1) {
            coupling
                .add_edge(p((base + o) as u32), p((base + o + 1) as u32))
                .unwrap();
        }
        let comp: Vec<_> = (0..compute_per_core)
            .map(|i| p((base + i) as u32))
            .collect();
        let cm: Vec<_> = (0..comm_per_core)
            .map(|i| p((base + compute_per_core + i) as u32))
            .collect();
        topo.add_core(CoreDescriptor::new(
            CoreId::new(c as u32),
            format!("core_{c}"),
            comp,
            cm.clone(),
        ));
        comms.push(cm);
    }

    let mut link = InterCoreLink::new(
        LinkId::new(0),
        CoreId::new(0),
        CoreId::new(1),
        comms[0].iter().copied(),
        comms[1].iter().copied(),
        InterCoreLinkKind::EprPair,
        link_capacity,
    );
    if let Some(lat) = latency_ns {
        link = link.with_latency_ns(lat);
    }
    topo.add_link(link);

    let edges: Vec<_> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();

    let mut rz = TargetOperationBuilder::new("rz", 1)
        .parameter_domains(vec![ParameterDomain::Angle4Pi])
        .connectivity(OperationConnectivity::all_single_qubits(total));
    let mut sx = TargetOperationBuilder::new("sx", 1)
        .connectivity(OperationConnectivity::all_single_qubits(total));
    let mut cx = TargetOperationBuilder::new("cx", 2)
        .connectivity(OperationConnectivity::undirected_two_qubit(edges));
    if with_gate_durations {
        rz = rz.duration(0.0);
        sx = sx.duration(35.0);
        cx = cx.duration(200.0);
    }

    let res = ResourceModel::from_modular_topology(&topo);
    TargetBuilder::new("mod_2c_cal", total)
        .add_operation(rz.build())
        .add_operation(sx.build())
        .add_operation(cx.build())
        .modular_topology(topo)
        .resources(res)
        .build()
        .unwrap()
}

fn build_4core_calibrated(
    compute_per_core: usize,
    link_capacity: usize,
    latencies: [Option<f64>; 4],
) -> Target {
    let per_core = compute_per_core + 1;
    let total = 4 * per_core;
    let mut coupling = CouplingGraph::new(total, Directionality::Undirected);
    let mut topo = ModularTopology::new();
    let mut comms = Vec::new();

    for c in 0..4usize {
        let base = c * per_core;
        for o in 0..(per_core - 1) {
            coupling
                .add_edge(p((base + o) as u32), p((base + o + 1) as u32))
                .unwrap();
        }
        let comp: Vec<_> = (0..compute_per_core)
            .map(|i| p((base + i) as u32))
            .collect();
        let cm = p((base + compute_per_core) as u32);
        topo.add_core(CoreDescriptor::new(
            CoreId::new(c as u32),
            format!("core_{c}"),
            comp,
            [cm],
        ));
        comms.push(cm);
    }

    for (id, (a, b)) in [(0usize, 1usize), (1, 2), (2, 3), (3, 0)]
        .into_iter()
        .enumerate()
    {
        let mut link = InterCoreLink::new(
            LinkId::new(id as u32),
            CoreId::new(a as u32),
            CoreId::new(b as u32),
            [comms[a]],
            [comms[b]],
            InterCoreLinkKind::EprPair,
            link_capacity,
        );
        if let Some(lat) = latencies[id] {
            link = link.with_latency_ns(lat);
        }
        topo.add_link(link);
    }

    let edges: Vec<_> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();
    let res = ResourceModel::from_modular_topology(&topo);
    TargetBuilder::new("mod_4c_cal", total)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(total))
                .duration(0.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(total))
                .duration(35.0)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .duration(200.0)
                .build(),
        )
        .modular_topology(topo)
        .resources(res)
        .build()
        .unwrap()
}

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
            let theta = PI / (1usize << (j - i)) as f64;
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(j)],
                vec![ParameterExpr::constant(theta / 2.0)],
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
                vec![ParameterExpr::constant(-theta / 2.0)],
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
                vec![ParameterExpr::constant(theta / 2.0)],
            ))
            .unwrap();
        }
    }
    c
}

fn make_native_qaoa(n: usize, layers: usize) -> Circuit {
    let mut c = Circuit::new(format!("qaoa_{n}_{layers}"));
    c.add_quantum_register("q", n).unwrap();
    for q in 0..n {
        push_native_h(&mut c, q);
    }
    for _ in 0..layers {
        for q in 0..n {
            let next = (q + 1) % n;
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(q), QubitId(next)],
                vec![],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "rz",
                vec![QubitId(next)],
                vec![ParameterExpr::constant(0.3)],
            ))
            .unwrap();
            c.add_operation(Operation::custom_gate(
                "cx",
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
    c
}

#[test]
fn test_resource_id_inter_core_link_validation_and_lane() {
    let res = ResourceId::InterCoreLink(3);
    assert_eq!(res.to_string(), "inter_core_link:3");
    let lane = TimelineLaneKind::InterCoreLink(3);
    assert_eq!(lane.id_string(), "inter_core_link_3");
    assert_eq!(lane.display_label(), "Inter-Core Link 3");

    // Unknown LinkId on modular target must fail closed.
    let mut bad_res = ResourceModel::new();
    bad_res.set_capacity(ResourceId::InterCoreLink(99), 1);
    let base = build_2core_calibrated(2, 1, 1, Some(100.0), true);
    let err = TargetBuilder::new("bad_link_res", base.num_qubits())
        .add_operation(base.operation("rz").unwrap().clone())
        .modular_topology(base.modular_topology().unwrap().clone())
        .resources(bad_res)
        .build()
        .unwrap_err();
    assert!(matches!(err, TargetError::InvalidResourceModel { .. }));

    // InterCoreLink on non-modular target must fail closed.
    let mut mono_bad_res = ResourceModel::new();
    mono_bad_res.set_capacity(ResourceId::InterCoreLink(0), 1);
    let err2 = TargetBuilder::new("mono_bad_link", 2)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(2))
                .build(),
        )
        .resources(mono_bad_res)
        .build()
        .unwrap_err();
    assert!(matches!(err2, TargetError::InvalidResourceModel { .. }));
}

#[test]
fn test_contention_capacity_1_vs_2_and_comm_qubit_collision() {
    let validator = ScheduleValidator::new();

    // 1. Capacity = 1 with 2 independent transfers on distinct comm pairs -> strictly serialized.
    // Core 0: compute=[0,1], comm=[2,3]; Core 1: compute=[4,5], comm=[6,7].
    let t_cap1 = build_2core_calibrated(2, 2, 1, Some(100.0), true);
    let reqs_2 = vec![
        TransferRequest {
            op_id: OperationId(1),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(2),
            comm_dst: p(6),
            logical_qubit: QubitId(0),
            predecessors: vec![],
        },
        TransferRequest {
            op_id: OperationId(2),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(3),
            comm_dst: p(7),
            logical_qubit: QubitId(1),
            predecessors: vec![],
        },
    ];
    let s1 = schedule_modular_transfers(&reqs_2, &t_cap1).unwrap();
    assert_eq!(s1.transfers[0].start_time_ns, 0.0);
    assert_eq!(s1.transfers[0].end_time_ns, 100.0);
    assert_eq!(s1.transfers[1].start_time_ns, 100.0);
    assert_eq!(s1.transfers[1].end_time_ns, 200.0);
    assert_eq!(s1.total_link_contention_delay_ns, 100.0);
    assert_eq!(s1.makespan_ns, 200.0);
    assert_eq!(s1.peak_link_utilization[&LinkId::new(0)], 1);
    assert!(validator.validate_modular_schedule(&s1, &t_cap1).is_valid);

    // 2. Capacity = 2 with 3 independent transfers on distinct comm pairs -> 2 parallel, 3rd waits.
    let t_cap2 = build_2core_calibrated(2, 3, 2, Some(100.0), true);
    // Core 0: compute=[0,1], comm=[2,3,4]; Core 1: compute=[5,6], comm=[7,8,9].
    let reqs_3 = vec![
        TransferRequest {
            op_id: OperationId(1),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(2),
            comm_dst: p(7),
            logical_qubit: QubitId(0),
            predecessors: vec![],
        },
        TransferRequest {
            op_id: OperationId(2),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(3),
            comm_dst: p(8),
            logical_qubit: QubitId(1),
            predecessors: vec![],
        },
        TransferRequest {
            op_id: OperationId(3),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(4),
            comm_dst: p(9),
            logical_qubit: QubitId(2),
            predecessors: vec![],
        },
    ];
    let s2 = schedule_modular_transfers(&reqs_3, &t_cap2).unwrap();
    assert_eq!(s2.transfers[0].start_time_ns, 0.0);
    assert_eq!(s2.transfers[1].start_time_ns, 0.0);
    assert_eq!(s2.transfers[2].start_time_ns, 100.0);
    assert_eq!(s2.transfers[2].end_time_ns, 200.0);
    assert_eq!(s2.total_link_contention_delay_ns, 100.0);
    assert_eq!(s2.makespan_ns, 200.0);
    assert_eq!(s2.peak_link_utilization[&LinkId::new(0)], 2);
    assert!(validator.validate_modular_schedule(&s2, &t_cap2).is_valid);

    // 3. Capacity = 4, shared comm_src qubit -> MUST still serialize on qubit exclusivity!
    let t_cap4 = build_2core_calibrated(2, 2, 4, Some(100.0), true);
    let reqs_shared_q = vec![
        TransferRequest {
            op_id: OperationId(1),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(2),
            comm_dst: p(6),
            logical_qubit: QubitId(0),
            predecessors: vec![],
        },
        TransferRequest {
            op_id: OperationId(2),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(2),
            comm_dst: p(7),
            logical_qubit: QubitId(1),
            predecessors: vec![],
        },
    ];
    let s3 = schedule_modular_transfers(&reqs_shared_q, &t_cap4).unwrap();
    assert_eq!(s3.transfers[0].start_time_ns, 0.0);
    assert_eq!(s3.transfers[1].start_time_ns, 100.0);
    assert_eq!(s3.makespan_ns, 200.0);
    assert!(validator.validate_modular_schedule(&s3, &t_cap4).is_valid);

    eprintln!(
        "[P119 Contention] cap1=[0..100, 100..200] peak={} | cap2=[0..100, 0..100, 100..200] peak={} | shared_q_cap4=[0..100, 100..200]",
        s1.peak_link_utilization[&LinkId::new(0)],
        s2.peak_link_utilization[&LinkId::new(0)]
    );
}

#[test]
fn test_unknown_duration_refusal_and_partial_calibration() {
    let validator = ScheduleValidator::new();

    // 1. Missing link latency_ns -> ScheduleError::UnknownDuration.
    let uncal_link = build_2core_calibrated(2, 1, 1, None, true);
    let req = vec![TransferRequest {
        op_id: OperationId(1),
        slice_index: 1,
        link_id: LinkId::new(0),
        comm_src: p(2),
        comm_dst: p(5),
        logical_qubit: QubitId(0),
        predecessors: vec![],
    }];
    assert!(matches!(
        schedule_modular_transfers(&req, &uncal_link),
        Err(ScheduleError::UnknownDuration { .. })
    ));

    // 2. Explicit Some(0.0) latency IS allowed when explicitly declared.
    let zero_lat = build_2core_calibrated(2, 1, 1, Some(0.0), true);
    let s_zero = schedule_modular_transfers(&req, &zero_lat).unwrap();
    assert_eq!(s_zero.makespan_ns, 0.0);
    assert!(
        validator
            .validate_modular_schedule(&s_zero, &zero_lat)
            .is_valid
    );

    // 3. Partial calibration: link 0 calibrated, link 1 uncalibrated.
    //    Unused link 1 must NOT block scheduling link 0; using link 1 MUST fail closed.
    let partial_4c = build_4core_calibrated(2, 1, [Some(120.0), None, Some(120.0), Some(120.0)]);
    let req_link0 = vec![TransferRequest {
        op_id: OperationId(1),
        slice_index: 1,
        link_id: LinkId::new(0),
        comm_src: p(2),
        comm_dst: p(5),
        logical_qubit: QubitId(0),
        predecessors: vec![],
    }];
    assert!(schedule_modular_transfers(&req_link0, &partial_4c).is_ok());

    let req_link1 = vec![TransferRequest {
        op_id: OperationId(2),
        slice_index: 1,
        link_id: LinkId::new(1),
        comm_src: p(5),
        comm_dst: p(8),
        logical_qubit: QubitId(1),
        predecessors: vec![],
    }];
    assert!(matches!(
        schedule_modular_transfers(&req_link1, &partial_4c),
        Err(ScheduleError::UnknownDuration { .. })
    ));

    // 4. Missing intra-core gate duration in schedule_modular_routed_circuit -> UnknownDuration.
    let no_gate_dur = build_2core_calibrated(2, 1, 1, Some(100.0), false);
    let ghz = make_native_ghz(4);
    let routed = ModularRouter::route(
        &ghz,
        &no_gate_dur,
        &ModularRoutingConfig::hqa(HqaConfig::hop_count()),
    )
    .unwrap();
    assert!(matches!(
        schedule_modular_routed_circuit(&routed, &no_gate_dur),
        Err(ScheduleError::UnknownDuration { .. })
    ));
}

#[test]
fn test_validator_fault_injections_4_of_4_caught() {
    let validator = ScheduleValidator::new();
    let t_cap1 = build_2core_calibrated(2, 2, 1, Some(100.0), true);
    let reqs = vec![
        TransferRequest {
            op_id: OperationId(1),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(2),
            comm_dst: p(6),
            logical_qubit: QubitId(0),
            predecessors: vec![],
        },
        TransferRequest {
            op_id: OperationId(2),
            slice_index: 1,
            link_id: LinkId::new(0),
            comm_src: p(3),
            comm_dst: p(7),
            logical_qubit: QubitId(1),
            predecessors: vec![OperationId(1)],
        },
    ];
    let valid = schedule_modular_transfers(&reqs, &t_cap1).unwrap();
    assert!(
        validator
            .validate_modular_schedule(&valid, &t_cap1)
            .is_valid
    );

    // Fault 1: Over-capacity overlap (2 transfers forced into [0, 100) on cap=1 link).
    let mut f1 = valid.clone();
    f1.transfers[1].start_time_ns = 0.0;
    f1.transfers[1].end_time_ns = 100.0;
    f1.operations[1].start_time = 0.0;
    f1.operations[1].end_time = 100.0;
    let r1 = validator.validate_modular_schedule(&f1, &t_cap1);
    assert!(!r1.is_valid);
    assert!(r1
        .violations
        .iter()
        .any(|v| matches!(v, ScheduleValidationError::CapacityExceeded { .. })));

    // Fault 2: Communication-qubit collision.
    let mut f2 = valid.clone();
    f2.transfers[1].comm_src = p(2);
    f2.transfers[1].start_time_ns = 20.0;
    f2.transfers[1].end_time_ns = 120.0;
    f2.operations[1].operands = vec![p(2), p(7)];
    f2.operations[1].start_time = 20.0;
    f2.operations[1].end_time = 120.0;
    let r2 = validator.validate_modular_schedule(&f2, &t_cap1);
    assert!(!r2.is_valid);
    assert!(r2
        .violations
        .iter()
        .any(|v| matches!(v, ScheduleValidationError::QubitCollision { .. })));

    // Fault 3: Link duration mismatch (50ns vs declared 100ns).
    let mut f3 = valid.clone();
    f3.transfers[0].duration_ns = 50.0;
    f3.transfers[0].end_time_ns = 50.0;
    let r3 = validator.validate_modular_schedule(&f3, &t_cap1);
    assert!(!r3.is_valid);
    assert!(r3
        .violations
        .iter()
        .any(|v| matches!(v, ScheduleValidationError::DurationMismatch { .. })));

    // Fault 4: Predecessor inversion (op 2 starts at 50ns before pred op 1 ends at 100ns).
    let mut f4 = valid.clone();
    f4.transfers[1].start_time_ns = 50.0;
    f4.transfers[1].end_time_ns = 150.0;
    f4.operations[1].start_time = 50.0;
    f4.operations[1].end_time = 150.0;
    let r4 = validator.validate_modular_schedule(&f4, &t_cap1);
    assert!(!r4.is_valid);
    assert!(r4
        .violations
        .iter()
        .any(|v| matches!(v, ScheduleValidationError::PredecessorViolation { .. })));

    eprintln!("[P119 Faults] Caught 4/4 validator faults (CapacityExceeded, QubitCollision, DurationMismatch, PredecessorViolation)");
}

#[test]
fn test_end_to_end_modular_route_schedule_validate_2c_and_4c() {
    let validator = ScheduleValidator::new();
    let t2 = build_2core_calibrated(3, 1, 1, Some(150.0), true); // 8 phys, 6 compute
    let t4 = build_4core_calibrated(2, 1, [Some(120.0), Some(150.0), Some(120.0), Some(200.0)]); // 12 phys, 8 compute

    let cases = [
        ("2c_ghz6", &t2, make_native_ghz(6)),
        ("2c_qft6", &t2, make_native_qft(6)),
        ("2c_qaoa6", &t2, make_native_qaoa(6, 2)),
        ("4c_ghz8", &t4, make_native_ghz(8)),
        ("4c_qaoa8", &t4, make_native_qaoa(8, 1)),
    ];

    for (label, target, circuit) in cases {
        for (pname, cfg) in [
            ("hqa", ModularRoutingConfig::hqa(HqaConfig::hop_count())),
            (
                "fgp_roee",
                ModularRoutingConfig::fgp_roee(FgpRoeeConfig::hop_count()),
            ),
        ] {
            let routed = ModularRouter::route(&circuit, target, &cfg).unwrap();
            let sched1 = schedule_modular_routed_circuit(&routed, target).unwrap();
            let sched2 = schedule_modular_routed_circuit(&routed, target).unwrap();
            assert_eq!(sched1, sched2, "schedule must be deterministic");

            let report = validator.validate_modular_schedule(&sched1, target);
            assert!(
                report.is_valid,
                "{label} ({pname}) failed ScheduleValidator: {:?}",
                report.violations
            );

            eprintln!(
                "[P119 E2E] {label:8} {pname:8}: ops={:3} xfers={:2} makespan={:7.1}ns cont_delay={:6.1}ns peak={:?}",
                sched1.operations.len(),
                sched1.transfers.len(),
                sched1.makespan_ns,
                sched1.total_link_contention_delay_ns,
                sched1.peak_link_utilization.values().copied().collect::<Vec<_>>()
            );
        }
    }
}
