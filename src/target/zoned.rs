//! Zoned neutral-atom hardware architecture model (`ADR-0013`).
//!
//! Provides provider-neutral descriptions of reconfigurable neutral-atom arrays
//! partitioned into functional zones (`Storage`, `Entangling`, `Readout`, `Reservoir`),
//! optional 2D coordinates, optional non-overlapping zone rectangles, and acousto-optic
//! deflector (`AOD`) row/column constraints.
//!
//! # Invariants
//! - **Deterministic Collections**: All maps and sets use `BTreeMap` / `BTreeSet`.
//! - **Explicit Unknown Principle**: Optional bounds, capacities, spacing, speed, and
//!   durations remain `Option` (`None` = unknown, never defaulted to `0.0`).
//! - **Non-Overlapping Geometry**: Distinct zones with declared [`ZoneRect`] bounds
//!   cannot have strictly overlapping interiors (shared boundary edges are allowed).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::target::calibration::Provenance;
use crate::target::error::TargetError;
use crate::target::operation::PhysicalQubitId;

/// Strongly typed identifier for a functional neutral-atom zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ZoneId(pub u32);

impl ZoneId {
    /// Creates a new [`ZoneId`].
    #[inline]
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the numeric zone index.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for ZoneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "zone:{}", self.0)
    }
}

/// Functional role of a spatial zone in a neutral-atom processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ZoneKind {
    /// Long-coherence atom storage zone.
    Storage,
    /// Rydberg entangling interaction zone.
    Entangling,
    /// Fluorescence measurement / readout zone.
    Readout,
    /// Atom reservoir / reload buffer zone.
    Reservoir,
}

impl fmt::Display for ZoneKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage => write!(f, "storage"),
            Self::Entangling => write!(f, "entangling"),
            Self::Readout => write!(f, "readout"),
            Self::Reservoir => write!(f, "reservoir"),
        }
    }
}

/// Axis-aligned bounding rectangle in micrometers (`um`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneRect {
    /// Minimum X coordinate (`um`).
    pub x_min: f64,
    /// Minimum Y coordinate (`um`).
    pub y_min: f64,
    /// Maximum X coordinate (`um`, strictly greater than `x_min`).
    pub x_max: f64,
    /// Maximum Y coordinate (`um`, strictly greater than `y_min`).
    pub y_max: f64,
}

impl ZoneRect {
    /// Creates a new [`ZoneRect`].
    #[inline]
    pub const fn new(x_min: f64, y_min: f64, x_max: f64, y_max: f64) -> Self {
        Self {
            x_min,
            y_min,
            x_max,
            y_max,
        }
    }

    /// Validates that coordinates are finite with strict positive width and height.
    pub fn validate(&self, context: &str) -> Result<(), TargetError> {
        if !(self.x_min.is_finite()
            && self.y_min.is_finite()
            && self.x_max.is_finite()
            && self.y_max.is_finite())
        {
            return Err(TargetError::InvalidZonedArchitecture {
                reason: format!("{context}: zone rectangle contains non-finite coordinate"),
            });
        }
        if self.x_min >= self.x_max || self.y_min >= self.y_max {
            return Err(TargetError::InvalidZonedArchitecture {
                reason: format!(
                    "{context}: zone rectangle requires x_min < x_max and y_min < y_max, got ({}, {})..({}, {})",
                    self.x_min, self.y_min, self.x_max, self.y_max
                ),
            });
        }
        Ok(())
    }

    /// Returns `true` if `coord` lies inside or on the boundary of this rectangle.
    #[inline]
    pub fn contains(&self, coord: SiteCoordinate) -> bool {
        coord.x_um >= self.x_min
            && coord.x_um <= self.x_max
            && coord.y_um >= self.y_min
            && coord.y_um <= self.y_max
    }

    /// Returns `true` if the open interiors of `self` and `other` overlap.
    ///
    /// Touching boundary edges are permitted (`false`).
    #[inline]
    pub fn interior_overlaps(&self, other: &Self) -> bool {
        self.x_min < other.x_max
            && other.x_min < self.x_max
            && self.y_min < other.y_max
            && other.y_min < self.y_max
    }
}

/// 2D physical site coordinate in micrometers (`um`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiteCoordinate {
    /// X coordinate in micrometers.
    pub x_um: f64,
    /// Y coordinate in micrometers.
    pub y_um: f64,
}

impl SiteCoordinate {
    /// Creates a new [`SiteCoordinate`].
    #[inline]
    pub const fn new(x_um: f64, y_um: f64) -> Self {
        Self { x_um, y_um }
    }

    /// Validates that both coordinates are finite.
    pub fn validate(&self, context: &str) -> Result<(), TargetError> {
        if !self.x_um.is_finite() || !self.y_um.is_finite() {
            return Err(TargetError::InvalidZonedArchitecture {
                reason: format!(
                    "{context}: site coordinate ({}, {}) must be finite",
                    self.x_um, self.y_um
                ),
            });
        }
        Ok(())
    }
}

/// Description of one functional zone in a [`ZonedArchitecture`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneDescriptor {
    /// Unique zone identifier.
    pub id: ZoneId,
    /// Human-readable zone name (e.g. `"entangling_0"`).
    pub name: String,
    /// Functional role of this zone.
    pub kind: ZoneKind,
    /// Optional 2D spatial bounds in micrometers (`None` = unspecified).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<ZoneRect>,
    /// Optional maximum atom occupancy (`None` = unspecified).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<usize>,
    /// Static home physical qubit sites assigned to this zone.
    pub sites: BTreeSet<PhysicalQubitId>,
}

impl ZoneDescriptor {
    /// Creates a new [`ZoneDescriptor`] with optional bounds and capacity left `None`.
    pub fn new(
        id: ZoneId,
        name: impl Into<String>,
        kind: ZoneKind,
        sites: impl IntoIterator<Item = PhysicalQubitId>,
    ) -> Self {
        Self {
            id,
            name: name.into(),
            kind,
            bounds: None,
            capacity: None,
            sites: sites.into_iter().collect(),
        }
    }

    /// Attaches spatial bounding rectangle in micrometers.
    pub fn with_bounds(mut self, bounds: ZoneRect) -> Self {
        self.bounds = Some(bounds);
        self
    }

    /// Attaches maximum atom occupancy capacity.
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = Some(capacity);
        self
    }

    /// Returns `true` if `qubit` has this zone as its home zone.
    #[inline]
    pub fn contains_site(&self, qubit: PhysicalQubitId) -> bool {
        self.sites.contains(&qubit)
    }
}

/// Acousto-optic deflector (`AOD`) grid movement constraints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AodConstraints {
    /// Number of addressable AOD rows (`>= 1`).
    pub num_rows: usize,
    /// Number of addressable AOD columns (`>= 1`).
    pub num_cols: usize,
    /// Optional minimum center-to-center inter-atom spacing in micrometers (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_spacing_um: Option<f64>,
    /// Optional maximum shuttling velocity in micrometers per microsecond (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shuttling_speed_um_per_us: Option<f64>,
    /// Whether relative row/column order must be strictly preserved during a move batch.
    pub preserve_order: bool,
    /// Whether two AOD rows are permitted to cross each other in a single batch.
    pub allow_row_crossing: bool,
    /// Whether two AOD columns are permitted to cross each other in a single batch.
    pub allow_col_crossing: bool,
}

impl AodConstraints {
    /// Constructs strict non-crossing AOD constraints with unknown spacing and speed (`None`).
    pub fn strict_non_crossing(num_rows: usize, num_cols: usize) -> Self {
        Self {
            num_rows,
            num_cols,
            min_spacing_um: None,
            max_shuttling_speed_um_per_us: None,
            preserve_order: true,
            allow_row_crossing: false,
            allow_col_crossing: false,
        }
    }

    /// Sets explicit minimum inter-atom spacing in micrometers.
    pub fn with_min_spacing_um(mut self, min_spacing_um: f64) -> Self {
        self.min_spacing_um = Some(min_spacing_um);
        self
    }

    /// Sets explicit maximum shuttling velocity in micrometers per microsecond.
    pub fn with_max_shuttling_speed_um_per_us(mut self, speed: f64) -> Self {
        self.max_shuttling_speed_um_per_us = Some(speed);
        self
    }

    /// Validates all AOD constraint invariants fail-closed.
    pub fn validate(&self) -> Result<(), TargetError> {
        if self.num_rows == 0 || self.num_cols == 0 {
            return Err(TargetError::InvalidZonedArchitecture {
                reason: format!(
                    "AOD dimensions must be >= 1, got {}x{}",
                    self.num_rows, self.num_cols
                ),
            });
        }
        if let Some(spacing) = self.min_spacing_um {
            if !spacing.is_finite() || spacing <= 0.0 {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!("AOD min_spacing_um {spacing} must be finite and > 0.0"),
                });
            }
        }
        if let Some(speed) = self.max_shuttling_speed_um_per_us {
            if !speed.is_finite() || speed <= 0.0 {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!(
                        "AOD max_shuttling_speed_um_per_us {speed} must be finite and > 0.0"
                    ),
                });
            }
        }
        Ok(())
    }
}

/// Optional zoned neutral-atom hardware description attached to a [`crate::target::Target`].
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ZonedArchitecture {
    /// Functional zones keyed deterministically by [`ZoneId`].
    pub zones: BTreeMap<ZoneId, ZoneDescriptor>,
    /// Optional AOD movement constraints (`None` = unspecified).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aod: Option<AodConstraints>,
    /// Optional 2D site coordinates in micrometers keyed deterministically by qubit ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub site_coordinates: BTreeMap<PhysicalQubitId, SiteCoordinate>,
    /// Optional nominal entangling pulse duration in nanoseconds (`None` = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entangling_duration_ns: Option<f64>,
    /// Optional nominal zone-transfer shuttle duration in nanoseconds (`None` = unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shuttle_transfer_duration_ns: Option<f64>,
    /// Optional hardware characterization provenance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

impl ZonedArchitecture {
    /// Creates an empty [`ZonedArchitecture`] (must declare at least one zone to validate).
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a [`ZoneDescriptor`] keyed by its [`ZoneId`].
    pub fn add_zone(&mut self, zone: ZoneDescriptor) -> &mut Self {
        self.zones.insert(zone.id, zone);
        self
    }

    /// Attaches [`AodConstraints`].
    pub fn with_aod(mut self, aod: AodConstraints) -> Self {
        self.aod = Some(aod);
        self
    }

    /// Sets the 2D coordinate of a physical qubit site in micrometers.
    pub fn set_site_coordinate(
        &mut self,
        qubit: PhysicalQubitId,
        coord: SiteCoordinate,
    ) -> &mut Self {
        self.site_coordinates.insert(qubit, coord);
        self
    }

    /// Returns the number of declared zones.
    #[inline]
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    /// Returns `true` if more than one zone is declared.
    #[inline]
    pub fn is_multi_zone(&self) -> bool {
        self.zones.len() > 1
    }

    /// Returns the home [`ZoneId`] containing `qubit`, if any.
    pub fn zone_of(&self, qubit: PhysicalQubitId) -> Option<ZoneId> {
        self.zones
            .values()
            .find(|z| z.contains_site(qubit))
            .map(|z| z.id)
    }

    /// Returns all zones matching `kind` in deterministic [`ZoneId`] order.
    pub fn zones_of_kind(&self, kind: ZoneKind) -> Vec<&ZoneDescriptor> {
        self.zones.values().filter(|z| z.kind == kind).collect()
    }

    /// Returns all sites belonging to zones of the given `kind`.
    pub fn sites_of_kind(&self, kind: ZoneKind) -> BTreeSet<PhysicalQubitId> {
        self.zones
            .values()
            .filter(|z| z.kind == kind)
            .flat_map(|z| z.sites.iter().copied())
            .collect()
    }

    /// Returns all storage-zone sites.
    #[inline]
    pub fn storage_sites(&self) -> BTreeSet<PhysicalQubitId> {
        self.sites_of_kind(ZoneKind::Storage)
    }

    /// Returns all entangling-zone sites.
    #[inline]
    pub fn entangling_sites(&self) -> BTreeSet<PhysicalQubitId> {
        self.sites_of_kind(ZoneKind::Entangling)
    }

    /// Returns all readout-zone sites.
    #[inline]
    pub fn readout_sites(&self) -> BTreeSet<PhysicalQubitId> {
        self.sites_of_kind(ZoneKind::Readout)
    }

    /// Validates all `ADR-0013` invariants against `num_qubits` fail-closed.
    pub fn validate(&self, num_qubits: usize) -> Result<(), TargetError> {
        if self.zones.is_empty() {
            return Err(TargetError::InvalidZonedArchitecture {
                reason: "zoned architecture must declare at least one zone".to_string(),
            });
        }

        let mut owner: BTreeMap<PhysicalQubitId, ZoneId> = BTreeMap::new();
        let mut bounded_zones: Vec<(ZoneId, ZoneRect)> = Vec::new();

        for (&key_id, zone) in &self.zones {
            if key_id != zone.id {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!("zone map key {key_id} does not match zone.id {}", zone.id),
                });
            }
            if let Some(cap) = zone.capacity {
                if cap == 0 {
                    return Err(TargetError::InvalidZonedArchitecture {
                        reason: format!("zone {} must declare capacity >= 1", zone.id),
                    });
                }
                if zone.sites.len() > cap {
                    return Err(TargetError::InvalidZonedArchitecture {
                        reason: format!(
                            "zone {} declares {} sites exceeding capacity {cap}",
                            zone.id,
                            zone.sites.len()
                        ),
                    });
                }
            }
            if let Some(rect) = zone.bounds {
                rect.validate(&format!("zone {}", zone.id))?;
                for &(prev_id, prev_rect) in &bounded_zones {
                    if rect.interior_overlaps(&prev_rect) {
                        return Err(TargetError::InvalidZonedArchitecture {
                            reason: format!(
                                "zone {} bounds overlap interior of zone {prev_id}",
                                zone.id
                            ),
                        });
                    }
                }
                bounded_zones.push((zone.id, rect));
            }
            for &q in &zone.sites {
                if q.index() >= num_qubits {
                    return Err(TargetError::InvalidZonedArchitecture {
                        reason: format!(
                            "site qubit {q} in zone {} is out of bounds for capacity {num_qubits}",
                            zone.id
                        ),
                    });
                }
                if let Some(prev_zone) = owner.insert(q, zone.id) {
                    return Err(TargetError::InvalidZonedArchitecture {
                        reason: format!(
                            "site qubit {q} belongs to multiple home zones ({prev_zone} and {})",
                            zone.id
                        ),
                    });
                }
            }
        }

        for (&q, &coord) in &self.site_coordinates {
            if q.index() >= num_qubits {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!(
                        "site coordinate qubit {q} is out of bounds for capacity {num_qubits}"
                    ),
                });
            }
            coord.validate(&format!("site {q}"))?;
            if let Some(zid) = owner.get(&q) {
                if let Some(rect) = self.zones[zid].bounds {
                    if !rect.contains(coord) {
                        return Err(TargetError::InvalidZonedArchitecture {
                            reason: format!(
                                "site {q} coordinate ({}, {}) lies outside home zone {zid} bounds",
                                coord.x_um, coord.y_um
                            ),
                        });
                    }
                }
            }
        }

        if let Some(aod) = &self.aod {
            aod.validate()?;
        }

        if let Some(dur) = self.entangling_duration_ns {
            if !dur.is_finite() || dur < 0.0 {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!("entangling_duration_ns {dur} must be finite and non-negative"),
                });
            }
        }
        if let Some(dur) = self.shuttle_transfer_duration_ns {
            if !dur.is_finite() || dur < 0.0 {
                return Err(TargetError::InvalidZonedArchitecture {
                    reason: format!(
                        "shuttle_transfer_duration_ns {dur} must be finite and non-negative"
                    ),
                });
            }
        }

        Ok(())
    }
}
