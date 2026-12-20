//! Canonical QIR 2.0 opaque-pointer (`ptr`) intrinsic registry (`ADR-0014`).

/// Semantic category of a QIR intrinsic call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QirIntrinsicKind {
    /// Reversible unitary quantum instruction (`__quantum__qis__*`).
    ReversibleQis,
    /// Irreversible measurement (`__quantum__qis__mz__body`).
    Measurement,
    /// Active qubit reset (`__quantum__qis__reset__body`, Adaptive only).
    Reset,
    /// Runtime helper (`__quantum__rt__*`).
    Runtime,
}

/// Exact LLVM IR declaration signature for a QIR 2.0 intrinsic (opaque `ptr` only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntrinsicSig {
    /// Intrinsic symbol name without leading `@`.
    pub name: &'static str,
    /// LLVM return type (`"void"` or `"i1"`).
    pub ret_ty: &'static str,
    /// Ordered parameter types (opaque `"ptr"`, `"double"`, or `"i64"`).
    pub param_tys: &'static [&'static str],
    /// Semantic classification.
    pub kind: QirIntrinsicKind,
}

impl IntrinsicSig {
    /// Formats the exact LLVM IR `declare` line for this intrinsic.
    pub fn format_declare(&self) -> String {
        format!(
            "declare {} @{}({})",
            self.ret_ty,
            self.name,
            self.param_tys.join(", ")
        )
    }
}

/// Returns the QIR 2.0 intrinsic signature for a QCC unitary gate mnemonic and arity, if direct.
pub fn lookup_gate_intrinsic(gate_name: &str, arity: usize) -> Option<IntrinsicSig> {
    match (gate_name, arity) {
        ("h", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__h__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("x", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__x__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("y", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__y__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("z", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__z__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("s", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__s__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("sdg", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__s__adj",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("t", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__t__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("tdg", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__t__adj",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("sx", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__sx__body",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("sxdg", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__sx__adj",
            ret_ty: "void",
            param_tys: &["ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("rx", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__rx__body",
            ret_ty: "void",
            param_tys: &["double", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("ry", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__ry__body",
            ret_ty: "void",
            param_tys: &["double", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("rz", 1) => Some(IntrinsicSig {
            name: "__quantum__qis__rz__body",
            ret_ty: "void",
            param_tys: &["double", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("cx" | "cnot", 2) => Some(IntrinsicSig {
            name: "__quantum__qis__cnot__body",
            ret_ty: "void",
            param_tys: &["ptr", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("cz", 2) => Some(IntrinsicSig {
            name: "__quantum__qis__cz__body",
            ret_ty: "void",
            param_tys: &["ptr", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("swap", 2) => Some(IntrinsicSig {
            name: "__quantum__qis__swap__body",
            ret_ty: "void",
            param_tys: &["ptr", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("rzz", 2) => Some(IntrinsicSig {
            name: "__quantum__qis__rzz__body",
            ret_ty: "void",
            param_tys: &["double", "ptr", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        ("ccx" | "toffoli", 3) => Some(IntrinsicSig {
            name: "__quantum__qis__ccx__body",
            ret_ty: "void",
            param_tys: &["ptr", "ptr", "ptr"],
            kind: QirIntrinsicKind::ReversibleQis,
        }),
        _ => None,
    }
}

/// Intrinsic for irreversible measurement `mz(qubit, result)`.
pub const INTRINSIC_MZ: IntrinsicSig = IntrinsicSig {
    name: "__quantum__qis__mz__body",
    ret_ty: "void",
    param_tys: &["ptr", "ptr"],
    kind: QirIntrinsicKind::Measurement,
};

/// Intrinsic for active reset `reset(qubit)` (Adaptive Profile only).
pub const INTRINSIC_RESET: IntrinsicSig = IntrinsicSig {
    name: "__quantum__qis__reset__body",
    ret_ty: "void",
    param_tys: &["ptr"],
    kind: QirIntrinsicKind::Reset,
};

/// Runtime initializer `__quantum__rt__initialize(ptr)`.
pub const INTRINSIC_INIT: IntrinsicSig = IntrinsicSig {
    name: "__quantum__rt__initialize",
    ret_ty: "void",
    param_tys: &["ptr"],
    kind: QirIntrinsicKind::Runtime,
};

/// Runtime classical result readout `__quantum__rt__read_result(ptr) -> i1` (Adaptive only).
pub const INTRINSIC_READ_RESULT: IntrinsicSig = IntrinsicSig {
    name: "__quantum__rt__read_result",
    ret_ty: "i1",
    param_tys: &["ptr"],
    kind: QirIntrinsicKind::Runtime,
};

/// Runtime result output recorder `__quantum__rt__result_record_output(ptr, ptr)`.
pub const INTRINSIC_RECORD_RESULT: IntrinsicSig = IntrinsicSig {
    name: "__quantum__rt__result_record_output",
    ret_ty: "void",
    param_tys: &["ptr", "ptr"],
    kind: QirIntrinsicKind::Runtime,
};

/// Runtime tuple output recorder `__quantum__rt__tuple_record_output(i64, ptr)`.
pub const INTRINSIC_RECORD_TUPLE: IntrinsicSig = IntrinsicSig {
    name: "__quantum__rt__tuple_record_output",
    ret_ty: "void",
    param_tys: &["i64", "ptr"],
    kind: QirIntrinsicKind::Runtime,
};
