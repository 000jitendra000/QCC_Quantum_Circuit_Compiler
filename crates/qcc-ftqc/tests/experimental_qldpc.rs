//! Targeted Phase 132 tests for the quarantined `experimental-qldpc` module (`V4-S08.P132`).
//!
//! Strictly gated behind `#[cfg(feature = "experimental-qldpc")]` so default builds skip cleanly.

#![cfg(feature = "experimental-qldpc")]

use qcc::ir::operation::Operation;
use qcc::ir::wire::QubitId;
use qcc::Circuit;

use qcc_ftqc::experimental_qldpc::{
    bb_144_12_12_gross, bb_72_12_6, bivariate_bicycle_code, estimate_qldpc_pcs_surgery,
    hypergraph_product, planar_surface_9_1_3, repetition_parity_check, steane_7_1_3, BinaryMatrix,
    CssCode, QldpcSurgeryConfig,
};
use qcc_ftqc::lattice_surgery::extract_pbc;
use qcc_ftqc::mcx::{synthesize_mcx, McxAncillaMode, McxConfig, McxSpec};
use qcc_ftqc::FtqcError;

fn print_summary(code: &CssCode) -> qcc_ftqc::experimental_qldpc::CssCodeSummary {
    let s = code.summary().unwrap();
    assert!(s.orthogonality_verified);
    println!(
        "QLDPC_CODE: name={} n={} rank_hx={} rank_hz={} k={} d={:?} rate={:.4} max_w={} max_deg={} ortho=PASS",
        s.name,
        s.num_physical_qubits,
        s.rank_hx,
        s.rank_hz,
        s.num_logical_qubits,
        s.distance,
        s.encoding_rate,
        s.max_check_weight,
        s.max_qubit_degree
    );
    s
}

#[test]
fn css_steane_and_surface_exact_gf2_orthogonality() {
    let steane = steane_7_1_3().unwrap();
    let ss = print_summary(&steane);
    assert_eq!(ss.num_physical_qubits, 7);
    assert_eq!(ss.rank_hx, 3);
    assert_eq!(ss.rank_hz, 3);
    assert_eq!(ss.num_logical_qubits, 1);
    assert_eq!(ss.distance, Some(3));
    assert_eq!(ss.max_check_weight, 4);

    let surface = planar_surface_9_1_3().unwrap();
    let s9 = print_summary(&surface);
    assert_eq!(s9.num_physical_qubits, 9);
    assert_eq!(s9.rank_hx, 4);
    assert_eq!(s9.rank_hz, 4);
    assert_eq!(s9.num_logical_qubits, 1);
    assert_eq!(s9.distance, Some(3));

    // Deterministic serde JSON round-trip.
    let j1 = serde_json::to_string(&steane).unwrap();
    let decoded: CssCode = serde_json::from_str(&j1).unwrap();
    assert_eq!(decoded, steane);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), j1);
}

#[test]
fn constructions_hypergraph_and_bivariate_bicycle_codes() {
    // 1. Hypergraph product of two 3-bit repetition codes -> [[13, 1]] orthogonal CSS code.
    let rep3 = repetition_parity_check(3).unwrap();
    let hgp = hypergraph_product("hgp_rep3_rep3", &rep3, &rep3).unwrap();
    let hs = print_summary(&hgp);
    assert_eq!(hs.num_physical_qubits, 13);
    assert_eq!(hs.num_logical_qubits, 1);
    assert_eq!(hs.distance, None); // Explicit Unknown unless analytically proven.
    assert!(hs.max_check_weight <= 4);

    // 2. Bravyi et al. [[72, 12, 6]] bivariate bicycle code.
    let bb72 = bb_72_12_6().unwrap();
    let s72 = print_summary(&bb72);
    assert_eq!(s72.num_physical_qubits, 72);
    assert_eq!(s72.rank_hx, 30);
    assert_eq!(s72.rank_hz, 30);
    assert_eq!(s72.num_logical_qubits, 12);
    assert_eq!(s72.distance, Some(6));
    assert_eq!(s72.max_check_weight, 6);
    assert_eq!(s72.max_qubit_degree, 6);

    // 3. Bravyi et al. Gross [[144, 12, 12]] bivariate bicycle code.
    let bb144 = bb_144_12_12_gross().unwrap();
    let s144 = print_summary(&bb144);
    assert_eq!(s144.num_physical_qubits, 144);
    assert_eq!(s144.rank_hx, 66);
    assert_eq!(s144.rank_hz, 66);
    assert_eq!(s144.num_logical_qubits, 12);
    assert_eq!(s144.distance, Some(12));
    assert_eq!(s144.max_check_weight, 6);
    assert_eq!(s144.max_qubit_degree, 6);
}

#[test]
fn surgery_pcs_accounting_and_explicit_unknown() {
    let mut toffoli = Circuit::new("toffoli");
    toffoli.add_quantum_register("q", 3).unwrap();
    toffoli
        .add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    toffoli
        .add_operation(Operation::custom_gate(
            "ccx",
            vec![QubitId(0), QubitId(1), QubitId(2)],
            vec![],
        ))
        .unwrap();
    let pbc_tof = extract_pbc(&toffoli).unwrap();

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
    let pbc_mcx3 = extract_pbc(&mcx3).unwrap();

    let bb144 = bb_144_12_12_gross().unwrap();
    let rep3 = repetition_parity_check(3).unwrap();
    let hgp = hypergraph_product("hgp_rep3_rep3", &rep3, &rep3).unwrap();

    // Known distance + omitted cycle_time_ns -> surface ratio computed, physical time None.
    let rep_gross =
        estimate_qldpc_pcs_surgery(&bb144, &pbc_mcx3, &QldpcSurgeryConfig::default()).unwrap();
    assert_eq!(rep_gross.estimated_distance, Some(12));
    assert!(rep_gross.surface_code_equivalent_qubits.is_some());
    assert!(rep_gross.qubit_overhead_ratio_vs_surface.is_some());
    assert!(rep_gross.estimated_physical_time_ns.is_none());
    println!(
        "QLDPC_SURGERY: code={} workload=mcx3_vchain blocks={} qldpc_phys={} surf_equiv={:?} ratio={:?} t_rot={} cycles={} time_ns={:?}",
        rep_gross.code_summary.name,
        rep_gross.code_blocks_needed,
        rep_gross.total_qldpc_physical_qubits,
        rep_gross.surface_code_equivalent_qubits,
        rep_gross.qubit_overhead_ratio_vs_surface,
        rep_gross.t_rotations,
        rep_gross.estimated_logical_cycles,
        rep_gross.estimated_physical_time_ns
    );

    // Deterministic JSON round-trip.
    let j1 = serde_json::to_string(&rep_gross).unwrap();
    let decoded: qcc_ftqc::experimental_qldpc::QldpcSurgeryReport =
        serde_json::from_str(&j1).unwrap();
    assert_eq!(decoded, rep_gross);
    assert_eq!(serde_json::to_string(&decoded).unwrap(), j1);

    // Unknown distance (`hgp`) + known cycle_time_ns -> surface comparison strictly None!
    let rep_hgp = estimate_qldpc_pcs_surgery(
        &hgp,
        &pbc_tof,
        &QldpcSurgeryConfig {
            bridge_ancillas_per_check: 2,
            pcs_overhead_factor: 2,
            cycle_time_ns: Some(500.0),
        },
    )
    .unwrap();
    assert_eq!(rep_hgp.estimated_distance, None);
    assert_eq!(rep_hgp.surface_code_equivalent_qubits, None);
    assert_eq!(rep_hgp.qubit_overhead_ratio_vs_surface, None);
    assert_eq!(
        rep_hgp.estimated_physical_time_ns,
        Some(500.0 * rep_hgp.estimated_logical_cycles as f64)
    );
}

#[test]
fn css_adversarial_fault_injections_rejected() {
    let base = steane_7_1_3().unwrap();

    // Fault 1: Single-bit flip in H_X breaks H_X H_Z^T == 0.
    let mut hx_bad = base.hx.clone();
    hx_bad.flip(0, 1);
    assert!(matches!(
        CssCode::new("bad_hx", hx_bad, base.hz.clone(), Some(3)),
        Err(FtqcError::LatticeSurgeryError(_))
    ));

    // Fault 2: Single-bit flip in H_Z breaks H_X H_Z^T == 0.
    let mut hz_bad = base.hz.clone();
    hz_bad.flip(2, 0);
    assert!(matches!(
        CssCode::new("bad_hz", base.hx.clone(), hz_bad, Some(3)),
        Err(FtqcError::LatticeSurgeryError(_))
    ));

    // Fault 3: Column-width mismatch between H_X and H_Z.
    let wide = BinaryMatrix::zeros(2, 8);
    assert!(matches!(
        CssCode::new("mismatch", base.hx.clone(), wide, None),
        Err(FtqcError::LatticeSurgeryError(_))
    ));

    // Fault 4: Degenerate / empty matrix or invalid distance / bad BB term.
    assert!(BinaryMatrix::from_rows(&[]).is_err());
    assert!(matches!(
        CssCode::new("zero_dist", base.hx.clone(), base.hz.clone(), Some(0)),
        Err(FtqcError::LatticeSurgeryError(_))
    ));
    assert!(matches!(
        bivariate_bicycle_code("bad_bb", 4, 4, &[(5, 0)], &[(0, 1)], None),
        Err(FtqcError::LatticeSurgeryError(_))
    ));

    println!("QLDPC_FAULTS: 4/4 CAUGHT");
}
