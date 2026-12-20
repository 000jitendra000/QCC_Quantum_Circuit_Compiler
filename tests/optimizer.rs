//! Integration test runner for the QCC compiler optimizer subsystem.

#[path = "optimizer/batched_rewrites.rs"]
mod batched_rewrites;
#[path = "optimizer/box_boundary.rs"]
mod box_boundary;
#[path = "optimizer/cancellation.rs"]
mod cancellation;
#[path = "optimizer/commutation.rs"]
mod commutation;
#[path = "optimizer/commutation_reorder.rs"]
mod commutation_reorder;
#[path = "optimizer/commutative_cancellation.rs"]
mod commutative_cancellation;
#[path = "optimizer/commutative_cancellation_spec.rs"]
mod commutative_cancellation_spec;
#[path = "optimizer/fusion.rs"]
mod fusion;
#[path = "optimizer/identity.rs"]
mod identity;
#[path = "optimizer/kak_resynthesis.rs"]
mod kak_resynthesis;
#[path = "optimizer/logical_swap_elision.rs"]
mod logical_swap_elision;
#[path = "optimizer/mcmr_reuse.rs"]
mod mcmr_reuse;
#[path = "optimizer/pauli_network.rs"]
mod pauli_network;
#[path = "optimizer/phase_poly_extract.rs"]
mod phase_poly_extract;
#[path = "optimizer/phase_polynomial.rs"]
mod phase_polynomial;
#[path = "optimizer/pipeline.rs"]
mod pipeline;
#[path = "optimizer/rotation_merge.rs"]
mod rotation_merge;
#[path = "optimizer/zx_simplify.rs"]
mod zx_simplify;
