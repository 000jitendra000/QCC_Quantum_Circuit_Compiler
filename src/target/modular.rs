//! Modular multi-core quantum hardware topology model (`ADR-0013`).
//!
//! Provides provider-neutral descriptions of multi-core quantum processors composed
//! of disjoint physical cores, explicit `Compute` vs. `Communication` qubit roles,
//! and capacity-bounded inter-core links (`Telegate`, `Teledata`, `EprPair`).
//!
//! # Invariants
//! - **Deterministic Collections**: All maps and sets use `BTreeMap` / `BTreeSet`.
//! - **Disjoint Complete Partition**: `ModularTopology::validate(num_qubits)` requires
//!   every physical qubit `0..num_qubits` to belong to exactly one core and strictly
//!   one role (`Compute` or `Communication`).
//! - **Explicit Unknown Principle**: Optional link latency and error estimates remain
//!   `Option<f64>` (`None` = unknown, never defaulted to `0.0`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::target::calibration::Provenance;
use crate::target::connectivity::CouplingGraph;
use crate::target::error::TargetError;
use crate::target::operation::PhysicalQubitId;

/// Strongly typed identifier for a physical quantum core inside a modular device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CoreId(pub u32);

impl CoreId {
    /// Creates a new [`CoreId`].
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the numeric core index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for CoreId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "core:{}", self.0)
    }
}

/// Strongly typed identifier for an inter-core communication link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LinkId(pub u32);

impl LinkId {
    /// Creates a new [`LinkId`].
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the numeric link index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for LinkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "link:{}", self.0)
    }
}

/// Hardware role of a physical qubit within its owning core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CoreQubitRole {
    /// Dedicated compute qubit used for local logical computation.
    Compute,
    /// Communication / brokering qubit permitted as an inter-core link endpoint.
    Communication,
}

impl fmt::Display for CoreQubitRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compute => write!(f, "compute"),
            Self::Communication => write!(f, "communication"),
        }
    }
}

/// Physical communication primitive supported by an inter-core link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum InterCoreLinkKind {
    /// Remote two-qubit gate executed via entanglement without relocating data qubits.
    Telegate,
    /// Quantum state transfer relocating a logical qubit across cores.
    Teledata,
    /// Raw Bell / EPR pair generation channel connecting two cores.
    EprPair,
}

impl fmt::Display for InterCoreLinkKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Telegate => write!(f, "telegate"),
            Self::Teledata => write!(f, "teledata"),
            Self::EprPair => write!(f, "epr_pair"),
        }
    }
}

/// Description of a single physical core within a [`ModularTopology`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreDescriptor {
    /// Unique identifier for this core.
    pub id: CoreId,
    /// Human-readable core label (e.g. `"core_0"`).
    pub name: String,
    /// Physical qubits reserved for local compute operations.
    pub compute_qubits: BTreeSet<PhysicalQubitId>,
    /// Physical qubits reserved for inter-core communication links.
    pub communication_qubits: BTreeSet<PhysicalQubitId>,
}

impl CoreDescriptor {
    /// Creates a new [`CoreDescriptor`] with explicit compute and communication qubit sets.
    pub fn new(
        id: CoreId,
        name: impl Into<String>,
        compute_qubits: impl IntoIterator<Item = PhysicalQubitId>,
        communication_qubits: impl IntoIterator<Item = PhysicalQubitId>,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            compute_qubits: compute_qubits.into_iter().collect(),
            communication_qubits: communication_qubits.into_iter().collect(),
        }
    }

    /// Returns total number of physical qubits owned by this core.
    #[inline]
    pub fn total_qubits(&self) -> usize {
        self.compute_qubits.len() + self.communication_qubits.len()
    }

    /// Returns `true` if `qubit` belongs to either role in this core.
    #[inline]
    pub fn contains(&self, qubit: PhysicalQubitId) -> bool {
        self.compute_qubits.contains(&qubit) || self.communication_qubits.contains(&qubit)
    }

    /// Returns the role of `qubit` within this core, or `None` if not owned by this core.
    pub fn role_of(&self, qubit: PhysicalQubitId) -> Option<CoreQubitRole> {
        if self.compute_qubits.contains(&qubit) {
            Some(CoreQubitRole::Compute)
        } else if self.communication_qubits.contains(&qubit) {
            Some(CoreQubitRole::Communication)
        } else {
            None
        }
    }
}

/// Description of a capacity-bounded communication link between two distinct cores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InterCoreLink {
    /// Unique identifier for this inter-core link.
    pub id: LinkId,
    /// First connected core (`core_a != core_b`).
    pub core_a: CoreId,
    /// Second connected core (`core_b != core_a`).
    pub core_b: CoreId,
    /// Communication qubits on `core_a` attached to this link.
    pub endpoints_a: BTreeSet<PhysicalQubitId>,
    /// Communication qubits on `core_b` attached to this link.
    pub endpoints_b: BTreeSet<PhysicalQubitId>,
    /// Primitive communication mechanism provided by this link.
    pub kind: InterCoreLinkKind,
    /// Maximum number of concurrent inter-core operations supported (`>= 1`).
    pub capacity: usize,
    /// Optional inter-core link latency in nanoseconds (`None` = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ns: Option<f64>,
    /// Optional per-transfer/per-pair infidelity estimate in `[0.0, 1.0]` (`None` = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_estimate: Option<f64>,
    /// Optional link characterization provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

impl InterCoreLink {
    /// Constructs a new inter-core link with unknown (`None`) latency, error, and provenance.
    pub fn new(
        id: LinkId,
        core_a: CoreId,
        core_b: CoreId,
        endpoints_a: impl IntoIterator<Item = PhysicalQubitId>,
        endpoints_b: impl IntoIterator<Item = PhysicalQubitId>,
        kind: InterCoreLinkKind,
        capacity: usize,
    ) -> Self {
        Self {
            id,
            core_a,
            core_b,
            endpoints_a: endpoints_a.into_iter().collect(),
            endpoints_b: endpoints_b.into_iter().collect(),
            kind,
            capacity,
            latency_ns: None,
            error_estimate: None,
            provenance: None,
        }
    }

    /// Sets explicit link latency in nanoseconds.
    pub fn with_latency_ns(mut self, latency_ns: f64) -> Self {
        self.latency_ns = Some(latency_ns);
        self
    }

    /// Sets explicit link error estimate (infidelity in `[0.0, 1.0]`).
    pub fn with_error_estimate(mut self, error_estimate: f64) -> Self {
        self.error_estimate = Some(error_estimate);
        self
    }

    /// Sets link provenance metadata.
    pub fn with_provenance(mut self, provenance: Provenance) -> Self {
        self.provenance = Some(provenance);
        self
    }

    /// Returns `true` if this link directly connects `a` and `b` in either order.
    #[inline]
    pub fn connects(&self, a: CoreId, b: CoreId) -> bool {
        (self.core_a == a && self.core_b == b) || (self.core_a == b && self.core_b == a)
    }
}

/// Optional multi-core modular hardware description attached to a [`crate::target::Target`].
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ModularTopology {
    /// Cores keyed deterministically by [`CoreId`].
    pub cores: BTreeMap<CoreId, CoreDescriptor>,
    /// Inter-core communication links keyed deterministically by [`LinkId`].
    pub links: BTreeMap<LinkId, InterCoreLink>,
}

impl ModularTopology {
    /// Creates an empty [`ModularTopology`] (must be populated before validation).
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a [`CoreDescriptor`] keyed by its [`CoreId`].
    pub fn add_core(&mut self, core: CoreDescriptor) -> &mut Self {
        self.cores.insert(core.id, core);
        self
    }

    /// Inserts an [`InterCoreLink`] keyed by its [`LinkId`].
    pub fn add_link(&mut self, link: InterCoreLink) -> &mut Self {
        self.links.insert(link.id, link);
        self
    }

    /// Returns the number of cores.
    #[inline]
    pub fn core_count(&self) -> usize {
        self.cores.len()
    }

    /// Returns the number of inter-core links.
    #[inline]
    pub fn link_count(&self) -> usize {
        self.links.len()
    }

    /// Returns the total compute qubit capacity summed across all cores.
    pub fn total_compute_qubits(&self) -> usize {
        self.cores.values().map(|c| c.compute_qubits.len()).sum()
    }

    /// Returns the total communication qubit capacity summed across all cores.
    pub fn total_communication_qubits(&self) -> usize {
        self.cores
            .values()
            .map(|c| c.communication_qubits.len())
            .sum()
    }

    /// Returns the [`CoreId`] owning `qubit`, or `None` if not assigned.
    pub fn core_of(&self, qubit: PhysicalQubitId) -> Option<CoreId> {
        self.cores
            .values()
            .find(|c| c.contains(qubit))
            .map(|c| c.id)
    }

    /// Returns the [`CoreQubitRole`] of `qubit`, or `None` if not assigned.
    pub fn qubit_role(&self, qubit: PhysicalQubitId) -> Option<CoreQubitRole> {
        self.cores.values().find_map(|c| c.role_of(qubit))
    }

    /// Returns `true` if `qubit` is designated as a communication qubit.
    #[inline]
    pub fn is_communication_qubit(&self, qubit: PhysicalQubitId) -> bool {
        self.qubit_role(qubit) == Some(CoreQubitRole::Communication)
    }

    /// Returns `true` if `qubit` is designated as a compute qubit.
    #[inline]
    pub fn is_compute_qubit(&self, qubit: PhysicalQubitId) -> bool {
        self.qubit_role(qubit) == Some(CoreQubitRole::Compute)
    }

    /// Returns `true` if both qubits belong to the same core.
    pub fn is_intra_core_pair(&self, u: PhysicalQubitId, v: PhysicalQubitId) -> bool {
        match (self.core_of(u), self.core_of(v)) {
            (Some(cu), Some(cv)) => cu == cv,
            _ => false,
        }
    }

    /// Returns `Some((core_u, core_v))` when `u` and `v` belong to two distinct cores.
    pub fn inter_core_pair(
        &self,
        u: PhysicalQubitId,
        v: PhysicalQubitId,
    ) -> Option<(CoreId, CoreId)> {
        let cu = self.core_of(u)?;
        let cv = self.core_of(v)?;
        if cu != cv {
            Some((cu, cv))
        } else {
            None
        }
    }

    /// Returns all inter-core links directly connecting `core_a` and `core_b` in deterministic order.
    pub fn links_between(&self, core_a: CoreId, core_b: CoreId) -> Vec<&InterCoreLink> {
        self.links
            .values()
            .filter(|l| l.connects(core_a, core_b))
            .collect()
    }

    /// Checks that no native edge in `coupling` directly bridges two distinct cores.
    ///
    /// Returns a list of `(u, v, core_u, core_v)` violations found in deterministic order.
    pub fn find_cross_core_coupling_edges(
        &self,
        coupling: &CouplingGraph,
    ) -> Vec<(PhysicalQubitId, PhysicalQubitId, CoreId, CoreId)> {
        let mut violations = Vec::new();
        for &(u, v) in &coupling.edges {
            if let Some((cu, cv)) = self.inter_core_pair(u, v) {
                violations.push((u, v, cu, cv));
            }
        }
        violations
    }

    /// Returns `Ok(())` if every native edge in `coupling` stays strictly inside a single core.
    pub fn validate_coupling_isolation(&self, coupling: &CouplingGraph) -> Result<(), TargetError> {
        let violations = self.find_cross_core_coupling_edges(coupling);
        if let Some((u, v, cu, cv)) = violations.first() {
            return Err(TargetError::InvalidModularTopology {
                reason: format!(
                    "native coupling edge ({u}, {v}) crosses core boundary ({cu} -> {cv}); found {} violation(s)",
                    violations.len()
                ),
            });
        }
        Ok(())
    }

    /// Validates all `ADR-0013` invariants against `num_qubits` fail-closed.
    pub fn validate(&self, num_qubits: usize) -> Result<(), TargetError> {
        if self.cores.is_empty() {
            return Err(TargetError::InvalidModularTopology {
                reason: "modular topology must declare at least one core".to_string(),
            });
        }

        let mut owner: BTreeMap<PhysicalQubitId, CoreId> = BTreeMap::new();

        for (&key_id, core) in &self.cores {
            if key_id != core.id {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("core map key {key_id} does not match core.id {}", core.id),
                });
            }
            if core.total_qubits() == 0 {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("core {} must own at least one physical qubit", core.id),
                });
            }

            if let Some(dup) = core
                .compute_qubits
                .intersection(&core.communication_qubits)
                .next()
            {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!(
                        "physical qubit {dup} in core {} cannot be both compute and communication",
                        core.id
                    ),
                });
            }

            for &q in core.compute_qubits.iter().chain(&core.communication_qubits) {
                if q.index() >= num_qubits {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "physical qubit {q} in core {} is out of bounds for capacity {num_qubits}",
                            core.id
                        ),
                    });
                }
                if let Some(prev_core) = owner.insert(q, core.id) {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "physical qubit {q} is assigned to multiple cores ({prev_core} and {})",
                            core.id
                        ),
                    });
                }
            }
        }

        for idx in 0..num_qubits {
            let q = PhysicalQubitId::new(idx as u32);
            if !owner.contains_key(&q) {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!(
                        "physical qubit {q} is unassigned; modular topology must partition all 0..{num_qubits}"
                    ),
                });
            }
        }

        for (&key_id, link) in &self.links {
            if key_id != link.id {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("link map key {key_id} does not match link.id {}", link.id),
                });
            }
            if link.core_a == link.core_b {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!(
                        "link {} cannot connect core {} to itself",
                        link.id, link.core_a
                    ),
                });
            }
            let Some(core_a) = self.cores.get(&link.core_a) else {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("link {} references unknown core_a {}", link.id, link.core_a),
                });
            };
            let Some(core_b) = self.cores.get(&link.core_b) else {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("link {} references unknown core_b {}", link.id, link.core_b),
                });
            };
            if link.capacity == 0 {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!("link {} must declare capacity >= 1", link.id),
                });
            }
            if link.endpoints_a.is_empty() || link.endpoints_b.is_empty() {
                return Err(TargetError::InvalidModularTopology {
                    reason: format!(
                        "link {} must declare non-empty communication endpoints on both cores",
                        link.id
                    ),
                });
            }
            for &q in &link.endpoints_a {
                if !core_a.communication_qubits.contains(&q) {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "link {} endpoint {q} is not a communication qubit of {}",
                            link.id, link.core_a
                        ),
                    });
                }
            }
            for &q in &link.endpoints_b {
                if !core_b.communication_qubits.contains(&q) {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "link {} endpoint {q} is not a communication qubit of {}",
                            link.id, link.core_b
                        ),
                    });
                }
            }
            if let Some(lat) = link.latency_ns {
                if !lat.is_finite() || lat < 0.0 {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "link {} latency_ns {lat} must be finite and non-negative",
                            link.id
                        ),
                    });
                }
            }
            if let Some(err) = link.error_estimate {
                if !err.is_finite() || !(0.0..=1.0).contains(&err) {
                    return Err(TargetError::InvalidModularTopology {
                        reason: format!(
                            "link {} error_estimate {err} must be finite and in [0.0, 1.0]",
                            link.id
                        ),
                    });
                }
            }
        }

        Ok(())
    }
}
