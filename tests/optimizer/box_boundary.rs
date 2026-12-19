use qcc::ir::{BoxAnnotation, Circuit, DurationSpec, IrDurationUnit, Operation, QubitId};
use qcc::opt::{CompilerPass, PassContext};
use qcc::optimizer::passes::{
    CommutativeTwoQubitCancellationPass, InverseCancellationPass, KakResynthesisPass,
    OneQubitFusionPass, RotationMergePass,
};
use qcc::quantum::gate::Gate;
use qcc::quantum::parameter::Angle;
use qcc::target::{OperationConnectivity, PhysicalQubitId, Target, TargetOperationBuilder};

fn make_box_ann() -> BoxAnnotation {
    BoxAnnotation::new("dd_xy4")
        .with_duration(DurationSpec::stretch("idle_0", 1.0))
        .with_attribute("sequence", "xy4")
}

#[test]
fn test_optimizer_passes_do_not_cancel_or_fuse_across_box_boundary() {
    let mut circuit = Circuit::new("box_barrier_1q");
    circuit.add_quantum_register("q", 1).unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::H, vec![QubitId(0)]))
        .unwrap();
    circuit
        .add_operation(Operation::box_boundary(vec![QubitId(0)], make_box_ann()))
        .unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::H, vec![QubitId(0)]))
        .unwrap();

    let mut ctx = PassContext::new();

    let inv_res = InverseCancellationPass::default()
        .run(&mut circuit, &mut ctx)
        .unwrap();
    assert!(!inv_res.modified, "H -> BoxBoundary -> H must NOT cancel");
    assert_eq!(circuit.num_operations(), 3);

    let fus_res = OneQubitFusionPass::default()
        .run(&mut circuit, &mut ctx)
        .unwrap();
    assert!(!fus_res.modified, "H -> BoxBoundary -> H must NOT fuse");
    assert_eq!(circuit.num_operations(), 3);

    let rot_res = RotationMergePass::default()
        .run(&mut circuit, &mut ctx)
        .unwrap();
    assert!(!rot_res.modified);
    assert_eq!(circuit.num_operations(), 3);
}

#[test]
fn test_rotation_merge_and_comm_cancel_respect_box_boundary() {
    let mut circuit = Circuit::new("box_barrier_rz");
    circuit.add_quantum_register("q", 1).unwrap();
    circuit
        .add_operation(Operation::gate(
            &Gate::Rz(Angle::from_radians(0.4)),
            vec![QubitId(0)],
        ))
        .unwrap();
    circuit
        .add_operation(Operation::box_boundary(
            vec![QubitId(0)],
            BoxAnnotation::new("delay")
                .with_duration(DurationSpec::fixed(100.0, IrDurationUnit::Ns)),
        ))
        .unwrap();
    circuit
        .add_operation(Operation::gate(
            &Gate::Rz(Angle::from_radians(0.6)),
            vec![QubitId(0)],
        ))
        .unwrap();

    let mut ctx = PassContext::new();
    let res = RotationMergePass::default()
        .run(&mut circuit, &mut ctx)
        .unwrap();
    assert!(!res.modified, "Rz must NOT merge across BoxBoundary");
    assert_eq!(circuit.num_operations(), 3);
}

#[test]
fn test_kak_and_commutative_cancel_respect_box_boundary() {
    let mut circuit = Circuit::new("box_barrier_2q");
    circuit.add_quantum_register("q", 2).unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::CX, vec![QubitId(0), QubitId(1)]))
        .unwrap();
    circuit
        .add_operation(Operation::box_boundary(
            vec![QubitId(0), QubitId(1)],
            make_box_ann(),
        ))
        .unwrap();
    circuit
        .add_operation(Operation::gate(&Gate::CX, vec![QubitId(0), QubitId(1)]))
        .unwrap();

    let mut ctx = PassContext::new();
    let cc_res = CommutativeTwoQubitCancellationPass::default()
        .run(&mut circuit, &mut ctx)
        .unwrap();
    assert!(!cc_res.modified, "CX -> BoxBoundary -> CX must NOT cancel");
    assert_eq!(circuit.num_operations(), 3);

    let target = Target::builder("line2", 2)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .connectivity(OperationConnectivity::all_single_qubits(2))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(2))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(OperationConnectivity::undirected_two_qubit([(
                    PhysicalQubitId::new(0),
                    PhysicalQubitId::new(1),
                )]))
                .build(),
        )
        .build()
        .unwrap();
    let stats = KakResynthesisPass::new()
        .run(&mut circuit, &target)
        .unwrap();
    assert_eq!(
        stats.blocks_resynthesized, 0,
        "KAK must NOT merge 2Q gates across BoxBoundary"
    );
    assert_eq!(circuit.num_operations(), 3);
}

#[test]
fn test_simulator_and_verifier_fail_closed_on_box_boundary() {
    let mut circuit = Circuit::new("box_fail_closed");
    circuit.add_quantum_register("q", 1).unwrap();
    circuit
        .add_operation(Operation::box_boundary(vec![QubitId(0)], make_box_ann()))
        .unwrap();

    assert!(
        qcc::simulator::CircuitExecutor::new()
            .execute(&circuit)
            .is_err(),
        "statevector executor must reject BoxBoundary"
    );
    assert!(
        qcc::verification::EquivalenceChecker::default()
            .validate_unitary_circuit(&circuit)
            .is_err(),
        "unitary verifier must reject BoxBoundary"
    );
    assert!(
        qcc::backend::emit_openqasm(&circuit).is_err(),
        "OpenQASM emitter must reject BoxBoundary rather than silently dropping it"
    );
}
