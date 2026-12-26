//! Comprehensive exact-equivalence & benchmark tests for Track C Phase C2
//! (`T`-par, zero-ancilla Pauli-`T` merging, and opt-in Hadamard gadgetization).

use std::f64::consts::PI;

use qcc::ir::circuit::Circuit;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::simulator::{execute_circuit, execute_circuit_with_initial_state, StateVector};

use qcc_ftqc::{
    apply_h_gadgetization, decompose_circuit_gridsynth, estimate_ftqc_resources,
    optimize_clifford_t, pauli_t_merge, synthesize_mcx, t_par_optimize, verify_h_gadget_branches,
    GridsynthConfig, McxAncillaMode, McxConfig, McxSpec, TOptConfig,
};

fn add_g(c: &mut Circuit, name: &str, qubits: &[usize]) {
    c.add_operation(Operation::custom_gate(
        name,
        qubits.iter().map(|&q| QubitId(q)).collect(),
        vec![],
    ))
    .unwrap();
}

fn add_rz(c: &mut Circuit, q: usize, angle: f64) {
    c.add_operation(Operation::custom_gate(
        "rz",
        vec![QubitId(q)],
        vec![ParameterExpr::Constant(angle)],
    ))
    .unwrap();
}

fn add_cp(c: &mut Circuit, ctrl: usize, targ: usize, angle: f64) {
    // Exact decomposition cp(theta) = rz(theta/2, ctrl); rz(theta/2, targ); cx; rz(-theta/2, targ); cx
    add_rz(c, ctrl, angle * 0.5);
    add_rz(c, targ, angle * 0.5);
    add_g(c, "cx", &[ctrl, targ]);
    add_rz(c, targ, -angle * 0.5);
    add_g(c, "cx", &[ctrl, targ]);
}

/// Amy et al. (2013) exact 7-`T` `CCX(c0, c1, tgt)` decomposition.
fn add_ccx_7t(c: &mut Circuit, c0: usize, c1: usize, tgt: usize) {
    add_g(c, "h", &[tgt]);
    add_g(c, "cx", &[c1, tgt]);
    add_g(c, "tdg", &[tgt]);
    add_g(c, "cx", &[c0, tgt]);
    add_g(c, "t", &[tgt]);
    add_g(c, "cx", &[c1, tgt]);
    add_g(c, "tdg", &[tgt]);
    add_g(c, "cx", &[c0, tgt]);
    add_g(c, "t", &[c1]);
    add_g(c, "t", &[tgt]);
    add_g(c, "h", &[tgt]);
    add_g(c, "cx", &[c0, c1]);
    add_g(c, "t", &[c0]);
    add_g(c, "tdg", &[c1]);
    add_g(c, "cx", &[c0, c1]);
}

/// Computes `min_phi ||psi_a - e^{i phi} psi_b||_2`.
fn state_error_up_to_global_phase(a: &StateVector, b: &StateVector) -> f64 {
    let aa = a.amplitudes();
    let bb = b.amplitudes();
    assert_eq!(aa.len(), bb.len());
    let (mut ir, mut ii) = (0.0f64, 0.0f64);
    for (u, v) in aa.iter().zip(bb.iter()) {
        ir += u.re * v.re + u.im * v.im;
        ii += u.re * v.im - u.im * v.re;
    }
    let mag = (ir * ir + ii * ii).sqrt().max(1e-30);
    let (pr, pi) = (ir / mag, ii / mag);
    let mut err_sq = 0.0f64;
    for (u, v) in aa.iter().zip(bb.iter()) {
        let er = v.re - (pr * u.re - pi * u.im);
        let ei = v.im - (pr * u.im + pi * u.re);
        err_sq += er * er + ei * ei;
    }
    err_sq.sqrt()
}

/// Builds a deterministic non-trivial initial superposition over `n` qubits so phase errors on
/// all basis amplitudes are exercised simultaneously.
fn entangled_test_state(n: usize, seed: u64) -> StateVector {
    let dim = 1usize << n;
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut next_f = || {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 11) as f64 / ((1u64 << 53) as f64)) * 2.0 - 1.0
    };
    let mut init = Circuit::new("zero");
    init.add_quantum_register("q", n).unwrap();
    let mut amps = execute_circuit(&init).unwrap().0.amplitudes().to_vec();
    let mut norm_sq = 0.0f64;
    for a in amps.iter_mut().take(dim) {
        a.re = next_f();
        a.im = next_f();
        norm_sq += a.re * a.re + a.im * a.im;
    }
    let inv = norm_sq.sqrt();
    for a in &mut amps {
        a.re /= inv;
        a.im /= inv;
    }
    StateVector::from_amplitudes(n, amps).unwrap()
}

/// Verifies exact statevector equivalence `< tol` across computational basis probes AND
/// entangled superpositions.
fn verify_equiv(orig: &Circuit, opt: &Circuit, tol: f64, label: &str) -> f64 {
    let n = orig.num_qubits();
    assert_eq!(n, opt.num_qubits(), "{label}: qubit count changed");
    let mut max_err = 0.0f64;

    // 1. Entangled superposition probe (exercises all 2^n amplitudes & relative phases simultaneously!).
    for seed in [1u64, 42u64] {
        let psi = entangled_test_state(n, seed.wrapping_add(n as u64 * 17));
        let sv_a = execute_circuit_with_initial_state(orig, psi.clone())
            .unwrap()
            .0;
        let sv_b = execute_circuit_with_initial_state(opt, psi).unwrap().0;
        let err = state_error_up_to_global_phase(&sv_a, &sv_b);
        max_err = max_err.max(err);
    }

    // 2. Computational basis probes (all for n <= 4, sampled corner states for n <= 8).
    let basis_list: Vec<usize> = if n <= 4 {
        (0..(1usize << n)).collect()
    } else {
        vec![0, 1, (1usize << n) - 1, 0b101010 & ((1usize << n) - 1)]
    };
    let mut zero = Circuit::new("z");
    zero.add_quantum_register("q", n).unwrap();
    let zero_amps = execute_circuit(&zero).unwrap().0.amplitudes().to_vec();
    for basis in basis_list {
        let mut amps = zero_amps.clone();
        amps[0].re = 0.0;
        amps[basis].re = 1.0;
        let sv_in = StateVector::from_amplitudes(n, amps).unwrap();
        let sv_a = execute_circuit_with_initial_state(orig, sv_in.clone())
            .unwrap()
            .0;
        let sv_b = execute_circuit_with_initial_state(opt, sv_in).unwrap().0;
        let err = state_error_up_to_global_phase(&sv_a, &sv_b);
        max_err = max_err.max(err);
    }

    assert!(
        max_err < tol,
        "{label}: statevector mismatch {max_err:.3e} >= {tol:.3e}"
    );
    max_err
}

fn build_ripple_carry_adder_4q() -> Circuit {
    // 4-qubit Cuccaro-style carry-ripple fragment using 7-T Toffolis + CNOTs.
    let mut c = Circuit::new("adder_4q");
    c.add_quantum_register("q", 4).unwrap();
    // MAJ(0, 1, 2)
    add_g(&mut c, "cx", &[2, 1]);
    add_g(&mut c, "cx", &[2, 0]);
    add_ccx_7t(&mut c, 0, 1, 2);
    // Compute carry into 3
    add_g(&mut c, "cx", &[2, 3]);
    // UMA(0, 1, 2)
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[2, 0]);
    add_g(&mut c, "cx", &[0, 1]);
    c
}

fn build_ripple_carry_adder_6q() -> Circuit {
    // 6-qubit 2-stage Cuccaro MAJ/UMA ripple-carry adder (4 Toffolis = 28 T).
    let mut c = Circuit::new("adder_6q");
    c.add_quantum_register("q", 6).unwrap();
    // MAJ(0,1,2)
    add_g(&mut c, "cx", &[2, 1]);
    add_g(&mut c, "cx", &[2, 0]);
    add_ccx_7t(&mut c, 0, 1, 2);
    // MAJ(2,3,4)
    add_g(&mut c, "cx", &[4, 3]);
    add_g(&mut c, "cx", &[4, 2]);
    add_ccx_7t(&mut c, 2, 3, 4);
    // Carry out into 5
    add_g(&mut c, "cx", &[4, 5]);
    // UMA(2,3,4)
    add_ccx_7t(&mut c, 2, 3, 4);
    add_g(&mut c, "cx", &[4, 2]);
    add_g(&mut c, "cx", &[2, 3]);
    // UMA(0,1,2)
    add_ccx_7t(&mut c, 0, 1, 2);
    add_g(&mut c, "cx", &[2, 0]);
    add_g(&mut c, "cx", &[0, 1]);
    c
}

fn build_qft(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("qft_{n}"));
    c.add_quantum_register("q", n).unwrap();
    for i in 0..n {
        add_g(&mut c, "h", &[i]);
        for j in (i + 1)..n {
            let angle = PI / (1usize << (j - i)) as f64;
            add_cp(&mut c, j, i, angle);
        }
    }
    for i in 0..(n / 2) {
        add_g(&mut c, "swap", &[i, n - 1 - i]);
    }
    c
}

fn build_trotter_ising(n: usize, reps: usize) -> Circuit {
    let mut c = Circuit::new(format!("ising_{n}q_{reps}r"));
    c.add_quantum_register("q", n).unwrap();
    let j_angle = 0.37;
    let h_angle = 0.21;
    for _ in 0..reps {
        for i in 0..(n - 1) {
            add_g(&mut c, "cx", &[i, i + 1]);
            add_rz(&mut c, i + 1, 2.0 * j_angle);
            add_g(&mut c, "cx", &[i, i + 1]);
        }
        for i in 0..n {
            add_g(&mut c, "h", &[i]);
            add_rz(&mut c, i, 2.0 * h_angle);
            add_g(&mut c, "h", &[i]);
        }
    }
    c
}

fn pct_delta(before: usize, after: usize) -> String {
    if before == 0 {
        return "0.0%".to_string();
    }
    let pct = (after as f64 - before as f64) * 100.0 / (before as f64);
    format!("{pct:+.1}%")
}

struct BenchRow {
    name: String,
    qubits: usize,
    t_b: usize,
    t_a: usize,
    td_b: usize,
    td_a: usize,
    cx_b: usize,
    cx_a: usize,
    max_err: f64,
}

fn run_and_check(name: &str, circuit: &Circuit, tol: f64) -> BenchRow {
    let res = optimize_clifford_t(circuit, &TOptConfig::default()).unwrap();
    assert!(
        res.report.t_count_after <= res.report.t_count_before,
        "{name}: t_count regressed {} -> {}",
        res.report.t_count_before,
        res.report.t_count_after
    );
    assert!(
        res.report.t_depth_after <= res.report.t_depth_before,
        "{name}: t_depth regressed {} -> {}",
        res.report.t_depth_before,
        res.report.t_depth_after
    );
    let max_err = verify_equiv(circuit, &res.circuit, tol, name);
    BenchRow {
        name: name.to_string(),
        qubits: circuit.num_qubits(),
        t_b: res.report.t_count_before,
        t_a: res.report.t_count_after,
        td_b: res.report.t_depth_before,
        td_a: res.report.t_depth_after,
        cx_b: res.report.cnot_count_before,
        cx_a: res.report.cnot_count_after,
        max_err,
    }
}

#[test]
fn test_1_planted_phase_poly_and_serial_t_chains() {
    // (a) Serial T^8 cancels completely.
    let mut serial = Circuit::new("serial_t8");
    serial.add_quantum_register("q", 2).unwrap();
    for _ in 0..8 {
        add_g(&mut serial, "t", &[0]);
    }
    let res = optimize_clifford_t(&serial, &TOptConfig::default()).unwrap();
    assert_eq!(res.report.t_count_after, 0);
    assert_eq!(res.report.t_depth_after, 0);
    verify_equiv(&serial, &res.circuit, 1e-11, "serial_t8");

    // (b) Planted parity cancellation: T(0); CX(0,1); T(1); CX(0,1); Tdg(1) -> parity (0^1)
    // stays intact, while T(0); CX(1,0); Tdg(0); CX(1,0) cancels completely!
    let mut planted = Circuit::new("planted_cancel");
    planted.add_quantum_register("q", 3).unwrap();
    add_g(&mut planted, "t", &[0]);
    add_g(&mut planted, "cx", &[1, 0]);
    add_g(&mut planted, "t", &[0]); // parity x0 ^ x1
    add_g(&mut planted, "cx", &[1, 2]);
    add_g(&mut planted, "cx", &[2, 0]); // parity x0 ^ x2
    add_g(&mut planted, "cx", &[2, 0]);
    add_g(&mut planted, "cx", &[1, 2]);
    add_g(&mut planted, "tdg", &[0]); // cancels x0 ^ x1!
    add_g(&mut planted, "cx", &[1, 0]);
    add_g(&mut planted, "t", &[0]); // merges with first T(0) -> S(0)!

    let tpar = t_par_optimize(&planted).unwrap();
    assert_eq!(tpar.t_count_after, 0, "expected full planted cancellation");
    verify_equiv(&planted, &tpar.circuit, 1e-11, "planted_cancel");

    // (c) T-depth compression across 4q parity tree (4 odd terms of rank 4 -> T-depth 1!).
    let mut depth4 = Circuit::new("depth_compress_4q");
    depth4.add_quantum_register("q", 4).unwrap();
    add_g(&mut depth4, "t", &[0]);
    add_g(&mut depth4, "cx", &[0, 1]);
    add_g(&mut depth4, "t", &[1]); // x0^x1
    add_g(&mut depth4, "cx", &[1, 2]);
    add_g(&mut depth4, "t", &[2]); // x0^x1^x2
    add_g(&mut depth4, "cx", &[2, 3]);
    add_g(&mut depth4, "t", &[3]); // x0^x1^x2^x3
    let r4 = t_par_optimize(&depth4).unwrap();
    assert_eq!(r4.t_depth_before, 4);
    assert_eq!(
        r4.t_depth_after, 1,
        "4 independent parities fit in T-depth 1"
    );
    assert_eq!(r4.t_count_after, 4);
    verify_equiv(&depth4, &r4.circuit, 1e-11, "depth_compress_4q");

    // (d) Direct pauli_t_merge reduces a commuting non-phase-poly pair across H gates.
    let mut cross_h = Circuit::new("cross_h_pauli");
    cross_h.add_quantum_register("q", 2).unwrap();
    add_g(&mut cross_h, "h", &[0]);
    add_g(&mut cross_h, "t", &[0]); // exp(-i pi/8 X_0)
    add_g(&mut cross_h, "h", &[0]);
    add_g(&mut cross_h, "h", &[0]);
    add_g(&mut cross_h, "cx", &[0, 1]);
    add_g(&mut cross_h, "t", &[1]); // Z_0 Z_1 commutes with X_0? Wait use H-Z-H -> X_0 X_1
    add_g(&mut cross_h, "cx", &[0, 1]);
    add_g(&mut cross_h, "h", &[0]);
    add_g(&mut cross_h, "tdg", &[0]); // cancels first exp(-i pi/8 X_0)!
    add_g(&mut cross_h, "h", &[0]);
    // Also a simple commuting pair on distinct Paulis: X_0 * X_1 and X_0
    let mut comm = Circuit::new("commuting_xx");
    comm.add_quantum_register("q", 2).unwrap();
    add_g(&mut comm, "h", &[0]);
    add_g(&mut comm, "t", &[0]); // X_0
    add_g(&mut comm, "h", &[0]);
    add_g(&mut comm, "h", &[1]);
    add_g(&mut comm, "cx", &[0, 1]);
    add_g(&mut comm, "t", &[1]); // Z_0 X_1? No, H(1) before CX -> H(0),H(1) after gives X_0 X_1!
    add_g(&mut comm, "cx", &[0, 1]);
    add_g(&mut comm, "h", &[1]);
    add_g(&mut comm, "h", &[0]);
    add_g(&mut comm, "tdg", &[0]); // X_0
    add_g(&mut comm, "h", &[0]);
    let pm = pauli_t_merge(&comm).unwrap();
    assert!(pm.t_count_after <= pm.t_count_before);
    verify_equiv(&comm, &pm.circuit, 1e-11, "commuting_xx");
    verify_equiv(
        &cross_h,
        &pauli_t_merge(&cross_h).unwrap().circuit,
        1e-11,
        "cross_h",
    );
}

#[test]
fn test_2_toffoli_and_pairs() {
    // Single 7-T Toffoli.
    let mut tof = Circuit::new("toffoli_7t");
    tof.add_quantum_register("q", 3).unwrap();
    add_ccx_7t(&mut tof, 0, 1, 2);
    let r1 = run_and_check("toffoli_7t", &tof, 1e-11);
    assert_eq!(r1.t_b, 7);
    assert_eq!(r1.t_a, 7);

    // Back-to-back Toffoli pair -> CCX^2 = I (14 T -> 0 T!).
    let mut tof2 = Circuit::new("toffoli_pair_b2b");
    tof2.add_quantum_register("q", 3).unwrap();
    add_ccx_7t(&mut tof2, 0, 1, 2);
    add_ccx_7t(&mut tof2, 0, 1, 2);
    let r2 = run_and_check("toffoli_pair_b2b", &tof2, 1e-11);
    assert_eq!(r2.t_b, 14);
    assert_eq!(r2.t_a, 0, "back-to-back Toffolis must cancel completely");

    // Shared-control Toffoli pair: CCX(0,1,2); CCX(0,1,3) -> shared control phase terms merge!
    let mut tof_sc = Circuit::new("toffoli_shared_ctrl");
    tof_sc.add_quantum_register("q", 4).unwrap();
    add_ccx_7t(&mut tof_sc, 0, 1, 2);
    add_ccx_7t(&mut tof_sc, 0, 1, 3);
    let r3 = run_and_check("toffoli_shared_ctrl", &tof_sc, 1e-11);
    assert_eq!(r3.t_b, 14);
    assert!(
        r3.t_a <= 8,
        "shared-control Toffolis should merge shared (0,1,0^1) terms (got {})",
        r3.t_a
    );
}

#[test]
fn test_3_to_6_benchmark_table_and_exact_equivalence() {
    let mut rows: Vec<BenchRow> = Vec::new();

    // 1. Back-to-back & shared-control Toffoli pairs.
    let mut tof_b2b = Circuit::new("tof_pair_b2b");
    tof_b2b.add_quantum_register("q", 3).unwrap();
    add_ccx_7t(&mut tof_b2b, 0, 1, 2);
    add_ccx_7t(&mut tof_b2b, 0, 1, 2);
    rows.push(run_and_check("Toffoli pair (b2b)", &tof_b2b, 1e-11));

    let mut tof_sc = Circuit::new("tof_shared");
    tof_sc.add_quantum_register("q", 4).unwrap();
    add_ccx_7t(&mut tof_sc, 0, 1, 2);
    add_ccx_7t(&mut tof_sc, 0, 1, 3);
    rows.push(run_and_check("Toffoli pair (shared)", &tof_sc, 1e-11));

    // 2. Ripple-carry adders (4q, 6q).
    let add4 = build_ripple_carry_adder_4q();
    rows.push(run_and_check("Adder 4q (MAJ/UMA)", &add4, 1e-11));
    let add6 = build_ripple_carry_adder_6q();
    rows.push(run_and_check("Adder 6q (MAJ/UMA)", &add6, 1e-11));

    // 3. MCX(4) and MCX(5): VChainClean (exact Clifford+T) and NoAncilla (via Gridsynth).
    let mcx_cfg = McxConfig {
        expand_toffoli: true,
    };
    let mcx4_vc = synthesize_mcx(
        &McxSpec {
            num_qubits: 7,
            controls: (0..4).map(QubitId).collect(),
            target: QubitId(4),
            ancillas: vec![QubitId(5), QubitId(6)],
            mode: McxAncillaMode::VChainClean,
        },
        &mcx_cfg,
    )
    .unwrap()
    .circuit;
    rows.push(run_and_check("MCX(4) VChainClean", &mcx4_vc, 1e-11));

    let mcx5_vc = synthesize_mcx(
        &McxSpec {
            num_qubits: 9,
            controls: (0..5).map(QubitId).collect(),
            target: QubitId(5),
            ancillas: vec![QubitId(6), QubitId(7), QubitId(8)],
            mode: McxAncillaMode::VChainClean,
        },
        &mcx_cfg,
    )
    .unwrap()
    .circuit;
    rows.push(run_and_check("MCX(5) VChainClean", &mcx5_vc, 1e-11));

    let gs_cfg = GridsynthConfig {
        epsilon: 1e-4,
        ..GridsynthConfig::default()
    };
    let mcx4_na_raw = synthesize_mcx(
        &McxSpec {
            num_qubits: 5,
            controls: (0..4).map(QubitId).collect(),
            target: QubitId(4),
            ancillas: vec![],
            mode: McxAncillaMode::NoAncilla,
        },
        &mcx_cfg,
    )
    .unwrap()
    .circuit;
    let mcx4_na = decompose_circuit_gridsynth(&mcx4_na_raw, &gs_cfg)
        .unwrap()
        .circuit;
    rows.push(run_and_check("MCX(4) NoAncilla (GS)", &mcx4_na, 1e-11));

    // 4. QFT-4 (Gridsynth eps=1e-4).
    let qft4_raw = build_qft(4);
    let qft4 = decompose_circuit_gridsynth(&qft4_raw, &gs_cfg)
        .unwrap()
        .circuit;
    rows.push(run_and_check("QFT-4 (GS 1e-4)", &qft4, 1e-11));

    // 5. 2-rep Trotter Ising chains (4q, 6q) lowered via Gridsynth eps=1e-4.
    let ising4 = decompose_circuit_gridsynth(&build_trotter_ising(4, 2), &gs_cfg)
        .unwrap()
        .circuit;
    rows.push(run_and_check("Ising 4q 2-rep (GS)", &ising4, 1e-11));
    let ising6 = decompose_circuit_gridsynth(&build_trotter_ising(6, 2), &gs_cfg)
        .unwrap()
        .circuit;
    rows.push(run_and_check("Ising 6q 2-rep (GS)", &ising6, 1e-11));

    println!("\n=== Track C Phase C2 — T-Count & T-Depth Optimization Benchmark ===");
    println!(
        "{:<24} {:>6} {:>20} {:>22} {:>13} {:>12}",
        "Circuit",
        "Qubits",
        "T (before->after)",
        "T-depth (before->after)",
        "CNOT (b->a)",
        "Max SV Err"
    );
    println!("{}", "-".repeat(102));
    for r in &rows {
        println!(
            "{:<24} {:>6} {:>4}->{:<4} ({:>6}) {:>4}->{:<4} ({:>6})   {:>4}->{:<4}   {:.3e}",
            r.name,
            r.qubits,
            r.t_b,
            r.t_a,
            pct_delta(r.t_b, r.t_a),
            r.td_b,
            r.td_a,
            pct_delta(r.td_b, r.td_a),
            r.cx_b,
            r.cx_a,
            r.max_err
        );
    }
}

#[test]
fn test_7_hadamard_gadgetization_branches_and_adr0001() {
    // Circuit with 2 internal H gates sitting between T/Tdg gates.
    let mut c = Circuit::new("h_gadget_demo");
    c.add_quantum_register("q", 2).unwrap();
    add_g(&mut c, "h", &[0]);
    add_g(&mut c, "t", &[0]);
    add_g(&mut c, "cx", &[0, 1]);
    add_g(&mut c, "h", &[0]); // internal H #1
    add_g(&mut c, "t", &[0]);
    add_g(&mut c, "tdg", &[1]);
    add_g(&mut c, "h", &[0]); // internal H #2
    add_g(&mut c, "t", &[0]);
    add_g(&mut c, "cx", &[0, 1]);

    // Default config keeps H-gadgetization strictly OFF (0 ancillas).
    let off = optimize_clifford_t(&c, &TOptConfig::default()).unwrap();
    assert_eq!(off.report.h_gadgets_applied, 0);
    assert_eq!(off.report.ancillas_allocated, 0);
    assert_eq!(off.circuit.num_qubits(), c.num_qubits());

    // Opt-in with 1 ancilla gadgets exactly 1 internal H.
    let g1 = apply_h_gadgetization(&c, 1).unwrap();
    assert_eq!(g1.h_gadgets_applied, 1);
    assert_eq!(g1.ancillas_allocated, 1);
    let err1 = verify_h_gadget_branches(&c, &g1, 1e-12).unwrap();
    assert!(err1 < 1e-12);

    // Opt-in with 4 ancillas gadgets both internal Hs (4 branches verified + ADR-0001!).
    let g2 = apply_h_gadgetization(&c, 4).unwrap();
    assert_eq!(g2.h_gadgets_applied, 2);
    assert_eq!(g2.ancillas_allocated, 2);
    let err2 = verify_h_gadget_branches(&c, &g2, 1e-12).unwrap();
    assert!(err2 < 1e-12);
}

#[test]
fn test_8_edge_cases_and_15_random_5q_clifford_t_seeds() {
    // 1. Empty circuit.
    let mut empty = Circuit::new("empty");
    empty.add_quantum_register("q", 3).unwrap();
    let re = optimize_clifford_t(&empty, &TOptConfig::default()).unwrap();
    assert_eq!(re.report.t_count_after, 0);
    verify_equiv(&empty, &re.circuit, 1e-12, "empty");

    // 2. Pure Clifford circuit.
    let mut cliff = Circuit::new("pure_clifford");
    cliff.add_quantum_register("q", 3).unwrap();
    add_g(&mut cliff, "h", &[0]);
    add_g(&mut cliff, "s", &[0]);
    add_g(&mut cliff, "cx", &[0, 1]);
    add_g(&mut cliff, "cz", &[1, 2]);
    add_g(&mut cliff, "sdg", &[2]);
    add_g(&mut cliff, "z", &[1]);
    let rc = optimize_clifford_t(&cliff, &TOptConfig::default()).unwrap();
    assert_eq!(rc.report.t_count_after, 0);
    assert_eq!(rc.report.t_depth_after, 0);
    verify_equiv(&cliff, &rc.circuit, 1e-12, "pure_clifford");

    // 3. Non-Clifford angle must fail closed with FtqcError.
    let mut bad = Circuit::new("non_ct_angle");
    bad.add_quantum_register("q", 1).unwrap();
    add_rz(&mut bad, 0, 0.1234567);
    assert!(optimize_clifford_t(&bad, &TOptConfig::default()).is_err());
    assert!(pauli_t_merge(&bad).is_err());

    // 4. pauli_t_merge rejects measurement / reset cleanly.
    let mut meas = Circuit::new("with_meas");
    meas.add_quantum_register("q", 1).unwrap();
    meas.add_classical_register("c", 1).unwrap();
    add_g(&mut meas, "t", &[0]);
    meas.add_operation(Operation::Measure {
        qubit: QubitId(0),
        destination: ClassicalBitId(0),
    })
    .unwrap();
    assert!(pauli_t_merge(&meas).is_err());
    // optimize_clifford_t still handles it cleanly without panicking.
    assert!(optimize_clifford_t(&meas, &TOptConfig::default()).is_ok());

    // 5. Verify resources stay exact after optimization on 15 random 5q Clifford+T seeds.
    for seed in 0..15u64 {
        let mut x = seed.wrapping_mul(0xD1B5_4A32_D192_ED03).wrapping_add(1337);
        let mut next = || {
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };

        let mut c = Circuit::new(format!("rand_5q_{seed}"));
        c.add_quantum_register("q", 5).unwrap();
        let gate_count = 35 + (next() % 20) as usize;
        for _ in 0..gate_count {
            let kind = next() % 11;
            let q0 = (next() % 5) as usize;
            let q1 = (q0 + 1 + (next() % 4) as usize) % 5;
            match kind {
                0 | 1 => add_g(&mut c, "t", &[q0]),
                2 | 3 => add_g(&mut c, "tdg", &[q0]),
                4 => add_g(&mut c, "s", &[q0]),
                5 => add_g(&mut c, "sdg", &[q0]),
                6 => add_g(&mut c, "h", &[q0]),
                7 => add_g(&mut c, "z", &[q0]),
                8 => add_g(&mut c, "cz", &[q0, q1]),
                _ => add_g(&mut c, "cx", &[q0, q1]),
            }
        }

        let res_before = estimate_ftqc_resources(&c).unwrap();
        let opt = optimize_clifford_t(&c, &TOptConfig::default()).unwrap();
        let res_after = estimate_ftqc_resources(&opt.circuit).unwrap();
        assert!(res_after.t_count <= res_before.t_count);
        assert!(res_after.t_depth <= res_before.t_depth);
        verify_equiv(&c, &opt.circuit, 1e-11, &format!("rand_5q_{seed}"));

        // Also test standalone `pauli_t_merge` and `t_par_optimize` independently!
        let pm = pauli_t_merge(&c).unwrap();
        assert!(pm.t_count_after <= pm.t_count_before);
        verify_equiv(&c, &pm.circuit, 1e-11, &format!("pm_rand_{seed}"));

        let tp = t_par_optimize(&c).unwrap();
        assert!((tp.t_count_after, tp.t_depth_after) <= (tp.t_count_before, tp.t_depth_before));
        verify_equiv(&c, &tp.circuit, 1e-11, &format!("tpar_rand_{seed}"));
    }
}
