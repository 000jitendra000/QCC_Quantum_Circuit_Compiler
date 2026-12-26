//! Top-level integration test entry point for QCC Routing module.

#[path = "routing/layout.rs"]
mod layout;

#[path = "routing/placement.rs"]
mod placement;

#[path = "routing/greedy.rs"]
mod greedy;

#[path = "routing/swap_rewrite.rs"]
mod swap_rewrite;

#[path = "routing/metrics.rs"]
mod metrics;

#[path = "routing/sabre_frontier.rs"]
mod sabre_frontier;

#[path = "routing/sabre_heuristic.rs"]
mod sabre_heuristic;

#[path = "routing/sabre_bidirectional.rs"]
mod sabre_bidirectional;

#[path = "routing/property.rs"]
mod property;

#[path = "routing/differential.rs"]
mod differential;

#[path = "routing/search_config.rs"]
mod search_config;

#[path = "routing/multi_seed.rs"]
mod multi_seed;

#[path = "routing/candidate_selection.rs"]
mod candidate_selection;

#[path = "routing/wp2b_diversification.rs"]
mod wp2b_diversification;

#[path = "routing/fast_sabre.rs"]
mod fast_sabre;

#[path = "routing/fidelity_distance.rs"]
mod fidelity_distance;

#[path = "routing/fidelity_routing.rs"]
mod fidelity_routing;

#[path = "routing/parallel_determinism.rs"]
mod parallel_determinism;

#[path = "routing/vf2_layout.rs"]
mod vf2_layout;

#[path = "routing/dynamic_routing.rs"]
mod dynamic_routing;

#[path = "routing/commutation_sabre.rs"]
mod commutation_sabre;

#[path = "routing/regressions/mod.rs"]
mod regressions;
