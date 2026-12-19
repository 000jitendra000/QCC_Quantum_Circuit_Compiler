//! Integration tests for synthesis templates and decomposition registry.

#[path = "synthesis/templates/swap.rs"]
mod swap;

#[path = "synthesis/templates/cx_cz.rs"]
mod cx_cz;

#[path = "synthesis/templates/toffoli.rs"]
mod toffoli;

#[path = "synthesis/templates/registry.rs"]
mod registry;

#[path = "synthesis/single_qubit.rs"]
mod single_qubit;

#[path = "synthesis/kak.rs"]
mod kak;

#[path = "synthesis/kak_cz.rs"]
mod kak_cz;

#[path = "synthesis/kak_rzz.rs"]
mod kak_rzz;

#[path = "synthesis/single_qubit_rx.rs"]
mod single_qubit_rx;
