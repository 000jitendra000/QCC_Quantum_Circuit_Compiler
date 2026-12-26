//! Compact flat-buffer opcode protocol for batched PyO3 compilation (`V4-S01.P090`).
//!
//! Eliminates per-gate `Vec<(String, Vec<usize>, Vec<f64>)>` allocations across the
//! Python↔Rust boundary while preserving exact gate semantics, `global_phase`,
//! classical bit destinations on `measure`, `reset`, and multi-qubit `barrier` ordering.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

pub const OP_RZ: u16 = 0;
pub const OP_SX: u16 = 1;
pub const OP_SXDG: u16 = 2;
pub const OP_RX: u16 = 3;
pub const OP_RY: u16 = 4;
pub const OP_X: u16 = 5;
pub const OP_Y: u16 = 6;
pub const OP_Z: u16 = 7;
pub const OP_H: u16 = 8;
pub const OP_S: u16 = 9;
pub const OP_SDG: u16 = 10;
pub const OP_T: u16 = 11;
pub const OP_TDG: u16 = 12;
pub const OP_U: u16 = 13;
pub const OP_U3: u16 = 14;
pub const OP_P: u16 = 15;
pub const OP_U1: u16 = 16;
pub const OP_CX: u16 = 17;
pub const OP_CZ: u16 = 18;
pub const OP_SWAP: u16 = 19;
/// Compact opcode for Heron fractional `rzz(theta)` (`ADR-0009`).
pub const OP_RZZ: u16 = 20;
pub const OP_CP: u16 = 21;
pub const OP_CRZ: u16 = 22;
pub const OP_CCX: u16 = 23;
pub const OP_ID: u16 = 24;
pub const OP_MEASURE: u16 = 25;
pub const OP_RESET: u16 = 26;
pub const OP_BARRIER: u16 = 27;
pub const OP_CY: u16 = 28;
pub const OP_CS: u16 = 29;
pub const OP_CSDG: u16 = 30;
pub const OP_CSX: u16 = 31;
pub const OP_DCX: u16 = 32;
pub const OP_ISWAP: u16 = 33;
pub const OP_RXX: u16 = 34;
pub const OP_RYY: u16 = 35;
pub const OP_ECR: u16 = 36;
/// Escape opcode indexing into `custom_names` side-table.
pub const OP_CUSTOM: u16 = 0xFFFF;

/// Sentinel value indicating no qubit operand in `q0` / `q1`.
pub const NO_QUBIT: u32 = u32::MAX;

/// Maps a canonical lowercase gate/instruction name to its compact `u16` opcode.
pub fn name_to_opcode(name: &str) -> u16 {
    match name {
        "rz" => OP_RZ,
        "sx" => OP_SX,
        "sxdg" => OP_SXDG,
        "rx" => OP_RX,
        "ry" => OP_RY,
        "x" => OP_X,
        "y" => OP_Y,
        "z" => OP_Z,
        "h" => OP_H,
        "s" => OP_S,
        "sdg" => OP_SDG,
        "t" => OP_T,
        "tdg" => OP_TDG,
        "u" => OP_U,
        "u3" => OP_U3,
        "p" => OP_P,
        "u1" => OP_U1,
        "cx" => OP_CX,
        "cz" => OP_CZ,
        "cy" => OP_CY,
        "cs" => OP_CS,
        "csdg" => OP_CSDG,
        "csx" => OP_CSX,
        "dcx" => OP_DCX,
        "iswap" => OP_ISWAP,
        "rxx" => OP_RXX,
        "ryy" => OP_RYY,
        "ecr" => OP_ECR,
        "swap" => OP_SWAP,
        "rzz" => OP_RZZ,
        "cp" => OP_CP,
        "crz" => OP_CRZ,
        "ccx" | "toffoli" => OP_CCX,
        "id" | "i" => OP_ID,
        "measure" => OP_MEASURE,
        "reset" => OP_RESET,
        "barrier" => OP_BARRIER,
        _ => OP_CUSTOM,
    }
}

/// Maps a compact `u16` opcode to its canonical lowercase mnemonic (except `OP_CUSTOM`).
pub fn opcode_to_name(op: u16) -> Option<&'static str> {
    match op {
        OP_RZ => Some("rz"),
        OP_SX => Some("sx"),
        OP_SXDG => Some("sxdg"),
        OP_RX => Some("rx"),
        OP_RY => Some("ry"),
        OP_X => Some("x"),
        OP_Y => Some("y"),
        OP_Z => Some("z"),
        OP_H => Some("h"),
        OP_S => Some("s"),
        OP_SDG => Some("sdg"),
        OP_T => Some("t"),
        OP_TDG => Some("tdg"),
        OP_U => Some("u"),
        OP_U3 => Some("u3"),
        OP_P => Some("p"),
        OP_U1 => Some("u1"),
        OP_CX => Some("cx"),
        OP_CZ => Some("cz"),
        OP_CY => Some("cy"),
        OP_CS => Some("cs"),
        OP_CSDG => Some("csdg"),
        OP_CSX => Some("csx"),
        OP_DCX => Some("dcx"),
        OP_ISWAP => Some("iswap"),
        OP_RXX => Some("rxx"),
        OP_RYY => Some("ryy"),
        OP_ECR => Some("ecr"),
        OP_SWAP => Some("swap"),
        OP_RZZ => Some("rzz"),
        OP_CP => Some("cp"),
        OP_CRZ => Some("crz"),
        OP_CCX => Some("ccx"),
        OP_ID => Some("id"),
        OP_MEASURE => Some("measure"),
        OP_RESET => Some("reset"),
        OP_BARRIER => Some("barrier"),
        _ => None,
    }
}

/// Validates CSR-style offset array invariants (`len == num_ops + 1`, monotonic, in bounds).
pub fn validate_offsets(
    name: &str,
    offsets: &[u32],
    num_ops: usize,
    data_len: usize,
) -> PyResult<()> {
    if offsets.len() != num_ops + 1 {
        return Err(PyValueError::new_err(format!(
            "{name} length {} must equal len(op_codes) + 1 ({})",
            offsets.len(),
            num_ops + 1
        )));
    }
    if offsets[0] != 0 {
        return Err(PyValueError::new_err(format!(
            "{name}[0] must be 0, got {}",
            offsets[0]
        )));
    }
    let last = offsets[num_ops] as usize;
    if last != data_len {
        return Err(PyValueError::new_err(format!(
            "{name}[-1] ({last}) does not match backing buffer length ({data_len})"
        )));
    }
    for w in offsets.windows(2) {
        if w[1] < w[0] {
            return Err(PyValueError::new_err(format!(
                "{name} must be monotonically non-decreasing (got {} > {})",
                w[0], w[1]
            )));
        }
    }
    Ok(())
}

/// Compact flat-buffer compilation result returned by `compile_circuit_batched`.
#[pyclass(name = "BatchedCompileResult", from_py_object)]
#[derive(Clone, Debug)]
pub struct BatchedCompileResult {
    /// Flat opcode stream (`u16` constants exported on `_qcc_py`).
    #[pyo3(get)]
    pub op_codes: Vec<u16>,
    /// Primary physical qubit operand per operation (`u32::MAX` if none).
    #[pyo3(get)]
    pub q0: Vec<u32>,
    /// Second physical qubit operand per 2Q gate, or classical bit destination for `OP_MEASURE`.
    #[pyo3(get)]
    pub q1: Vec<u32>,
    /// Extra operand storage for 3Q+ gates (`ccx`) and multi-qubit `barrier` instructions.
    #[pyo3(get)]
    pub qubits_extra: Vec<u32>,
    /// CSR offsets into `qubits_extra` (length `op_codes.len() + 1` when `qubits_extra` is non-empty, else empty).
    #[pyo3(get)]
    pub extra_offsets: Vec<u32>,
    /// CSR offsets into `params` (length `op_codes.len() + 1`).
    #[pyo3(get)]
    pub param_offsets: Vec<u32>,
    /// Flat parameter stream (`f64` radians).
    #[pyo3(get)]
    pub params: Vec<f64>,
    /// Side-table for `OP_CUSTOM` operation names (indexed sequentially per `OP_CUSTOM` entry).
    #[pyo3(get)]
    pub custom_names: Vec<String>,
    /// Ordered physical measurements `(phys_qubit, clbit)`.
    #[pyo3(get)]
    pub physical_measures: Vec<(usize, usize)>,
    /// Number of logical qubits in the input circuit.
    #[pyo3(get)]
    pub num_logical_qubits: usize,
    /// Number of physical qubits on the target device.
    #[pyo3(get)]
    pub num_physical_qubits: usize,
    /// Initial layout mapping `initial_layout[logical_q] = physical_p`.
    #[pyo3(get)]
    pub initial_layout: Vec<usize>,
    /// Final layout mapping `final_layout[logical_q] = physical_p`.
    #[pyo3(get)]
    pub final_layout: Vec<usize>,
    /// Final circuit-level global phase in radians.
    #[pyo3(get)]
    pub global_phase: f64,
    /// Unitary gate count in the final physical circuit.
    #[pyo3(get)]
    pub gate_count: usize,
    /// Physical `cx` gate count in the final physical circuit.
    #[pyo3(get)]
    pub cx_count: usize,
    /// Physical `cz` gate count in the final physical circuit.
    #[pyo3(get)]
    pub cz_count: usize,
    /// Physical fractional `rzz` gate count in the final physical circuit.
    #[pyo3(get)]
    pub rzz_count: usize,
    /// Number of physical routing SWAPs inserted by SABRE before decomposition.
    #[pyo3(get)]
    pub router_swaps_inserted: usize,
    /// Critical-path DAG depth of the final physical circuit.
    #[pyo3(get)]
    pub depth: usize,
    /// Whether the final physical circuit passed `TargetLegalityValidator`.
    #[pyo3(get)]
    pub is_legal: bool,
    /// Analytical circuit fidelity proxy $F_{\text{est}} \in [0, 1]$ (ADR-0010), or `None` if uncalibrated/incomplete.
    #[pyo3(get)]
    pub estimated_fidelity: Option<f64>,
    /// Number of physical microwave DD pulse gates (`x` or `sx`) inserted in Stage 6.5.
    #[pyo3(get)]
    pub dd_pulses_inserted: usize,
    /// Total idle duration (ns) covered by inserted DD sequences, or `None` when DD was skipped/disabled.
    #[pyo3(get)]
    pub dd_suppressed_idle_ns: Option<f64>,
    /// Truthful Stage 7 internal verification status label.
    #[pyo3(get)]
    pub verification_status: String,
    /// `True` only when Stage 7 statevector equivalence ran and passed.
    #[pyo3(get)]
    pub is_equivalent: bool,
    /// In-Rust `CompilerPipeline::compile` wall-clock elapsed time in milliseconds.
    #[pyo3(get)]
    pub rust_compile_ms: f64,
}

#[pymethods]
impl BatchedCompileResult {
    /// Backward-compatible alias for [`Self::rust_compile_ms`].
    #[getter]
    fn compile_time_ms(&self) -> f64 {
        self.rust_compile_ms
    }

    /// Total native two-qubit entangling gates (`cx + cz + rzz`).
    #[getter]
    fn two_qubit_gate_count(&self) -> usize {
        self.cx_count + self.cz_count + self.rzz_count
    }

    fn __repr__(&self) -> String {
        format!(
            "BatchedCompileResult(logical={}, physical={}, ops={}, gates={}, cx={}, cz={}, rzz={}, swaps={}, depth={}, legal={}, ver='{}', rust_ms={:.3})",
            self.num_logical_qubits,
            self.num_physical_qubits,
            self.op_codes.len(),
            self.gate_count,
            self.cx_count,
            self.cz_count,
            self.rzz_count,
            self.router_swaps_inserted,
            self.depth,
            self.is_legal,
            self.verification_status,
            self.rust_compile_ms,
        )
    }
}

/// Decoded single operation view inside flat batched input arrays.
pub struct DecodedOp<'a> {
    pub op_code: u16,
    pub custom_name: Option<&'a str>,
    pub qubits: &'a [u32],
    pub params: &'a [f64],
    pub clbit: i32,
}

/// Decodes flat batched input buffers into validated chronological operation views.
pub fn decode_batched_ops<'a>(
    op_codes: &'a [u16],
    qubit_offsets: &'a [u32],
    qubits: &'a [u32],
    param_offsets: &'a [u32],
    params: &'a [f64],
    clbit_targets: &'a [i32],
    custom_names: &'a [String],
) -> PyResult<Vec<DecodedOp<'a>>> {
    let n = op_codes.len();
    validate_offsets("qubit_offsets", qubit_offsets, n, qubits.len())?;
    validate_offsets("param_offsets", param_offsets, n, params.len())?;
    if clbit_targets.len() != n {
        return Err(PyValueError::new_err(format!(
            "clbit_targets length {} must equal len(op_codes) ({n})",
            clbit_targets.len()
        )));
    }

    let mut out = Vec::with_capacity(n);
    let mut custom_cursor = 0usize;
    for i in 0..n {
        let code = op_codes[i];
        let q_start = qubit_offsets[i] as usize;
        let q_end = qubit_offsets[i + 1] as usize;
        let p_start = param_offsets[i] as usize;
        let p_end = param_offsets[i + 1] as usize;
        let custom_name = if code == OP_CUSTOM {
            let name = custom_names.get(custom_cursor).ok_or_else(|| {
                PyValueError::new_err(format!(
                    "OP_CUSTOM at index {i} missing entry in custom_names side-table"
                ))
            })?;
            custom_cursor += 1;
            Some(name.as_str())
        } else {
            None
        };
        out.push(DecodedOp {
            op_code: code,
            custom_name,
            qubits: &qubits[q_start..q_end],
            params: &params[p_start..p_end],
            clbit: clbit_targets[i],
        });
    }
    if custom_cursor != custom_names.len() {
        return Err(PyValueError::new_err(format!(
            "custom_names has {} entries, but only {custom_cursor} OP_CUSTOM opcodes were present",
            custom_names.len()
        )));
    }
    Ok(out)
}
