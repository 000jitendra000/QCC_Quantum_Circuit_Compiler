//! Quantum circuit synthesis, decomposition templates, and basis translation engines.
//!
//! Provides mathematically verified decomposition templates (SWAP, CX/CZ, Toffoli)
//! and synthesis primitives for quantum circuit compilation.

pub mod fractional;
pub mod kak;
pub mod single_qubit;
pub mod templates;

pub use fractional::{
    expand_rzz_to_legal_ops, fold_rzz_angle, FoldedRzz, FoldedRzzEntangler,
    DEFAULT_RZZ_ZERO_TOLERANCE,
};

pub use kak::{
    canonical_interaction_matrix, extract_common_global_phase, reconstruct_operations_matrix,
    KakCxDirection, KakDecomposition, KakError, KakSynthesisResult, KakSynthesizer,
    TwoQubitNativeBasis, WeylCoordinates, DEFAULT_KAK_UNITARY_TOLERANCE,
    DEFAULT_KAK_VERIFICATION_TOLERANCE, DEFAULT_KAK_WEYL_TOLERANCE,
};
pub use single_qubit::{
    normalize_angle_with_spinor_shift, SingleQubitSynthesis, SingleQubitSynthesizer,
    SynthesisError, SynthesizedOneQubitSequence,
};
pub use templates::{
    CxToCzTemplate, CzToCxTemplate, DecompositionTemplate, Matrix8x8, Precondition,
    SwapToCxTemplate, TemplateError, TemplateId, TemplateRegistry, ToffoliToCxTemplate,
};
