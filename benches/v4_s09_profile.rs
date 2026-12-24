//! Phase 137 (`V4-S09.P137`) offline release stage & heap-allocation profiler for `127q`/`156q`.
//!
//! Uses a bench-local atomic counting `GlobalAlloc` wrapping `std::alloc::System` strictly
//! inside `benches/` (`0` `unsafe` anywhere in `src/`, zero new external crates).
//!
//! Profiles `heavy_hex_127` (1,000 CX) and `heavy_hex_156_fractional` (1,200 2Q) across
//! `O2` (`threads=1`, `threads=4`) and `O3` (`threads=1`), reporting per-stage wall ms,
//! allocation count, realloc count, bytes allocated, peak live bytes, and OpenQASM 3 SHA-256.
//!
//! Usage:
//! `cargo bench --offline --bench v4_s09_profile -- --out target/v4_s09_p137_profile/baseline.json`

use std::alloc::{GlobalAlloc, Layout, System};
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use qcc::backend::openqasm::emit_openqasm;
use qcc::builder::CircuitBuilder;
use qcc::compiler::config::CompilerConfig;
use qcc::compiler::pipeline::CompilerPipeline;
use qcc::compiler::sha256_hex;
use qcc::frontend::{OpenQasmFrontend, SourceBuffer};
use qcc::ir::circuit::Circuit;
use qcc::ir::parameter::ParameterExpr;
use qcc::opt::context::PassContext;
use qcc::opt::pass::CompilerPass;
use qcc::optimizer::passes::{KakResynthesisPass, OneQubitFusionPass};
use qcc::optimizer::{
    compute_circuit_depth, elide_logical_swaps, OptimizationLevel, OptimizerConfig,
    OptimizerPipeline,
};
use qcc::routing::sabre::SabreBidirectionalRouter;
use qcc::target::{heavy_hex_127, heavy_hex_156_fractional, OperationConnectivity, Target};
use qcc::translation::{BasisTranslationEngine, TwoQubitDirectionCorrector};
use serde::Serialize;
use std::collections::BTreeMap;

struct CountingAlloc;

static ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static DEALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static REALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static BYTES_ALLOCATED: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicI64 = AtomicI64::new(0);
static PEAK_LIVE_BYTES: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
static GLOBAL_ALLOC: CountingAlloc = CountingAlloc;

#[inline]
fn record_live_add(bytes: usize) {
    let cur = LIVE_BYTES.fetch_add(bytes as i64, Ordering::Relaxed) + bytes as i64;
    if cur > 0 {
        PEAK_LIVE_BYTES.fetch_max(cur as u64, Ordering::Relaxed);
    }
}

#[inline]
fn record_live_sub(bytes: usize) {
    LIVE_BYTES.fetch_sub(bytes as i64, Ordering::Relaxed);
}

// SAFETY: Delegates all allocation invariants straight to `std::alloc::System` with lock-free
// atomic counters and zero allocations/panics inside the allocator hooks.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(layout.size() as u64, Ordering::Relaxed);
        record_live_add(layout.size());
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        DEALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        record_live_sub(layout.size());
        System.dealloc(ptr, layout);
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(layout.size() as u64, Ordering::Relaxed);
        record_live_add(layout.size());
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        REALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        BYTES_ALLOCATED.fetch_add(new_size as u64, Ordering::Relaxed);
        let delta = new_size as i64 - layout.size() as i64;
        if delta >= 0 {
            record_live_add(delta as usize);
        } else {
            record_live_sub((-delta) as usize);
        }
        System.realloc(ptr, layout, new_size)
    }
}

#[derive(Clone, Copy, Debug)]
struct AllocSnap {
    allocs: u64,
    deallocs: u64,
    reallocs: u64,
    bytes: u64,
    peak_live: u64,
}

#[inline]
fn reset_peak() {
    let cur = LIVE_BYTES.load(Ordering::Relaxed).max(0) as u64;
    PEAK_LIVE_BYTES.store(cur, Ordering::Relaxed);
}

#[inline]
fn snap() -> AllocSnap {
    AllocSnap {
        allocs: ALLOC_COUNT.load(Ordering::Relaxed),
        deallocs: DEALLOC_COUNT.load(Ordering::Relaxed),
        reallocs: REALLOC_COUNT.load(Ordering::Relaxed),
        bytes: BYTES_ALLOCATED.load(Ordering::Relaxed),
        peak_live: PEAK_LIVE_BYTES.load(Ordering::Relaxed),
    }
}

#[derive(Clone, Debug, Serialize)]
struct StageStats {
    stage: String,
    ms: f64,
    allocs: u64,
    deallocs: u64,
    reallocs: u64,
    bytes_allocated: u64,
    peak_live_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
struct EndToEndStats {
    name: String,
    qubits: usize,
    opt_level: String,
    threads: usize,
    trials: usize,
    p50_ms: f64,
    p95_ms: f64,
    min_ms: f64,
    allocs_p50: u64,
    reallocs_p50: u64,
    bytes_p50: u64,
    peak_live_bytes_p50: u64,
    two_q_count: usize,
    depth: usize,
    swaps: usize,
    qasm_sha256: String,
    legal: bool,
}

#[derive(Clone, Debug, Serialize)]
struct ProfileReport {
    qcc_version: String,
    label: String,
    end_to_end: Vec<EndToEndStats>,
    stages_127q_o2: Vec<StageStats>,
    stages_156q_o2: Vec<StageStats>,
}

fn percentile_f64(sorted: &[f64], p: f64) -> f64 {
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn percentile_u64(sorted: &[u64], p: f64) -> u64 {
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn build_heavy_hex_workload(
    name: &str,
    n_qubits: usize,
    num_2q: usize,
    fractional: bool,
) -> Circuit {
    let mut b = CircuitBuilder::new(name);
    let qreg = b.add_quantum_register("q", n_qubits).unwrap();
    let handles: Vec<_> = (0..n_qubits).map(|i| qreg.q(i).unwrap()).collect();
    let mut state: u64 = 0x5EED_0137_0000_0000 ^ (n_qubits as u64);
    let mut next_u64 = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };

    for &h in &handles {
        b.rz(h, ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
            .unwrap();
        b.custom_gate("sx", &[h], vec![]).unwrap();
        b.rz(h, ParameterExpr::constant(std::f64::consts::FRAC_PI_2))
            .unwrap();
    }
    for step in 0..num_2q {
        let a = (next_u64() as usize) % n_qubits;
        let mut c = (next_u64() as usize) % (n_qubits - 1);
        if c >= a {
            c += 1;
        }
        if fractional && step % 2 == 0 {
            let angle = (((next_u64() % 150) as f64) + 1.0) / 100.0;
            b.custom_gate(
                "rzz",
                &[handles[a], handles[c]],
                vec![ParameterExpr::constant(angle)],
            )
            .unwrap();
        } else if fractional {
            b.cz(handles[a], handles[c]).unwrap();
        } else {
            b.cx(handles[a], handles[c]).unwrap();
        }
        if step % 3 == 0 {
            let angle = (((next_u64() % 314) as f64) + 1.0) / 100.0;
            b.rz(handles[a], ParameterExpr::constant(angle)).unwrap();
        }
    }
    b.finish().unwrap()
}

fn count_2q_gates(c: &Circuit) -> usize {
    c.graph
        .nodes()
        .filter(|n| n.operation.qubits().len() == 2)
        .count()
}

fn measure_stage<T>(name: &str, f: impl FnOnce() -> T) -> (T, StageStats) {
    reset_peak();
    let s0 = snap();
    let t0 = Instant::now();
    let out = f();
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let s1 = snap();
    (
        out,
        StageStats {
            stage: name.to_string(),
            ms,
            allocs: s1.allocs.saturating_sub(s0.allocs),
            deallocs: s1.deallocs.saturating_sub(s0.deallocs),
            reallocs: s1.reallocs.saturating_sub(s0.reallocs),
            bytes_allocated: s1.bytes.saturating_sub(s0.bytes),
            peak_live_bytes: s1.peak_live,
        },
    )
}

fn make_routing_basis_target(target: &Target) -> Target {
    let mut routing_target = target.clone();
    routing_target.name = format!("{}_routing_basis", target.name());
    let mut relaxed_ops = BTreeMap::new();
    for (op_id, desc) in target.operations() {
        let mut relaxed = desc.clone();
        if desc.quantum_arity == 1 {
            relaxed.connectivity = OperationConnectivity::all_single_qubits(target.num_qubits());
        } else if desc.quantum_arity == 2 {
            relaxed.connectivity = OperationConnectivity::AllToAll;
        }
        relaxed_ops.insert(op_id.clone(), relaxed);
    }
    routing_target.operations = relaxed_ops;
    routing_target
}

fn make_routing_connectivity_target(target: &Target) -> Target {
    let mut routing_target = target.clone();
    routing_target.name = format!("{}_undirected_routing", target.name());
    let mut updated_ops = BTreeMap::new();
    for (op_id, desc) in target.operations() {
        let mut desc = desc.clone();
        if desc.is_two_qubit() {
            let tuples = desc.connectivity.allowed_tuples(target.num_qubits(), 2);
            let mut undirected_edges = Vec::new();
            for t in tuples {
                if t.len() == 2 {
                    undirected_edges.push((t[0], t[1]));
                }
            }
            if !undirected_edges.is_empty() {
                desc.connectivity = OperationConnectivity::undirected_two_qubit(undirected_edges);
            }
        }
        updated_ops.insert(op_id.clone(), desc);
    }
    routing_target.operations = updated_ops;
    routing_target
}

fn profile_stages(circuit: &Circuit, target: &Target, label: &str) -> Vec<StageStats> {
    let mut stages = Vec::new();

    // 0. OpenQASM 3 emit + frontend parse/lower
    let (qasm_in, emit_in_st) =
        measure_stage("0a_emit_input_qasm", || emit_openqasm(circuit).unwrap());
    let frontend = OpenQasmFrontend::new();
    let buf = SourceBuffer::new(label, qasm_in);
    let (_parsed, parse_st) = measure_stage("0b_frontend_lower", || frontend.lower(&buf, None));
    stages.push(emit_in_st);
    stages.push(parse_st);

    // 1. Logical Optimization (O2)
    let opt_pipe = OptimizerPipeline::new(OptimizerConfig::new(OptimizationLevel::O2));
    let (opt_circ, st1) = measure_stage("1_stage1_optimizer_o2", || {
        let mut c = circuit.clone();
        let _ = opt_pipe.optimize(&mut c).unwrap();
        c
    });
    stages.push(st1);

    // 1.5 Logical SWAP Elision
    let (_elided, st15) = measure_stage("1.5_swap_elision", || elide_logical_swaps(&opt_circ));
    stages.push(st15);

    // 2. Pre-routing Basis Translation (all-to-all connectivity, matching CompilerPipeline)
    let basis_target = make_routing_basis_target(target);
    let basis_engine = BasisTranslationEngine::new(basis_target);
    let (pre_routed, st2) = measure_stage("2_pre_routing_translate", || {
        basis_engine.translate_circuit(&opt_circ).unwrap().0
    });
    stages.push(st2);

    // 3. SABRE Routing (B=1, undirected connectivity matching CompilerPipeline)
    let route_target = make_routing_connectivity_target(target);
    let router = SabreBidirectionalRouter::default();
    let (routed_res, st3) = measure_stage("3_sabre_routing_b1", || {
        router
            .route_circuit(&pre_routed, &route_target, None)
            .unwrap()
    });
    stages.push(st3);

    // 4. Direction Correction + Post-routing translate (zero-clone fast paths matching CompilerPipeline)
    let post_trans = BasisTranslationEngine::new(target.clone());
    let (mut post_circ, st4) = measure_stage("4_post_route_direction", || {
        let mut c = routed_res.0.clone();
        let dir = TwoQubitDirectionCorrector::new(target.clone());
        let _ = dir.correct_circuit_in_place(&mut c);
        let _ = post_trans.translate_circuit_in_place(&mut c);
        c
    });
    stages.push(st4);

    // 4.5 KAK Resynthesis
    let (_, st45) = measure_stage("4.5_kak_resynthesis", || {
        let pass = KakResynthesisPass::new();
        let _ = pass.run(&mut post_circ, target).unwrap();
    });
    stages.push(st45);

    // 4.6 Post-KAK 1Q Fusion
    let (_, st46) = measure_stage("4.6_post_kak_1q_fusion", || {
        let mut pass = OneQubitFusionPass::new();
        let mut ctx = PassContext::new();
        let _ = pass.run(&mut post_circ, &mut ctx).unwrap();
    });
    stages.push(st46);

    // 5. OpenQASM 3 Emit
    let (_, st5) = measure_stage("5_emit_output_qasm", || {
        black_box(emit_openqasm(&post_circ).unwrap())
    });
    stages.push(st5);

    stages
}

fn bench_e2e(
    name: &str,
    circuit: &Circuit,
    target: &Target,
    level: OptimizationLevel,
    threads: usize,
    trials: usize,
) -> EndToEndStats {
    let mut cfg = CompilerConfig::for_level(level);
    cfg.threads = Some(threads);
    cfg.verification.enabled = false;

    let pipe = CompilerPipeline::new(cfg);

    // Warmup
    let warm = pipe.compile(circuit, target).unwrap();
    black_box(&warm);
    let out_qasm = emit_openqasm(&warm.physical_circuit).unwrap_or_default();
    let sha = sha256_hex(out_qasm.as_bytes());
    let two_q = count_2q_gates(&warm.physical_circuit);
    let depth = compute_circuit_depth(&warm.physical_circuit);
    let swaps = warm.report.routing.swaps_inserted;
    let legal = warm.report.legality.is_legal;
    drop(warm);

    let mut times = Vec::with_capacity(trials);
    let mut allocs = Vec::with_capacity(trials);
    let mut reallocs = Vec::with_capacity(trials);
    let mut bytes = Vec::with_capacity(trials);
    let mut peaks = Vec::with_capacity(trials);

    for _ in 0..trials {
        reset_peak();
        let s0 = snap();
        let t0 = Instant::now();
        let res = pipe.compile(circuit, target).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let s1 = snap();
        black_box(res);
        times.push(ms);
        allocs.push(s1.allocs.saturating_sub(s0.allocs));
        reallocs.push(s1.reallocs.saturating_sub(s0.reallocs));
        bytes.push(s1.bytes.saturating_sub(s0.bytes));
        peaks.push(s1.peak_live);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    allocs.sort();
    reallocs.sort();
    bytes.sort();
    peaks.sort();

    EndToEndStats {
        name: name.to_string(),
        qubits: target.num_qubits(),
        opt_level: format!("{level:?}"),
        threads,
        trials,
        min_ms: times[0],
        p50_ms: percentile_f64(&times, 0.5),
        p95_ms: percentile_f64(&times, 0.95),
        allocs_p50: percentile_u64(&allocs, 0.5),
        reallocs_p50: percentile_u64(&reallocs, 0.5),
        bytes_p50: percentile_u64(&bytes, 0.5),
        peak_live_bytes_p50: percentile_u64(&peaks, 0.5),
        two_q_count: two_q,
        depth,
        swaps,
        qasm_sha256: sha,
        legal,
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let out_path = args
        .iter()
        .position(|a| a == "--out")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let label = args
        .iter()
        .position(|a| a == "--label")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "default".to_string());
    let trials: usize = 5;

    let t127 = heavy_hex_127();
    let c127 = build_heavy_hex_workload("hh127_prof", 127, 1000, false);
    let t156 = heavy_hex_156_fractional();
    let c156 = build_heavy_hex_workload("hh156_prof", 156, 1200, true);

    let stages_127q_o2 = profile_stages(&c127, &t127, "hh127.qasm");
    println!("--- STAGES 127q O2 ---");
    for s in &stages_127q_o2 {
        println!(
            "  {:24} {:7.2} ms | allocs={:7} reallocs={:5} bytes={:9} peak={:8}",
            s.stage, s.ms, s.allocs, s.reallocs, s.bytes_allocated, s.peak_live_bytes
        );
    }
    let stages_156q_o2 = profile_stages(&c156, &t156, "hh156.qasm");
    println!("--- STAGES 156q O2 ---");
    for s in &stages_156q_o2 {
        println!(
            "  {:24} {:7.2} ms | allocs={:7} reallocs={:5} bytes={:9} peak={:8}",
            s.stage, s.ms, s.allocs, s.reallocs, s.bytes_allocated, s.peak_live_bytes
        );
    }

    let end_to_end = vec![
        bench_e2e(
            "heavy_hex_127",
            &c127,
            &t127,
            OptimizationLevel::O2,
            1,
            trials,
        ),
        bench_e2e(
            "heavy_hex_127",
            &c127,
            &t127,
            OptimizationLevel::O2,
            4,
            trials,
        ),
        bench_e2e("heavy_hex_127", &c127, &t127, OptimizationLevel::O3, 1, 3),
        bench_e2e(
            "heavy_hex_156_frac",
            &c156,
            &t156,
            OptimizationLevel::O2,
            1,
            trials,
        ),
        bench_e2e(
            "heavy_hex_156_frac",
            &c156,
            &t156,
            OptimizationLevel::O2,
            4,
            trials,
        ),
        bench_e2e(
            "heavy_hex_156_frac",
            &c156,
            &t156,
            OptimizationLevel::O3,
            1,
            3,
        ),
    ];

    println!("=== V4-S09 P137 E2E ({label}) ===");
    for e in &end_to_end {
        println!(
            "E2E {:18} {} t={} | p50={:7.2} ms p95={:7.2} ms | allocs={:7} bytes={:9} peak={:8} | 2q={} d={} sw={} sha={}.. legal={}",
            e.name, e.opt_level, e.threads, e.p50_ms, e.p95_ms,
            e.allocs_p50, e.bytes_p50, e.peak_live_bytes_p50,
            e.two_q_count, e.depth, e.swaps, &e.qasm_sha256[..12], e.legal
        );
    }

    let report = ProfileReport {
        qcc_version: qcc::PKG_VERSION.to_string(),
        label,
        end_to_end,
        stages_127q_o2,
        stages_156q_o2,
    };

    if let Some(p) = out_path {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, serde_json::to_string_pretty(&report).unwrap() + "\n").unwrap();
    }
}
