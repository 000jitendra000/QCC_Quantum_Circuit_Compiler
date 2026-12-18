//! Targeted correctness, hazard, phase, determinism, and diagnostic accounting tests
//! for batched Stage 1 optimizer rewrites (WP11).

use std::f64::consts::{FRAC_PI_2, PI};

use qcc::compiler::pass_diagnostic::{PassDiagnosticConfig, PassStatus};
use qcc::ir::operation::Operation;
use qcc::opt::context::PassContext;
use qcc::opt::pass::CompilerPass;
use qcc::optimizer::config::{OptimizationLevel, OptimizerConfig};
use qcc::optimizer::passes::one_qubit_fusion::OneQubitFusionPass;
use qcc::optimizer::passes::rotation_merge::RotationMergePass;
use qcc::optimizer::pipeline::OptimizerPipeline;
use qcc::verification::check_equivalence;
use qcc::CircuitBuilder;

#[test]
fn test_batched_rotation_merge_multi_qubit_runs_and_spinor_phase() {
    let mut b = CircuitBuilder::new("batched_rm_spinor");
    let q = b.add_quantum_register("q", 3).unwrap();

    // q[0]: 4-gate run summing to 2*pi (0 gates emitted, +pi spinor phase)
    b.rz(q[0], FRAC_PI_2).unwrap();
    b.rz(q[0], FRAC_PI_2).unwrap();
    b.rz(q[0], FRAC_PI_2).unwrap();
    b.rz(q[0], FRAC_PI_2).unwrap();

    // q[1]: 4-gate run summing to 4*pi (0 gates emitted, 0 phase)
    b.rx(q[1], PI).unwrap();
    b.rx(q[1], PI).unwrap();
    b.rx(q[1], PI).unwrap();
    b.rx(q[1], PI).unwrap();

    // q[2]: 3-gate run summing to 0.9 rad (1 gate emitted)
    b.ry(q[2], 0.2).unwrap();
    b.ry(q[2], 0.3).unwrap();
    b.ry(q[2], 0.4).unwrap();

    let mut circuit = b.finish().unwrap();
    let orig = circuit.clone();

    let mut pass = RotationMergePass::new();
    let mut ctx = PassContext::new();
    let res = pass.run(&mut circuit, &mut ctx).unwrap();
    assert!(res.modified);

    let stats = pass.last_stats().unwrap();
    assert_eq!(stats.rotations_merged, 7);
    assert_eq!(stats.phase_zero_identities_eliminated, 3);
    assert_eq!(stats.non_zero_rotations_fused, 4);
    assert_eq!(stats.operations_removed, 14);
    assert_eq!(stats.operations_added, 4);
    assert_eq!(circuit.num_operations(), 1);

    let gp = circuit
        .global_phase()
        .as_constant()
        .unwrap()
        .rem_euclid(2.0 * PI);
    assert!(
        (gp - PI).abs() < 1e-12,
        "expected spinor pi phase, got {gp}"
    );

    let verdict = check_equivalence(&orig, &circuit).unwrap();
    assert!(verdict.is_equivalent);
}

#[test]
fn test_batched_one_qubit_fusion_respects_barriers_measure_reset_hazards() {
    let mut b = CircuitBuilder::new("batched_fusion_boundaries");
    let q = b.add_quantum_register("q", 3).unwrap();
    let c = b.add_classical_register("c", 3).unwrap();

    // Pre-barrier 1Q chains on all 3 qubits
    b.h(q[0]).unwrap();
    b.s(q[0]).unwrap();
    b.t(q[0]).unwrap();

    b.x(q[1]).unwrap();
    b.h(q[1]).unwrap();

    b.rz(q[2], 0.3).unwrap();
    b.ry(q[2], 0.7).unwrap();

    // Barriers must never be crossed by fusion
    b.barrier(&[q[0], q[1], q[2]]).unwrap();

    // Post-barrier chain before measurement/reset
    b.h(q[0]).unwrap();
    b.t(q[0]).unwrap();
    b.measure(q[0], c[0]).unwrap();

    // Chain separated by reset
    b.h(q[1]).unwrap();
    b.z(q[1]).unwrap();
    b.reset(q[1]).unwrap();
    b.h(q[1]).unwrap();
    b.s(q[1]).unwrap();
    b.measure(q[1], c[1]).unwrap();

    // Classical RAW/WAR/WAW hazards after measurement
    b.classical("combine", &[c[0], c[1]], &[c[2]]).unwrap();
    b.classical("overwrite", &[c[2]], &[c[0]]).unwrap();

    let mut circuit = b.finish().unwrap();
    let mut pass = OneQubitFusionPass::new();
    let mut ctx = PassContext::new();
    let res = pass.run(&mut circuit, &mut ctx).unwrap();
    assert!(res.modified);
    assert!(circuit.validate().is_ok());

    let ops = circuit.graph.ordered_nodes().unwrap();
    let barrier_pos = ops
        .iter()
        .position(|n| matches!(n.operation, Operation::Barrier { ref qubits } if qubits.len() == 3))
        .expect("barrier preserved");
    let reset_pos = ops
        .iter()
        .position(|n| matches!(n.operation, Operation::Reset { qubit } if qubit == q[1].qubit_id()))
        .expect("reset preserved");
    let m0_pos = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Measure { destination, .. } if destination.0 == 0),
        )
        .expect("measure c[0] preserved");
    let m1_pos = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Measure { destination, .. } if destination.0 == 1),
        )
        .expect("measure c[1] preserved");
    let cl_pos = ops
        .iter()
        .position(
            |n| matches!(n.operation, Operation::Classical { ref name, .. } if name == "combine"),
        )
        .expect("classical op preserved");

    assert!(barrier_pos < m0_pos);
    assert!(barrier_pos < reset_pos);
    assert!(reset_pos < m1_pos);
    assert!(m0_pos < cl_pos && m1_pos < cl_pos);
}

#[test]
fn test_batched_o2_pipeline_determinism_and_idempotence() {
    let build = || {
        let mut b = CircuitBuilder::new("batched_o2_det");
        let q = b.add_quantum_register("q", 4).unwrap();
        for i in 0..4 {
            b.h(q[i]).unwrap();
            b.rz(q[i], 0.25 * ((i + 1) as f64)).unwrap();
        }
        b.cx(q[0], q[1]).unwrap();
        b.cx(q[1], q[0]).unwrap();
        b.rz(q[0], 0.3).unwrap();
        b.rz(q[0], -0.3).unwrap();
        b.id_gate(q[2]).unwrap();
        b.cx(q[2], q[3]).unwrap();
        b.h(q[3]).unwrap();
        b.s(q[3]).unwrap();
        b.t(q[3]).unwrap();
        b.finish().unwrap()
    };

    let orig = build();
    let mut c1 = orig.clone();
    let mut c2 = orig.clone();

    let pipe = OptimizerPipeline::new(OptimizerConfig::new(OptimizationLevel::O2));
    let r1 = pipe.optimize(&mut c1).unwrap();
    let r2 = pipe.optimize(&mut c2).unwrap();

    assert_eq!(r1.final_metrics, r2.final_metrics);
    assert_eq!(r1.iterations_executed, r2.iterations_executed);
    assert_eq!(r1.total_passes_modified, r2.total_passes_modified);

    let ops1: Vec<String> = c1
        .graph
        .ordered_nodes()
        .unwrap()
        .into_iter()
        .map(|n| n.operation.to_string())
        .collect();
    let ops2: Vec<String> = c2
        .graph
        .ordered_nodes()
        .unwrap()
        .into_iter()
        .map(|n| n.operation.to_string())
        .collect();
    assert_eq!(ops1, ops2);

    // Fixed-point idempotence: running O2 again performs zero modifications.
    let r_idem = pipe.optimize(&mut c1).unwrap();
    assert_eq!(r_idem.total_passes_modified, 0);
    assert_eq!(r_idem.iterations_executed, 1);

    let verdict = check_equivalence(&orig, &c1).unwrap();
    assert!(verdict.is_equivalent);
}

#[test]
fn test_batched_pass_diagnostic_report_accounting_and_fingerprints() {
    let mut b = CircuitBuilder::new("batched_diag");
    let q = b.add_quantum_register("q", 2).unwrap();
    // Triggers identity elimination, inverse cancellation, rotation merge, and 1Q fusion
    b.id_gate(q[0]).unwrap();
    b.rz(q[0], 0.4).unwrap();
    b.rz(q[0], 0.6).unwrap();
    b.x(q[1]).unwrap();
    b.x(q[1]).unwrap();
    b.h(q[1]).unwrap();
    b.s(q[1]).unwrap();
    b.cx(q[0], q[1]).unwrap();
    let mut circuit = b.finish().unwrap();

    let mut cfg = OptimizerConfig::new(OptimizationLevel::O2);
    cfg.diagnostics = PassDiagnosticConfig {
        enabled: true,
        collect_metrics: true,
        collect_fingerprints: true,
        ..Default::default()
    };

    let report = OptimizerPipeline::new(cfg).optimize(&mut circuit).unwrap();
    assert!(!report.pass_diagnostics.is_empty());

    let rm_diag = report
        .pass_diagnostics
        .iter()
        .find(|d| d.pass_id == "rotation_merge" && d.transformation.operations_removed > 0)
        .expect("modifying rotation_merge diagnostic recorded");
    assert_eq!(rm_diag.status, PassStatus::Ran);
    assert_eq!(rm_diag.transformation.operations_removed, 2);
    assert_eq!(rm_diag.transformation.operations_added, 1);
    assert_ne!(
        rm_diag.fingerprints.input_fingerprint,
        rm_diag.fingerprints.output_fingerprint
    );

    let fusion_diag = report
        .pass_diagnostics
        .iter()
        .find(|d| d.pass_id == "one_qubit_fusion" && d.transformation.operations_removed > 0)
        .expect("modifying one_qubit_fusion diagnostic recorded");
    assert_eq!(fusion_diag.status, PassStatus::Ran);
    assert!(fusion_diag.transformation.operations_removed >= 2);
    assert_ne!(
        fusion_diag.fingerprints.input_fingerprint,
        fusion_diag.fingerprints.output_fingerprint
    );
}
