//! Targeted tests for bounded local ZX-calculus rewriting, gFlow-preserving frontier extraction,
//! and cost-gated `ZxSimplifyPass` (`ADR-0011`, `V4-S04.P107`).

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};

use num_complex::Complex64;
use proptest::prelude::*;
use qcc::ir::annotation::{BoxAnnotation, DurationSpec, IrDurationUnit};
use qcc::ir::circuit::Circuit;
use qcc::ir::node::OperationId;
use qcc::ir::operation::Operation;
use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::optimizer::nonlocal::{
    extract_circuit_from_graph_like, ZxEdgeType, ZxGraph, ZxVertexKind,
};
use qcc::optimizer::passes::zx_simplify::{ZxSimplifyConfig, ZxSimplifyPass};
use qcc::simulator::{execute_circuit_with_initial_state, StateVector};

const TOL: f64 = 1e-12;

#[derive(Clone, Debug)]
enum RandomGate {
    H(usize),
    Z(usize),
    S(usize),
    Sdg(usize),
    T(usize),
    Tdg(usize),
    X(usize),
    Sx(usize),
    Rz(usize, f64),
    Rx(usize, f64),
    Ry(usize, f64),
    Cx(usize, usize),
    Cz(usize, usize),
    Swap(usize, usize),
}

fn gate_strategy(max_q: usize) -> impl Strategy<Value = RandomGate> {
    prop_oneof![
        (0..max_q).prop_map(RandomGate::H),
        (0..max_q).prop_map(RandomGate::Z),
        (0..max_q).prop_map(RandomGate::S),
        (0..max_q).prop_map(RandomGate::Sdg),
        (0..max_q).prop_map(RandomGate::T),
        (0..max_q).prop_map(RandomGate::Tdg),
        (0..max_q).prop_map(RandomGate::X),
        (0..max_q).prop_map(RandomGate::Sx),
        (0..max_q, -4.0 * PI..4.0 * PI).prop_map(|(q, a)| RandomGate::Rz(q, a)),
        (0..max_q, -4.0 * PI..4.0 * PI).prop_map(|(q, a)| RandomGate::Rx(q, a)),
        (0..max_q, -4.0 * PI..4.0 * PI).prop_map(|(q, a)| RandomGate::Ry(q, a)),
        (0..max_q, 0..max_q).prop_filter_map("distinct cx", |(a, b)| {
            (a != b).then_some(RandomGate::Cx(a, b))
        }),
        (0..max_q, 0..max_q).prop_filter_map("distinct cz", |(a, b)| {
            (a != b).then_some(RandomGate::Cz(a, b))
        }),
        (0..max_q, 0..max_q).prop_filter_map("distinct swap", |(a, b)| {
            (a != b).then_some(RandomGate::Swap(a, b))
        }),
    ]
}

fn build_circuit(num_qubits: usize, gates: &[RandomGate]) -> Circuit {
    let mut c = Circuit::new("zx_test");
    c.add_quantum_register("q", num_qubits).unwrap();
    for g in gates {
        let op = match *g {
            RandomGate::H(i) => Operation::custom_gate("h", vec![QubitId(i)], vec![]),
            RandomGate::Z(i) => Operation::custom_gate("z", vec![QubitId(i)], vec![]),
            RandomGate::S(i) => Operation::custom_gate("s", vec![QubitId(i)], vec![]),
            RandomGate::Sdg(i) => Operation::custom_gate("sdg", vec![QubitId(i)], vec![]),
            RandomGate::T(i) => Operation::custom_gate("t", vec![QubitId(i)], vec![]),
            RandomGate::Tdg(i) => Operation::custom_gate("tdg", vec![QubitId(i)], vec![]),
            RandomGate::X(i) => Operation::custom_gate("x", vec![QubitId(i)], vec![]),
            RandomGate::Sx(i) => Operation::custom_gate("sx", vec![QubitId(i)], vec![]),
            RandomGate::Rz(i, a) => {
                Operation::custom_gate("rz", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Rx(i, a) => {
                Operation::custom_gate("rx", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Ry(i, a) => {
                Operation::custom_gate("ry", vec![QubitId(i)], vec![ParameterExpr::constant(a)])
            }
            RandomGate::Cx(a, b) => {
                Operation::custom_gate("cx", vec![QubitId(a), QubitId(b)], vec![])
            }
            RandomGate::Cz(a, b) => {
                Operation::custom_gate("cz", vec![QubitId(a), QubitId(b)], vec![])
            }
            RandomGate::Swap(a, b) => {
                Operation::custom_gate("swap", vec![QubitId(a), QubitId(b)], vec![])
            }
        };
        c.add_operation(op).unwrap();
    }
    c
}

fn make_probe(num_qubits: usize) -> StateVector {
    let dim = 1usize << num_qubits;
    let norm = 1.0 / (dim as f64).sqrt();
    let amps: Vec<Complex64> = (0..dim)
        .map(|i| {
            let angle = (i as f64) * 0.613 + 0.31;
            Complex64::new(norm * angle.cos(), norm * angle.sin())
        })
        .collect();
    StateVector::from_amplitudes(num_qubits, amps).unwrap()
}

fn strict_state_diff(orig: &Circuit, opt: &Circuit, probe: &StateVector) -> f64 {
    let (sa, _) = execute_circuit_with_initial_state(orig, probe.clone()).unwrap();
    let (sb, _) = execute_circuit_with_initial_state(opt, probe.clone()).unwrap();
    sa.amplitudes()
        .iter()
        .zip(sb.amplitudes().iter())
        .map(|(a, b)| (*a - *b).norm())
        .fold(0.0_f64, f64::max)
}

fn build_from_ops(num_qubits: usize, ops: Vec<Operation>, global_phase: f64) -> Circuit {
    let mut c = Circuit::new("zx_extracted");
    c.add_quantum_register("q", num_qubits).unwrap();
    for op in ops {
        c.add_operation(op).unwrap();
    }
    if global_phase.abs() > 0.0 {
        c.global_phase = ParameterExpr::constant(global_phase);
    }
    c
}

/// Evaluates an open ZxGraph's exact unitary matrix up to positive real norm by direct tensor
/// contraction over small graphs (`<= 8` live interior vertices).
fn eval_zx_matrix_small(g: &ZxGraph) -> Vec<Vec<Complex64>> {
    let k = g.num_qubits;
    let dim = 1usize << k;
    let interior: Vec<usize> = (0..g.vertices.len())
        .filter(|&v| g.is_z_spider(v))
        .collect();
    let mut mat = vec![vec![Complex64::new(0.0, 0.0); dim]; dim];
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;

    let mut edges: Vec<(usize, usize, ZxEdgeType)> = Vec::new();
    for (u, slot) in g.vertices.iter().enumerate() {
        if let Some(vx) = slot {
            for (&v, &e) in &vx.neighbors {
                if u < v {
                    edges.push((u, v, e));
                }
            }
        }
    }

    let phase_factor = Complex64::from_polar(1.0, g.scalar_phase);
    let n_int = interior.len();
    let mut assign = vec![0u8; g.vertices.len()];

    for (out_bits, row) in mat.iter_mut().enumerate() {
        for q in 0..k {
            assign[g.outputs[q]] = ((out_bits >> q) & 1) as u8;
        }
        for (in_bits, cell) in row.iter_mut().enumerate() {
            for q in 0..k {
                assign[g.inputs[q]] = ((in_bits >> q) & 1) as u8;
            }
            let mut sum = Complex64::new(0.0, 0.0);
            for int_bits in 0..(1usize << n_int) {
                let mut amp = Complex64::new(1.0, 0.0);
                for (ii, &v) in interior.iter().enumerate() {
                    let b = ((int_bits >> ii) & 1) as u8;
                    assign[v] = b;
                    if b == 1 {
                        amp *= Complex64::from_polar(1.0, g.phase(v).unwrap());
                    }
                }
                let mut ok = true;
                for &(u, v, e) in &edges {
                    match e {
                        ZxEdgeType::Simple => {
                            if assign[u] != assign[v] {
                                ok = false;
                                break;
                            }
                        }
                        ZxEdgeType::Hadamard => {
                            amp *= inv_sqrt2;
                            if assign[u] == 1 && assign[v] == 1 {
                                amp = -amp;
                            }
                        }
                    }
                }
                if ok {
                    sum += amp;
                }
            }
            *cell = sum * phase_factor;
        }
    }
    mat
}

/// Computes max amplitude difference between two ZX diagrams after normalizing out positive real
/// scalar factor (strictly preserving global phase!).
fn strict_zx_phase_diff(a: &ZxGraph, b: &ZxGraph) -> f64 {
    let ma = eval_zx_matrix_small(a);
    let mb = eval_zx_matrix_small(b);
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for r in 0..ma.len() {
        for c in 0..ma.len() {
            na += ma[r][c].norm_sqr();
            nb += mb[r][c].norm_sqr();
        }
    }
    let sa = na.sqrt();
    let sb = nb.sqrt();
    let mut max_d = 0.0_f64;
    for r in 0..ma.len() {
        for c in 0..ma.len() {
            let d = (ma[r][c] / sa - mb[r][c] / sb).norm();
            if d > max_d {
                max_d = d;
            }
        }
    }
    max_d
}

#[test]
fn test_rule_by_rule_global_phase_exactness() {
    let env = HashMap::new();

    // 1. Round-trip `from_slice -> to_graph_like -> extract` (no rewrites) across all gates.
    let orig = build_circuit(
        3,
        &[
            RandomGate::H(0),
            RandomGate::S(0),
            RandomGate::Sdg(1),
            RandomGate::T(2),
            RandomGate::Tdg(1),
            RandomGate::Z(0),
            RandomGate::X(2),
            RandomGate::Sx(1),
            RandomGate::Rz(0, 0.73),
            RandomGate::Rx(1, -1.17),
            RandomGate::Ry(2, 0.55),
            RandomGate::Cx(0, 1),
            RandomGate::Cz(1, 2),
            RandomGate::Swap(0, 2),
        ],
    );
    let op_ids: Vec<OperationId> = orig.graph.deterministic_topological_order().unwrap();
    let qs = vec![QubitId(0), QubitId(1), QubitId(2)];
    let mut zx = ZxGraph::from_slice(&orig, &op_ids, &qs, 256, &env).unwrap();
    zx.to_graph_like().unwrap();
    let (ext_ops, ext_phase) = extract_circuit_from_graph_like(&zx, &qs, 512).unwrap();
    let ext_circ = build_from_ops(3, ext_ops, ext_phase);
    let rt_diff = strict_state_diff(&orig, &ext_circ, &make_probe(3));
    assert!(rt_diff < TOL, "round-trip diff={rt_diff:.3e}");

    // 2. Local Complementation (`lcomp`) exact global phase for s=+1 and s=-1 and degrees 1,2,3.
    let mut lcomp_worst = 0.0_f64;
    for s in [1.0_f64, -1.0_f64] {
        for deg in 1usize..=3 {
            let mut g = ZxGraph::identity(deg, 64).unwrap();
            let u = g
                .add_vertex(ZxVertexKind::ZSpider {
                    phase: s * FRAC_PI_2,
                })
                .unwrap();
            let mut boundary_spiders = Vec::new();
            for q in 0..deg {
                let b = g
                    .add_vertex(ZxVertexKind::ZSpider {
                        phase: 0.21 * (q as f64 + 1.0),
                    })
                    .unwrap();
                let inp = g.inputs[q];
                let out = g.outputs[q];
                g.remove_edge(inp, out);
                g.add_edge_reducing(inp, b, ZxEdgeType::Simple);
                g.add_edge_reducing(b, out, ZxEdgeType::Simple);
                g.add_edge_reducing(u, b, ZxEdgeType::Hadamard);
                boundary_spiders.push(b);
            }
            let before = g.clone();
            assert!(g.apply_lcomp(u));
            let d = strict_zx_phase_diff(&before, &g);
            lcomp_worst = lcomp_worst.max(d);
            assert!(d < TOL, "lcomp s={s} deg={deg} diff={d:.3e}");
        }
    }

    // 3. Pivoting (`pivot`) exact global phase for all 4 (a, b) ∈ {0, 1}^2 with non-empty A, B, C!
    let mut pivot_worst = 0.0_f64;
    for a in [0u8, 1u8] {
        for b in [0u8, 1u8] {
            let mut g = ZxGraph::identity(3, 64).unwrap();
            let mut bs = Vec::new();
            for q in 0..3 {
                let sp = g
                    .add_vertex(ZxVertexKind::ZSpider {
                        phase: 0.37 * (q as f64),
                    })
                    .unwrap();
                let inp = g.inputs[q];
                let out = g.outputs[q];
                g.remove_edge(inp, out);
                g.add_edge_reducing(inp, sp, ZxEdgeType::Simple);
                g.add_edge_reducing(sp, out, ZxEdgeType::Simple);
                bs.push(sp);
            }
            let u = g
                .add_vertex(ZxVertexKind::ZSpider {
                    phase: (a as f64) * PI,
                })
                .unwrap();
            let v = g
                .add_vertex(ZxVertexKind::ZSpider {
                    phase: (b as f64) * PI,
                })
                .unwrap();
            g.add_edge_reducing(u, v, ZxEdgeType::Hadamard);
            // A = {bs[0]}, B = {bs[1]}, C = {bs[2]}
            g.add_edge_reducing(u, bs[0], ZxEdgeType::Hadamard);
            g.add_edge_reducing(v, bs[1], ZxEdgeType::Hadamard);
            g.add_edge_reducing(u, bs[2], ZxEdgeType::Hadamard);
            g.add_edge_reducing(v, bs[2], ZxEdgeType::Hadamard);
            let before = g.clone();
            assert!(g.apply_pivot(u, v));
            let d = strict_zx_phase_diff(&before, &g);
            pivot_worst = pivot_worst.max(d);
            assert!(d < TOL, "pivot a={a} b={b} diff={d:.3e}");
        }
    }

    // 4. Phase-Gadget Fusion (`gadget_fuse`) with stem phase 0 and π.
    let mut g = ZxGraph::identity(2, 64).unwrap();
    let mut bs = Vec::new();
    for q in 0..2 {
        let sp = g.add_vertex(ZxVertexKind::ZSpider { phase: 0.13 }).unwrap();
        let inp = g.inputs[q];
        let out = g.outputs[q];
        g.remove_edge(inp, out);
        g.add_edge_reducing(inp, sp, ZxEdgeType::Simple);
        g.add_edge_reducing(sp, out, ZxEdgeType::Simple);
        bs.push(sp);
    }
    // Gadget 1: stem phase 0, leaf phase 0.45
    let s1 = g.add_vertex(ZxVertexKind::ZSpider { phase: 0.0 }).unwrap();
    let l1 = g.add_vertex(ZxVertexKind::ZSpider { phase: 0.45 }).unwrap();
    g.add_edge_reducing(s1, l1, ZxEdgeType::Hadamard);
    g.add_edge_reducing(s1, bs[0], ZxEdgeType::Hadamard);
    g.add_edge_reducing(s1, bs[1], ZxEdgeType::Hadamard);
    // Gadget 2: stem phase π, leaf phase 0.80
    let s2 = g.add_vertex(ZxVertexKind::ZSpider { phase: PI }).unwrap();
    let l2 = g.add_vertex(ZxVertexKind::ZSpider { phase: 0.80 }).unwrap();
    g.add_edge_reducing(s2, l2, ZxEdgeType::Hadamard);
    g.add_edge_reducing(s2, bs[0], ZxEdgeType::Hadamard);
    g.add_edge_reducing(s2, bs[1], ZxEdgeType::Hadamard);
    let before = g.clone();
    assert!(g.apply_one_gadget_fusion());
    let gf_diff = strict_zx_phase_diff(&before, &g);
    assert!(gf_diff < TOL, "gadget_fuse diff={gf_diff:.3e}");

    println!(
        "[P107 Rules] roundtrip={rt_diff:.3e} lcomp_worst={lcomp_worst:.3e} pivot_worst={pivot_worst:.3e} gadget_fuse={gf_diff:.3e}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, .. ProptestConfig::default() })]
    #[test]
    fn prop_zx_simplify_pass_500_cases_non_increasing_2q_and_exact_phase(
        num_qubits in 2usize..=5,
        gates in prop::collection::vec(gate_strategy(5), 4..=20),
    ) {
        let filtered: Vec<RandomGate> = gates
            .into_iter()
            .filter(|g| match *g {
                RandomGate::H(a)
                | RandomGate::Z(a)
                | RandomGate::S(a)
                | RandomGate::Sdg(a)
                | RandomGate::T(a)
                | RandomGate::Tdg(a)
                | RandomGate::X(a)
                | RandomGate::Sx(a)
                | RandomGate::Rz(a, _)
                | RandomGate::Rx(a, _)
                | RandomGate::Ry(a, _) => a < num_qubits,
                RandomGate::Cx(a, b) | RandomGate::Cz(a, b) | RandomGate::Swap(a, b) => {
                    a < num_qubits && b < num_qubits
                }
            })
            .collect();
        prop_assume!(!filtered.is_empty());

        let orig = build_circuit(num_qubits, &filtered);
        let mut opt = orig.clone();
        let stats = ZxSimplifyPass::new().run_with_stats(&mut opt).unwrap();
        opt.validate().unwrap();
        prop_assert!(
            stats.two_q_after <= stats.two_q_before,
            "2Q blowup: {} -> {}",
            stats.two_q_before,
            stats.two_q_after
        );
        let diff = strict_state_diff(&orig, &opt, &make_probe(num_qubits));
        prop_assert!(diff < TOL, "strict state diff={diff:.3e}");
    }
}

#[test]
fn report_500_case_zx_simplify_compression_and_error() {
    let mut seed: u64 = 0x5EED_CAFE_1070_ABCD;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut tot_acc = 0usize;
    let mut tot_rej = 0usize;
    let mut tot_abort = 0usize;
    let mut tot_vrem = 0usize;
    let mut tot_2q_before = 0usize;
    let mut tot_2q_after = 0usize;
    let mut worst_err = 0.0_f64;

    for _ in 0..500 {
        let num_qubits = 2 + (next_u64() as usize % 4);
        let len = 6 + (next_u64() as usize % 15);
        let mut gates = Vec::with_capacity(len);
        for _ in 0..len {
            let pick = next_u64() % 14;
            let a = next_u64() as usize % num_qubits;
            let b = (a + 1 + (next_u64() as usize % (num_qubits - 1))) % num_qubits;
            let angle = ((next_u64() as f64) / (u64::MAX as f64) * 4.0 - 2.0) * PI;
            let g = match pick {
                0 => RandomGate::H(a),
                1 => RandomGate::Z(a),
                2 => RandomGate::S(a),
                3 => RandomGate::Sdg(a),
                4 => RandomGate::T(a),
                5 => RandomGate::Tdg(a),
                6 => RandomGate::X(a),
                7 => RandomGate::Sx(a),
                8 => RandomGate::Rz(a, angle),
                9 => RandomGate::Rx(a, angle),
                10 => RandomGate::Ry(a, angle),
                11 => RandomGate::Cx(a, b),
                12 => RandomGate::Cz(a, b),
                _ => RandomGate::Swap(a, b),
            };
            gates.push(g);
        }

        let orig = build_circuit(num_qubits, &gates);
        let mut opt = orig.clone();
        let stats = ZxSimplifyPass::new().run_with_stats(&mut opt).unwrap();
        opt.validate().unwrap();
        assert!(stats.two_q_after <= stats.two_q_before);

        tot_acc += stats.slices_accepted;
        tot_rej += stats.slices_rejected_by_cost;
        tot_abort += stats.slices_aborted_by_budget;
        tot_vrem += stats.vertices_removed;
        tot_2q_before += stats.two_q_before;
        tot_2q_after += stats.two_q_after;

        let err = strict_state_diff(&orig, &opt, &make_probe(num_qubits));
        worst_err = worst_err.max(err);
        assert!(err < TOL, "500-case err={err:.3e}");
    }

    let pct = if tot_2q_before > 0 {
        100.0 * (tot_2q_after as f64 - tot_2q_before as f64) / (tot_2q_before as f64)
    } else {
        0.0
    };
    println!(
        "[P107 500-case] accepted={tot_acc} rejected={tot_rej} aborted={tot_abort} v_removed={tot_vrem} 2Q: {tot_2q_before} -> {tot_2q_after} ({pct:+.1}%) worst_err={worst_err:.3e}"
    );
}

#[test]
fn test_nonlocal_zx_fixture_and_budget_bailout() {
    // 1. Hadamard-separated CZ/CNOT cancellation: H; CX(0,1); H(1); CZ(0,1); H(0) == H(0) (2 -> 0 2Q!).
    let orig = build_circuit(
        2,
        &[
            RandomGate::H(1),
            RandomGate::Cx(0, 1),
            RandomGate::H(1),
            RandomGate::Cz(0, 1),
            RandomGate::H(0),
        ],
    );
    let mut opt = orig.clone();
    let stats = ZxSimplifyPass::new().run_with_stats(&mut opt).unwrap();
    let err = strict_state_diff(&orig, &opt, &make_probe(2));
    assert!(err < TOL, "H-CX-H-CZ fixture err={err:.3e}");
    assert_eq!(stats.two_q_before, 2);
    assert_eq!(stats.two_q_after, 0);
    println!(
        "[P107 Fixture H-CX-H-CZ] 2Q: {} -> {} (v_removed={}, err={:.3e})",
        stats.two_q_before, stats.two_q_after, stats.vertices_removed, err
    );

    // 2. Clifford-conjugated T-gate cancellation: S; CX(0,1); H(1); S(1); H(1); CX(0,1); Sdg == ...
    //    Specifically a 3-CNOT redundant SWAP-pair with interior Hadamard conjugation.
    let orig2 = build_circuit(
        3,
        &[
            RandomGate::H(1),
            RandomGate::Cx(0, 1),
            RandomGate::H(1),
            RandomGate::S(0),
            RandomGate::Cx(1, 2),
            RandomGate::Sdg(0),
            RandomGate::Cz(0, 1),
            RandomGate::Cx(1, 2),
        ],
    );
    let mut opt2 = orig2.clone();
    let stats2 = ZxSimplifyPass::new().run_with_stats(&mut opt2).unwrap();
    let err2 = strict_state_diff(&orig2, &opt2, &make_probe(3));
    assert!(err2 < TOL, "3q ZX fixture err={err2:.3e}");
    assert!(stats2.two_q_after < stats2.two_q_before);
    println!(
        "[P107 Fixture 3Q] 2Q: {} -> {} (v_removed={}, err={:.3e})",
        stats2.two_q_before, stats2.two_q_after, stats2.vertices_removed, err2
    );

    // 3. Budget bailout: `max_vertices = 4` must skip cleanly without panicking.
    let mut bail = orig2.clone();
    let mut pass_tight = ZxSimplifyPass::with_config(ZxSimplifyConfig::new().with_max_vertices(4));
    let st_bail = pass_tight.run_with_stats(&mut bail).unwrap();
    assert!(st_bail.slices_aborted_by_budget >= 1);
    assert_eq!(st_bail.slices_accepted, 0);
    assert_eq!(st_bail.two_q_after, st_bail.two_q_before);

    // 4. Boundary isolation: BoxBoundary, Barrier, Measure, symbolic parameter.
    let mut bc = Circuit::new("zx_boundaries");
    bc.add_quantum_register("q", 2).unwrap();
    bc.add_classical_register("c", 1).unwrap();
    let (q0, q1) = (QubitId(0), QubitId(1));
    bc.add_operation(Operation::custom_gate("cz", vec![q0, q1], vec![]))
        .unwrap();
    bc.add_operation(Operation::box_boundary(
        vec![q0, q1],
        BoxAnnotation::new("opaque").with_duration(DurationSpec::fixed(50.0, IrDurationUnit::Ns)),
    ))
    .unwrap();
    bc.add_operation(Operation::custom_gate("cz", vec![q0, q1], vec![]))
        .unwrap();
    bc.add_operation(Operation::barrier(vec![q0, q1])).unwrap();
    bc.add_operation(Operation::custom_gate(
        "rz",
        vec![q0],
        vec![ParameterExpr::symbol("alpha")],
    ))
    .unwrap();
    bc.add_operation(Operation::measure(q0, ClassicalBitId(0)))
        .unwrap();
    let st_bc = ZxSimplifyPass::new().run_with_stats(&mut bc).unwrap();
    bc.validate().unwrap();
    assert_eq!(st_bc.slices_accepted, 0);
    assert_eq!(st_bc.two_q_before, 2);
    assert_eq!(st_bc.two_q_after, 2);
}
