//! Phase 92 (`V4-S02.P092`) tests for:
//! 1. `ParameterDomain::Interval` boundary, tolerance, `NaN`/`Inf`, and canonical `Eq`/`Hash` checks.
//! 2. Fail-closed `TargetLegalityValidator` & `TargetQuery` enforcement (including symbolic params).
//! 3. `matrix_rzz(theta)` unitarity, diagonal action, and `RZZ(π/2) == exp(-iπ/4)(S ⊗ S)CZ` identity.
//! 4. `dispatch_gate("rzz", ...)` simulation and `GateCatalog::lookup("rzz").is_none()` preservation.
//! 5. Structural graph invariants & Explicit Unknown Principle for `heavy_hex_133`, `heavy_hex_156`,
//!    and `heron_line_5_fractional`.

use std::collections::hash_map::DefaultHasher;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
use std::hash::{Hash, Hasher};

use num_complex::Complex64;
use qcc::builder::CircuitBuilder;
use qcc::gate_catalog::GateCatalog;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::parameter::ParameterExpr;
use qcc::quantum::{kron_2x2, matrix_cz, matrix_rzz, matrix_s, matrix_sdg, matrix_x, Matrix4x4};
use qcc::simulator::operation_dispatch::dispatch_gate;
use qcc::simulator::StateVector;
use qcc::target::{
    analyze_topology_invariants, heavy_hex_133, heavy_hex_133_coupling, heavy_hex_133_fractional,
    heavy_hex_156, heavy_hex_156_coupling, heavy_hex_156_fractional, heron_line_5_fractional,
    LegalityError, PhysicalQubitId, Target, TargetLegalityError, TargetLegalityValidator,
};
use qcc::translation::rules::check_operation_legality_with_exprs;

const TOL: f64 = 1e-12;

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

fn verify_target_uncalibrated(target: &Target) {
    assert!(
        target.calibration.is_none(),
        "preset '{}' must leave calibration None (Explicit Unknown Principle)",
        target.name
    );
    assert!(
        target.timing.is_none(),
        "preset '{}' must leave timing None (Explicit Unknown Principle)",
        target.name
    );
    for op in target.operations.values() {
        assert!(
            op.duration.is_none(),
            "preset '{}' op '{}' duration must remain None",
            target.name,
            op.name
        );
        assert!(
            op.error_estimate.is_none(),
            "preset '{}' op '{}' error_estimate must remain None",
            target.name,
            op.name
        );
    }
}

#[test]
fn test_parameter_domain_interval_boundaries_and_nonfinite() {
    let dom = ParameterDomain::heron_rzz();
    assert!(dom.is_bounded());
    assert_eq!(format!("{dom}"), format!("(0, {FRAC_PI_2}]"));

    // Accepted values in (0, pi/2]
    assert!(dom.contains(1e-6));
    assert!(dom.contains(FRAC_PI_4));
    assert!(dom.contains(FRAC_PI_2));
    assert!(dom.contains(FRAC_PI_2 + 5e-13)); // within inclusive upper tolerance

    // Rejected values
    assert!(!dom.contains(0.0));
    assert!(!dom.contains(-0.0));
    assert!(!dom.contains(-0.5));
    assert!(!dom.contains(FRAC_PI_2 + 1e-4));
    assert!(!dom.contains(f64::NAN));
    assert!(!dom.contains(f64::INFINITY));
    assert!(!dom.contains(f64::NEG_INFINITY));
}

#[test]
fn test_parameter_domain_interval_canonical_eq_and_hash() {
    let a = ParameterDomain::Interval {
        min: 0.0,
        max: PI,
        min_inclusive: true,
        max_inclusive: true,
        tolerance: 1e-12,
    };
    let b = ParameterDomain::Interval {
        min: -0.0,
        max: PI,
        min_inclusive: true,
        max_inclusive: true,
        tolerance: 1e-12,
    };
    assert_eq!(a, b);
    assert_eq!(hash_of(&a), hash_of(&b));

    let invalid = ParameterDomain::Interval {
        min: 2.0,
        max: 1.0,
        min_inclusive: true,
        max_inclusive: true,
        tolerance: 0.0,
    };
    assert!(!invalid.contains(1.5));
}

#[test]
fn test_rzz_excluded_from_logical_gate_catalog() {
    assert!(GateCatalog::lookup("rzz").is_none());
}

#[test]
fn test_matrix_rzz_unitarity_and_adr0009_identities() {
    // Unitarity & exact diagonal action across multiple angles
    for &theta in &[0.0, 1e-6, 0.37, FRAC_PI_4, FRAC_PI_2, -0.73, PI, 2.3] {
        let u = matrix_rzz(theta);
        assert!(u.is_unitary(TOL), "matrix_rzz({theta}) must be unitary");
        let u_inv = matrix_rzz(-theta);
        assert!(u.matmul(&u_inv).approx_eq(&Matrix4x4::identity(), TOL));

        // Basis check: diag(e^{-iθ/2}, e^{+iθ/2}, e^{+iθ/2}, e^{-iθ/2})
        let e_neg = Complex64::from_polar(1.0, -0.5 * theta);
        let e_pos = Complex64::from_polar(1.0, 0.5 * theta);
        assert!((u.0[0][0] - e_neg).norm() < TOL);
        assert!((u.0[1][1] - e_pos).norm() < TOL);
        assert!((u.0[2][2] - e_pos).norm() < TOL);
        assert!((u.0[3][3] - e_neg).norm() < TOL);

        // X ⊗ I conjugation flips angle: (X ⊗ I) RZZ(θ) (X ⊗ I) = RZZ(-θ)
        let xi = kron_2x2(&matrix_x(), &qcc::quantum::Matrix2x2::identity());
        let flipped = xi.matmul(&u).matmul(&xi);
        assert!(flipped.approx_eq(&u_inv, TOL));
    }

    // ADR-0009 exact identity: RZZ(π/2) = e^{-iπ/4} (S ⊗ S) CZ
    let rzz_half_pi = matrix_rzz(FRAC_PI_2);
    let phase_neg = Complex64::from_polar(1.0, -FRAC_PI_4);
    let ss_cz = kron_2x2(&matrix_s(), &matrix_s())
        .matmul(&matrix_cz())
        .scale(phase_neg);
    assert!(rzz_half_pi.approx_eq(&ss_cz, TOL));

    // Symmetric identity: RZZ(-π/2) = e^{+iπ/4} (S† ⊗ S†) CZ
    let rzz_neg_half_pi = matrix_rzz(-FRAC_PI_2);
    let phase_pos = Complex64::from_polar(1.0, FRAC_PI_4);
    let sdgsdg_cz = kron_2x2(&matrix_sdg(), &matrix_sdg())
        .matmul(&matrix_cz())
        .scale(phase_pos);
    assert!(rzz_neg_half_pi.approx_eq(&sdgsdg_cz, TOL));
}

#[test]
fn test_dispatch_gate_rzz_matches_matrix_and_validates_arity() {
    let mut sv = StateVector::new(2).expect("2q statevector");
    dispatch_gate(&mut sv, "h", &[0], &[], None).unwrap();
    dispatch_gate(&mut sv, "h", &[1], &[], None).unwrap();
    let theta = 0.63;
    dispatch_gate(
        &mut sv,
        "rzz",
        &[0, 1],
        &[ParameterExpr::constant(theta)],
        None,
    )
    .unwrap();

    // |++> = 1/2 (|00> + |01> + |10> + |11>)
    let e_neg = Complex64::from_polar(0.5, -0.5 * theta);
    let e_pos = Complex64::from_polar(0.5, 0.5 * theta);
    assert!((sv.amplitudes()[0] - e_neg).norm() < TOL);
    assert!((sv.amplitudes()[1] - e_pos).norm() < TOL);
    assert!((sv.amplitudes()[2] - e_pos).norm() < TOL);
    assert!((sv.amplitudes()[3] - e_neg).norm() < TOL);

    // Wrong operand count and wrong parameter count fail cleanly
    assert!(dispatch_gate(
        &mut sv,
        "rzz",
        &[0],
        &[ParameterExpr::constant(theta)],
        None
    )
    .is_err());
    assert!(dispatch_gate(&mut sv, "rzz", &[0, 1], &[], None).is_err());
}

#[test]
fn test_target_legality_validator_enforces_interval_and_symbolic_fail_closed() {
    let target = heron_line_5_fractional();
    let validator = TargetLegalityValidator::new(target.clone());

    // Valid circuit: rzz(pi/4), cz, rx(0.7)
    let mut b = CircuitBuilder::new("valid_heron");
    let q = b.add_quantum_register("q", 5).unwrap();
    b.custom_gate(
        "rzz",
        &[q[0], q[1]],
        vec![ParameterExpr::constant(FRAC_PI_4)],
    )
    .unwrap();
    b.cz(q[1], q[2]).unwrap();
    b.rx(q[2], 0.7).unwrap();
    let valid_circuit = b.finish().unwrap();
    assert!(validator.validate_circuit(&valid_circuit).is_ok());

    // Out-of-domain angles rejected via TargetQuery and TargetLegalityValidator
    for &bad in &[0.0, -0.0, -0.2, FRAC_PI_2 + 1e-4] {
        let err = target
            .check_parameter_legality("rzz", &[bad])
            .expect_err("out-of-domain rzz must fail");
        assert!(matches!(
            err,
            LegalityError::ParameterDomainViolation { .. }
        ));

        let mut bb = CircuitBuilder::new("bad_heron");
        let qq = bb.add_quantum_register("q", 5).unwrap();
        bb.custom_gate("rzz", &[qq[0], qq[1]], vec![ParameterExpr::constant(bad)])
            .unwrap();
        let bad_circuit = bb.finish().unwrap();
        let err = validator
            .validate_circuit(&bad_circuit)
            .expect_err("validator must reject out-of-domain rzz");
        match err {
            TargetLegalityError::ValidationFailed { violations, .. } => {
                assert_eq!(violations.len(), 1);
                assert!(matches!(
                    violations[0].error,
                    LegalityError::ParameterDomainViolation { .. }
                ));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    // Unresolved symbolic rzz(theta) fails closed in both validator and translation rule helper
    let sym = ParameterExpr::symbol("theta");
    let rule_err = check_operation_legality_with_exprs(
        &target,
        "rzz",
        &[PhysicalQubitId::new(0), PhysicalQubitId::new(1)],
        std::slice::from_ref(&sym),
    )
    .expect_err("symbolic rzz on bounded domain must fail closed");
    assert!(matches!(
        rule_err,
        LegalityError::UnresolvedBoundedParameter { .. }
    ));

    let mut sb = CircuitBuilder::new("sym_heron");
    let sq = sb.add_quantum_register("q", 5).unwrap();
    sb.custom_gate("rzz", &[sq[0], sq[1]], vec![sym]).unwrap();
    let sym_circuit = sb.finish().unwrap();
    let err = validator
        .validate_circuit(&sym_circuit)
        .expect_err("validator must fail closed on symbolic rzz");
    match err {
        TargetLegalityError::ValidationFailed { violations, .. } => {
            assert_eq!(violations.len(), 1);
            assert!(matches!(
                violations[0].error,
                LegalityError::UnresolvedBoundedParameter { .. }
            ));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn test_heron_133_and_156_structural_invariants_and_uncalibrated() {
    let g133 = heavy_hex_133_coupling();
    let s133 = analyze_topology_invariants(&g133);
    assert_eq!(s133.num_qubits, 133);
    assert_eq!(s133.undirected_edges, 150);
    assert!(s133.is_connected);
    assert!(s133.max_degree <= 3);
    assert!(s133.is_bipartite);
    println!("heavy_hex_133: {s133:?}");

    let g156 = heavy_hex_156_coupling();
    let s156 = analyze_topology_invariants(&g156);
    assert_eq!(s156.num_qubits, 156);
    assert_eq!(s156.undirected_edges, 176);
    assert!(s156.is_connected);
    assert!(s156.max_degree <= 3);
    assert!(s156.is_bipartite);
    println!("heavy_hex_156: {s156:?}");

    let t133 = heavy_hex_133();
    let t133f = heavy_hex_133_fractional();
    let t156 = heavy_hex_156();
    let t156f = heavy_hex_156_fractional();
    let t5f = heron_line_5_fractional();

    for t in [&t133, &t133f, &t156, &t156f, &t5f] {
        verify_target_uncalibrated(t);
    }

    // Check symmetric cz/rzz edges and exact rzz domain on fractional targets
    for (t, g) in [(&t133f, &g133), (&t156f, &g156)] {
        assert!(t.operation("cz").is_some());
        assert!(t.operation("rzz").is_some());
        assert!(t.operation("rx").is_some());
        assert!(t.operation("cx").is_none());
        let rzz_desc = t.operation("rzz").unwrap();
        assert_eq!(
            rzz_desc.parameter_domains,
            vec![ParameterDomain::heron_rzz()]
        );
        for &(u, v) in &g.edges {
            assert!(t.is_legal("cz", &[u, v], &[]));
            assert!(t.is_legal("cz", &[v, u], &[]));
            assert!(t.is_legal("rzz", &[u, v], &[FRAC_PI_4]));
            assert!(t.is_legal("rzz", &[v, u], &[FRAC_PI_4]));
            assert!(!t.is_legal("rzz", &[u, v], &[0.0]));
            assert!(!t.is_legal("rzz", &[u, v], &[PI]));
        }
    }
}
