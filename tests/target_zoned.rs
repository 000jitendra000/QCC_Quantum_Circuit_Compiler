//! Phase 116 (`V4-S06.P116`) tests for `ZonedArchitecture` and `zoned_neutral_atom_target` (`ADR-0013`).

use qcc::gate_signature::ParameterDomain;
use qcc::target::{
    zoned_neutral_atom_target, AodConstraints, OperationConnectivity, PhysicalQubitId,
    SiteCoordinate, Target, TargetError, TargetOperationBuilder, ZoneDescriptor, ZoneId, ZoneKind,
    ZoneRect, ZonedArchitecture,
};

fn p(i: u32) -> PhysicalQubitId {
    PhysicalQubitId::new(i)
}

fn minimal_monolithic_target(num_qubits: usize) -> Target {
    Target::builder("mono_zoned_test", num_qubits)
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

fn valid_zoned_arch() -> ZonedArchitecture {
    let mut z = ZonedArchitecture::new().with_aod(AodConstraints::strict_non_crossing(3, 4));
    z.add_zone(
        ZoneDescriptor::new(ZoneId::new(0), "storage_0", ZoneKind::Storage, [p(0), p(1)])
            .with_bounds(ZoneRect::new(0.0, 0.0, 20.0, 10.0))
            .with_capacity(4),
    );
    z.add_zone(
        ZoneDescriptor::new(
            ZoneId::new(1),
            "entangling_0",
            ZoneKind::Entangling,
            [p(2), p(3)],
        )
        .with_bounds(ZoneRect::new(0.0, 10.0, 20.0, 20.0)) // touching y=10.0 edge allowed
        .with_capacity(2),
    );
    z.add_zone(
        ZoneDescriptor::new(ZoneId::new(2), "readout_0", ZoneKind::Readout, [p(4)])
            .with_bounds(ZoneRect::new(0.0, 20.0, 20.0, 30.0))
            .with_capacity(2),
    );
    z.set_site_coordinate(p(0), SiteCoordinate::new(5.0, 5.0));
    z.set_site_coordinate(p(1), SiteCoordinate::new(15.0, 5.0));
    z.set_site_coordinate(p(2), SiteCoordinate::new(5.0, 15.0));
    z.set_site_coordinate(p(3), SiteCoordinate::new(15.0, 15.0));
    z.set_site_coordinate(p(4), SiteCoordinate::new(10.0, 25.0));
    z
}

#[test]
fn test_valid_zoned_architecture_queries_and_serde_roundtrip() {
    let z = valid_zoned_arch();
    let target = minimal_monolithic_target(5).with_zoned_architecture(z);
    target.validate().unwrap();

    assert!(target.is_zoned());
    assert!(!target.is_modular());
    let za = target.zoned_architecture().unwrap();
    assert_eq!(za.zone_count(), 3);
    assert!(za.is_multi_zone());
    assert_eq!(za.zone_of(p(0)), Some(ZoneId::new(0)));
    assert_eq!(za.zone_of(p(3)), Some(ZoneId::new(1)));
    assert_eq!(za.zone_of(p(4)), Some(ZoneId::new(2)));
    assert_eq!(za.zones_of_kind(ZoneKind::Entangling).len(), 1);
    assert_eq!(za.storage_sites().len(), 2);
    assert_eq!(za.entangling_sites().len(), 2);
    assert_eq!(za.readout_sites().len(), 1);

    // Explicit Unknown Principle: optional durations, spacing, speed stay None and omitted.
    assert_eq!(za.entangling_duration_ns, None);
    assert_eq!(za.shuttle_transfer_duration_ns, None);
    let aod = za.aod.as_ref().unwrap();
    assert_eq!(aod.min_spacing_um, None);
    assert_eq!(aod.max_shuttling_speed_um_per_us, None);

    let json1 = target.to_json().unwrap();
    assert!(json1.contains("zoned_architecture"));
    assert!(!json1.contains("modular_topology"));
    assert!(!json1.contains("entangling_duration_ns"));
    assert!(!json1.contains("min_spacing_um"));

    let rt = Target::from_json(&json1).unwrap();
    assert_eq!(target, rt);
    assert_eq!(json1, rt.to_json().unwrap());
}

#[test]
fn test_zoned_neutral_atom_preset_and_invalid_args() {
    let target = zoned_neutral_atom_target(6, 4, 2).unwrap();
    assert_eq!(target.num_qubits(), 12);
    assert!(target.is_zoned());
    assert!(!target.is_modular());

    let za = target.zoned_architecture().unwrap();
    assert_eq!(za.zone_count(), 3);
    assert_eq!(za.storage_sites().len(), 6);
    assert_eq!(za.entangling_sites().len(), 4);
    assert_eq!(za.readout_sites().len(), 2);
    assert_eq!(za.site_coordinates.len(), 12);
    assert_eq!(za.entangling_duration_ns, None);
    assert_eq!(za.shuttle_transfer_duration_ns, None);

    let rt = Target::from_json(&target.to_json().unwrap()).unwrap();
    assert_eq!(target, rt);

    // Invalid preset args fail closed.
    assert!(matches!(
        zoned_neutral_atom_target(0, 2, 1),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));
    assert!(matches!(
        zoned_neutral_atom_target(2, 1, 1),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));
    assert!(matches!(
        zoned_neutral_atom_target(2, 2, 0),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));
}

#[test]
fn test_zoned_architecture_fail_closed_rejections() {
    // 1. Empty zones
    assert!(matches!(
        ZonedArchitecture::new().validate(4),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 2. Zone map key mismatch
    let mut z = valid_zoned_arch();
    let z0 = z.zones.remove(&ZoneId::new(0)).unwrap();
    z.zones.insert(ZoneId::new(7), z0);
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 3. Zero capacity
    let mut z = valid_zoned_arch();
    z.zones.get_mut(&ZoneId::new(2)).unwrap().capacity = Some(0);
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 4. Over-capacity zone
    let mut z = valid_zoned_arch();
    z.zones.get_mut(&ZoneId::new(0)).unwrap().capacity = Some(1);
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 5. Degenerate / inverted / NaN ZoneRect
    for bad_rect in [
        ZoneRect::new(10.0, 0.0, 10.0, 5.0),
        ZoneRect::new(0.0, 5.0, 10.0, 2.0),
        ZoneRect::new(f64::NAN, 0.0, 10.0, 5.0),
    ] {
        let mut z = valid_zoned_arch();
        z.zones.get_mut(&ZoneId::new(0)).unwrap().bounds = Some(bad_rect);
        assert!(matches!(
            z.validate(5),
            Err(TargetError::InvalidZonedArchitecture { .. })
        ));
    }

    // 6. Strictly overlapping zone interiors
    let mut z = valid_zoned_arch();
    z.zones.get_mut(&ZoneId::new(1)).unwrap().bounds = Some(ZoneRect::new(5.0, 9.0, 15.0, 19.0));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 7. Duplicate home-zone site assignment
    let mut z = valid_zoned_arch();
    z.zones.get_mut(&ZoneId::new(1)).unwrap().sites.insert(p(0));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 8. Out-of-bounds site qubit
    assert!(matches!(
        valid_zoned_arch().validate(4),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 9. Coordinate outside home zone bounds
    let mut z = valid_zoned_arch();
    z.set_site_coordinate(p(0), SiteCoordinate::new(25.0, 5.0));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 10. Non-finite site coordinate
    let mut z = valid_zoned_arch();
    z.set_site_coordinate(p(0), SiteCoordinate::new(f64::INFINITY, 5.0));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 11. Invalid AOD dimensions / spacing / speed
    let mut z = valid_zoned_arch();
    z.aod = Some(AodConstraints::strict_non_crossing(0, 4));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    let mut z = valid_zoned_arch();
    z.aod = Some(AodConstraints::strict_non_crossing(3, 4).with_min_spacing_um(0.0));
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    let mut z = valid_zoned_arch();
    z.aod = Some(
        AodConstraints::strict_non_crossing(3, 4).with_max_shuttling_speed_um_per_us(f64::NAN),
    );
    assert!(matches!(
        z.validate(5),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));

    // 12. Invalid optional durations
    for bad_dur in [-0.1, f64::NAN, f64::INFINITY] {
        let mut z = valid_zoned_arch();
        z.entangling_duration_ns = Some(bad_dur);
        assert!(matches!(
            z.validate(5),
            Err(TargetError::InvalidZonedArchitecture { .. })
        ));

        let mut z = valid_zoned_arch();
        z.shuttle_transfer_duration_ns = Some(bad_dur);
        assert!(matches!(
            z.validate(5),
            Err(TargetError::InvalidZonedArchitecture { .. })
        ));
    }

    // 13. Valid optional durations/spacing/speed pass & from_json rejects invalid payload.
    let mut z_ok = valid_zoned_arch();
    z_ok.aod = Some(
        AodConstraints::strict_non_crossing(3, 4)
            .with_min_spacing_um(2.0)
            .with_max_shuttling_speed_um_per_us(0.5),
    );
    z_ok.entangling_duration_ns = Some(200.0);
    z_ok.shuttle_transfer_duration_ns = Some(5000.0);
    z_ok.validate(5).unwrap();

    let mut bad_target = minimal_monolithic_target(5).with_zoned_architecture(valid_zoned_arch());
    bad_target
        .zoned_architecture
        .as_mut()
        .unwrap()
        .zones
        .get_mut(&ZoneId::new(0))
        .unwrap()
        .capacity = Some(0);
    let bad_json = serde_json::to_string(&bad_target).unwrap();
    assert!(matches!(
        Target::from_json(&bad_json),
        Err(TargetError::InvalidZonedArchitecture { .. })
    ));
}
