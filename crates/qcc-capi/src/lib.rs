//! Isolated C99 ABI crate for the Quantum Circuit Compiler (`qcc`, `ADR-0014`).
//!
//! Strictly isolated as its own `[workspace]` (`cdylib` + `staticlib`) depending solely on
//! root `qcc` with zero external crates. Narrowly scoped `unsafe` blocks live exclusively
//! inside this crate's raw-pointer FFI shims, guarded by explicit null checks and
//! `std::panic::catch_unwind` so no Rust panic ever unwinds across the C ABI.

pub mod error;
pub mod handles;

use std::os::raw::c_char;
use std::time::Instant;

use qcc::ir::parameter::ParameterExpr;
use qcc::ir::wire::QubitId;
use qcc::optimizer::CircuitMetrics;
use qcc::target::{PhysicalQubitId, Target};
use qcc::{
    emit_mlir, emit_openqasm, emit_qir, lower_qasm_str, Circuit, CompilerPipeline, MlirDialect,
    MlirEmitOptions, QirEmitOptions, QirProfile,
};

use crate::error::{ffi_guard, into_owned_cstr, read_cstr, write_out_ptr};
pub use crate::error::{qcc_clear_last_error, qcc_last_error_message, qcc_string_free, QccStatus};
use crate::handles::{
    append_barrier, append_gate, append_measure, append_reset, build_compile_config,
    circuit_has_non_unitary, extract_compile_metrics, resolve_target_preset,
};
pub use crate::handles::{
    QccCircuit, QccCompileMetrics, QccCompileOptions, QccCompileResult, QccLayout, QccTarget,
};

/// Returns the QCC C ABI library version string as a heap-owned NUL-terminated string.
///
/// The caller must free the returned pointer with [`qcc_string_free`].
#[no_mangle]
pub extern "C" fn qcc_version() -> *mut c_char {
    into_owned_cstr(env!("CARGO_PKG_VERSION").to_string()).unwrap_or(std::ptr::null_mut())
}

/// Returns the default compilation options (`O2`, `kak_resynthesis=true`, `elide_swaps=true`).
#[no_mangle]
pub extern "C" fn qcc_compile_options_default() -> QccCompileOptions {
    QccCompileOptions::default()
}

// ---------------------------------------------------------------------------
// Circuit construction, OpenQASM 3 I/O, and metadata
// ---------------------------------------------------------------------------

/// Creates a new empty circuit with `num_qubits` quantum wires and `num_clbits` classical bits.
///
/// # Safety
/// `out` must be a valid non-null writable pointer to `*mut QccCircuit`.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_new(
    name: *const c_char,
    num_qubits: usize,
    num_clbits: usize,
    out: *mut *mut QccCircuit,
) -> QccStatus {
    ffi_guard(|| {
        if out.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null output pointer for qcc_circuit_new".to_string(),
            ));
        }
        let circuit_name = if name.is_null() {
            "capi_circuit"
        } else {
            unsafe { read_cstr(name, "name") }?
        };
        if num_qubits == 0 {
            return Err((
                QccStatus::QCC_ERR_INVALID_ARG,
                "num_qubits must be >= 1".to_string(),
            ));
        }
        let mut circuit = Circuit::new(circuit_name);
        circuit
            .add_quantum_register("q", num_qubits)
            .map_err(|e| (QccStatus::QCC_ERR_INVALID_ARG, format!("invalid qreg: {e}")))?;
        if num_clbits > 0 {
            circuit
                .add_classical_register("c", num_clbits)
                .map_err(|e| (QccStatus::QCC_ERR_INVALID_ARG, format!("invalid creg: {e}")))?;
        }
        let boxed = Box::into_raw(Box::new(QccCircuit { inner: circuit }));
        unsafe { write_out_ptr(out, boxed, "out") }
    })
}

/// Frees a [`QccCircuit`] handle. Safe to call with `NULL`.
///
/// # Safety
/// `circuit` must be `NULL` or an owned pointer returned by QCC not yet freed.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_free(circuit: *mut QccCircuit) {
    if !circuit.is_null() {
        drop(unsafe { Box::from_raw(circuit) });
    }
}

/// Parses an OpenQASM 3 string into a newly allocated [`QccCircuit`] handle.
///
/// # Safety
/// `qasm` must be a valid NUL-terminated UTF-8 C string; `out` must be a valid writable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_from_qasm(
    qasm: *const c_char,
    out: *mut *mut QccCircuit,
) -> QccStatus {
    ffi_guard(|| {
        if out.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null output pointer for qcc_circuit_from_qasm".to_string(),
            ));
        }
        let src = unsafe { read_cstr(qasm, "qasm") }?;
        let parsed = lower_qasm_str(src, None, None);
        let Some(circuit) = parsed.output else {
            let msg = parsed
                .diagnostics
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join("; ");
            return Err((
                QccStatus::QCC_ERR_PARSE,
                if msg.is_empty() {
                    "OpenQASM parse error".to_string()
                } else {
                    format!("OpenQASM parse error: {msg}")
                },
            ));
        };
        let boxed = Box::into_raw(Box::new(QccCircuit { inner: circuit }));
        unsafe { write_out_ptr(out, boxed, "out") }
    })
}

/// Emits a [`QccCircuit`] as a heap-owned textual MLIR string (free with [`qcc_string_free`]).
///
/// `dialect`: `0` = imperative resource-reference (`!qcc.qubit`), `1` = linear SSA value-semantic
/// (`!qcc.val_qubit`). Any other value fails closed with `QCC_ERR_INVALID_ARG`.
///
/// # Safety
/// `circuit` and `out_mlir` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_to_mlir(
    circuit: *const QccCircuit,
    dialect: u32,
    out_mlir: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() || out_mlir.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_circuit_to_mlir".to_string(),
            ));
        }
        let mlir_dialect = match dialect {
            0 => MlirDialect::ImperativeRef,
            1 => MlirDialect::SsaValue,
            other => {
                return Err((
                    QccStatus::QCC_ERR_INVALID_ARG,
                    format!("invalid MLIR dialect code {other}; expected 0 (ref) or 1 (value)"),
                ));
            }
        };
        let c = unsafe { &(*circuit).inner };
        let mlir = emit_mlir(c, &MlirEmitOptions::for_dialect(mlir_dialect))
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("MLIR emit error: {e}")))?;
        let raw = into_owned_cstr(mlir)?;
        unsafe { write_out_ptr(out_mlir, raw, "out_mlir") }
    })
}

/// Emits a [`QccCircuit`] as a heap-owned QIR 2.0 textual LLVM IR (`.ll`) string
/// (free with [`qcc_string_free`]).
///
/// `profile`: `0` = Base Profile (`base_profile`), `1` = Adaptive Profile (`adaptive_profile`).
/// Any other value fails closed with `QCC_ERR_INVALID_ARG`.
///
/// # Safety
/// `circuit` and `out_qir` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_to_qir(
    circuit: *const QccCircuit,
    profile: u32,
    out_qir: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() || out_qir.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_circuit_to_qir".to_string(),
            ));
        }
        let qir_profile = match profile {
            0 => QirProfile::Base,
            1 => QirProfile::Adaptive,
            other => {
                return Err((
                    QccStatus::QCC_ERR_INVALID_ARG,
                    format!("invalid QIR profile code {other}; expected 0 (base) or 1 (adaptive)"),
                ));
            }
        };
        let c = unsafe { &(*circuit).inner };
        let qir = emit_qir(c, &QirEmitOptions::for_profile(qir_profile))
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("QIR emit error: {e}")))?;
        let raw = into_owned_cstr(qir)?;
        unsafe { write_out_ptr(out_qir, raw, "out_qir") }
    })
}

/// Emits a [`QccCircuit`] as a heap-owned OpenQASM 3 string (free with [`qcc_string_free`]).
///
/// # Safety
/// `circuit` and `out_qasm` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_to_qasm(
    circuit: *const QccCircuit,
    out_qasm: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() || out_qasm.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_circuit_to_qasm".to_string(),
            ));
        }
        let c = unsafe { &(*circuit).inner };
        let qasm = emit_openqasm(c)
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("OpenQASM emit error: {e}")))?;
        let raw = into_owned_cstr(qasm)?;
        unsafe { write_out_ptr(out_qasm, raw, "out_qasm") }
    })
}

/// Appends a single-qubit or multi-qubit gate by mnemonic, qubit array, and optional parameter array.
///
/// # Safety
/// `circuit` and `name` must be valid non-null pointers; `qubits` must point to `num_qubits`
/// elements; `params` may be `NULL` only when `num_params == 0`.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_add_gate(
    circuit: *mut QccCircuit,
    name: *const c_char,
    qubits: *const usize,
    num_qubits: usize,
    params: *const f64,
    num_params: usize,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null circuit pointer".to_string(),
            ));
        }
        if num_qubits > 0 && qubits.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null qubits pointer with non-zero num_qubits".to_string(),
            ));
        }
        if num_params > 0 && params.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null params pointer with non-zero num_params".to_string(),
            ));
        }
        let gate_name = unsafe { read_cstr(name, "gate name") }?;
        let q_slice = if num_qubits == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(qubits, num_qubits) }
        };
        let p_slice = if num_params == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(params, num_params) }
        };
        let c = unsafe { &mut (*circuit).inner };
        append_gate(c, gate_name, q_slice, p_slice)
    })
}

/// Appends a measurement of `qubit` into classical bit `clbit`.
///
/// # Safety
/// `circuit` must be a valid non-null mutable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_add_measure(
    circuit: *mut QccCircuit,
    qubit: usize,
    clbit: usize,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null circuit pointer".to_string(),
            ));
        }
        let c = unsafe { &mut (*circuit).inner };
        append_measure(c, qubit, clbit)
    })
}

/// Appends an active reset to `|0>` on `qubit`.
///
/// # Safety
/// `circuit` must be a valid non-null mutable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_add_reset(
    circuit: *mut QccCircuit,
    qubit: usize,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null circuit pointer".to_string(),
            ));
        }
        let c = unsafe { &mut (*circuit).inner };
        append_reset(c, qubit)
    })
}

/// Appends a synchronization barrier across `qubits[0..num_qubits]`.
///
/// # Safety
/// `circuit` must be non-null; `qubits` must be non-null when `num_qubits > 0`.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_add_barrier(
    circuit: *mut QccCircuit,
    qubits: *const usize,
    num_qubits: usize,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null circuit pointer".to_string(),
            ));
        }
        if num_qubits > 0 && qubits.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null qubits pointer with non-zero num_qubits".to_string(),
            ));
        }
        let q_slice = if num_qubits == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(qubits, num_qubits) }
        };
        let c = unsafe { &mut (*circuit).inner };
        append_barrier(c, q_slice)
    })
}

/// Sets the circuit-level global phase in radians.
///
/// # Safety
/// `circuit` must be a valid non-null mutable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_set_global_phase(
    circuit: *mut QccCircuit,
    phase_rad: f64,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null circuit pointer".to_string(),
            ));
        }
        if !phase_rad.is_finite() {
            return Err((
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("non-finite global phase: {phase_rad}"),
            ));
        }
        let c = unsafe { &mut (*circuit).inner };
        c.set_global_phase(ParameterExpr::constant(phase_rad));
        Ok(())
    })
}

/// Returns the number of quantum wires in `circuit`, or `0` if `circuit` is `NULL`.
///
/// # Safety
/// `circuit` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_num_qubits(circuit: *const QccCircuit) -> usize {
    if circuit.is_null() {
        0
    } else {
        unsafe { (*circuit).inner.num_qubits() }
    }
}

/// Returns the number of classical bits in `circuit`, or `0` if `circuit` is `NULL`.
///
/// # Safety
/// `circuit` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_num_clbits(circuit: *const QccCircuit) -> usize {
    if circuit.is_null() {
        0
    } else {
        unsafe { (*circuit).inner.num_classical_bits() }
    }
}

/// Returns the unitary gate count of `circuit`, or `0` if `circuit` is `NULL`.
///
/// # Safety
/// `circuit` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_gate_count(circuit: *const QccCircuit) -> usize {
    if circuit.is_null() {
        0
    } else {
        CircuitMetrics::compute(unsafe { &(*circuit).inner }).gate_count
    }
}

/// Returns the critical-path DAG depth of `circuit`, or `0` if `circuit` is `NULL`.
///
/// # Safety
/// `circuit` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_depth(circuit: *const QccCircuit) -> usize {
    if circuit.is_null() {
        0
    } else {
        CircuitMetrics::compute(unsafe { &(*circuit).inner }).circuit_depth
    }
}

/// Returns the circuit-level global phase in radians, or `0.0` if `NULL` or symbolic.
///
/// # Safety
/// `circuit` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_circuit_global_phase(circuit: *const QccCircuit) -> f64 {
    if circuit.is_null() {
        0.0
    } else {
        unsafe { (*circuit).inner.global_phase() }
            .as_constant()
            .unwrap_or(0.0)
    }
}

// ---------------------------------------------------------------------------
// Target presets, JSON I/O, and metadata
// ---------------------------------------------------------------------------

/// Creates a [`QccTarget`] from a canonical preset string (e.g. `"linear:4"`, `"heavy_hex_27"`).
///
/// # Safety
/// `preset` must be a valid NUL-terminated UTF-8 string; `out` must be a valid writable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_preset(
    preset: *const c_char,
    out: *mut *mut QccTarget,
) -> QccStatus {
    ffi_guard(|| {
        if out.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null output pointer for qcc_target_preset".to_string(),
            ));
        }
        let spec = unsafe { read_cstr(preset, "preset") }?;
        let target = resolve_target_preset(spec)?;
        let boxed = Box::into_raw(Box::new(QccTarget { inner: target }));
        unsafe { write_out_ptr(out, boxed, "out") }
    })
}

/// Deserializes and validates a [`QccTarget`] from a JSON string.
///
/// # Safety
/// `json` must be a valid NUL-terminated UTF-8 string; `out` must be a valid writable pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_from_json(
    json: *const c_char,
    out: *mut *mut QccTarget,
) -> QccStatus {
    ffi_guard(|| {
        if out.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null output pointer for qcc_target_from_json".to_string(),
            ));
        }
        let text = unsafe { read_cstr(json, "json") }?;
        let target = Target::from_json(text).map_err(|e| {
            (
                QccStatus::QCC_ERR_TARGET,
                format!("invalid target JSON: {e}"),
            )
        })?;
        let boxed = Box::into_raw(Box::new(QccTarget { inner: target }));
        unsafe { write_out_ptr(out, boxed, "out") }
    })
}

/// Serializes a [`QccTarget`] to a heap-owned JSON string (free with [`qcc_string_free`]).
///
/// # Safety
/// `target` and `out_json` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_to_json(
    target: *const QccTarget,
    out_json: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if target.is_null() || out_json.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_target_to_json".to_string(),
            ));
        }
        let json = unsafe { (*target).inner.to_json() }
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("target JSON error: {e}")))?;
        let raw = into_owned_cstr(json)?;
        unsafe { write_out_ptr(out_json, raw, "out_json") }
    })
}

/// Frees a [`QccTarget`] handle. Safe to call with `NULL`.
///
/// # Safety
/// `target` must be `NULL` or an owned pointer returned by QCC not yet freed.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_free(target: *mut QccTarget) {
    if !target.is_null() {
        drop(unsafe { Box::from_raw(target) });
    }
}

/// Returns the number of physical qubits on `target`, or `0` if `NULL`.
///
/// # Safety
/// `target` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_num_qubits(target: *const QccTarget) -> usize {
    if target.is_null() {
        0
    } else {
        unsafe { (*target).inner.num_qubits() }
    }
}

/// Returns a heap-owned copy of `target`'s name (free with [`qcc_string_free`]).
///
/// # Safety
/// `target` and `out_name` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_name(
    target: *const QccTarget,
    out_name: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if target.is_null() || out_name.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_target_name".to_string(),
            ));
        }
        let name = unsafe { (*target).inner.name() }.to_string();
        let raw = into_owned_cstr(name)?;
        unsafe { write_out_ptr(out_name, raw, "out_name") }
    })
}

/// Returns `true` if `target` carries a modular multi-core topology descriptor.
///
/// # Safety
/// `target` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_is_modular(target: *const QccTarget) -> bool {
    !target.is_null() && unsafe { (*target).inner.is_modular() }
}

/// Returns `true` if `target` carries a zoned neutral-atom architecture descriptor.
///
/// # Safety
/// `target` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_target_is_zoned(target: *const QccTarget) -> bool {
    !target.is_null() && unsafe { (*target).inner.is_zoned() }
}

// ---------------------------------------------------------------------------
// Layout handle accessors
// ---------------------------------------------------------------------------

/// Frees a [`QccLayout`] handle. Safe to call with `NULL`.
///
/// # Safety
/// `layout` must be `NULL` or an owned pointer returned by QCC not yet freed.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_free(layout: *mut QccLayout) {
    if !layout.is_null() {
        drop(unsafe { Box::from_raw(layout) });
    }
}

/// Returns the number of logical qubits in `layout`, or `0` if `NULL`.
///
/// # Safety
/// `layout` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_num_logical(layout: *const QccLayout) -> usize {
    if layout.is_null() {
        0
    } else {
        unsafe { (*layout).inner.num_logical() }
    }
}

/// Returns the number of physical qubits in `layout`, or `0` if `NULL`.
///
/// # Safety
/// `layout` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_num_physical(layout: *const QccLayout) -> usize {
    if layout.is_null() {
        0
    } else {
        unsafe { (*layout).inner.num_physical() }
    }
}

/// Looks up the physical qubit mapped to `logical_qubit`. Writes `usize::MAX` if unassigned.
///
/// # Safety
/// `layout` and `out_physical` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_get_physical(
    layout: *const QccLayout,
    logical_qubit: usize,
    out_physical: *mut usize,
) -> QccStatus {
    ffi_guard(|| {
        if layout.is_null() || out_physical.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_layout_get_physical".to_string(),
            ));
        }
        let map = unsafe { &(*layout).inner };
        let phys = map
            .get_physical(QubitId(logical_qubit))
            .map(|p| p.0 as usize)
            .unwrap_or(usize::MAX);
        unsafe { *out_physical = phys };
        Ok(())
    })
}

/// Looks up the logical qubit occupying `physical_qubit`. Writes `usize::MAX` if idle/ancilla.
///
/// # Safety
/// `layout` and `out_logical` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_get_logical(
    layout: *const QccLayout,
    physical_qubit: usize,
    out_logical: *mut usize,
) -> QccStatus {
    ffi_guard(|| {
        if layout.is_null() || out_logical.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_layout_get_logical".to_string(),
            ));
        }
        let Ok(phys_u32) = u32::try_from(physical_qubit) else {
            return Err((
                QccStatus::QCC_ERR_INVALID_ARG,
                format!("physical_qubit {physical_qubit} exceeds u32 range"),
            ));
        };
        let map = unsafe { &(*layout).inner };
        let logical = map
            .get_logical(PhysicalQubitId::new(phys_u32))
            .map(|q| q.0)
            .unwrap_or(usize::MAX);
        unsafe { *out_logical = logical };
        Ok(())
    })
}

/// Serializes `layout` to a heap-owned JSON string (free with [`qcc_string_free`]).
///
/// # Safety
/// `layout` and `out_json` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_layout_to_json(
    layout: *const QccLayout,
    out_json: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if layout.is_null() || out_json.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_layout_to_json".to_string(),
            ));
        }
        let json = unsafe { (*layout).inner.to_json() }
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("layout JSON error: {e}")))?;
        let raw = into_owned_cstr(json)?;
        unsafe { write_out_ptr(out_json, raw, "out_json") }
    })
}

// ---------------------------------------------------------------------------
// Compilation pipeline & result accessors
// ---------------------------------------------------------------------------

/// Compiles `circuit` onto `target` using `options` (or defaults if `options` is `NULL`).
///
/// Input `circuit` and `target` are never mutated or freed.
///
/// # Safety
/// `circuit`, `target`, and `out_result` must be valid non-null pointers; `options` may be `NULL`.
#[no_mangle]
pub unsafe extern "C" fn qcc_compile(
    circuit: *const QccCircuit,
    target: *const QccTarget,
    options: *const QccCompileOptions,
    out_result: *mut *mut QccCompileResult,
) -> QccStatus {
    ffi_guard(|| {
        if circuit.is_null() || target.is_null() || out_result.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_compile".to_string(),
            ));
        }
        let c = unsafe { &(*circuit).inner };
        let t = unsafe { &(*target).inner };
        let opts = if options.is_null() {
            QccCompileOptions::default()
        } else {
            unsafe { *options }
        };
        let cfg = build_compile_config(&opts, circuit_has_non_unitary(c))?;
        let pipeline = CompilerPipeline::new(cfg);
        let t0 = Instant::now();
        let compiled = pipeline.compile(c, t).map_err(|e| {
            (
                QccStatus::QCC_ERR_COMPILE,
                format!("compilation failed: {e}"),
            )
        })?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let boxed = Box::into_raw(Box::new(QccCompileResult {
            inner: compiled,
            compile_time_ms: elapsed_ms,
        }));
        unsafe { write_out_ptr(out_result, boxed, "out_result") }
    })
}

/// Frees a [`QccCompileResult`] handle. Safe to call with `NULL`.
///
/// # Safety
/// `result` must be `NULL` or an owned pointer returned by QCC not yet freed.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_free(result: *mut QccCompileResult) {
    if !result.is_null() {
        drop(unsafe { Box::from_raw(result) });
    }
}

/// Returns an independent owned [`QccCircuit`] clone of the compiled physical circuit.
///
/// # Safety
/// `result` and `out_circuit` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_physical_circuit(
    result: *const QccCompileResult,
    out_circuit: *mut *mut QccCircuit,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_circuit.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_physical_circuit".to_string(),
            ));
        }
        let cloned = unsafe { (*result).inner.physical_circuit.clone() };
        let boxed = Box::into_raw(Box::new(QccCircuit { inner: cloned }));
        unsafe { write_out_ptr(out_circuit, boxed, "out_circuit") }
    })
}

/// Returns an independent owned [`QccLayout`] handle representing `initial_layout`.
///
/// # Safety
/// `result` and `out_layout` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_initial_layout(
    result: *const QccCompileResult,
    out_layout: *mut *mut QccLayout,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_layout.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_initial_layout".to_string(),
            ));
        }
        let cloned = unsafe { (*result).inner.layout.initial().clone() };
        let boxed = Box::into_raw(Box::new(QccLayout { inner: cloned }));
        unsafe { write_out_ptr(out_layout, boxed, "out_layout") }
    })
}

/// Returns an independent owned [`QccLayout`] handle representing `final_layout`.
///
/// # Safety
/// `result` and `out_layout` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_final_layout(
    result: *const QccCompileResult,
    out_layout: *mut *mut QccLayout,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_layout.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_final_layout".to_string(),
            ));
        }
        let cloned = unsafe { (*result).inner.layout.final_layout().clone() };
        let boxed = Box::into_raw(Box::new(QccLayout { inner: cloned }));
        unsafe { write_out_ptr(out_layout, boxed, "out_layout") }
    })
}

/// Emits the compiled physical circuit as a heap-owned OpenQASM 3 string.
///
/// # Safety
/// `result` and `out_qasm` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_qasm(
    result: *const QccCompileResult,
    out_qasm: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_qasm.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_qasm".to_string(),
            ));
        }
        let qasm = emit_openqasm(unsafe { &(*result).inner.physical_circuit })
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("OpenQASM emit error: {e}")))?;
        let raw = into_owned_cstr(qasm)?;
        unsafe { write_out_ptr(out_qasm, raw, "out_qasm") }
    })
}

/// Serializes the full `CompilationReport` as a heap-owned JSON string.
///
/// # Safety
/// `result` and `out_json` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_report_json(
    result: *const QccCompileResult,
    out_json: *mut *mut c_char,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_json.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_report_json".to_string(),
            ));
        }
        let json = unsafe { (*result).inner.report.to_json() }
            .map_err(|e| (QccStatus::QCC_ERR_EMIT, format!("report JSON error: {e}")))?;
        let raw = into_owned_cstr(json)?;
        unsafe { write_out_ptr(out_json, raw, "out_json") }
    })
}

/// Fills `out_metrics` with summary metrics extracted directly from `result`.
///
/// # Safety
/// `result` and `out_metrics` must be valid non-null pointers.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_metrics(
    result: *const QccCompileResult,
    out_metrics: *mut QccCompileMetrics,
) -> QccStatus {
    ffi_guard(|| {
        if result.is_null() || out_metrics.is_null() {
            return Err((
                QccStatus::QCC_ERR_NULL_POINTER,
                "null pointer passed to qcc_result_metrics".to_string(),
            ));
        }
        let res = unsafe { &*result };
        let metrics = extract_compile_metrics(&res.inner, res.compile_time_ms);
        unsafe { *out_metrics = metrics };
        Ok(())
    })
}

/// Returns `true` if `result` passed target legality validation.
///
/// # Safety
/// `result` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_is_legal(result: *const QccCompileResult) -> bool {
    !result.is_null() && unsafe { (*result).inner.report.legality.is_legal }
}

/// Returns `true` if Stage 7 statevector equivalence ran and passed.
///
/// # Safety
/// `result` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_is_verified(result: *const QccCompileResult) -> bool {
    !result.is_null() && unsafe { (*result).inner.report.metrics.is_verified }
}

/// Returns the in-Rust compilation elapsed time in milliseconds, or `0.0` if `NULL`.
///
/// # Safety
/// `result` must be `NULL` or a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn qcc_result_compile_time_ms(result: *const QccCompileResult) -> f64 {
    if result.is_null() {
        0.0
    } else {
        unsafe { (*result).compile_time_ms }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::ffi::{CStr, CString};

    unsafe fn take_owned_string(ptr: *mut c_char) -> String {
        assert!(!ptr.is_null());
        let s = CStr::from_ptr(ptr).to_str().unwrap().to_string();
        qcc_string_free(ptr);
        s
    }

    #[test]
    fn ffi_guard_catches_panic_without_unwinding() {
        let status = ffi_guard(|| -> Result<(), (QccStatus, String)> {
            panic!("synthetic panic for firewall test");
        });
        assert_eq!(status, QccStatus::QCC_ERR_PANIC);
        let msg = unsafe { take_owned_string(qcc_last_error_message()) };
        assert!(msg.contains("synthetic panic for firewall test"));
        qcc_clear_last_error();
        assert!(qcc_last_error_message().is_null());
    }

    #[test]
    fn null_safety_and_free_null_are_clean() {
        unsafe {
            qcc_string_free(std::ptr::null_mut());
            qcc_circuit_free(std::ptr::null_mut());
            qcc_target_free(std::ptr::null_mut());
            qcc_layout_free(std::ptr::null_mut());
            qcc_result_free(std::ptr::null_mut());

            assert_eq!(qcc_circuit_num_qubits(std::ptr::null()), 0);
            assert_eq!(qcc_circuit_num_clbits(std::ptr::null()), 0);
            assert_eq!(qcc_circuit_gate_count(std::ptr::null()), 0);
            assert_eq!(qcc_circuit_depth(std::ptr::null()), 0);
            assert_eq!(qcc_circuit_global_phase(std::ptr::null()), 0.0);
            assert_eq!(qcc_target_num_qubits(std::ptr::null()), 0);
            assert!(!qcc_target_is_modular(std::ptr::null()));
            assert!(!qcc_target_is_zoned(std::ptr::null()));
            assert_eq!(qcc_layout_num_logical(std::ptr::null()), 0);
            assert_eq!(qcc_layout_num_physical(std::ptr::null()), 0);
            assert!(!qcc_result_is_legal(std::ptr::null()));
            assert!(!qcc_result_is_verified(std::ptr::null()));
            assert_eq!(qcc_result_compile_time_ms(std::ptr::null()), 0.0);

            let mut out_c: *mut QccCircuit = std::ptr::null_mut();
            assert_eq!(
                qcc_circuit_from_qasm(std::ptr::null(), &mut out_c),
                QccStatus::QCC_ERR_NULL_POINTER
            );
            assert_eq!(
                qcc_circuit_new(std::ptr::null(), 2, 0, std::ptr::null_mut()),
                QccStatus::QCC_ERR_NULL_POINTER
            );

            let mut out_t: *mut QccTarget = std::ptr::null_mut();
            assert_eq!(
                qcc_target_preset(std::ptr::null(), &mut out_t),
                QccStatus::QCC_ERR_NULL_POINTER
            );
            let mut out_r: *mut QccCompileResult = std::ptr::null_mut();
            assert_eq!(
                qcc_compile(
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    &mut out_r
                ),
                QccStatus::QCC_ERR_NULL_POINTER
            );
        }
    }

    #[test]
    fn negative_validation_fails_closed() {
        unsafe {
            let mut c: *mut QccCircuit = std::ptr::null_mut();
            let name = CString::new("neg").unwrap();
            assert_eq!(
                qcc_circuit_new(name.as_ptr(), 0, 0, &mut c),
                QccStatus::QCC_ERR_INVALID_ARG
            );
            assert_eq!(
                qcc_circuit_new(name.as_ptr(), 2, 0, &mut c),
                QccStatus::QCC_OK
            );

            // Out-of-bounds qubit
            let h = CString::new("h").unwrap();
            let bad_q = [5usize];
            assert_eq!(
                qcc_circuit_add_gate(c, h.as_ptr(), bad_q.as_ptr(), 1, std::ptr::null(), 0),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            // Non-finite parameter
            let rz = CString::new("rz").unwrap();
            let q0 = [0usize];
            let nan = [f64::NAN];
            assert_eq!(
                qcc_circuit_add_gate(c, rz.as_ptr(), q0.as_ptr(), 1, nan.as_ptr(), 1),
                QccStatus::QCC_ERR_INVALID_ARG
            );
            assert_eq!(
                qcc_circuit_set_global_phase(c, f64::INFINITY),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            // Invalid UTF-8
            let bad_utf8 = [0xffu8 as c_char, 0];
            let mut t: *mut QccTarget = std::ptr::null_mut();
            assert_eq!(
                qcc_target_preset(bad_utf8.as_ptr(), &mut t),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            // Unknown preset
            let bad_preset = CString::new("quantum_unicorn_99").unwrap();
            assert_eq!(
                qcc_target_preset(bad_preset.as_ptr(), &mut t),
                QccStatus::QCC_ERR_TARGET
            );

            // Invalid opt_level and routing_candidates
            let lin = CString::new("linear:2").unwrap();
            assert_eq!(qcc_target_preset(lin.as_ptr(), &mut t), QccStatus::QCC_OK);
            let mut opts = qcc_compile_options_default();
            opts.opt_level = 9;
            let mut res: *mut QccCompileResult = std::ptr::null_mut();
            assert_eq!(
                qcc_compile(c, t, &opts, &mut res),
                QccStatus::QCC_ERR_INVALID_ARG
            );
            opts.opt_level = 2;
            opts.routing_candidates = 0;
            assert_eq!(
                qcc_compile(c, t, &opts, &mut res),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            // Invalid QASM
            let bad_qasm = CString::new("OPENQASM 3.0; nonsense ???;").unwrap();
            let mut parsed: *mut QccCircuit = std::ptr::null_mut();
            assert_eq!(
                qcc_circuit_from_qasm(bad_qasm.as_ptr(), &mut parsed),
                QccStatus::QCC_ERR_PARSE
            );

            qcc_target_free(t);
            qcc_circuit_free(c);
        }
    }

    #[test]
    fn bell_qft_and_heavy_hex_27_compile_deterministically() {
        unsafe {
            let ver = take_owned_string(qcc_version());
            assert_eq!(ver, env!("CARGO_PKG_VERSION"));

            let qasm = CString::new(
                "OPENQASM 3.0;\ninclude \"stdgates.inc\";\ngphase(0.25);\nqubit[2] q;\nh q[0];\ncx q[0], q[1];\n",
            )
            .unwrap();
            let mut c: *mut QccCircuit = std::ptr::null_mut();
            assert_eq!(
                qcc_circuit_from_qasm(qasm.as_ptr(), &mut c),
                QccStatus::QCC_OK
            );
            assert_eq!(qcc_circuit_num_qubits(c), 2);
            assert_eq!(qcc_circuit_gate_count(c), 2);
            assert!((qcc_circuit_global_phase(c) - 0.25).abs() < 1e-12);

            let mut rt_qasm: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_circuit_to_qasm(c, &mut rt_qasm), QccStatus::QCC_OK);
            let rt_str = take_owned_string(rt_qasm);
            assert!(rt_str.contains("gphase"));

            // Verify both MLIR dialects + invalid dialect fail-closed
            let mut mlir_ref: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_circuit_to_mlir(c, 0, &mut mlir_ref), QccStatus::QCC_OK);
            assert!(take_owned_string(mlir_ref).contains("!qcc.qubit"));
            let mut mlir_val: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_circuit_to_mlir(c, 1, &mut mlir_val), QccStatus::QCC_OK);
            assert!(take_owned_string(mlir_val).contains("!qcc.val_qubit"));
            assert_eq!(
                qcc_circuit_to_mlir(c, 99, &mut mlir_val),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            // Verify both QIR 2.0 profiles + invalid profile fail-closed
            let mut qir_base: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_circuit_to_qir(c, 0, &mut qir_base), QccStatus::QCC_OK);
            let qir_base_s = take_owned_string(qir_base);
            assert!(qir_base_s.contains("base_profile"));
            let mut qir_adapt: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_circuit_to_qir(c, 1, &mut qir_adapt), QccStatus::QCC_OK);
            assert!(take_owned_string(qir_adapt).contains("adaptive_profile"));
            assert_eq!(
                qcc_circuit_to_qir(c, 99, &mut qir_adapt),
                QccStatus::QCC_ERR_INVALID_ARG
            );

            let preset = CString::new("heavy_hex_27").unwrap();
            let mut t: *mut QccTarget = std::ptr::null_mut();
            assert_eq!(
                qcc_target_preset(preset.as_ptr(), &mut t),
                QccStatus::QCC_OK
            );
            assert_eq!(qcc_target_num_qubits(t), 27);

            // Round-trip target JSON
            let mut t_json: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_target_to_json(t, &mut t_json), QccStatus::QCC_OK);
            let mut t2: *mut QccTarget = std::ptr::null_mut();
            assert_eq!(qcc_target_from_json(t_json, &mut t2), QccStatus::QCC_OK);
            qcc_string_free(t_json);
            assert_eq!(qcc_target_num_qubits(t2), 27);

            let mut opts = qcc_compile_options_default();
            opts.threads = 1;
            let mut r1: *mut QccCompileResult = std::ptr::null_mut();
            let mut r2: *mut QccCompileResult = std::ptr::null_mut();
            assert_eq!(qcc_compile(c, t, &opts, &mut r1), QccStatus::QCC_OK);
            assert_eq!(qcc_compile(c, t, &opts, &mut r2), QccStatus::QCC_OK);
            assert!(qcc_result_is_legal(r1));
            assert!(qcc_result_is_legal(r2));

            let mut m1 = std::mem::zeroed::<QccCompileMetrics>();
            assert_eq!(qcc_result_metrics(r1, &mut m1), QccStatus::QCC_OK);
            assert_eq!(m1.cx_count, 1);
            assert!(m1.is_legal);

            let mut q1: *mut c_char = std::ptr::null_mut();
            let mut q2: *mut c_char = std::ptr::null_mut();
            assert_eq!(qcc_result_qasm(r1, &mut q1), QccStatus::QCC_OK);
            assert_eq!(qcc_result_qasm(r2, &mut q2), QccStatus::QCC_OK);
            assert_eq!(take_owned_string(q1), take_owned_string(q2));

            let mut init_l: *mut QccLayout = std::ptr::null_mut();
            let mut final_l: *mut QccLayout = std::ptr::null_mut();
            assert_eq!(
                qcc_result_initial_layout(r1, &mut init_l),
                QccStatus::QCC_OK
            );
            assert_eq!(qcc_result_final_layout(r1, &mut final_l), QccStatus::QCC_OK);
            assert_eq!(qcc_layout_num_logical(init_l), 2);
            assert_eq!(qcc_layout_num_physical(init_l), 27);
            let mut p0: usize = 0;
            assert_eq!(
                qcc_layout_get_physical(final_l, 0, &mut p0),
                QccStatus::QCC_OK
            );
            assert!(p0 < 27);
            let mut l0: usize = 0;
            assert_eq!(
                qcc_layout_get_logical(final_l, p0, &mut l0),
                QccStatus::QCC_OK
            );
            assert_eq!(l0, 0);

            qcc_layout_free(init_l);
            qcc_layout_free(final_l);
            qcc_result_free(r1);
            qcc_result_free(r2);
            qcc_target_free(t2);
            qcc_target_free(t);
            qcc_circuit_free(c);
        }
    }

    #[test]
    fn header_exports_match_rust_abi_symbols_one_to_one() {
        let mut rust_syms = BTreeSet::new();
        for src in [include_str!("error.rs"), include_str!("lib.rs")] {
            for line in src.lines() {
                if let Some(rest) = line.trim().strip_prefix("pub extern \"C\" fn ") {
                    if let Some(name) = rest.split('(').next() {
                        rust_syms.insert(name.trim().to_string());
                    }
                } else if let Some(rest) = line.trim().strip_prefix("pub unsafe extern \"C\" fn ") {
                    if let Some(name) = rest.split('(').next() {
                        rust_syms.insert(name.trim().to_string());
                    }
                }
            }
        }

        let header = include_str!("../include/qcc.h");
        let mut header_syms = BTreeSet::new();
        for stmt in header.split(';') {
            let flat = stmt
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.starts_with('#') && !l.starts_with("/*") && !l.starts_with('*'))
                .collect::<Vec<_>>()
                .join(" ");
            if flat.contains("typedef ") || !flat.contains('(') {
                continue;
            }
            if let Some(before_paren) = flat.split('(').next() {
                if let Some(ident) = before_paren
                    .split(|c: char| c.is_whitespace() || c == '*')
                    .rev()
                    .find(|s| !s.is_empty())
                {
                    if ident.starts_with("qcc_") {
                        header_syms.insert(ident.to_string());
                    }
                }
            }
        }

        assert!(!rust_syms.is_empty());
        assert_eq!(
            rust_syms, header_syms,
            "mismatch between exported Rust extern \"C\" functions and include/qcc.h"
        );
    }
}
