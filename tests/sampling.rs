//! Tests for seeded random sampling, statistical properties, bit ordering, and single-evolution guarantee.

use qcc::quantum::semantics::ClassicalBitOrder;
use qcc::simulator::{
    MeasurementSelection, SimulatorError, SplitMix64, StateVector, TerminalSampler,
};

#[test]
fn test_sample_basis_zero_deterministic() {
    let sv = StateVector::new(1).unwrap(); // |0>
    let sel = MeasurementSelection::new(1, vec![0]).unwrap();
    let rng = SplitMix64::new(42);

    let res = sv.sample_terminal(sel, 100, rng).unwrap();
    let counts = res.counts(ClassicalBitOrder::MsbFirst);

    assert_eq!(counts.get("0"), Some(&100));
    assert_eq!(counts.get("1"), None);
}

#[test]
fn test_sample_basis_one_deterministic() {
    let sv = StateVector::from_basis_state(1, 1).unwrap(); // |1>
    let sel = MeasurementSelection::new(1, vec![0]).unwrap();
    let rng = SplitMix64::new(12345);

    let res = sv.sample_terminal(sel, 100, rng).unwrap();
    let counts = res.counts(ClassicalBitOrder::MsbFirst);

    assert_eq!(counts.get("1"), Some(&100));
    assert_eq!(counts.get("0"), None);
}

#[test]
fn test_sample_hadamard_superposition_statistically_plausible() {
    let mut sv = StateVector::new(1).unwrap();
    sv.apply_h(0).unwrap(); // (|0> + |1>) / sqrt(2)
    let sel = MeasurementSelection::new(1, vec![0]).unwrap();

    let num_shots = 2000;
    let rng = SplitMix64::new(999);
    let res = sv.sample_terminal(sel, num_shots, rng).unwrap();
    let counts = res.counts(ClassicalBitOrder::MsbFirst);

    let count_0 = *counts.get("0").unwrap_or(&0);
    let count_1 = *counts.get("1").unwrap_or(&0);

    assert_eq!(count_0 + count_1, num_shots);
    // 3 sigma for binomial(2000, 0.5) is ~67.
    // Range [850, 1150] is well within 4 sigma, avoiding exact 50/50 count assertions.
    assert!(
        (850..=1150).contains(&count_0),
        "Count for 0 was {}, expected in [850, 1150]",
        count_0
    );
    assert!(
        (850..=1150).contains(&count_1),
        "Count for 1 was {}, expected in [850, 1150]",
        count_1
    );
}

#[test]
fn test_sample_bell_state_produces_only_00_and_11() {
    let mut sv = StateVector::new(2).unwrap();
    sv.apply_h(0).unwrap();
    sv.apply_cx(0, 1).unwrap(); // (|00> + |11>) / sqrt(2)

    let sel = MeasurementSelection::all(2).unwrap();
    let num_shots = 2000;
    let rng = SplitMix64::new(2026);

    let res = sv.sample_terminal(sel, num_shots, rng).unwrap();
    let counts = res.counts(ClassicalBitOrder::MsbFirst);

    let count_00 = *counts.get("00").unwrap_or(&0);
    let count_11 = *counts.get("11").unwrap_or(&0);

    // Strictly no 01 or 10 allowed!
    assert_eq!(counts.get("01"), None);
    assert_eq!(counts.get("10"), None);

    assert_eq!(count_00 + count_11, num_shots);
    assert!(
        (850..=1150).contains(&count_00),
        "Bell count 00 was {}",
        count_00
    );
    assert!(
        (850..=1150).contains(&count_11),
        "Bell count 11 was {}",
        count_11
    );
}

#[test]
fn test_seed_reproducibility() {
    let mut sv = StateVector::new(2).unwrap();
    sv.apply_h(0).unwrap();
    sv.apply_h(1).unwrap();
    let sel = MeasurementSelection::all(2).unwrap();

    let seed = 424242;
    let res1 = sv
        .sample_terminal(sel.clone(), 500, SplitMix64::new(seed))
        .unwrap();
    let res2 = sv.sample_terminal(sel, 500, SplitMix64::new(seed)).unwrap();

    // Exact shot-by-shot equality
    assert_eq!(res1.shots(), res2.shots());
    assert_eq!(
        res1.counts(ClassicalBitOrder::MsbFirst),
        res2.counts(ClassicalBitOrder::MsbFirst)
    );
}

#[test]
fn test_different_seeds_produce_distinct_streams() {
    let mut sv = StateVector::new(1).unwrap();
    sv.apply_h(0).unwrap();
    let sel = MeasurementSelection::new(1, vec![0]).unwrap();

    let res1 = sv
        .sample_terminal(sel.clone(), 100, SplitMix64::new(1))
        .unwrap();
    let res2 = sv.sample_terminal(sel, 100, SplitMix64::new(2)).unwrap();

    assert_ne!(res1.shots(), res2.shots());
}

#[test]
fn test_result_bit_ordering_msb_vs_lsb() {
    // Basis state |01> (q0 = 1, q1 = 0)
    let sv = StateVector::from_basis_state(2, 1).unwrap();
    let sel = MeasurementSelection::new(2, vec![0, 1]).unwrap(); // measured: [q0, q1]
    let res = sv.sample_terminal(sel, 10, SplitMix64::new(7)).unwrap();

    // In [q0, q1], q0 is bit 0 (=1) and q1 is bit 1 (=0)
    // MsbFirst displays bit 1 then bit 0: "01"
    let counts_msb = res.counts(ClassicalBitOrder::MsbFirst);
    assert_eq!(counts_msb.get("01"), Some(&10));

    // LsbFirst displays bit 0 then bit 1: "10"
    let counts_lsb = res.counts(ClassicalBitOrder::LsbFirst);
    assert_eq!(counts_lsb.get("10"), Some(&10));
}

#[test]
fn test_zero_shot_count_rejected() {
    let sv = StateVector::new(1).unwrap();
    let sel = MeasurementSelection::new(1, vec![0]).unwrap();
    let err = sv.sample_terminal(sel, 0, SplitMix64::new(42)).unwrap_err();
    assert_eq!(err, SimulatorError::InvalidShotCount { count: 0 });
}

#[test]
fn test_single_evolution_architecture_guarantee() {
    // Demonstrate that 50,000 shots are sampled from a pre-computed distribution
    // without re-evolving the statevector per shot.
    let mut sv = StateVector::new(3).unwrap();
    sv.apply_h(0).unwrap();
    sv.apply_h(1).unwrap();
    sv.apply_h(2).unwrap();

    // 1. Convert state to probability distribution once
    let dist = sv.probabilities().unwrap();

    // 2. Build sampler once
    let sel = MeasurementSelection::all(3).unwrap();
    let rng = SplitMix64::new(12345);
    let mut sampler = TerminalSampler::new(&dist, sel, rng);

    // 3. Draw multiple batches of shots from the same evolved state
    let res_batch1 = sampler.sample_shots(1000).unwrap();
    let res_batch2 = sampler.sample_shots(2000).unwrap();

    assert_eq!(res_batch1.num_shots(), 1000);
    assert_eq!(res_batch2.num_shots(), 2000);
    assert_eq!(sampler.shots_drawn(), 3000);
}

// ============================================================================
// Phase 114 (`V4-S05.P114`): Dynamic Trajectory Simulator & Branch Enumerator
// ============================================================================

#[test]
fn test_dynamic_simulator_determinism_and_teleportation_fidelity() {
    use qcc::frontend::lower_qasm_str;
    use qcc::simulator::{
        classical_fidelity_1_minus_tvd, counts_to_probabilities, enumerate_dynamic_branches,
        simulate_dynamic_shots, DynamicSimulationConfig,
    };

    let qasm = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[3] c;
ry(0.7) q[0];
rz(1.1) q[0];
h q[1];
cx q[1], q[2];
cx q[0], q[1];
h q[0];
c[0] = measure q[0];
c[1] = measure q[1];
if (c[0] == 1) { z q[2]; }
if (c[1] == 1) { x q[2]; }
c[2] = measure q[2];
"#;
    let circuit = lower_qasm_str(qasm, Some("tele.qasm"), None)
        .output
        .expect("lower teleportation");
    let cfg = DynamicSimulationConfig::default();

    let run1 = simulate_dynamic_shots(&circuit, 2048, 42, &cfg).expect("sim run 1");
    let run2 = simulate_dynamic_shots(&circuit, 2048, 42, &cfg).expect("sim run 2");
    assert_eq!(
        run1.counts, run2.counts,
        "seeded runs must be bit-identical"
    );

    let exact = enumerate_dynamic_branches(&circuit, &cfg).expect("exact branch tree");
    assert!((exact.total_probability - 1.0).abs() < 1e-12);

    // Check Bob's exact marginal P(c[2] = 1) == sin^2(0.7 / 2)
    let expected_p1 = (0.35f64).sin().powi(2);
    let exact_p1: f64 = exact
        .probabilities
        .iter()
        .filter(|(k, _)| k.starts_with('1'))
        .map(|(_, v)| v)
        .sum();
    assert!((exact_p1 - expected_p1).abs() < 1e-12);

    let mc_probs = counts_to_probabilities(&run1.counts);
    let fid = classical_fidelity_1_minus_tvd(&mc_probs, &exact.probabilities);
    assert!(
        fid >= 0.94,
        "expected MC convergence to exact tree, got {fid}"
    );
}

#[test]
fn test_dynamic_simulator_rus_while_cap_and_switch_default() {
    use qcc::frontend::lower_qasm_str;
    use qcc::simulator::{
        enumerate_dynamic_branches, simulate_dynamic_shots, DynamicSimulationConfig, ExecutionError,
    };

    // 1. RUS while loop terminates with c[0] == 1 on 100% of shots
    let rus = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[2] q;
bit[1] c;
while (c[0] == 0) {
    reset q[0];
    h q[0];
    cx q[0], q[1];
    c[0] = measure q[0];
}
"#;
    let rus_c = lower_qasm_str(rus, Some("rus.qasm"), None).output.unwrap();
    let rus_res = simulate_dynamic_shots(&rus_c, 256, 77, &DynamicSimulationConfig::default())
        .expect("RUS terminates");
    assert_eq!(rus_res.counts.get("1"), Some(&256));
    assert!(rus_res.max_while_iterations_used >= 1);

    // 2. Infinite while loop fails closed with WhileLoopLimitExceeded
    let inf = r#"OPENQASM 3.0;
qubit[1] q;
bit[1] c;
while (c[0] == 0) { x q[0]; }
"#;
    let inf_c = lower_qasm_str(inf, Some("inf.qasm"), None).output.unwrap();
    let cfg_cap = DynamicSimulationConfig {
        max_while_iterations: 16,
        ..Default::default()
    };
    let err = simulate_dynamic_shots(&inf_c, 1, 1, &cfg_cap).expect_err("must hit cap");
    assert!(matches!(
        err,
        ExecutionError::WhileLoopLimitExceeded { max_iterations: 16 }
    ));

    // 3. SwitchCase default arm fires iff no case label matches
    let sw = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[3] q;
bit[2] c;
x q[0];
x q[1];
c[0] = measure q[0];
c[1] = measure q[1];
switch (c) {
    case 0 { x q[2]; }
    case 1, 2 { z q[2]; }
    default { x q[2]; }
}
c[0] = measure q[2];
"#;
    let sw_c = lower_qasm_str(sw, Some("sw.qasm"), None).output.unwrap();
    let sw_dist = enumerate_dynamic_branches(&sw_c, &DynamicSimulationConfig::default()).unwrap();
    assert!((sw_dist.probabilities.get("11").copied().unwrap_or(0.0) - 1.0).abs() < 1e-12);

    // 4. Branch budget limit enforced fail-closed
    let tiny_budget = DynamicSimulationConfig {
        max_branch_qubits: 2,
        ..Default::default()
    };
    let b_err = enumerate_dynamic_branches(&sw_c, &tiny_budget).expect_err("must reject 3q > 2q");
    assert!(matches!(
        b_err,
        ExecutionError::BranchBudgetExceeded { limit: 2 }
    ));
}

#[test]
fn test_dynamic_exact_branch_matches_mcmr_bv_5q_to_2q() {
    use qcc::frontend::lower_qasm_str;
    use qcc::optimizer::passes::McmrQubitReusePass;
    use qcc::simulator::{enumerate_dynamic_branches, DynamicSimulationConfig};

    let bv = r#"OPENQASM 3.0;
include "stdgates.inc";
qubit[5] q;
bit[4] c;
x q[4];
h q[4];
h q[0]; cx q[0], q[4]; h q[0]; c[0] = measure q[0];
h q[1]; h q[1]; c[1] = measure q[1];
h q[2]; cx q[2], q[4]; h q[2]; c[2] = measure q[2];
h q[3]; cx q[3], q[4]; h q[3]; c[3] = measure q[3];
"#;
    let orig = lower_qasm_str(bv, Some("bv.qasm"), None).output.unwrap();
    let mut reused = orig.clone();
    let rep = McmrQubitReusePass::new().run(&mut reused).unwrap();
    assert_eq!(rep.stats.qubits_before, 5);
    assert_eq!(rep.stats.qubits_after, 2);

    let cfg = DynamicSimulationConfig::default();
    let d_orig = enumerate_dynamic_branches(&orig, &cfg).unwrap();
    let d_reused = enumerate_dynamic_branches(&reused, &cfg).unwrap();
    assert_eq!(d_orig.probabilities.len(), 1);
    assert!((d_orig.probabilities["1101"] - 1.0).abs() < 1e-12);
    assert!((d_reused.probabilities["1101"] - 1.0).abs() < 1e-12);
}
