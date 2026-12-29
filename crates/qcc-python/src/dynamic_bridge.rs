//! Dynamic control-flow compilation and simulation PyO3 bridge (`ADR-0012`, `V4-S05.P114`).
//!
//! Translates structured Python dicts representing `QccIR` `Circuit`s (including nested `IfElse`,
//! `WhileLoop`, and `SwitchCase` ops with full little-endian `ClassicalCondition` trees) into
//! Rust, executes `CompilerPipeline::compile` / `simulate_dynamic_shots` / `enumerate_dynamic_branches`
//! with the Python GIL released via `py.detach`, and converts compiled physical circuits back.

use std::collections::BTreeMap;
use std::time::Instant;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyDict, PyList};
use qcc::compiler::{CompilerConfig, CompilerPipeline};
use qcc::frontend::lower_qasm_str;
use qcc::gate_signature::ParameterDomain;
use qcc::ir::{
    Circuit, ClassicalBitId, ClassicalCondition, ClassicalRegisterRef, ControlFlowOp, Operation,
    ParameterExpr, QubitId, SwitchCaseArm, MAX_CONTROL_FLOW_DEPTH,
};
use qcc::optimizer::OptimizationLevel;
use qcc::simulator::{enumerate_dynamic_branches, simulate_dynamic_shots, DynamicSimulationConfig};
use qcc::target::{
    DynamicCapabilities, OperationConnectivity, PhysicalQubitId, Target, TargetOperationBuilder,
};

fn parse_condition(obj: &Bound<'_, PyAny>) -> PyResult<ClassicalCondition> {
    let d = obj.cast::<PyDict>()?;
    let kind: String = d
        .get_item("kind")?
        .ok_or_else(|| PyValueError::new_err("condition dict missing 'kind'"))?
        .extract()?;
    match kind.as_str() {
        "bit_eq" => {
            let bit: usize = d
                .get_item("bit")?
                .ok_or_else(|| PyValueError::new_err("bit_eq missing 'bit'"))?
                .extract()?;
            let expected: bool = d
                .get_item("expected")?
                .ok_or_else(|| PyValueError::new_err("bit_eq missing 'expected'"))?
                .extract()?;
            Ok(ClassicalCondition::BitEquals {
                bit: ClassicalBitId(bit),
                expected,
            })
        }
        "reg_eq" => {
            let bits: Vec<usize> = d
                .get_item("bits")?
                .ok_or_else(|| PyValueError::new_err("reg_eq missing 'bits'"))?
                .extract()?;
            let value: u64 = d
                .get_item("value")?
                .ok_or_else(|| PyValueError::new_err("reg_eq missing 'value'"))?
                .extract()?;
            Ok(ClassicalCondition::RegisterEquals {
                bits: bits.into_iter().map(ClassicalBitId).collect(),
                value,
            })
        }
        "reg_ne" => {
            let bits: Vec<usize> = d
                .get_item("bits")?
                .ok_or_else(|| PyValueError::new_err("reg_ne missing 'bits'"))?
                .extract()?;
            let value: u64 = d
                .get_item("value")?
                .ok_or_else(|| PyValueError::new_err("reg_ne missing 'value'"))?
                .extract()?;
            Ok(ClassicalCondition::RegisterNotEquals {
                bits: bits.into_iter().map(ClassicalBitId).collect(),
                value,
            })
        }
        "not" => {
            let inner = d
                .get_item("inner")?
                .ok_or_else(|| PyValueError::new_err("not missing 'inner'"))?;
            Ok(ClassicalCondition::Not(Box::new(parse_condition(&inner)?)))
        }
        "and" | "or" | "xor" => {
            let lhs = d
                .get_item("lhs")?
                .ok_or_else(|| PyValueError::new_err("binary condition missing 'lhs'"))?;
            let rhs = d
                .get_item("rhs")?
                .ok_or_else(|| PyValueError::new_err("binary condition missing 'rhs'"))?;
            let l = Box::new(parse_condition(&lhs)?);
            let r = Box::new(parse_condition(&rhs)?);
            match kind.as_str() {
                "and" => Ok(ClassicalCondition::And(l, r)),
                "or" => Ok(ClassicalCondition::Or(l, r)),
                _ => Ok(ClassicalCondition::Xor(l, r)),
            }
        }
        other => Err(PyValueError::new_err(format!(
            "unsupported condition kind '{other}'"
        ))),
    }
}

fn condition_to_py(py: Python<'_>, cond: &ClassicalCondition) -> PyResult<Py<PyAny>> {
    let d = PyDict::new(py);
    match cond {
        ClassicalCondition::BitEquals { bit, expected } => {
            d.set_item("kind", "bit_eq")?;
            d.set_item("bit", bit.0)?;
            d.set_item("expected", *expected)?;
        }
        ClassicalCondition::RegisterEquals { bits, value } => {
            d.set_item("kind", "reg_eq")?;
            d.set_item("bits", bits.iter().map(|b| b.0).collect::<Vec<_>>())?;
            d.set_item("value", *value)?;
        }
        ClassicalCondition::RegisterNotEquals { bits, value } => {
            d.set_item("kind", "reg_ne")?;
            d.set_item("bits", bits.iter().map(|b| b.0).collect::<Vec<_>>())?;
            d.set_item("value", *value)?;
        }
        ClassicalCondition::Not(inner) => {
            d.set_item("kind", "not")?;
            d.set_item("inner", condition_to_py(py, inner)?)?;
        }
        ClassicalCondition::And(a, b) => {
            d.set_item("kind", "and")?;
            d.set_item("lhs", condition_to_py(py, a)?)?;
            d.set_item("rhs", condition_to_py(py, b)?)?;
        }
        ClassicalCondition::Or(a, b) => {
            d.set_item("kind", "or")?;
            d.set_item("lhs", condition_to_py(py, a)?)?;
            d.set_item("rhs", condition_to_py(py, b)?)?;
        }
        ClassicalCondition::Xor(a, b) => {
            d.set_item("kind", "xor")?;
            d.set_item("lhs", condition_to_py(py, a)?)?;
            d.set_item("rhs", condition_to_py(py, b)?)?;
        }
    }
    Ok(d.into_any().unbind())
}

fn build_circuit_from_ops(
    name: &str,
    num_qubits: usize,
    num_clbits: usize,
    global_phase: f64,
    ops_list: &Bound<'_, PyList>,
) -> PyResult<Circuit> {
    let mut c = Circuit::new(name);
    c.add_quantum_register("q", num_qubits)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    if num_clbits > 0 {
        c.add_classical_register("c", num_clbits)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
    }
    if global_phase != 0.0 {
        c.set_global_phase(ParameterExpr::constant(global_phase));
    }

    for item in ops_list.iter() {
        let d = item.cast::<PyDict>()?;
        let kind: String = d
            .get_item("kind")?
            .ok_or_else(|| PyValueError::new_err("op dict missing 'kind'"))?
            .extract()?;
        match kind.as_str() {
            "gate" => {
                let gname: String = d
                    .get_item("name")?
                    .ok_or_else(|| PyValueError::new_err("gate missing 'name'"))?
                    .extract()?;
                let qubits: Vec<usize> = d
                    .get_item("qubits")?
                    .ok_or_else(|| PyValueError::new_err("gate missing 'qubits'"))?
                    .extract()?;
                let params: Vec<f64> = match d.get_item("params")? {
                    Some(v) => v.extract()?,
                    None => Vec::new(),
                };
                c.add_operation(Operation::Gate {
                    gate_name: gname,
                    qubits: qubits.into_iter().map(QubitId).collect(),
                    parameters: params.into_iter().map(ParameterExpr::constant).collect(),
                })
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "measure" => {
                let q: usize = d
                    .get_item("qubit")?
                    .ok_or_else(|| PyValueError::new_err("measure missing 'qubit'"))?
                    .extract()?;
                let cl: usize = d
                    .get_item("clbit")?
                    .ok_or_else(|| PyValueError::new_err("measure missing 'clbit'"))?
                    .extract()?;
                c.add_operation(Operation::measure(QubitId(q), ClassicalBitId(cl)))
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "reset" => {
                let q: usize = d
                    .get_item("qubit")?
                    .ok_or_else(|| PyValueError::new_err("reset missing 'qubit'"))?
                    .extract()?;
                c.add_operation(Operation::reset(QubitId(q)))
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "barrier" => {
                let qubits: Vec<usize> = match d.get_item("qubits")? {
                    Some(v) => v.extract()?,
                    None => Vec::new(),
                };
                c.add_operation(Operation::barrier(
                    qubits.into_iter().map(QubitId).collect(),
                ))
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "if_else" => {
                let cond_obj = d
                    .get_item("condition")?
                    .ok_or_else(|| PyValueError::new_err("if_else missing 'condition'"))?;
                let condition = parse_condition(&cond_obj)?;
                let then_obj = d
                    .get_item("then_ops")?
                    .ok_or_else(|| PyValueError::new_err("if_else missing 'then_ops'"))?;
                let then_body = build_circuit_from_ops(
                    "if_then",
                    num_qubits,
                    num_clbits,
                    0.0,
                    then_obj.cast::<PyList>()?,
                )?;
                let else_body = match d.get_item("else_ops")? {
                    Some(v) if !v.is_none() => Some(Box::new(build_circuit_from_ops(
                        "if_else",
                        num_qubits,
                        num_clbits,
                        0.0,
                        v.cast::<PyList>()?,
                    )?)),
                    _ => None,
                };
                c.add_operation(Operation::control_flow(ControlFlowOp::IfElse {
                    condition,
                    then_body: Box::new(then_body),
                    else_body,
                }))
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "while_loop" => {
                let cond_obj = d
                    .get_item("condition")?
                    .ok_or_else(|| PyValueError::new_err("while_loop missing 'condition'"))?;
                let condition = parse_condition(&cond_obj)?;
                let body_obj = d
                    .get_item("body_ops")?
                    .ok_or_else(|| PyValueError::new_err("while_loop missing 'body_ops'"))?;
                let max_iterations: Option<u32> = match d.get_item("max_iterations")? {
                    Some(v) if !v.is_none() => Some(v.extract()?),
                    _ => None,
                };
                let body = build_circuit_from_ops(
                    "while_body",
                    num_qubits,
                    num_clbits,
                    0.0,
                    body_obj.cast::<PyList>()?,
                )?;
                c.add_operation(Operation::control_flow(ControlFlowOp::WhileLoop {
                    condition,
                    body: Box::new(body),
                    max_iterations,
                }))
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            "switch_case" => {
                let reg_name: String = match d.get_item("register_name")? {
                    Some(v) => v.extract()?,
                    None => "c".to_string(),
                };
                let bits: Vec<usize> = d
                    .get_item("bits")?
                    .ok_or_else(|| PyValueError::new_err("switch_case missing 'bits'"))?
                    .extract()?;
                let cases_obj = d
                    .get_item("cases")?
                    .ok_or_else(|| PyValueError::new_err("switch_case missing 'cases'"))?;
                let mut cases = Vec::new();
                for (idx, arm_obj) in cases_obj.cast::<PyList>()?.iter().enumerate() {
                    let ad = arm_obj.cast::<PyDict>()?;
                    let labels: Vec<u64> = ad
                        .get_item("labels")?
                        .ok_or_else(|| PyValueError::new_err("case arm missing 'labels'"))?
                        .extract()?;
                    let arm_ops = ad
                        .get_item("ops")?
                        .ok_or_else(|| PyValueError::new_err("case arm missing 'ops'"))?;
                    let body = build_circuit_from_ops(
                        &format!("switch_case_{idx}"),
                        num_qubits,
                        num_clbits,
                        0.0,
                        arm_ops.cast::<PyList>()?,
                    )?;
                    cases.push(SwitchCaseArm {
                        labels,
                        body: Box::new(body),
                    });
                }
                let default_body = match d.get_item("default_ops")? {
                    Some(v) if !v.is_none() => Some(Box::new(build_circuit_from_ops(
                        "switch_default",
                        num_qubits,
                        num_clbits,
                        0.0,
                        v.cast::<PyList>()?,
                    )?)),
                    _ => None,
                };
                c.add_operation(Operation::control_flow(ControlFlowOp::SwitchCase {
                    register: ClassicalRegisterRef::new(
                        reg_name,
                        bits.into_iter().map(ClassicalBitId).collect(),
                    ),
                    cases,
                    default_body,
                }))
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            }
            other => {
                return Err(PyValueError::new_err(format!(
                    "unsupported dynamic op kind '{other}'"
                )));
            }
        }
    }

    c.validate()
        .map_err(|e| PyValueError::new_err(format!("invalid dynamic circuit: {e}")))?;
    Ok(c)
}

fn parse_dynamic_spec(spec: &Bound<'_, PyDict>) -> PyResult<Circuit> {
    let num_qubits: usize = spec
        .get_item("num_qubits")?
        .ok_or_else(|| PyValueError::new_err("spec missing 'num_qubits'"))?
        .extract()?;
    let num_clbits: usize = match spec.get_item("num_clbits")? {
        Some(v) => v.extract()?,
        None => 0,
    };
    let global_phase: f64 = match spec.get_item("global_phase")? {
        Some(v) => v.extract()?,
        None => 0.0,
    };
    let ops_obj = spec
        .get_item("ops")?
        .ok_or_else(|| PyValueError::new_err("spec missing 'ops'"))?;
    build_circuit_from_ops(
        "py_dynamic",
        num_qubits,
        num_clbits,
        global_phase,
        ops_obj.cast::<PyList>()?,
    )
}

fn circuit_ops_to_py(py: Python<'_>, circuit: &Circuit) -> PyResult<Py<PyList>> {
    let out = PyList::empty(py);
    let ordered = circuit
        .graph
        .ordered_nodes()
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    for node in ordered {
        let d = PyDict::new(py);
        match &node.operation {
            Operation::Gate {
                gate_name,
                qubits,
                parameters,
            } => {
                d.set_item("kind", "gate")?;
                d.set_item("name", gate_name)?;
                d.set_item("qubits", qubits.iter().map(|q| q.0).collect::<Vec<_>>())?;
                let pvals: Vec<f64> = parameters
                    .iter()
                    .map(|p| p.as_constant().unwrap_or(0.0))
                    .collect();
                d.set_item("params", pvals)?;
            }
            Operation::Measure { qubit, destination } => {
                d.set_item("kind", "measure")?;
                d.set_item("qubit", qubit.0)?;
                d.set_item("clbit", destination.0)?;
            }
            Operation::Reset { qubit } => {
                d.set_item("kind", "reset")?;
                d.set_item("qubit", qubit.0)?;
            }
            Operation::Barrier { qubits } => {
                d.set_item("kind", "barrier")?;
                d.set_item("qubits", qubits.iter().map(|q| q.0).collect::<Vec<_>>())?;
            }
            Operation::ControlFlow { op, .. } => match op.as_ref() {
                ControlFlowOp::IfElse {
                    condition,
                    then_body,
                    else_body,
                } => {
                    d.set_item("kind", "if_else")?;
                    d.set_item("condition", condition_to_py(py, condition)?)?;
                    d.set_item("then_ops", circuit_ops_to_py(py, then_body)?)?;
                    match else_body {
                        Some(eb) => d.set_item("else_ops", circuit_ops_to_py(py, eb)?)?,
                        None => d.set_item("else_ops", py.None())?,
                    }
                }
                ControlFlowOp::WhileLoop {
                    condition,
                    body,
                    max_iterations,
                } => {
                    d.set_item("kind", "while_loop")?;
                    d.set_item("condition", condition_to_py(py, condition)?)?;
                    d.set_item("body_ops", circuit_ops_to_py(py, body)?)?;
                    d.set_item("max_iterations", *max_iterations)?;
                }
                ControlFlowOp::SwitchCase {
                    register,
                    cases,
                    default_body,
                } => {
                    d.set_item("kind", "switch_case")?;
                    d.set_item("register_name", &register.name)?;
                    d.set_item(
                        "bits",
                        register.bits.iter().map(|b| b.0).collect::<Vec<_>>(),
                    )?;
                    let py_cases = PyList::empty(py);
                    for arm in cases {
                        let ad = PyDict::new(py);
                        ad.set_item("labels", arm.labels.clone())?;
                        ad.set_item("ops", circuit_ops_to_py(py, &arm.body)?)?;
                        py_cases.append(ad)?;
                    }
                    d.set_item("cases", py_cases)?;
                    match default_body {
                        Some(db) => d.set_item("default_ops", circuit_ops_to_py(py, db)?)?,
                        None => d.set_item("default_ops", py.None())?,
                    }
                }
            },
            other => {
                return Err(PyValueError::new_err(format!(
                    "cannot export operation '{other}' to dynamic Python spec"
                )));
            }
        }
        out.append(d)?;
    }
    Ok(out.unbind())
}

fn parse_dynamic_caps(obj: Option<&Bound<'_, PyDict>>) -> PyResult<Option<DynamicCapabilities>> {
    let Some(d) = obj else {
        return Ok(None);
    };
    let get_bool = |k: &str| -> PyResult<bool> {
        match d.get_item(k)? {
            Some(v) => v.extract(),
            None => Ok(false),
        }
    };
    let max_nesting_depth: usize = match d.get_item("max_nesting_depth")? {
        Some(v) => v.extract()?,
        None => MAX_CONTROL_FLOW_DEPTH,
    };
    Ok(Some(DynamicCapabilities {
        mid_circuit_measurement: get_bool("mid_circuit_measurement")?,
        reset: get_bool("reset")?,
        if_else: get_bool("if_else")?,
        while_loop: get_bool("while_loop")?,
        switch_case: get_bool("switch_case")?,
        max_nesting_depth,
    }))
}

fn build_dynamic_target(
    edges: Vec<(usize, usize)>,
    num_physical: usize,
    directed: bool,
    basis_mode: Option<&str>,
    caps: Option<DynamicCapabilities>,
) -> PyResult<Target> {
    let phys_edges: Vec<(PhysicalQubitId, PhysicalQubitId)> = edges
        .into_iter()
        .map(|(u, v)| (PhysicalQubitId(u as u32), PhysicalQubitId(v as u32)))
        .collect();
    let conn = if directed {
        OperationConnectivity::directed_two_qubit(phys_edges)
    } else {
        OperationConnectivity::undirected_two_qubit(phys_edges)
    };
    let mut b = Target::builder("py_dynamic_target", num_physical)
        .add_operation(
            TargetOperationBuilder::new("rz", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("sx", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("x", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("measure", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        )
        .add_operation(
            TargetOperationBuilder::new("reset", 1)
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        );

    let mode = basis_mode
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "cx".to_string());
    let is_heron_frac = matches!(
        mode.as_str(),
        "heron" | "heron_fractional" | "cz_rzz" | "fractional"
    );
    let is_cz = mode == "cz";
    let is_ecr = mode == "ecr";
    let is_iswap = mode == "iswap";
    let is_rxx = mode == "rxx";
    let is_rzz = mode == "rzz";
    if !(mode == "cx" || is_heron_frac || is_cz || is_ecr || is_iswap || is_rxx || is_rzz) {
        return Err(PyValueError::new_err(format!(
            "unsupported basis_mode '{mode}'; expected 'cx', 'cz', 'heron_fractional', 'ecr', 'iswap', 'rxx', or 'rzz'"
        )));
    }
    if is_heron_frac || is_iswap || is_rxx || is_rzz {
        b = b.add_operation(
            TargetOperationBuilder::new("rx", 1)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(OperationConnectivity::all_single_qubits(num_physical))
                .build(),
        );
    }
    if is_heron_frac {
        b = b
            .add_operation(
                TargetOperationBuilder::new("cz", 2)
                    .connectivity(conn.clone())
                    .build(),
            )
            .add_operation(
                TargetOperationBuilder::new("rzz", 2)
                    .parameter_domains(vec![ParameterDomain::heron_rzz()])
                    .connectivity(conn)
                    .build(),
            );
    } else if is_cz {
        b = b.add_operation(
            TargetOperationBuilder::new("cz", 2)
                .connectivity(conn)
                .build(),
        );
    } else if is_ecr {
        b = b.add_operation(
            TargetOperationBuilder::new("ecr", 2)
                .connectivity(conn)
                .build(),
        );
    } else if is_iswap {
        b = b.add_operation(
            TargetOperationBuilder::new("iswap", 2)
                .connectivity(conn)
                .build(),
        );
    } else if is_rxx {
        b = b.add_operation(
            TargetOperationBuilder::new("rxx", 2)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(conn)
                .build(),
        );
    } else if is_rzz {
        b = b.add_operation(
            TargetOperationBuilder::new("rzz", 2)
                .parameter_domains(vec![ParameterDomain::Angle4Pi])
                .connectivity(conn)
                .build(),
        );
    } else {
        b = b.add_operation(
            TargetOperationBuilder::new("cx", 2)
                .connectivity(conn)
                .build(),
        );
    }

    if let Some(c) = caps {
        b = b.dynamic_capabilities(c);
    }
    b.build().map_err(|e| PyValueError::new_err(e.to_string()))
}

fn counts_to_py(py: Python<'_>, counts: BTreeMap<String, usize>) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    for (k, v) in counts {
        d.set_item(k, v)?;
    }
    Ok(d.unbind())
}

/// Runs seeded dynamic trajectory simulation on an OpenQASM 3 string with GIL released.
#[pyfunction]
#[pyo3(signature = (qasm_source, *, shots = 1024, seed = 42, max_while_iterations = 1024))]
pub fn simulate_dynamic_qasm(
    py: Python<'_>,
    qasm_source: &str,
    shots: usize,
    seed: u64,
    max_while_iterations: u32,
) -> PyResult<Py<PyDict>> {
    let lower = lower_qasm_str(qasm_source, Some("py_dynamic_qasm"), None);
    if !lower.is_ok() {
        return Err(PyValueError::new_err(format!(
            "QASM3 parse/lowering failed: {:?}",
            lower.diagnostics
        )));
    }
    let circuit = lower
        .output
        .ok_or_else(|| PyValueError::new_err("empty lowered circuit"))?;
    let cfg = DynamicSimulationConfig {
        max_while_iterations,
        ..Default::default()
    };
    let sim = py
        .detach(move || simulate_dynamic_shots(&circuit, shots, seed, &cfg))
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    counts_to_py(py, sim.counts)
}

/// Computes exact weighted branch-tree probabilities on a small dynamic OpenQASM 3 string.
#[pyfunction]
#[pyo3(signature = (qasm_source, *, max_while_iterations = 1024, max_branches = 4096))]
pub fn enumerate_dynamic_qasm(
    py: Python<'_>,
    qasm_source: &str,
    max_while_iterations: u32,
    max_branches: usize,
) -> PyResult<Py<PyDict>> {
    let lower = lower_qasm_str(qasm_source, Some("py_dynamic_qasm"), None);
    if !lower.is_ok() {
        return Err(PyValueError::new_err(format!(
            "QASM3 parse/lowering failed: {:?}",
            lower.diagnostics
        )));
    }
    let circuit = lower
        .output
        .ok_or_else(|| PyValueError::new_err("empty lowered circuit"))?;
    let cfg = DynamicSimulationConfig {
        max_while_iterations,
        max_branches,
        ..Default::default()
    };
    let dist = py
        .detach(move || enumerate_dynamic_branches(&circuit, &cfg))
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    let d = PyDict::new(py);
    for (k, v) in dist.probabilities {
        d.set_item(k, v)?;
    }
    Ok(d.unbind())
}

/// Runs seeded dynamic trajectory simulation on a structured Python dynamic circuit spec dict.
#[pyfunction]
#[pyo3(signature = (spec, *, shots = 1024, seed = 42, max_while_iterations = 1024))]
pub fn simulate_dynamic_circuit_spec(
    py: Python<'_>,
    spec: &Bound<'_, PyDict>,
    shots: usize,
    seed: u64,
    max_while_iterations: u32,
) -> PyResult<Py<PyDict>> {
    let circuit = parse_dynamic_spec(spec)?;
    let cfg = DynamicSimulationConfig {
        max_while_iterations,
        ..Default::default()
    };
    let sim = py
        .detach(move || simulate_dynamic_shots(&circuit, shots, seed, &cfg))
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    counts_to_py(py, sim.counts)
}

/// Compiles (and optionally simulates) a dynamic circuit spec dict with the Python GIL released.
#[pyfunction]
#[pyo3(signature = (
    spec,
    coupling_edges,
    num_physical_qubits,
    *,
    directed = true,
    dynamic_capabilities = None,
    basis_mode = None,
    opt_level = 2,
    kak_resynthesis = None,
    simulate_shots = None,
    seed = 42,
    max_while_iterations = 1024,
))]
#[allow(clippy::too_many_arguments)]
pub fn compile_dynamic_circuit(
    py: Python<'_>,
    spec: &Bound<'_, PyDict>,
    coupling_edges: Vec<(usize, usize)>,
    num_physical_qubits: usize,
    directed: bool,
    dynamic_capabilities: Option<&Bound<'_, PyDict>>,
    basis_mode: Option<&str>,
    opt_level: u8,
    kak_resynthesis: Option<bool>,
    simulate_shots: Option<usize>,
    seed: u64,
    max_while_iterations: u32,
) -> PyResult<Py<PyDict>> {
    let circuit = parse_dynamic_spec(spec)?;
    let caps = parse_dynamic_caps(dynamic_capabilities)?;
    let target = build_dynamic_target(
        coupling_edges,
        num_physical_qubits,
        directed,
        basis_mode,
        caps,
    )?;
    let level = match opt_level {
        0 => OptimizationLevel::O0,
        1 => OptimizationLevel::O1,
        2 => OptimizationLevel::O2,
        3 => OptimizationLevel::O3,
        _ => return Err(PyValueError::new_err("opt_level must be 0, 1, 2, or 3")),
    };
    let mut cfg = CompilerConfig::for_level(level);
    if let Some(v) = kak_resynthesis {
        cfg.kak_resynthesis = v;
    }

    let sim_cfg = DynamicSimulationConfig {
        max_while_iterations,
        ..Default::default()
    };

    let (compiled, counts_opt, elapsed_ms) = py
        .detach(move || -> Result<_, String> {
            let t0 = Instant::now();
            let res = CompilerPipeline::new(cfg)
                .compile(&circuit, &target)
                .map_err(|e| e.to_string())?;
            let counts = match simulate_shots {
                Some(shots) => Some(
                    simulate_dynamic_shots(&res.physical_circuit, shots, seed, &sim_cfg)
                        .map_err(|e| e.to_string())?
                        .counts,
                ),
                None => None,
            };
            Ok((res, counts, t0.elapsed().as_secs_f64() * 1000.0))
        })
        .map_err(PyValueError::new_err)?;

    let out = PyDict::new(py);
    out.set_item("ops", circuit_ops_to_py(py, &compiled.physical_circuit)?)?;
    out.set_item("num_logical_qubits", compiled.report.logical_qubits)?;
    out.set_item("num_physical_qubits", compiled.report.physical_qubits)?;
    out.set_item("num_clbits", compiled.physical_circuit.num_classical_bits())?;
    let init_l: Vec<usize> = (0..compiled.report.logical_qubits)
        .map(|l| {
            compiled
                .layout
                .initial()
                .get_physical(QubitId(l))
                .map(|p| p.index())
                .unwrap_or(l)
        })
        .collect();
    let final_l: Vec<usize> = (0..compiled.report.logical_qubits)
        .map(|l| {
            compiled
                .layout
                .final_layout()
                .get_physical(QubitId(l))
                .map(|p| p.index())
                .unwrap_or(l)
        })
        .collect();
    out.set_item("initial_layout", init_l)?;
    out.set_item("final_layout", final_l)?;
    out.set_item(
        "global_phase",
        compiled
            .physical_circuit
            .global_phase()
            .as_constant()
            .unwrap_or(0.0),
    )?;
    out.set_item("swaps_inserted", compiled.report.metrics.swaps_inserted)?;
    out.set_item("is_legal", compiled.report.legality.is_legal)?;
    out.set_item(
        "verification_status",
        format!("{:?}", compiled.report.verification.status),
    )?;
    out.set_item("compile_time_ms", elapsed_ms)?;
    match counts_opt {
        Some(counts) => out.set_item("counts", counts_to_py(py, counts)?)?,
        None => out.set_item("counts", py.None())?,
    }
    Ok(out.unbind())
}
