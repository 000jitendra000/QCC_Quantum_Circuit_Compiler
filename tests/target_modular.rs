//! Phase 116 (`V4-S06.P116`) tests for `ModularTopology` and `modular_multi_core_target` (`ADR-0013`).

use qcc::gate_signature::ParameterDomain;
use qcc::target::{
    modular_multi_core_target, CoreDescriptor, CoreId, CoreQubitRole, CouplingGraph,
    Directionality, InterCoreLink, InterCoreLinkKind, LinkId, ModularTopology,
    OperationConnectivity, PhysicalQubitId, Target, TargetError, TargetOperationBuilder,
};

fn p(i: u32) -> PhysicalQubitId {
    PhysicalQubitId::new(i)
}

fn minimal_monolithic_target(num_qubits: usize) -> Target {
    Target::builder("mono_test", num_qubits)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_qubits))
                .build(),
        )
        .build()
        .unwrap()
}

fn valid_2core_topology() -> ModularTopology {
    let mut topo = ModularTopology::new();
    topo.add_core(CoreDescriptor::new(
        CoreId::new(0),
        "core_0",
        [p(0), p(1)],
        [p(2)],
    ));
    topo.add_core(CoreDescriptor::new(
        CoreId::new(1),
        "core_1",
        [p(3), p(4)],
        [p(5)],
    ));
    topo.add_link(InterCoreLink::new(
        LinkId::new(0),
        CoreId::new(0),
        CoreId::new(1),
        [p(2)],
        [p(5)],
        InterCoreLinkKind::EprPair,
        1,
    ));
    topo
}

#[test]
fn test_monolithic_target_omits_modular_topology_json() {
    let target = minimal_monolithic_target(4);
    assert!(!target.is_modular());
    assert!(target.modular_topology().is_none());

    let json = target.to_json().unwrap();
    assert!(!json.contains("modular_topology"));
    assert!(!json.contains("zoned_architecture"));

    let roundtrip = Target::from_json(&json).unwrap();
    assert_eq!(target, roundtrip);
}

#[test]
fn test_valid_modular_topology_queries_and_serde_roundtrip() {
    let topo = valid_2core_topology();
    let target = minimal_monolithic_target(6).with_modular_topology(topo.clone());
    target.validate().unwrap();

    assert!(target.is_modular());
    let m = target.modular_topology().unwrap();
    assert_eq!(m.core_count(), 2);
    assert_eq!(m.link_count(), 1);
    assert_eq!(m.total_compute_qubits(), 4);
    assert_eq!(m.total_communication_qubits(), 2);

    assert_eq!(m.core_of(p(0)), Some(CoreId::new(0)));
    assert_eq!(m.core_of(p(5)), Some(CoreId::new(1)));
    assert_eq!(m.core_of(p(9)), None);

    assert_eq!(m.qubit_role(p(1)), Some(CoreQubitRole::Compute));
    assert!(m.is_compute_qubit(p(1)));
    assert!(!m.is_communication_qubit(p(1)));

    assert_eq!(m.qubit_role(p(2)), Some(CoreQubitRole::Communication));
    assert!(m.is_communication_qubit(p(2)));
    assert!(!m.is_compute_qubit(p(2)));

    assert!(m.is_intra_core_pair(p(0), p(2)));
    assert!(!m.is_intra_core_pair(p(0), p(3)));
    assert_eq!(
        m.inter_core_pair(p(0), p(3)),
        Some((CoreId::new(0), CoreId::new(1)))
    );
    assert_eq!(m.inter_core_pair(p(0), p(1)), None);

    assert_eq!(m.links_between(CoreId::new(0), CoreId::new(1)).len(), 1);
    assert_eq!(m.links_between(CoreId::new(1), CoreId::new(0)).len(), 1);

    // Explicit Unknown Principle: missing latency/error stay None and omitted from JSON.
    let link = &m.links[&LinkId::new(0)];
    assert_eq!(link.latency_ns, None);
    assert_eq!(link.error_estimate, None);

    let json1 = target.to_json().unwrap();
    assert!(json1.contains("modular_topology"));
    assert!(!json1.contains("latency_ns"));
    assert!(!json1.contains("error_estimate"));

    let roundtrip = Target::from_json(&json1).unwrap();
    assert_eq!(target, roundtrip);
    let json2 = roundtrip.to_json().unwrap();
    assert_eq!(json1, json2);
}

#[test]
fn test_modular_presets_2_4_8_cores_and_isolation() {
    for (num_cores, expected_links) in [(2usize, 1usize), (4, 4), (8, 8)] {
        let target = modular_multi_core_target(num_cores, 3, 1, 2).unwrap();
        assert_eq!(target.num_qubits(), num_cores * 4);
        assert!(target.is_modular());
        assert!(!target.is_zoned());

        let m = target.modular_topology().unwrap();
        assert_eq!(m.core_count(), num_cores);
        assert_eq!(m.link_count(), expected_links);
        assert_eq!(m.total_compute_qubits(), num_cores * 3);
        assert_eq!(m.total_communication_qubits(), num_cores);

        let coupling = target.combined_coupling_graph();
        m.validate_coupling_isolation(&coupling).unwrap();

        for link in m.links.values() {
            assert_eq!(link.capacity, 2);
            assert_eq!(link.kind, InterCoreLinkKind::EprPair);
            assert_eq!(link.latency_ns, None);
            assert_eq!(link.error_estimate, None);
        }

        // JSON round-trip stays valid and deterministic.
        let rt = Target::from_json(&target.to_json().unwrap()).unwrap();
        assert_eq!(target, rt);
    }

    // Invalid preset args fail closed.
    assert!(matches!(
        modular_multi_core_target(0, 2, 1, 1),
        Err(TargetError::InvalidModularTopology { .. })
    ));
    assert!(matches!(
        modular_multi_core_target(2, 0, 1, 1),
        Err(TargetError::InvalidModularTopology { .. })
    ));
    assert!(matches!(
        modular_multi_core_target(2, 2, 0, 1),
        Err(TargetError::InvalidModularTopology { .. })
    ));
    assert!(matches!(
        modular_multi_core_target(2, 2, 1, 0),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // Single-core modular target requires zero links and zero comm qubits.
    let single = modular_multi_core_target(1, 3, 0, 0).unwrap();
    assert_eq!(single.modular_topology().unwrap().link_count(), 0);
}

#[test]
fn test_coupling_isolation_catches_cross_core_edge() {
    let topo = valid_2core_topology();
    let mut coupling = CouplingGraph::new(6, Directionality::Undirected);
    coupling.add_edge(p(0), p(1)).unwrap();
    coupling.add_edge(p(3), p(4)).unwrap();
    topo.validate_coupling_isolation(&coupling).unwrap();

    coupling.add_edge(p(2), p(5)).unwrap();
    let err = topo.validate_coupling_isolation(&coupling).unwrap_err();
    assert!(matches!(err, TargetError::InvalidModularTopology { .. }));
    assert!(err.to_string().contains("crosses core boundary"));
}

#[test]
fn test_modular_topology_fail_closed_rejections() {
    // 1. Empty topology
    assert!(matches!(
        ModularTopology::new().validate(2),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 2. Core map key mismatch
    let mut t = valid_2core_topology();
    let c1 = t.cores.remove(&CoreId::new(1)).unwrap();
    t.cores.insert(CoreId::new(9), c1);
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 3. Empty core
    let mut t = valid_2core_topology();
    t.cores
        .get_mut(&CoreId::new(0))
        .unwrap()
        .compute_qubits
        .clear();
    t.cores
        .get_mut(&CoreId::new(0))
        .unwrap()
        .communication_qubits
        .clear();
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 4. Qubit in both compute and communication
    let mut t = valid_2core_topology();
    t.cores
        .get_mut(&CoreId::new(0))
        .unwrap()
        .communication_qubits
        .insert(p(0));
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 5. Duplicate qubit across two cores
    let mut t = valid_2core_topology();
    t.cores
        .get_mut(&CoreId::new(1))
        .unwrap()
        .compute_qubits
        .insert(p(0));
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 6. Out-of-bounds qubit
    assert!(matches!(
        valid_2core_topology().validate(5),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 7. Unassigned qubit (incomplete partition)
    assert!(matches!(
        valid_2core_topology().validate(7),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 8. Link map key mismatch
    let mut t = valid_2core_topology();
    let l0 = t.links.remove(&LinkId::new(0)).unwrap();
    t.links.insert(LinkId::new(42), l0);
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 9. Self-link
    let mut t = valid_2core_topology();
    t.links.get_mut(&LinkId::new(0)).unwrap().core_b = CoreId::new(0);
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 10. Unknown core referenced by link
    let mut t = valid_2core_topology();
    t.links.get_mut(&LinkId::new(0)).unwrap().core_b = CoreId::new(99);
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 11. Zero link capacity
    let mut t = valid_2core_topology();
    t.links.get_mut(&LinkId::new(0)).unwrap().capacity = 0;
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 12. Empty link endpoint set
    let mut t = valid_2core_topology();
    t.links
        .get_mut(&LinkId::new(0))
        .unwrap()
        .endpoints_a
        .clear();
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 13. Compute qubit used as link endpoint
    let mut t = valid_2core_topology();
    t.links
        .get_mut(&LinkId::new(0))
        .unwrap()
        .endpoints_a
        .insert(p(0));
    assert!(matches!(
        t.validate(6),
        Err(TargetError::InvalidModularTopology { .. })
    ));

    // 14. Invalid latency_ns (negative / NaN / Inf)
    for bad_lat in [-1.0, f64::NAN, f64::INFINITY] {
        let mut t = valid_2core_topology();
        t.links.get_mut(&LinkId::new(0)).unwrap().latency_ns = Some(bad_lat);
        assert!(matches!(
            t.validate(6),
            Err(TargetError::InvalidModularTopology { .. })
        ));
    }

    // 15. Invalid error_estimate (< 0 / > 1 / NaN)
    for bad_err in [-0.01, 1.01, f64::NAN] {
        let mut t = valid_2core_topology();
        t.links.get_mut(&LinkId::new(0)).unwrap().error_estimate = Some(bad_err);
        assert!(matches!(
            t.validate(6),
            Err(TargetError::InvalidModularTopology { .. })
        ));
    }

    // 16. Valid optional calibration values accepted & Target::from_json rejects invalid payload.
    let mut valid_cal = valid_2core_topology();
    let link = valid_cal.links.get_mut(&LinkId::new(0)).unwrap();
    link.latency_ns = Some(150.0);
    link.error_estimate = Some(0.015);
    valid_cal.validate(6).unwrap();

    let mut invalid_target =
        minimal_monolithic_target(6).with_modular_topology(valid_2core_topology());
    invalid_target
        .modular_topology
        .as_mut()
        .unwrap()
        .links
        .get_mut(&LinkId::new(0))
        .unwrap()
        .capacity = 0;
    let bad_json = serde_json::to_string(&invalid_target).unwrap();
    assert!(matches!(
        Target::from_json(&bad_json),
        Err(TargetError::InvalidModularTopology { .. })
    ));
}
