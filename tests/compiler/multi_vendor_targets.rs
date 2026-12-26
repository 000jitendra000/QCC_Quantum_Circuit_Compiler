//! Phase B1 integration tests for multi-vendor hardware targets, new 2Q gates (`iswap`, `rxx`,
//! `ecr`), basis translation rules (`1e-11`), KAK 2Q synthesis across all 4 new bases (`1e-9`),
//! and All-to-All `O(N)` zero-SWAP routing fast-skip.

use std::f64::consts::{FRAC_PI_2, PI};

use num_complex::Complex64;
use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::algebra::invert_operation;
use qcc::optimizer::OptimizationLevel;
use qcc::quantum::gate_matrix::{
    kron_2x2, matrix_cx_c0_t1, matrix_cx_c1_t0, matrix_cz, matrix_ecr_c0_t1, matrix_ecr_c1_t0,
    matrix_h, matrix_iswap, matrix_iswap_dg, matrix_rx, matrix_rxx, matrix_ry, matrix_rz,
    matrix_rzz, matrix_s, matrix_sdg, matrix_swap, matrix_sx, matrix_x, matrix_z, Matrix2x2,
    Matrix4x4,
};
use qcc::quantum::parameter::Angle;
use qcc::synthesis::kak::{KakCxDirection, KakSynthesizer, TwoQubitNativeBasis};
use qcc::target::{
    google_grid_cz, google_grid_iswap, heavy_hex_127_ecr, heavy_hex_27_ecr,
    neutral_atom_kings_grid, trapped_ion_rxx, trapped_ion_rzz, OperationConnectivity,
    PhysicalQubitId, Target, TargetBuilder, TargetOperationBuilder,
};
use qcc::translation::rules::{
    CxToEcrRule, CxToIswapRule, CxToRxxRule, EcrDirectionCorrectionRule, EcrToCxRule,
    IswapDgToIswapRule, IswapToCxRule, RxxToCxRule, RzzToRxxRule, TranslationRule,
};
use qcc::verification::{LayoutEquivalenceChecker, VerificationTolerances};

fn eval_op_matrix(op: &Operation, q0: QubitId, q1: QubitId) -> Matrix4x4 {
    let p0 = op.parameters().first().and_then(|p| p.as_constant());
    match op.name() {
        "cx" if op.qubits() == [q0, q1] => matrix_cx_c0_t1(),
        "cx" if op.qubits() == [q1, q0] => matrix_cx_c1_t0(),
        "cz" => matrix_cz(),
        "swap" => matrix_swap(),
        "iswap" => matrix_iswap(),
        "iswap_dg" => matrix_iswap_dg(),
        "ecr" if op.qubits() == [q0, q1] => matrix_ecr_c0_t1(),
        "ecr" if op.qubits() == [q1, q0] => matrix_ecr_c1_t0(),
        "rxx" => matrix_rxx(p0.unwrap()),
        "rzz" => matrix_rzz(p0.unwrap()),
        name => {
            let m2 = match name {
                "h" => matrix_h(),
                "x" => matrix_x(),
                "z" => matrix_z(),
                "s" => matrix_s(),
                "sdg" => matrix_sdg(),
                "sx" => matrix_sx(),
                "rx" => matrix_rx(Angle::from_radians(p0.unwrap())),
                "ry" => matrix_ry(Angle::from_radians(p0.unwrap())),
                "rz" => matrix_rz(Angle::from_radians(p0.unwrap())),
                other => panic!("unexpected gate '{other}'"),
            };
            if op.qubits()[0] == q0 {
                kron_2x2(&Matrix2x2::identity(), &m2)
            } else {
                kron_2x2(&m2, &Matrix2x2::identity())
            }
        }
    }
}

fn eval_seq_matrix(ops: &[Operation], q0: QubitId, q1: QubitId) -> Matrix4x4 {
    let mut acc = Matrix4x4::identity();
    for op in ops {
        acc = eval_op_matrix(op, q0, q1).matmul(&acc);
    }
    acc
}

fn assert_rule_matrix_eq(
    label: &str,
    rule: &dyn TranslationRule,
    op: &Operation,
    target: &Target,
    tol: f64,
) {
    let q0 = QubitId(0);
    let q1 = QubitId(1);
    let cand = rule.decompose(op, target).expect("rule decomposes");
    let expected = eval_op_matrix(op, q0, q1);
    let actual = eval_seq_matrix(&cand.operations, q0, q1)
        .scale(Complex64::from_polar(1.0, cand.global_phase_delta));
    let diff = expected.max_difference(&actual);
    assert!(diff <= tol, "{label}: matrix diff {diff:.3e} > {tol:.3e}");
}

#[test]
fn test_new_2q_gate_inverses_and_translation_rules_1e11() {
    let q0 = QubitId(0);
    let q1 = QubitId(1);

    // 1. Exact inverses: U * U^† = I
    let isw_prod = matrix_iswap().matmul(&matrix_iswap_dg());
    assert!(isw_prod.max_difference(&Matrix4x4::identity()) <= 1e-12);
    let ecr_prod = matrix_ecr_c0_t1().matmul(&matrix_ecr_c0_t1());
    assert!(ecr_prod.max_difference(&Matrix4x4::identity()) <= 1e-12);
    let ecr_rev_prod = matrix_ecr_c1_t0().matmul(&matrix_ecr_c1_t0());
    assert!(ecr_rev_prod.max_difference(&Matrix4x4::identity()) <= 1e-12);
    let rxx_prod = matrix_rxx(0.73).matmul(&matrix_rxx(-0.73));
    assert!(rxx_prod.max_difference(&Matrix4x4::identity()) <= 1e-12);

    // Check invert_operation contracts
    assert_eq!(
        invert_operation(&Operation::custom_gate("ecr", vec![q0, q1], vec![]))
            .unwrap()
            .name(),
        "ecr"
    );
    assert_eq!(
        invert_operation(&Operation::custom_gate("iswap", vec![q0, q1], vec![]))
            .unwrap()
            .name(),
        "iswap_dg"
    );
    assert_eq!(
        invert_operation(&Operation::custom_gate("iswap_dg", vec![q0, q1], vec![]))
            .unwrap()
            .name(),
        "iswap"
    );
    let inv_rxx = invert_operation(&Operation::custom_gate(
        "rxx",
        vec![q0, q1],
        vec![ParameterExpr::constant(0.7)],
    ))
    .unwrap();
    assert_eq!(inv_rxx.name(), "rxx");
    assert!((inv_rxx.parameters()[0].as_constant().unwrap() + 0.7).abs() < 1e-15);

    // 2. Every new translation rule verified with exact global phase delta to 1e-11
    let dummy = trapped_ion_rxx(2).unwrap();
    let op_iswap = Operation::custom_gate("iswap", vec![q0, q1], vec![]);
    let op_iswap_dg = Operation::custom_gate("iswap_dg", vec![q0, q1], vec![]);
    let op_cx = Operation::custom_gate("cx", vec![q0, q1], vec![]);
    let op_rxx = Operation::custom_gate("rxx", vec![q0, q1], vec![ParameterExpr::constant(0.73)]);
    let op_rzz = Operation::custom_gate("rzz", vec![q0, q1], vec![ParameterExpr::constant(-1.19)]);
    let op_ecr = Operation::custom_gate("ecr", vec![q0, q1], vec![]);

    assert_rule_matrix_eq("iswap_to_cx", &IswapToCxRule, &op_iswap, &dummy, 1e-11);
    assert_rule_matrix_eq(
        "iswap_dg_to_iswap",
        &IswapDgToIswapRule,
        &op_iswap_dg,
        &dummy,
        1e-11,
    );
    assert_rule_matrix_eq("cx_to_iswap", &CxToIswapRule, &op_cx, &dummy, 1e-11);
    assert_rule_matrix_eq("rxx_to_cx", &RxxToCxRule, &op_rxx, &dummy, 1e-11);
    assert_rule_matrix_eq("cx_to_rxx", &CxToRxxRule, &op_cx, &dummy, 1e-11);
    assert_rule_matrix_eq("rzz_to_rxx", &RzzToRxxRule, &op_rzz, &dummy, 1e-11);
    assert_rule_matrix_eq("ecr_to_cx", &EcrToCxRule, &op_ecr, &dummy, 1e-11);
    assert_rule_matrix_eq("cx_to_ecr", &CxToEcrRule, &op_cx, &dummy, 1e-11);
    assert_rule_matrix_eq(
        "ecr_direction_reversal",
        &EcrDirectionCorrectionRule,
        &op_ecr,
        &dummy,
        1e-11,
    );
}

fn splitmix64(state: &mut u64) -> f64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 11) as f64) / ((1u64 << 53) as f64)
}

fn random_su2(rng: &mut u64) -> Matrix2x2 {
    let th = splitmix64(rng) * PI;
    let ph = splitmix64(rng) * 2.0 * PI;
    let la = splitmix64(rng) * 2.0 * PI;
    matrix_rz(Angle::from_radians(ph))
        .matmul(&matrix_ry(Angle::from_radians(th)))
        .matmul(&matrix_rz(Angle::from_radians(la)))
}

fn random_su4(rng: &mut u64) -> Matrix4x4 {
    let mut u = kron_2x2(&random_su2(rng), &random_su2(rng));
    let k = 1 + ((splitmix64(rng) * 3.0) as usize).min(2);
    for _ in 0..k {
        u = matrix_rzz((splitmix64(rng) - 0.5) * PI)
            .matmul(&matrix_rxx((splitmix64(rng) - 0.5) * PI))
            .matmul(&u);
        u = kron_2x2(&random_su2(rng), &random_su2(rng)).matmul(&u);
    }
    u
}

#[test]
fn test_kak_synthesis_all_4_new_bases_random_su4_and_standard_gates() {
    let q0 = QubitId(0);
    let q1 = QubitId(1);
    let synth = KakSynthesizer::new().with_verification_tolerance(1e-9);
    let mut rng = 0xB1_C0DE_5EED_0042u64;

    let mut cases: Vec<(&str, Matrix4x4)> = vec![
        ("cx", matrix_cx_c0_t1()),
        ("cz", matrix_cz()),
        ("swap", matrix_swap()),
        ("iswap", matrix_iswap()),
        ("rxx", matrix_rxx(0.7)),
        ("rzz", matrix_rzz(0.7)),
        ("ecr", matrix_ecr_c0_t1()),
    ];
    for i in 0..20 {
        let u = random_su4(&mut rng);
        cases.push((if i == 0 { "rand" } else { "rand_su4" }, u));
    }

    let bases = [
        ("ecr_c0t1", TwoQubitNativeBasis::Ecr(KakCxDirection::C0T1)),
        ("ecr_c1t0", TwoQubitNativeBasis::Ecr(KakCxDirection::C1T0)),
        ("iswap", TwoQubitNativeBasis::Iswap),
        ("rxx", TwoQubitNativeBasis::Rxx),
        ("rzz", TwoQubitNativeBasis::Rzz),
    ];

    for (bname, basis) in bases {
        for (cname, u) in &cases {
            let res = synth
                .synthesize_with_basis(u, q0, q1, basis)
                .unwrap_or_else(|e| panic!("KAK failed for basis={bname} case={cname}: {e}"));
            let n2q = res.two_qubit_gate_count();
            assert!(
                n2q <= 3,
                "basis={bname} case={cname}: emitted {n2q} > 3 2Q gates"
            );
            let rec = res.reconstruct_matrix(q0, q1);
            let diff = u.max_difference(&rec);
            assert!(
                diff <= 1e-9,
                "basis={bname} case={cname}: max_diff={diff:.3e}"
            );
            if *cname == "iswap" && bname == "iswap" {
                assert_eq!(res.iswap_count, 1);
            }
            if matches!(*cname, "cx" | "cz") && bname == "iswap" {
                assert_eq!(res.iswap_count, 2);
            }
            if matches!(*cname, "cx" | "cz" | "ecr") && bname.starts_with("ecr") {
                assert_eq!(res.ecr_count, 1);
            }
            if matches!(*cname, "cx" | "cz" | "rxx" | "rzz") && matches!(bname, "rxx" | "rzz") {
                assert_eq!(n2q, 1, "basis={bname} case={cname} should use 1 entangler");
            }
        }
    }
}

#[test]
fn test_all_to_all_fast_skip_zero_swaps_unitary_and_terminal_measure() {
    let target = trapped_ion_rxx(6).unwrap();
    let mut c = Circuit::new("ion_ghz6");
    c.add_quantum_register("q", 6).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    for i in 1..6 {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(0), QubitId(i)],
            vec![],
        ))
        .unwrap();
    }
    c.add_operation(Operation::custom_gate(
        "rxx",
        vec![QubitId(2), QubitId(5)],
        vec![ParameterExpr::constant(0.61)],
    ))
    .unwrap();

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
        let res = CompilerPipeline::new(CompilerConfig::for_level(level))
            .compile(&c, &target)
            .expect("all-to-all compile");
        assert_eq!(res.report.routing.swaps_inserted, 0);
        assert!(res.legality_report.is_valid());
        let verdict = checker
            .check_layout_equivalence(&c, &res.physical_circuit, &res.layout)
            .expect("equiv check");
        assert!(
            verdict.is_equivalent,
            "O={level:?} max_diff={:.3e}",
            verdict.max_amplitude_difference
        );
    }

    // With terminal measure + reset (non-unitary) — still 0 SWAPs and skips reverse_circuit!
    let mut cm = c.clone();
    cm.add_classical_register("c", 6).unwrap();
    for i in 0..6 {
        cm.add_operation(Operation::Measure {
            qubit: QubitId(i),
            destination: ClassicalBitId(i),
        })
        .unwrap();
    }
    let res_m = CompilerPipeline::new(CompilerConfig::for_level(OptimizationLevel::O2))
        .compile(&cm, &target)
        .expect("all-to-all compile with terminal measure");
    assert_eq!(res_m.report.routing.swaps_inserted, 0);
    assert!(res_m.legality_report.is_valid());
}

fn build_bell(n: usize) -> Circuit {
    let mut c = Circuit::new("bell");
    c.add_quantum_register("q", n).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    c.add_operation(Operation::custom_gate(
        "cx",
        vec![QubitId(0), QubitId(1)],
        vec![],
    ))
    .unwrap();
    c
}

fn build_ghz(n: usize) -> Circuit {
    let mut c = Circuit::new("ghz");
    c.add_quantum_register("q", n).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    for i in 0..(n - 1) {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(i), QubitId(i + 1)],
            vec![],
        ))
        .unwrap();
    }
    c
}

fn build_qft(n: usize) -> Circuit {
    let mut c = Circuit::new("qft");
    c.add_quantum_register("q", n).unwrap();
    for i in 0..n {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..n {
            let ang = PI / (1usize << (j - i)) as f64;
            c.add_operation(Operation::custom_gate(
                "cp",
                vec![QubitId(j), QubitId(i)],
                vec![ParameterExpr::constant(ang)],
            ))
            .unwrap();
        }
    }
    c
}

fn build_qaoa(n: usize) -> Circuit {
    let mut c = Circuit::new("qaoa");
    c.add_quantum_register("q", n).unwrap();
    for i in 0..n {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
    }
    for (k, &(u, v)) in [(0usize, 3usize), (1, 4), (2, 5), (0, 5), (1, 2)]
        .iter()
        .enumerate()
    {
        c.add_operation(Operation::custom_gate(
            "rzz",
            vec![QubitId(u), QubitId(v)],
            vec![ParameterExpr::constant(0.35 + 0.17 * k as f64)],
        ))
        .unwrap();
    }
    for i in 0..n {
        c.add_operation(Operation::custom_gate(
            "rx",
            vec![QubitId(i)],
            vec![ParameterExpr::constant(0.45)],
        ))
        .unwrap();
    }
    c
}

fn build_random_mixed(n: usize) -> Circuit {
    let mut c = Circuit::new("rand_mixed");
    c.add_quantum_register("q", n).unwrap();
    let mut rng = 0x51A0_2026_u64;
    for _ in 0..24 {
        let q = (splitmix64(&mut rng) * n as f64) as usize % n;
        let kind = (splitmix64(&mut rng) * 5.0) as usize;
        match kind {
            0 => c
                .add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
                .unwrap(),
            1 => c
                .add_operation(Operation::custom_gate("sx", vec![QubitId(q)], vec![]))
                .unwrap(),
            2 => c
                .add_operation(Operation::custom_gate(
                    "rz",
                    vec![QubitId(q)],
                    vec![ParameterExpr::constant(splitmix64(&mut rng) * 2.0 * PI)],
                ))
                .unwrap(),
            _ => {
                let q2 = (q + 1 + ((splitmix64(&mut rng) * (n - 1) as f64) as usize % (n - 1))) % n;
                let g = match (splitmix64(&mut rng) * 5.0) as usize {
                    0 => Operation::custom_gate("cx", vec![QubitId(q), QubitId(q2)], vec![]),
                    1 => Operation::custom_gate("cz", vec![QubitId(q), QubitId(q2)], vec![]),
                    2 => Operation::custom_gate("iswap", vec![QubitId(q), QubitId(q2)], vec![]),
                    3 => Operation::custom_gate("ecr", vec![QubitId(q), QubitId(q2)], vec![]),
                    _ => Operation::custom_gate(
                        "rxx",
                        vec![QubitId(q), QubitId(q2)],
                        vec![ParameterExpr::constant(splitmix64(&mut rng) * FRAC_PI_2)],
                    ),
                };
                c.add_operation(g).unwrap()
            }
        };
    }
    c
}

#[test]
fn test_all_6_multi_vendor_targets_o0_o2_o3_legality_and_equivalence() {
    // Structural sanity for King's grid (2x3: 7 orthogonal + 4 diagonal = 11 edges) and heavy_hex_127_ecr.
    let kings = neutral_atom_kings_grid(2, 3).unwrap();
    assert_eq!(kings.combined_coupling_graph().edges.len(), 22); // 11 undirected = 22 directed
    assert!(heavy_hex_127_ecr().is_operation_supported("ecr"));

    let targets = vec![
        ("google_grid_cz_2x3", google_grid_cz(2, 3).unwrap()),
        ("google_grid_iswap_2x3", google_grid_iswap(2, 3).unwrap()),
        ("ion_rxx_6", trapped_ion_rxx(6).unwrap()),
        ("ion_rzz_6", trapped_ion_rzz(6).unwrap()),
        ("neutral_atom_kings_2x3", kings),
        ("heavy_hex_27_ecr", heavy_hex_27_ecr()),
    ];
    let circuits = vec![
        ("bell", build_bell(6)),
        ("ghz", build_ghz(6)),
        ("qft", build_qft(6)),
        ("qaoa", build_qaoa(6)),
        ("mixed", build_random_mixed(6)),
    ];
    let checker = LayoutEquivalenceChecker::default().with_tolerances(VerificationTolerances {
        state_tolerance: 1e-9,
        matrix_tolerance: 1e-9,
        phase_tolerance: 1e-9,
        ..VerificationTolerances::default()
    });

    for (tname, target) in &targets {
        for (cname, circuit) in &circuits {
            for level in [
                OptimizationLevel::O0,
                OptimizationLevel::O2,
                OptimizationLevel::O3,
            ] {
                let res = CompilerPipeline::new(CompilerConfig::for_level(level))
                    .compile(circuit, target)
                    .unwrap_or_else(|e| {
                        panic!("target={tname} circuit={cname} level={level:?}: {e}")
                    });
                assert!(
                    res.legality_report.is_valid(),
                    "target={tname} circuit={cname} level={level:?}: {}",
                    res.legality_report.summary()
                );
                // Check only on 6q targets (heavy_hex_27 has 27 physical qubits, exceeds 16q SV cap).
                if target.num_qubits() <= 12 {
                    let verdict = checker
                        .check_layout_equivalence(circuit, &res.physical_circuit, &res.layout)
                        .unwrap_or_else(|e| {
                            panic!("target={tname} circuit={cname} level={level:?}: {e}")
                        });
                    assert!(
                        verdict.is_equivalent,
                        "target={tname} circuit={cname} level={level:?}: max_diff={:.3e}",
                        verdict.max_amplitude_difference
                    );
                }
            }
        }
    }
}

#[test]
fn test_directed_ecr_target_compiles_with_legality_and_equivalence() {
    let n = 4;
    let mut b = TargetBuilder::new("directed_ecr_4", n);
    let conn_1q = OperationConnectivity::all_single_qubits(n);
    b = b
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .add_parameter_domain(qcc::gate_signature::ParameterDomain::Angle4Pi)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(conn_1q.clone())
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(conn_1q)
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("ecr", 2)
                .connectivity(OperationConnectivity::directed_two_qubit(vec![
                    (PhysicalQubitId::new(0), PhysicalQubitId::new(1)),
                    (PhysicalQubitId::new(2), PhysicalQubitId::new(1)),
                    (PhysicalQubitId::new(2), PhysicalQubitId::new(3)),
                ]))
                .build(),
        );
    let target = b.build().unwrap();
    let circuit = build_random_mixed(4);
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
        let res = CompilerPipeline::new(CompilerConfig::for_level(level))
            .compile(&circuit, &target)
            .unwrap_or_else(|e| panic!("directed_ecr level={level:?}: {e}"));
        assert!(res.legality_report.is_valid());
        let verdict = checker
            .check_layout_equivalence(&circuit, &res.physical_circuit, &res.layout)
            .unwrap();
        assert!(
            verdict.is_equivalent,
            "directed_ecr level={level:?}: max_diff={:.3e}",
            verdict.max_amplitude_difference
        );
    }
}
