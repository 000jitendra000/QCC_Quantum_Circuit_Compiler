//! Unit, brute-force oracle, multi-core, latency-aware, and fail-closed tests for
//! `V4-S06.P117` (`slice_circuit`, `solve_hungarian`, `solve_hungarian_f64`, `HqaPartitioner`).

use std::collections::{BTreeMap, BTreeSet};

use qcc::gate_signature::ParameterDomain;
use qcc::ir::control_flow::{ClassicalCondition, ControlFlowOp};
use qcc::ir::operation::Operation;
use qcc::ir::wire::{ClassicalBitId, QubitId};
use qcc::ir::{Circuit, ParameterExpr};
use qcc::routing::{
    slice_circuit, slice_circuit_with_pair_capacity, solve_hungarian, solve_hungarian_f64,
    HqaConfig, HqaCostModel, HqaPartitioner, LogicalQubitId, ModularPartitionPlan,
    ModularRoutingError,
};
use qcc::target::{
    modular_multi_core_target, CoreDescriptor, CoreId, CouplingGraph, Directionality,
    InterCoreLink, InterCoreLinkKind, LinkId, ModularTopology, OperationConnectivity,
    PhysicalQubitId, Target, TargetBuilder, TargetOperationBuilder,
};

/// Deterministic SplitMix64 PRNG (zero external crates).
struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn range(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
}

fn brute_force_i64(cost: &[i64], rows: usize, cols: usize) -> Option<i128> {
    fn rec(
        r: usize,
        rows: usize,
        cols: usize,
        cost: &[i64],
        used: &mut [bool],
        acc: i128,
        best: &mut Option<i128>,
    ) {
        if r == rows {
            *best = Some(match *best {
                Some(b) => b.min(acc),
                None => acc,
            });
            return;
        }
        for c in 0..cols {
            if !used[c] {
                used[c] = true;
                rec(
                    r + 1,
                    rows,
                    cols,
                    cost,
                    used,
                    acc + cost[r * cols + c] as i128,
                    best,
                );
                used[c] = false;
            }
        }
    }
    let mut used = vec![false; cols];
    let mut best = None;
    rec(0, rows, cols, cost, &mut used, 0, &mut best);
    best
}

fn brute_force_f64(cost: &[f64], rows: usize, cols: usize) -> Option<f64> {
    fn rec(
        r: usize,
        rows: usize,
        cols: usize,
        cost: &[f64],
        used: &mut [bool],
        acc: f64,
        best: &mut Option<f64>,
    ) {
        if r == rows {
            *best = Some(match *best {
                Some(b) => b.min(acc),
                None => acc,
            });
            return;
        }
        for c in 0..cols {
            let v = cost[r * cols + c];
            if !used[c] && v.is_finite() {
                used[c] = true;
                rec(r + 1, rows, cols, cost, used, acc + v, best);
                used[c] = false;
            }
        }
    }
    let mut used = vec![false; cols];
    let mut best = None;
    rec(0, rows, cols, cost, &mut used, 0.0, &mut best);
    best
}

fn make_ghz(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("ghz_{n}"));
    c.add_quantum_register("q", n).unwrap();
    c.add_operation(Operation::custom_gate("h", vec![QubitId(0)], vec![]))
        .unwrap();
    for i in 0..n - 1 {
        c.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(i), QubitId(i + 1)],
            vec![],
        ))
        .unwrap();
    }
    c
}

fn make_qft(n: usize) -> Circuit {
    let mut c = Circuit::new(format!("qft_{n}"));
    c.add_quantum_register("q", n).unwrap();
    for i in 0..n {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(i)], vec![]))
            .unwrap();
        for j in (i + 1)..n {
            c.add_operation(Operation::custom_gate(
                "cp",
                vec![QubitId(j), QubitId(i)],
                vec![ParameterExpr::constant(
                    std::f64::consts::PI / (1usize << (j - i)) as f64,
                )],
            ))
            .unwrap();
        }
    }
    c
}

fn make_qaoa_ring(n: usize, layers: usize) -> Circuit {
    let mut c = Circuit::new(format!("qaoa_{n}_{layers}"));
    c.add_quantum_register("q", n).unwrap();
    for q in 0..n {
        c.add_operation(Operation::custom_gate("h", vec![QubitId(q)], vec![]))
            .unwrap();
    }
    for l in 0..layers {
        let gamma = 0.2 + 0.1 * l as f64;
        for q in 0..n {
            let next = (q + 1) % n;
            c.add_operation(Operation::custom_gate(
                "rzz",
                vec![QubitId(q), QubitId(next)],
                vec![ParameterExpr::constant(gamma)],
            ))
            .unwrap();
        }
        // Long-range chord couplings to exercise cross-core migration.
        if n >= 4 {
            for q in 0..(n / 2) {
                let opp = q + n / 2;
                c.add_operation(Operation::custom_gate(
                    "cx",
                    vec![QubitId(q), QubitId(opp)],
                    vec![],
                ))
                .unwrap();
            }
        }
        for q in 0..n {
            c.add_operation(Operation::custom_gate(
                "rx",
                vec![QubitId(q)],
                vec![ParameterExpr::constant(0.35)],
            ))
            .unwrap();
        }
    }
    c
}

fn make_random_layered(n: usize, layers: usize, seed: u64) -> Circuit {
    let mut rng = Rng(seed);
    let mut c = Circuit::new(format!("rand_{n}_{layers}_{seed}"));
    c.add_quantum_register("q", n).unwrap();
    for _ in 0..layers {
        let mut perm: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            let j = rng.range(i + 1);
            perm.swap(i, j);
        }
        for pair in perm.chunks_exact(2) {
            c.add_operation(Operation::custom_gate(
                "cx",
                vec![QubitId(pair[0]), QubitId(pair[1])],
                vec![],
            ))
            .unwrap();
        }
    }
    c
}

/// Naive round-robin static baseline: assigns qubit `i -> core (i % num_cores)` and counts
/// inter-core EPR pairs required for every cross-core 2Q gate (`2 * hop_dist` per remote gate
/// for teledata bring-together + return, or `1 * hop_dist` lower bound for telegate).
/// We use the conservative lower bound `1 * hop_dist` per cross-core 2Q gate.
fn naive_round_robin_epr(circuit: &Circuit, target: &Target) -> usize {
    let m = target.modular_topology().unwrap();
    let core_ids: Vec<CoreId> = m.cores.keys().copied().collect();
    let num_cores = core_ids.len();
    let mut core_idx = BTreeMap::new();
    for (i, &cid) in core_ids.iter().enumerate() {
        core_idx.insert(cid, i);
    }
    // BFS hop distance
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); num_cores];
    for link in m.links.values() {
        let a = core_idx[&link.core_a];
        let b = core_idx[&link.core_b];
        adj[a].push(b);
        adj[b].push(a);
    }
    let mut dist = vec![vec![0usize; num_cores]; num_cores];
    for src in 0..num_cores {
        let mut d = vec![usize::MAX; num_cores];
        d[src] = 0;
        let mut q = std::collections::VecDeque::new();
        q.push_back(src);
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if d[v] == usize::MAX {
                    d[v] = d[u] + 1;
                    q.push_back(v);
                }
            }
        }
        dist[src] = d;
    }

    let slices = slice_circuit(circuit).unwrap();
    let mut epr = 0usize;
    for s in slices {
        for (_, q0, q1) in s.two_qubit_gates {
            let c0 = q0.0 % num_cores;
            let c1 = q1.0 % num_cores;
            if c0 != c1 {
                epr += dist[c0][c1];
            }
        }
    }
    epr
}

fn verify_plan_invariants(circuit: &Circuit, target: &Target, plan: &ModularPartitionPlan) {
    let modular = target.modular_topology().unwrap();
    let n = circuit.num_qubits();
    assert_eq!(plan.slices.len(), plan.slices_ir.len());
    assert_eq!(plan.initial_assignment, plan.slices[0].assignment);

    let mut total_epr = 0usize;
    let mut flat_transfers = Vec::new();
    for (t, sa) in plan.slices.iter().enumerate() {
        assert_eq!(sa.slice_index, t);
        assert_eq!(sa.assignment.len(), n);

        // Verify per-core compute capacity strictly obeyed.
        let mut counts: BTreeMap<CoreId, usize> = BTreeMap::new();
        for q in 0..n {
            let cid = sa.assignment[&QubitId(q)];
            *counts.entry(cid).or_insert(0) += 1;
        }
        for (&cid, &cnt) in &counts {
            assert!(
                cnt <= modular.cores[&cid].compute_qubits.len(),
                "core {cid} exceeded compute cap in slice {t}"
            );
        }

        // Verify every 2Q gate in this slice is co-located on one core.
        for &(_, q0, q1) in &plan.slices_ir[t].two_qubit_gates {
            assert_eq!(
                sa.assignment[&q0], sa.assignment[&q1],
                "2Q gate ({q0}, {q1}) split across cores in slice {t}"
            );
        }

        // Verify transfer ledger matches exact assignment delta.
        if t == 0 {
            assert!(sa.transitions.is_empty());
        } else {
            let prev = &plan.slices[t - 1].assignment;
            let expected_moved: BTreeSet<LogicalQubitId> = (0..n)
                .map(QubitId)
                .filter(|q| prev[q] != sa.assignment[q])
                .collect();
            let actual_moved: BTreeSet<LogicalQubitId> =
                sa.transitions.iter().map(|tr| tr.qubit).collect();
            assert_eq!(expected_moved, actual_moved);
            for tr in &sa.transitions {
                assert_eq!(tr.slice_index, t);
                assert_eq!(tr.from_core, prev[&tr.qubit]);
                assert_eq!(tr.to_core, sa.assignment[&tr.qubit]);
                assert!(tr.hops >= 1);
                total_epr += tr.hops;
                flat_transfers.push(tr.clone());
            }
        }
    }

    assert_eq!(plan.total_epr_pairs, total_epr);
    assert_eq!(plan.inter_core_communications, flat_transfers);
}

#[test]
fn test_slicer_preserves_dag_order_and_splits_wide_layers() {
    let c = make_qaoa_ring(8, 2);
    let slices1 = slice_circuit(&c).unwrap();
    let slices2 = slice_circuit(&c).unwrap();
    assert_eq!(slices1, slices2);

    let mut slice_of = BTreeMap::new();
    for s in &slices1 {
        for &op_id in &s.operations {
            assert!(slice_of.insert(op_id, s.index).is_none());
        }
    }
    for (u, v, _) in c.graph.all_edges() {
        assert!(slice_of[&u] < slice_of[&v]);
    }

    // Wide parallel layer of 4 disjoint 2Q gates must split when cap == 2.
    let mut wide = Circuit::new("wide_parallel");
    wide.add_quantum_register("q", 8).unwrap();
    for pair in [(0, 1), (2, 3), (4, 5), (6, 7)] {
        wide.add_operation(Operation::custom_gate(
            "cx",
            vec![QubitId(pair.0), QubitId(pair.1)],
            vec![],
        ))
        .unwrap();
    }
    let wide_uncapped = slice_circuit(&wide).unwrap();
    assert_eq!(wide_uncapped.len(), 1);
    let capped = slice_circuit_with_pair_capacity(&wide, Some(2)).unwrap();
    assert_eq!(capped.len(), 2);
    for s in &capped {
        assert!(s.two_qubit_gates.len() <= 2);
    }

    // Dynamic ControlFlow fails closed cleanly.
    let mut dyn_c = Circuit::new("dyn");
    dyn_c.add_quantum_register("q", 2).unwrap();
    dyn_c.add_classical_register("c", 1).unwrap();
    let mut body = Circuit::new("body");
    body.add_quantum_register("q", 2).unwrap();
    body.add_classical_register("c", 1).unwrap();
    dyn_c
        .add_operation(Operation::control_flow(ControlFlowOp::IfElse {
            condition: ClassicalCondition::BitEquals {
                bit: ClassicalBitId(0),
                expected: true,
            },
            then_body: Box::new(body),
            else_body: None,
        }))
        .unwrap();
    assert!(matches!(
        slice_circuit(&dyn_c),
        Err(ModularRoutingError::UnsupportedControlFlow)
    ));
}

#[test]
fn test_hungarian_i64_exactness_vs_bruteforce_240_matrices() {
    let mut rng = Rng(0x000A_11CE_CAFE_u64);
    for case in 0..240 {
        let rows = 1 + rng.range(7); // 1..=7
        let cols = rows + rng.range(8 - rows); // rows..=7
        let cost: Vec<i64> = (0..rows * cols)
            .map(|_| (rng.next_u64() % 21) as i64 - 10)
            .collect();

        let assign = solve_hungarian(&cost, rows, cols).unwrap();
        let assign2 = solve_hungarian(&cost, rows, cols).unwrap();
        assert_eq!(assign, assign2, "case {case} must be deterministic");

        let uniq: BTreeSet<usize> = assign.iter().copied().collect();
        assert_eq!(uniq.len(), rows);
        let got: i128 = assign
            .iter()
            .enumerate()
            .map(|(r, &c)| cost[r * cols + c] as i128)
            .sum();
        let expected = brute_force_i64(&cost, rows, cols).unwrap();
        assert_eq!(
            got, expected,
            "i64 mismatch on case {case} ({rows}x{cols}): got={got} expected={expected}"
        );
    }

    // All-equal ties and extreme i64 boundaries (no overflow).
    let ties = vec![7_i64; 16];
    let assign = solve_hungarian(&ties, 4, 4).unwrap();
    assert_eq!(assign.len(), 4);
    assert_eq!(assign.iter().copied().collect::<BTreeSet<_>>().len(), 4);

    let extremes = vec![i64::MAX, i64::MIN, i64::MIN, i64::MAX];
    let assign_ext = solve_hungarian(&extremes, 2, 2).unwrap();
    assert_eq!(assign_ext, vec![1, 0]);
}

#[test]
fn test_hungarian_f64_exactness_forbidden_and_fail_closed() {
    let mut rng = Rng(0xBAD_5EED_2026_u64);
    let mut max_diff = 0.0_f64;
    let mut checked = 0usize;

    for _case in 0..220 {
        let rows = 1 + rng.range(6); // 1..=6
        let cols = rows + rng.range(7 - rows); // rows..=6
        let mut cost: Vec<f64> = (0..rows * cols)
            .map(|_| {
                if rng.range(5) == 0 {
                    f64::INFINITY
                } else {
                    ((rng.next_u64() % 1000) as f64) * 0.01 - 2.0
                }
            })
            .collect();
        // Guarantee feasibility on diagonal for oracle comparison (most cases).
        if checked % 5 != 4 {
            for r in 0..rows {
                if !cost[r * cols + r].is_finite() {
                    cost[r * cols + r] = ((rng.next_u64() % 100) as f64) * 0.1;
                }
            }
        }

        let expected = brute_force_f64(&cost, rows, cols);
        let got = solve_hungarian_f64(&cost, rows, cols);
        match (expected, got) {
            (Some(exp), Ok(assign)) => {
                let sum: f64 = assign
                    .iter()
                    .enumerate()
                    .map(|(r, &c)| cost[r * cols + c])
                    .sum();
                let diff = (sum - exp).abs();
                if diff > max_diff {
                    max_diff = diff;
                }
                assert!(diff < 1e-12, "f64 diff={diff} got={sum} exp={exp}");
            }
            (None, Err(ModularRoutingError::InfeasibleAssignment { .. })) => {}
            (exp, got) => panic!("mismatch between brute-force {exp:?} and solver {got:?}"),
        }
        checked += 1;
    }
    assert!(checked == 220 && max_diff < 1e-12);

    // Fail-closed invalid inputs.
    assert!(matches!(
        solve_hungarian(&[], 0, 3),
        Err(ModularRoutingError::InvalidCostMatrix { .. })
    ));
    assert!(matches!(
        solve_hungarian(&[1, 2, 3, 4], 3, 1),
        Err(ModularRoutingError::InvalidCostMatrix { .. })
    ));
    assert!(matches!(
        solve_hungarian(&[1, 2], 2, 2),
        Err(ModularRoutingError::InvalidCostMatrix { .. })
    ));
    assert!(matches!(
        solve_hungarian_f64(&[1.0, f64::NAN, 2.0, 3.0], 2, 2),
        Err(ModularRoutingError::InvalidCostMatrix { .. })
    ));
    assert!(matches!(
        solve_hungarian_f64(&[1.0, f64::NEG_INFINITY, 2.0, 3.0], 2, 2),
        Err(ModularRoutingError::InvalidCostMatrix { .. })
    ));
    // Hall's violation: 2 rows only allowed to pick column 0.
    assert!(matches!(
        solve_hungarian_f64(&[1.0, f64::INFINITY, 2.0, f64::INFINITY], 2, 2),
        Err(ModularRoutingError::InfeasibleAssignment { .. })
    ));

    // 128x128 scaling smoke.
    let n = 128usize;
    let big: Vec<i64> = (0..n * n).map(|i| ((i * 37 + 13) % 97) as i64).collect();
    let assign_big = solve_hungarian(&big, n, n).unwrap();
    assert_eq!(assign_big.len(), n);
    assert_eq!(assign_big.iter().copied().collect::<BTreeSet<_>>().len(), n);
}

#[test]
fn test_hqa_2_4_8_core_workloads_and_vs_naive() {
    let cases = [
        (2usize, 4usize, "ghz", make_ghz(8)),
        (2, 4, "qft", make_qft(8)),
        (2, 4, "qaoa", make_qaoa_ring(8, 2)),
        (2, 4, "rand", make_random_layered(8, 6, 42)),
        (4, 3, "ghz", make_ghz(12)),
        (4, 3, "qft", make_qft(12)),
        (4, 3, "qaoa", make_qaoa_ring(12, 2)),
        (4, 3, "rand", make_random_layered(12, 6, 99)),
        (8, 2, "ghz", make_ghz(16)),
        (8, 2, "qft", make_qft(16)),
        (8, 2, "qaoa", make_qaoa_ring(16, 2)),
        (8, 2, "rand", make_random_layered(16, 5, 123)),
    ];

    let cfg = HqaConfig::hop_count();
    let mut hqa_total = 0usize;
    let mut naive_total = 0usize;

    for (cores, compute_per_core, label, circuit) in cases {
        let target = modular_multi_core_target(cores, compute_per_core, 1, 1).unwrap();
        let plan1 = HqaPartitioner::partition(&circuit, &target, &cfg).unwrap();
        let plan2 = HqaPartitioner::partition(&circuit, &target, &cfg).unwrap();
        assert_eq!(
            plan1, plan2,
            "HQA must be deterministic on {cores}c {label}"
        );

        verify_plan_invariants(&circuit, &target, &plan1);
        assert_eq!(plan1.cost_model, HqaCostModel::HopCount);
        let expected_lat = if plan1.inter_core_communications.is_empty() {
            Some(0.0)
        } else {
            None
        };
        assert_eq!(plan1.total_latency_ns, expected_lat);

        // JSON round-trip preserves exact plan.
        let json = serde_json::to_string(&plan1).unwrap();
        let rt: ModularPartitionPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(plan1, rt);

        let naive_tg = naive_round_robin_epr(&circuit, &target);
        let naive_td = naive_tg * 2;
        eprintln!(
            "[P117 HQA] {cores}c {label:4}: slices={:2} transfers={:3} hqa_epr={:3} rr_tg_1x={:3} rr_td_2x={:3}",
            plan1.num_slices(),
            plan1.num_transfers(),
            plan1.total_epr_pairs,
            naive_tg,
            naive_td
        );
        hqa_total += plan1.total_epr_pairs;
        naive_total += naive_td;
    }

    assert!(
        hqa_total < naive_total,
        "expected aggregate HQA EPR ({hqa_total}) < naive round-robin teledata ({naive_total})"
    );
}

fn build_asymmetric_4core_target(with_latency: bool) -> Target {
    let mut coupling = CouplingGraph::new(16, Directionality::Undirected);
    let mut topo = ModularTopology::new();
    for c in 0..4u32 {
        let base = c * 4;
        for o in 0..3u32 {
            coupling
                .add_edge(
                    PhysicalQubitId::new(base + o),
                    PhysicalQubitId::new(base + o + 1),
                )
                .unwrap();
        }
        topo.add_core(CoreDescriptor::new(
            CoreId::new(c),
            format!("core_{c}"),
            [
                PhysicalQubitId::new(base),
                PhysicalQubitId::new(base + 1),
                PhysicalQubitId::new(base + 2),
            ],
            [PhysicalQubitId::new(base + 3)],
        ));
    }

    // Ring: 0-1 fast (50ns), 1-2 fast (50ns), 2-3 slow (500ns), 3-0 slow (500ns).
    let link_specs = [
        (0u32, 0u32, 1u32, 50.0_f64),
        (1, 1, 2, 50.0),
        (2, 2, 3, 500.0),
        (3, 3, 0, 500.0),
    ];
    for (id, a, b, lat) in link_specs {
        let mut link = InterCoreLink::new(
            LinkId::new(id),
            CoreId::new(a),
            CoreId::new(b),
            [PhysicalQubitId::new(a * 4 + 3)],
            [PhysicalQubitId::new(b * 4 + 3)],
            InterCoreLinkKind::EprPair,
            1,
        );
        if with_latency {
            link = link.with_latency_ns(lat);
        }
        topo.add_link(link);
    }

    let edges: Vec<_> = coupling
        .edges
        .iter()
        .filter(|&&(u, v)| u < v)
        .copied()
        .collect();

    TargetBuilder::new("asym_4core", 16)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(16))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(16))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit(edges))
                .build(),
        )
        .modular_topology(topo)
        .build()
        .unwrap()
}

#[test]
fn test_hqa_latency_aware_prefers_fast_links_and_fails_closed_when_uncalibrated() {
    let circuit = make_qaoa_ring(12, 3);

    // Uncalibrated target must reject LatencyAware mode fail-closed.
    let uncal = build_asymmetric_4core_target(false);
    let err = HqaPartitioner::partition(&circuit, &uncal, &HqaConfig::latency_aware()).unwrap_err();
    assert!(matches!(
        err,
        ModularRoutingError::MissingLinkLatency { .. }
    ));

    // Calibrated asymmetric 4-core target.
    let cal = build_asymmetric_4core_target(true);
    let plan_hop = HqaPartitioner::partition(&circuit, &cal, &HqaConfig::hop_count()).unwrap();
    let plan_lat = HqaPartitioner::partition(&circuit, &cal, &HqaConfig::latency_aware()).unwrap();

    verify_plan_invariants(&circuit, &cal, &plan_hop);
    verify_plan_invariants(&circuit, &cal, &plan_lat);

    let hop_lat = plan_hop.total_latency_ns.unwrap();
    let la_lat = plan_lat.total_latency_ns.unwrap();
    eprintln!(
        "[P117 Latency] hop_epr={} hop_lat={hop_lat:.1}ns | la_epr={} la_lat={la_lat:.1}ns",
        plan_hop.total_epr_pairs, plan_lat.total_epr_pairs
    );
    assert!(
        la_lat <= hop_lat,
        "latency-aware ({la_lat}ns) must not exceed hop-count ({hop_lat}ns)"
    );
    assert!(
        la_lat < 1000.0 || la_lat < hop_lat,
        "expected latency-aware HQA to exploit fast 50ns links"
    );

    // Partial calibration (one link missing latency) must still fail closed.
    let mut partial = build_asymmetric_4core_target(true);
    partial
        .modular_topology
        .as_mut()
        .unwrap()
        .links
        .get_mut(&LinkId::new(2))
        .unwrap()
        .latency_ns = None;
    assert!(matches!(
        HqaPartitioner::partition(&circuit, &partial, &HqaConfig::latency_aware()),
        Err(ModularRoutingError::MissingLinkLatency { link_id: LinkId(2) })
    ));
}

#[test]
fn test_hqa_fail_closed_guards() {
    let c = make_ghz(4);

    // 1. Monolithic target rejected.
    let mono = TargetBuilder::new("mono_4", 4)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(4))
                .build(),
        )
        .build()
        .unwrap();
    assert!(matches!(
        HqaPartitioner::partition(&c, &mono, &HqaConfig::hop_count()),
        Err(ModularRoutingError::NotModularTarget { .. })
    ));

    // 2. Circuit wider than total compute capacity rejected.
    let small = modular_multi_core_target(2, 1, 1, 1).unwrap();
    assert!(matches!(
        HqaPartitioner::partition(&c, &small, &HqaConfig::hop_count()),
        Err(ModularRoutingError::InsufficientCoreCapacity { .. })
    ));

    // 3. Max core compute capacity 1 with a 2Q gate rejected.
    let cap1 = modular_multi_core_target(4, 1, 1, 1).unwrap();
    assert!(matches!(
        HqaPartitioner::partition(&c, &cap1, &HqaConfig::hop_count()),
        Err(ModularRoutingError::InsufficientCoreCapacity { .. })
    ));

    // 4. Disconnected modular cores rejected.
    let mut disc_topo = ModularTopology::new();
    disc_topo.add_core(CoreDescriptor::new(
        CoreId::new(0),
        "c0",
        [PhysicalQubitId::new(0), PhysicalQubitId::new(1)],
        [PhysicalQubitId::new(2)],
    ));
    disc_topo.add_core(CoreDescriptor::new(
        CoreId::new(1),
        "c1",
        [PhysicalQubitId::new(3), PhysicalQubitId::new(4)],
        [PhysicalQubitId::new(5)],
    ));
    let disc_target = TargetBuilder::new("disc_2c", 6)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(6))
                .build(),
        )
        .modular_topology(disc_topo)
        .build()
        .unwrap();
    assert!(matches!(
        HqaPartitioner::partition(&c, &disc_target, &HqaConfig::hop_count()),
        Err(ModularRoutingError::DisconnectedCoreTopology { .. })
    ));

    // 5. Invalid config rejected.
    let ok_target = modular_multi_core_target(2, 3, 1, 1).unwrap();
    let bad_cfg = HqaConfig {
        lookahead_decay: 1.5,
        ..HqaConfig::hop_count()
    };
    assert!(matches!(
        HqaPartitioner::partition(&c, &ok_target, &bad_cfg),
        Err(ModularRoutingError::InvalidConfig { .. })
    ));
}
