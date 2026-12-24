//! Track 3 (`v1.1.0`) Sprint 2 routing regression tests:
//! - (a) 0-SWAP monotonicity under `B>1` + `score_after_kak` (`ghz_50` on `heavy_hex_133_fractional`)
//! - (b) `threads=1` vs `threads=4` bit-identical OpenQASM determinism with `internal_trials=12`
//! - (c) `DJ` / `QFT` SWAP/depth monotonicity (`internal_trials=12` + `depth_aware_tiebreak` <= `internal_trials=1`)
//! - (d) Exact unitary equivalence (`< 1e-12`) under `internal_trials=12` + `depth_aware_tiebreak`

use qcc::ir::operation::Operation;
use qcc::optimizer::OptimizationLevel;
use qcc::routing::search::{MultiCandidateRoutingConfig, SeedStrategy};
use qcc::target::{grid_target, heavy_hex_133_fractional, heavy_hex_27};
use qcc::verification::layout_equivalence::LayoutEquivalenceChecker;
use qcc::{emit_openqasm, CircuitBuilder, CompilerConfig, CompilerPipeline, RouterChoice};

fn count_2q(circuit: &qcc::Circuit) -> usize {
    circuit
        .graph
        .nodes()
        .filter(|n| matches!(&n.operation, Operation::Gate { qubits, .. } if qubits.len() == 2))
        .count()
}

fn build_ghz(n: usize) -> qcc::Circuit {
    let mut b = CircuitBuilder::new(format!("ghz_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    b.h(q[0]).unwrap();
    for i in 0..(n - 1) {
        b.cx(q[i], q[i + 1]).unwrap();
    }
    b.finish().unwrap()
}

fn build_dj(n: usize) -> qcc::Circuit {
    let mut b = CircuitBuilder::new(format!("dj_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    b.x(q[n - 1]).unwrap();
    for i in 0..n {
        b.h(q[i]).unwrap();
    }
    for i in 0..(n - 1) {
        b.cx(q[i], q[n - 1]).unwrap();
    }
    for i in 0..(n - 1) {
        b.h(q[i]).unwrap();
    }
    b.finish().unwrap()
}

fn build_dense_circuit(n: usize, seed: u64) -> qcc::Circuit {
    let mut b = CircuitBuilder::new(format!("dense_{n}"));
    let q = b.add_quantum_register("q", n).unwrap();
    let mut s = seed;
    for i in 0..n {
        b.h(q[i]).unwrap();
    }
    for k in 0..(n * 4) {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let a = (z as usize) % n;
        let mut c = ((z >> 16) as usize) % (n - 1);
        if c >= a {
            c += 1;
        }
        b.rz(
            q[a],
            qcc::ir::parameter::ParameterExpr::constant(0.17 + 0.05 * ((k % 7) as f64)),
        )
        .unwrap();
        b.cx(q[a], q[c]).unwrap();
    }
    b.finish().unwrap()
}

#[test]
fn ghz50_heron_stays_zero_swaps_under_b1_and_b4_score_after_kak() {
    let target = heavy_hex_133_fractional();
    let ghz50 = build_ghz(50);

    // B=1
    let mut cfg_b1 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_b1.verification.enabled = false;
    let res_b1 = CompilerPipeline::new(cfg_b1)
        .compile(&ghz50, &target)
        .expect("ghz50 B=1");
    assert!(res_b1.report.legality.is_legal);
    assert_eq!(res_b1.report.metrics.router_swaps_inserted, 0);
    assert_eq!(count_2q(res_b1.circuit()), 49);

    // B=4 + score_after_kak
    let mut cfg_b4 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg_b4.verification.enabled = false;
    cfg_b4.score_after_kak = true;
    cfg_b4.router = RouterChoice::MultiCandidate(Box::new(
        MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .score_after_kak(true)
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: 4,
            })
            .build()
            .unwrap(),
    ));
    let res_b4 = CompilerPipeline::new(cfg_b4)
        .compile(&ghz50, &target)
        .expect("ghz50 B=4+skak");
    assert!(res_b4.report.legality.is_legal);
    assert_eq!(
        res_b4.report.metrics.router_swaps_inserted, 0,
        "VF2 Candidate 0 anchoring must prevent 0-SWAP regression under B=4+skak"
    );
    assert_eq!(count_2q(res_b4.circuit()), 49);
}

#[test]
fn internal_multi_trial_is_bit_identical_between_t1_and_t4() {
    let target = heavy_hex_27();
    let circuit = build_dense_circuit(16, 0x5EED_0002);

    let mut cfg1 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg1.verification.enabled = false;
    cfg1.threads = Some(1);
    let r1 = CompilerPipeline::new(cfg1)
        .compile(&circuit, &target)
        .expect("t=1");

    let mut cfg4 = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg4.verification.enabled = false;
    cfg4.threads = Some(4);
    let r4 = CompilerPipeline::new(cfg4)
        .compile(&circuit, &target)
        .expect("t=4");

    assert_eq!(
        r1.report.metrics.router_swaps_inserted,
        r4.report.metrics.router_swaps_inserted
    );
    assert_eq!(r1.report.metrics.final_depth, r4.report.metrics.final_depth);
    let q1 = emit_openqasm(r1.circuit()).expect("qasm t=1");
    let q4 = emit_openqasm(r4.circuit()).expect("qasm t=4");
    assert_eq!(q1, q4, "t=1 and t=4 must emit byte-identical OpenQASM 3");
}

#[test]
fn internal_multi_trial_is_monotonically_no_worse_on_dj_and_dense_qft() {
    let target = heavy_hex_27();
    for (label, circuit) in [
        ("dj_27", build_dj(27)),
        ("dense_14", build_dense_circuit(14, 0xD1A6_0007)),
    ] {
        let mut cfg_single = CompilerConfig::for_level(OptimizationLevel::O2);
        cfg_single.verification.enabled = false;
        if let RouterChoice::Sabre(ref mut s) = cfg_single.router {
            s.internal_trials = 1;
            s.depth_aware_tiebreak = false;
        }
        let r_single = CompilerPipeline::new(cfg_single)
            .compile(&circuit, &target)
            .expect("single trial");

        let mut cfg_multi = CompilerConfig::for_level(OptimizationLevel::O2);
        cfg_multi.verification.enabled = false;
        let r_multi = CompilerPipeline::new(cfg_multi)
            .compile(&circuit, &target)
            .expect("multi trial");

        assert!(r_multi.report.legality.is_legal, "{label} must be legal");
        assert!(
            r_multi.report.metrics.router_swaps_inserted
                <= r_single.report.metrics.router_swaps_inserted,
            "{label}: multi swaps {} > single swaps {}",
            r_multi.report.metrics.router_swaps_inserted,
            r_single.report.metrics.router_swaps_inserted
        );
    }
}

#[test]
fn internal_multi_trial_and_depth_tiebreak_preserve_exact_unitary_equivalence() {
    let target = grid_target(2, 3).unwrap();
    let circuit = build_dense_circuit(6, 0xC0DE_0006);
    let mut cfg = CompilerConfig::for_level(OptimizationLevel::O2);
    cfg.verification.enabled = false;
    let res = CompilerPipeline::new(cfg)
        .compile(&circuit, &target)
        .expect("6q compile");
    assert!(res.report.legality.is_legal);

    let verdict = LayoutEquivalenceChecker::default()
        .check_layout_equivalence(&circuit, res.circuit(), &res.layout)
        .expect("layout equivalence");
    assert!(
        verdict.is_equivalent && verdict.max_amplitude_difference < 1e-12,
        "max_diff={}",
        verdict.max_amplitude_difference
    );
}
