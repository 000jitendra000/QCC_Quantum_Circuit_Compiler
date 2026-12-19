//! Offline Phase 86 single-threaded microbenchmark & allocation baseline (`V4-S01.P086`).
//!
//! Zero external dependencies (`harness = false`): uses a bench-local atomic counting
//! [`GlobalAlloc`] wrapping [`std::alloc::System`] strictly inside `benches/` (zero `unsafe`
//! anywhere in `src/`).
//!
//! Measures single-threaded `min / p50 / p95` latency (ms), allocation counts, realloc counts,
//! and bytes allocated across:
//! 1. Scaling curve (`4q`, `8q`, `12q`, `16q`, `20q`, `27q`, `65q`, `127q`):
//!    - `WeightedPlacer::place` (anchor sweep baseline for Phase 87 Rayon threshold)
//!    - `SabreBidirectionalRouter::route_circuit` (`B=1`)
//!    - `MultiCandidateSearchRunner::run` (`B=4` sequential baseline for Phase 87)
//! 2. Core pass microbenchmarks:
//!    - `KakResynthesisPass::run` (`27q` and `127q` Stage-4 pre-routed circuits; µs & allocs / block)
//!    - `OneQubitFusionPass` (native `RzSx` batched pass on `127q` post-KAK circuit)
//!    - `OpenQasmFrontend::lower` (`27q` and `127q` OpenQASM 3 parse + lower)
//!
//! Usage:
//! `cargo bench --offline --bench v4_s01_baseline`
//! `cargo bench --offline --bench v4_s01_baseline -- --json target/v4_s01_baseline.json`

use std::alloc::{GlobalAlloc, Layout, System};
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use qcc::builder::CircuitBuilder;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::frontend::{OpenQasmFrontend, SourceBuffer};
use qcc::ir::circuit::Circuit;
use qcc::ir::parameter::ParameterExpr;
use qcc::opt::context::PassContext;
use qcc::opt::pass::CompilerPass;
use qcc::optimizer::passes::{KakResynthesisPass, OneQubitFusionPass};
use qcc::routing::placement::{InteractionGraph, TopologyDistances, WeightedPlacer};
use qcc::routing::sabre::SabreBidirectionalRouter;
use qcc::routing::search::{MultiCandidateRoutingConfig, MultiCandidateSearchRunner, SeedStrategy};
use qcc::target::{grid_target, heavy_hex_127, heavy_hex_27, heavy_hex_65, Target};
use serde::Serialize;

/// Bench-local counting allocator wrapping `std::alloc::System` with relaxed atomics.
struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static REALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static BYTES_ALLOCATED: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL_ALLOC: CountingAlloc = CountingAlloc;

// SAFETY: Delegates all allocation/deallocation invariants directly to `std::alloc::System`.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(layout.size(), Ordering::Relaxed);
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        REALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(new_size, Ordering::Relaxed);
        System.realloc(ptr, layout, new_size)
    }
}

#[derive(Clone, Copy, Debug)]
struct AllocSnapshot {
    allocs: usize,
    reallocs: usize,
    bytes: usize,
}

#[inline]
fn snapshot_allocs() -> AllocSnapshot {
    AllocSnapshot {
        allocs: ALLOC_COUNT.load(Ordering::Relaxed),
        reallocs: REALLOC_COUNT.load(Ordering::Relaxed),
        bytes: BYTES_ALLOCATED.load(Ordering::Relaxed),
    }
}

#[inline]
fn diff_allocs(before: AllocSnapshot, after: AllocSnapshot) -> AllocSnapshot {
    AllocSnapshot {
        allocs: after.allocs.saturating_sub(before.allocs),
        reallocs: after.reallocs.saturating_sub(before.reallocs),
        bytes: after.bytes.saturating_sub(before.bytes),
    }
}

#[derive(Clone, Debug, Serialize)]
struct BenchStats {
    name: String,
    category: String,
    qubits: usize,
    topology: String,
    input_cx: usize,
    anchors_or_blocks: Option<usize>,
    trials: usize,
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    alloc_count_p50: usize,
    realloc_count_p50: usize,
    bytes_allocated_p50: usize,
    us_per_unit: Option<f64>,
    allocs_per_unit: Option<f64>,
    notes: String,
}

#[derive(Clone, Debug, Serialize)]
struct BaselineReport {
    qcc_version: String,
    results: Vec<BenchStats>,
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn percentile_usize_sorted(sorted: &[usize], p: f64) -> usize {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn measure<T, F>(
    trials: usize,
    mut warmup_fn: impl FnMut() -> T,
    mut f: F,
) -> (Vec<f64>, Vec<AllocSnapshot>)
where
    F: FnMut() -> T,
{
    let warm = warmup_fn();
    black_box(&warm);
    drop(warm);

    let mut times_ms = Vec::with_capacity(trials);
    let mut allocs = Vec::with_capacity(trials);
    for _ in 0..trials {
        let a0 = snapshot_allocs();
        let t0 = Instant::now();
        let out = f();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let a1 = snapshot_allocs();
        black_box(&out);
        drop(out);
        times_ms.push(elapsed_ms);
        allocs.push(diff_allocs(a0, a1));
    }
    (times_ms, allocs)
}

#[allow(clippy::too_many_arguments)]
fn summarize(
    name: impl Into<String>,
    category: impl Into<String>,
    qubits: usize,
    topology: impl Into<String>,
    input_cx: usize,
    anchors_or_blocks: Option<usize>,
    mut times_ms: Vec<f64>,
    allocs: Vec<AllocSnapshot>,
    notes: impl Into<String>,
) -> BenchStats {
    times_ms.sort_by(|a, b| a.total_cmp(b));
    let mut alloc_counts: Vec<usize> = allocs.iter().map(|a| a.allocs).collect();
    let mut realloc_counts: Vec<usize> = allocs.iter().map(|a| a.reallocs).collect();
    let mut byte_counts: Vec<usize> = allocs.iter().map(|a| a.bytes).collect();
    alloc_counts.sort_unstable();
    realloc_counts.sort_unstable();
    byte_counts.sort_unstable();

    let min_ms = times_ms.first().copied().unwrap_or(0.0);
    let p50_ms = percentile_sorted(&times_ms, 0.50);
    let p95_ms = percentile_sorted(&times_ms, 0.95);
    let alloc_count_p50 = percentile_usize_sorted(&alloc_counts, 0.50);
    let realloc_count_p50 = percentile_usize_sorted(&realloc_counts, 0.50);
    let bytes_allocated_p50 = percentile_usize_sorted(&byte_counts, 0.50);

    let (us_per_unit, allocs_per_unit) = match anchors_or_blocks {
        Some(units) if units > 0 => (
            Some((p50_ms * 1000.0) / units as f64),
            Some(alloc_count_p50 as f64 / units as f64),
        ),
        _ => (None, None),
    };

    BenchStats {
        name: name.into(),
        category: category.into(),
        qubits,
        topology: topology.into(),
        input_cx,
        anchors_or_blocks,
        trials: times_ms.len(),
        min_ms,
        p50_ms,
        p95_ms,
        alloc_count_p50,
        realloc_count_p50,
        bytes_allocated_p50,
        us_per_unit,
        allocs_per_unit,
        notes: notes.into(),
    }
}

/// Deterministic SplitMix64 generator matching WP8a / WP12 / WP14 Heavy-Hex workloads.
fn splitmix_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn build_synthetic_circuit(
    num_qubits: usize,
    total_cx: usize,
    seed: u64,
    native_rz_sx: bool,
) -> Circuit {
    let mut builder = CircuitBuilder::new(format!("synth_{num_qubits}q_{total_cx}cx"));
    let qreg = builder
        .add_quantum_register("q", num_qubits)
        .expect("add qreg");
    let handles: Vec<_> = (0..num_qubits)
        .map(|i| qreg.q(i).expect("valid q handle"))
        .collect();

    for &h in &handles {
        if native_rz_sx {
            builder
                .rz(h, ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
                .expect("rz pi/2");
            builder.custom_gate("sx", &[h], vec![]).expect("sx gate");
            builder
                .rz(h, ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
                .expect("rz pi/2");
        } else {
            builder.h(h).expect("h gate");
        }
    }

    let mut s = seed;
    for k in 0..total_cx {
        let a = (splitmix_next(&mut s) as usize) % num_qubits;
        let mut b = (splitmix_next(&mut s) as usize) % num_qubits;
        if a == b {
            b = (a + 1) % num_qubits;
        }
        let rz_a = 0.1 + 0.03 * ((k % 11) as f64);
        let rz_b = 0.2 + 0.05 * ((k % 7) as f64);
        builder
            .rz(handles[a], ParameterExpr::constant(rz_a))
            .expect("rz a");
        builder.cx(handles[a], handles[b]).expect("cx");
        builder
            .rz(handles[b], ParameterExpr::constant(rz_b))
            .expect("rz b");
    }
    builder.finish().expect("finish synthetic circuit")
}

fn build_synthetic_qasm(num_qubits: usize, total_cx: usize, seed: u64) -> String {
    let mut out = String::with_capacity(total_cx * 64 + num_qubits * 16 + 64);
    out.push_str("OPENQASM 3.0;\ninclude \"stdgates.inc\";\n");
    out.push_str(&format!("qubit[{num_qubits}] q;\n"));
    for i in 0..num_qubits {
        out.push_str(&format!("h q[{i}];\n"));
    }
    let mut s = seed;
    for k in 0..total_cx {
        let a = (splitmix_next(&mut s) as usize) % num_qubits;
        let mut b = (splitmix_next(&mut s) as usize) % num_qubits;
        if a == b {
            b = (a + 1) % num_qubits;
        }
        let rz_a = 0.1 + 0.03 * ((k % 11) as f64);
        let rz_b = 0.2 + 0.05 * ((k % 7) as f64);
        out.push_str(&format!("rz({rz_a:.6}) q[{a}];\n"));
        out.push_str(&format!("cx q[{a}], q[{b}];\n"));
        out.push_str(&format!("rz({rz_b:.6}) q[{b}];\n"));
    }
    out
}

fn parse_json_arg() -> Option<PathBuf> {
    let args: Vec<String> = env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--json" && i + 1 < args.len() {
            return Some(PathBuf::from(&args[i + 1]));
        }
        i += 1;
    }
    None
}

struct ScalingSpec {
    qubits: usize,
    topology: &'static str,
    input_cx: usize,
    trials: usize,
    b4_trials: usize,
    target_fn: fn() -> Target,
}

fn target_4() -> Target {
    grid_target(2, 2).expect("grid 2x2")
}
fn target_8() -> Target {
    grid_target(2, 4).expect("grid 2x4")
}
fn target_12() -> Target {
    grid_target(3, 4).expect("grid 3x4")
}
fn target_16() -> Target {
    grid_target(4, 4).expect("grid 4x4")
}
fn target_20() -> Target {
    grid_target(4, 5).expect("grid 4x5")
}

fn main() {
    let json_path = parse_json_arg();
    let specs = [
        ScalingSpec {
            qubits: 4,
            topology: "grid_2x2",
            input_cx: 32,
            trials: 9,
            b4_trials: 5,
            target_fn: target_4,
        },
        ScalingSpec {
            qubits: 8,
            topology: "grid_2x4",
            input_cx: 64,
            trials: 9,
            b4_trials: 5,
            target_fn: target_8,
        },
        ScalingSpec {
            qubits: 12,
            topology: "grid_3x4",
            input_cx: 96,
            trials: 9,
            b4_trials: 5,
            target_fn: target_12,
        },
        ScalingSpec {
            qubits: 16,
            topology: "grid_4x4",
            input_cx: 128,
            trials: 9,
            b4_trials: 5,
            target_fn: target_16,
        },
        ScalingSpec {
            qubits: 20,
            topology: "grid_4x5",
            input_cx: 160,
            trials: 7,
            b4_trials: 3,
            target_fn: target_20,
        },
        ScalingSpec {
            qubits: 27,
            topology: "heavy_hex_27",
            input_cx: 200,
            trials: 5,
            b4_trials: 3,
            target_fn: heavy_hex_27,
        },
        ScalingSpec {
            qubits: 65,
            topology: "heavy_hex_65",
            input_cx: 500,
            trials: 3,
            b4_trials: 2,
            target_fn: heavy_hex_65,
        },
        ScalingSpec {
            qubits: 127,
            topology: "heavy_hex_127",
            input_cx: 1000,
            trials: 3,
            b4_trials: 2,
            target_fn: heavy_hex_127,
        },
    ];

    let mut results: Vec<BenchStats> = Vec::new();
    let placer = WeightedPlacer::new();

    for spec in &specs {
        let target = (spec.target_fn)();
        let circuit =
            build_synthetic_circuit(spec.qubits, spec.input_cx, 0x100 + spec.qubits as u64, true);
        let coupling = target.combined_coupling_graph();
        let distances = TopologyDistances::from_coupling_graph(&coupling);
        let interactions = InteractionGraph::from_circuit(&circuit);
        let num_directed_anchors = distances.num_qubits().min(spec.qubits).max(1);
        let anchor_count: usize = (0..target.num_qubits())
            .map(|u| {
                distances
                    .neighbors(qcc::target::PhysicalQubitId::new(u as u32))
                    .len()
            })
            .sum();
        let _ = num_directed_anchors;

        // 1. WeightedPlacer::place
        let (p_times, p_allocs) = measure(
            spec.trials,
            || {
                placer
                    .place(&interactions, &distances)
                    .expect("warmup place")
            },
            || placer.place(&interactions, &distances).expect("place"),
        );
        results.push(summarize(
            format!("weighted_placer_{}q", spec.qubits),
            "WeightedPlacer",
            spec.qubits,
            spec.topology,
            spec.input_cx,
            Some(anchor_count),
            p_times,
            p_allocs,
            format!("{anchor_count} directed anchors"),
        ));

        // 2. SabreBidirectionalRouter::route_circuit (B=1)
        let sabre_cfg = qcc::routing::sabre::SabreRouterConfig {
            verify_equivalence: false,
            ..Default::default()
        };
        let router = SabreBidirectionalRouter::with_config(sabre_cfg);
        let mut b1_swaps = 0usize;
        let (s_times, s_allocs) = measure(
            spec.trials,
            || {
                let (c, rep) = router
                    .route_circuit(&circuit, &target, None)
                    .expect("warmup sabre");
                b1_swaps = rep.swaps_inserted;
                (c, rep)
            },
            || {
                router
                    .route_circuit(&circuit, &target, None)
                    .expect("sabre")
            },
        );
        results.push(summarize(
            format!("sabre_b1_{}q", spec.qubits),
            "SABRE B=1",
            spec.qubits,
            spec.topology,
            spec.input_cx,
            None,
            s_times,
            s_allocs,
            format!("{b1_swaps} swaps"),
        ));

        // 3. MultiCandidateSearchRunner (B=4 sequential)
        let mc_cfg = MultiCandidateRoutingConfig::builder()
            .candidate_count(4)
            .seed_strategy(SeedStrategy::Derived {
                base_seed: 42,
                count: 4,
            })
            .build()
            .expect("valid mc cfg");
        let runner = MultiCandidateSearchRunner::new(&circuit, &target, &mc_cfg);
        let (m_times, m_allocs) = measure(
            spec.b4_trials,
            || runner.run().expect("warmup mc b4"),
            || runner.run().expect("mc b4"),
        );
        results.push(summarize(
            format!("multi_cand_b4_{}q", spec.qubits),
            "MultiCandidate B=4",
            spec.qubits,
            spec.topology,
            spec.input_cx,
            Some(4),
            m_times,
            m_allocs,
            "4 candidates (seq)".to_string(),
        ));
    }

    // 4. Core Pass Microbenchmarks: KAK (27q & 127q), 1Q Fusion (127q), QASM3 Parse (27q & 127q)
    for (qubits, topology, input_cx, trials, target_fn) in [
        (
            27usize,
            "heavy_hex_27",
            200usize,
            5usize,
            heavy_hex_27 as fn() -> Target,
        ),
        (
            127usize,
            "heavy_hex_127",
            1000usize,
            3usize,
            heavy_hex_127 as fn() -> Target,
        ),
    ] {
        let target = target_fn();
        let circuit = build_synthetic_circuit(qubits, input_cx, 0x100 + qubits as u64, false);

        // Compile up to Stage 4 (KAK OFF) to capture the exact Stage-4 physical DAG.
        let stage4_cfg = CompilerConfig::default().with_kak_resynthesis(false);
        let stage4_res = CompilerPipeline::new(stage4_cfg)
            .compile(&circuit, &target)
            .expect("stage4 compile");
        let pre_kak = stage4_res.physical_circuit;

        let kak_pass = KakResynthesisPass::new();
        let mut blocks_examined = 0usize;
        let mut blocks_resynth = 0usize;
        let mut cx_delta = 0isize;
        let (k_times, k_allocs) = measure(
            trials,
            || {
                let mut c = pre_kak.clone();
                let st = kak_pass.run(&mut c, &target).expect("warmup kak");
                blocks_examined = st.blocks_examined;
                blocks_resynth = st.blocks_resynthesized;
                cx_delta = st.net_cx_reduction();
                (c, st)
            },
            || {
                let mut c = pre_kak.clone();
                let st = kak_pass.run(&mut c, &target).expect("kak");
                (c, st)
            },
        );
        // Subtract the pre_kak.clone() baseline cost from the KAK pass numbers by measuring clone alone.
        let (clone_times, clone_allocs) = measure(trials, || pre_kak.clone(), || pre_kak.clone());
        let clone_p50_ms = {
            let mut ct = clone_times.clone();
            ct.sort_by(|a, b| a.total_cmp(b));
            percentile_sorted(&ct, 0.50)
        };
        let clone_alloc_p50 = {
            let mut ca: Vec<usize> = clone_allocs.iter().map(|a| a.allocs).collect();
            ca.sort_unstable();
            percentile_usize_sorted(&ca, 0.50)
        };
        let clone_bytes_p50 = {
            let mut cb: Vec<usize> = clone_allocs.iter().map(|a| a.bytes).collect();
            cb.sort_unstable();
            percentile_usize_sorted(&cb, 0.50)
        };
        let net_k_times: Vec<f64> = k_times
            .iter()
            .zip(clone_times.iter())
            .map(|(t, c)| (t - c).max(0.0))
            .collect();
        let net_k_allocs: Vec<AllocSnapshot> = k_allocs
            .iter()
            .zip(clone_allocs.iter())
            .map(|(a, c)| diff_allocs(*c, *a))
            .collect();
        let _ = (clone_p50_ms, clone_alloc_p50, clone_bytes_p50);
        results.push(summarize(
            format!("kak_resynthesis_{qubits}q"),
            "KAK Pass",
            qubits,
            topology,
            input_cx,
            Some(blocks_examined),
            net_k_times,
            net_k_allocs,
            format!("{blocks_examined} blk ({blocks_resynth} resynth, -{cx_delta} CX)"),
        ));

        // 1Q native RzSx fusion on the post-KAK 127q physical circuit
        if qubits == 127 {
            let mut post_kak = pre_kak.clone();
            let _ = kak_pass
                .run(&mut post_kak, &target)
                .expect("prepare post_kak");
            let mut windows_fused = 0usize;
            let mut net_removed = 0isize;
            let (f_times, f_allocs) = measure(
                trials,
                || {
                    let mut c = post_kak.clone();
                    let mut pass = OneQubitFusionPass::new()
                        .with_target(target.clone())
                        .with_min_window_size(1);
                    let mut ctx = PassContext::new();
                    let _ = pass.run(&mut c, &mut ctx).expect("warmup 1q fusion");
                    if let Some(st) = pass.last_stats() {
                        windows_fused = st.windows_fused;
                        net_removed = st.net_operation_reduction();
                    }
                    c
                },
                || {
                    let mut c = post_kak.clone();
                    let mut pass = OneQubitFusionPass::new()
                        .with_target(target.clone())
                        .with_min_window_size(1);
                    let mut ctx = PassContext::new();
                    let _ = pass.run(&mut c, &mut ctx).expect("1q fusion");
                    c
                },
            );
            let (fclone_times, fclone_allocs) =
                measure(trials, || post_kak.clone(), || post_kak.clone());
            let net_f_times: Vec<f64> = f_times
                .iter()
                .zip(fclone_times.iter())
                .map(|(t, c)| (t - c).max(0.0))
                .collect();
            let net_f_allocs: Vec<AllocSnapshot> = f_allocs
                .iter()
                .zip(fclone_allocs.iter())
                .map(|(a, c)| diff_allocs(*c, *a))
                .collect();
            results.push(summarize(
                "one_qubit_fusion_rzsx_127q",
                "1Q Fusion RzSx",
                qubits,
                topology,
                input_cx,
                Some(windows_fused.max(1)),
                net_f_times,
                net_f_allocs,
                format!("{windows_fused} windows fused (-{net_removed} ops)"),
            ));
        }

        // OpenQASM 3 parse + lower
        let qasm_text = build_synthetic_qasm(qubits, input_cx, 0x100 + qubits as u64);
        let qasm_lines = qasm_text.lines().count();
        let qasm_bytes = qasm_text.len();
        let frontend = OpenQasmFrontend::new();
        let (q_times, q_allocs) = measure(
            trials,
            || {
                let buf = SourceBuffer::new("bench.qasm", qasm_text.clone());
                frontend
                    .lower(&buf, None)
                    .output
                    .expect("warmup qasm parse")
            },
            || {
                let buf = SourceBuffer::new("bench.qasm", qasm_text.as_str());
                frontend.lower(&buf, None).output.expect("qasm parse")
            },
        );
        results.push(summarize(
            format!("qasm3_parse_{qubits}q"),
            "QASM3 Parse",
            qubits,
            topology,
            input_cx,
            Some(qasm_lines),
            q_times,
            q_allocs,
            format!("{qasm_lines} lines ({qasm_bytes} B)"),
        ));
    }

    // Print Markdown table to stdout
    println!("| Benchmark | Category | Qubits | Topology | In CX | min ms | p50 ms | p95 ms | allocs (p50) | reallocs (p50) | bytes (p50) | us/unit | allocs/unit | Notes |");
    println!("|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|");
    for r in &results {
        let us_unit = r
            .us_per_unit
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "—".to_string());
        let al_unit = r
            .allocs_per_unit
            .map(|v| format!("{v:.1}"))
            .unwrap_or_else(|| "—".to_string());
        println!(
            "| `{}` | {} | {} | `{}` | {} | {:.3} | {:.3} | {:.3} | {} | {} | {} | {} | {} | {} |",
            r.name,
            r.category,
            r.qubits,
            r.topology,
            r.input_cx,
            r.min_ms,
            r.p50_ms,
            r.p95_ms,
            r.alloc_count_p50,
            r.realloc_count_p50,
            r.bytes_allocated_p50,
            us_unit,
            al_unit,
            r.notes,
        );
    }

    if let Some(path) = json_path {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create json parent dir");
        }
        let report = BaselineReport {
            qcc_version: env!("CARGO_PKG_VERSION").to_string(),
            results,
        };
        let encoded = serde_json::to_string_pretty(&report).expect("serialize report");
        fs::write(&path, encoded).expect("write json report");
        println!("\nSaved JSON baseline to {}", path.display());
    }
}
