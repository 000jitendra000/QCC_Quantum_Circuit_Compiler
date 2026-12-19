use qcc::target::{
    heavy_hex_127, heavy_hex_133, heavy_hex_156, heavy_hex_27, heavy_hex_65,
    heron_line_5_fractional, MetricKind, MetricValue, PhysicalQubitId, Provenance,
    QubitCalibration, TargetCalibration, TargetError, TupleCalibration,
};
use std::collections::BTreeSet;

fn declared_ops() -> BTreeSet<qcc::target::TargetOpId> {
    ["rz", "sx", "cx"]
        .into_iter()
        .map(qcc::target::TargetOpId::new)
        .collect()
}

#[test]
fn test_metric_value_provenance_and_is_known() {
    let prov = Provenance::new("backend_snapshot")
        .with_timestamp("2026-12-19T06:00:00Z")
        .with_method("randomized_benchmarking");

    let measured: MetricValue<f64> = MetricValue::measured(0.0025, prov.clone());
    assert!(measured.is_known());
    assert!(measured.is_measured());
    assert!(!measured.is_absent());
    assert_eq!(measured.value(), Some(&0.0025));
    assert_eq!(measured.kind(), Some(MetricKind::Measured));
    assert_eq!(measured.provenance(), Some(&prov));

    let estimated: MetricValue<f64> = MetricValue::estimated(0.01, None);
    assert!(estimated.is_known());
    assert!(estimated.is_estimated());
    assert!(!estimated.is_measured());
    assert_eq!(estimated.value(), Some(&0.01));
    assert_eq!(estimated.kind(), Some(MetricKind::Estimated));

    let absent: MetricValue<f64> = MetricValue::Absent;
    assert!(!absent.is_known());
    assert!(absent.is_absent());
    assert_eq!(absent.value(), None);
    assert_eq!(absent.kind(), None);
    assert_eq!(absent.provenance(), None);
}

#[test]
fn test_qubit_and_tuple_calibration_metric_accessors_preserve_none() {
    let empty_q = QubitCalibration::new();
    assert!(empty_q.t1_metric().is_absent());
    assert!(empty_q.t2_metric().is_absent());
    assert!(empty_q.readout_error_metric().is_absent());
    assert!(empty_q.readout_duration_metric().is_absent());
    assert!(empty_q.frequency_metric().is_absent());

    let prov = Provenance::new("ibm_snapshot").with_timestamp("2026-12-19T06:00:00Z");
    let q = QubitCalibration {
        t1: Some(120.0),
        t2: None, // Explicitly unknown!
        readout_error: Some(0.015),
        readout_duration: None,
        frequency: Some(5.12),
        provenance: Some(prov.clone()),
        metric_kind: Some(MetricKind::Measured),
    };
    assert!(q.t1_metric().is_measured());
    assert_eq!(q.t1_metric().value(), Some(&120.0));
    assert!(q.t2_metric().is_absent());
    assert!(q.readout_error_metric().is_measured());

    let t = TupleCalibration::new()
        .with_duration(320.0)
        .with_error(0.004)
        .with_provenance(prov)
        .with_metric_kind(MetricKind::Estimated);
    assert!(t.duration_metric().is_estimated());
    assert_eq!(t.duration_metric().value(), Some(&320.0));
    assert!(t.error_metric().is_estimated());
    assert_eq!(t.error_metric().value(), Some(&0.004));
    assert!(TupleCalibration::new().duration_metric().is_absent());
    assert!(TupleCalibration::new().error_metric().is_absent());
}

#[test]
fn test_zz_crosstalk_canonical_pair_and_deterministic_json_roundtrip() {
    let mut cal = TargetCalibration::new();
    let p0 = PhysicalQubitId::new(0);
    let p1 = PhysicalQubitId::new(1);
    let p2 = PhysicalQubitId::new(2);
    let p3 = PhysicalQubitId::new(3);
    let prov = Provenance::new("ramsey_zz").with_timestamp("2026-12-19T06:00:00Z");

    // Insert reversed order (p2, p1) and forward order (p0, p3)
    cal.set_zz_crosstalk(p2, p1, MetricValue::measured(18_500.0, prov.clone()));
    cal.set_zz_crosstalk(p0, p3, MetricValue::estimated(4_200.0, None));

    // Canonical lookup works identically in both orders
    assert_eq!(cal.zz_crosstalk_hz_value(p1, p2), Some(18_500.0));
    assert_eq!(cal.zz_crosstalk_hz_value(p2, p1), Some(18_500.0));
    assert_eq!(cal.zz_crosstalk_hz_value(p3, p0), Some(4_200.0));
    // Unpopulated pair stays Absent / None (never 0.0)
    assert!(cal.zz_crosstalk(p0, p1).is_absent());
    assert_eq!(cal.zz_crosstalk_hz_value(p0, p1), None);

    cal.validate("synth_4q", 4, &declared_ops()).unwrap();

    // Deterministic JSON serialization round-trip
    let json1 = serde_json::to_string_pretty(&cal).unwrap();
    let rt: TargetCalibration = serde_json::from_str(&json1).unwrap();
    let json2 = serde_json::to_string_pretty(&rt).unwrap();
    assert_eq!(json1, json2);
    assert_eq!(cal, rt);

    // Freshness check inspects zz_crosstalk_hz provenance too
    assert!(cal.validate_freshness("2026-12-19T06:05:00Z", 3600).is_ok());
    assert!(matches!(
        cal.validate_freshness("2026-12-20T06:05:00Z", 3600),
        Err(TargetError::StaleCalibration { .. })
    ));

    // Reject duplicate canonical pairs during JSON deserialization
    let dup_json = r#"{
        "zz_crosstalk_hz": [
            {"qubit_a": 0, "qubit_b": 1, "value": {"Estimated": {"value": 100.0}}},
            {"qubit_a": 1, "qubit_b": 0, "value": {"Estimated": {"value": 200.0}}}
        ]
    }"#;
    assert!(serde_json::from_str::<TargetCalibration>(dup_json).is_err());
}

#[test]
fn test_target_calibration_fail_closed_validation() {
    let ops = declared_ops();
    let p0 = PhysicalQubitId::new(0);
    let p1 = PhysicalQubitId::new(1);
    let p9 = PhysicalQubitId::new(9);

    // error > 1.0 rejected
    let mut cal = TargetCalibration::new();
    cal.set_tuple("cx", [p0, p1], TupleCalibration::new().with_error(1.01));
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::InvalidErrorEstimate { .. })
    ));

    // error < 0.0 rejected
    let mut cal = TargetCalibration::new();
    cal.set_tuple("cx", [p0, p1], TupleCalibration::new().with_error(-0.001));
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::InvalidErrorEstimate { .. })
    ));

    // NaN error rejected
    let mut cal = TargetCalibration::new();
    cal.set_tuple("cx", [p0, p1], TupleCalibration::new().with_error(f64::NAN));
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::InvalidErrorEstimate { .. })
    ));

    // T1 <= 0.0 and T2 <= 0.0 rejected
    let mut cal = TargetCalibration::new();
    cal.set_qubit(
        p0,
        QubitCalibration {
            t1: Some(0.0),
            ..QubitCalibration::new()
        },
    );
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::InvalidDuration { .. })
    ));

    let mut cal = TargetCalibration::new();
    cal.set_qubit(
        p0,
        QubitCalibration {
            t2: Some(-5.0),
            ..QubitCalibration::new()
        },
    );
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::InvalidDuration { .. })
    ));

    // Out-of-bounds physical qubit in zz_crosstalk_hz rejected
    let mut cal = TargetCalibration::new();
    cal.set_zz_crosstalk(p0, p9, MetricValue::estimated(1000.0, None));
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::QubitOutOfBounds { .. })
    ));

    // Self-loop crosstalk rejected
    let mut cal = TargetCalibration::new();
    cal.set_zz_crosstalk(p0, p0, MetricValue::estimated(1000.0, None));
    assert!(matches!(
        cal.validate("t", 4, &ops),
        Err(TargetError::SelfLoopEdge { .. })
    ));

    // NaN and Inf crosstalk rejected
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut cal = TargetCalibration::new();
        cal.set_zz_crosstalk(p0, p1, MetricValue::estimated(bad, None));
        assert!(matches!(
            cal.validate("t", 4, &ops),
            Err(TargetError::InvalidCrosstalk { .. })
        ));
    }
}

#[test]
fn test_uncalibrated_presets_keep_none_calibration_and_crosstalk() {
    for target in [
        heavy_hex_27(),
        heavy_hex_65(),
        heavy_hex_127(),
        heavy_hex_133(),
        heavy_hex_156(),
        heron_line_5_fractional(),
    ] {
        assert!(
            target.calibration.is_none(),
            "preset '{}' must remain uncalibrated (None)",
            target.name
        );
    }
}
