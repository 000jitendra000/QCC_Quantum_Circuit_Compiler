//! Strict independent AOD non-crossing row/column and zoned-trajectory validator
//! (`ADR-0013`, `V4-S06.P120.T02`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::routing::layout_map::LogicalQubitId;
use crate::routing::zoned::traits::{AodMoveBatch, ShuttlingPlan};
use crate::target::zoned::{AodConstraints, SiteCoordinate, ZoneId};
use crate::target::Target;

/// Geometric comparison tolerance in micrometers (`1e-9 um = 1 fm`).
const COORD_EPS: f64 = 1.0e-9;

/// Structured violation reported by [`validate_aod_batch`] or [`validate_shuttling_plan`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AodViolation {
    /// Two atoms crossed in the vertical (`y` / row) AOD axis during a single batch.
    RowCrossing {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Start `y` of `atom_a` (`um`).
        start_y_a: f64,
        /// Start `y` of `atom_b` (`um`).
        start_y_b: f64,
        /// End `y` of `atom_a` (`um`).
        end_y_a: f64,
        /// End `y` of `atom_b` (`um`).
        end_y_b: f64,
    },

    /// Two atoms crossed in the horizontal (`x` / column) AOD axis during a single batch.
    ColumnCrossing {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Start `x` of `atom_a` (`um`).
        start_x_a: f64,
        /// Start `x` of `atom_b` (`um`).
        start_x_b: f64,
        /// End `x` of `atom_a` (`um`).
        end_x_a: f64,
        /// End `x` of `atom_b` (`um`).
        end_x_b: f64,
    },

    /// Two atoms merged onto or split from the same AOD row within a single batch.
    RowMergeOrSplit {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Explanation (`"row merge"` or `"row split"`).
        reason: String,
    },

    /// Two atoms merged onto or split from the same AOD column within a single batch.
    ColumnMergeOrSplit {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Explanation (`"column merge"` or `"column split"`).
        reason: String,
    },

    /// Two atoms landed on the same destination coordinate.
    DestinationCollision {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Colliding coordinate (`um`).
        coord: SiteCoordinate,
    },

    /// Inter-atom Euclidean distance fell below `AodConstraints::min_spacing_um`.
    MinSpacingViolated {
        /// First atom.
        atom_a: LogicalQubitId,
        /// Second atom.
        atom_b: LogicalQubitId,
        /// Observed distance (`um`).
        distance_um: f64,
        /// Required minimum spacing (`um`).
        min_spacing_um: f64,
        /// Endpoint label (`"start"` or `"end"`).
        endpoint: String,
    },

    /// Implied move velocity exceeded `AodConstraints::max_shuttling_speed_um_per_us`.
    SpeedExceeded {
        /// Atom exceeding velocity limit.
        atom: LogicalQubitId,
        /// Move distance (`um`).
        distance_um: f64,
        /// Batch duration (`ns`).
        duration_ns: f64,
        /// Implied speed (`um/us`).
        implied_speed_um_per_us: f64,
        /// Configured velocity limit (`um/us`).
        max_speed_um_per_us: f64,
    },

    /// Number of distinct active AOD rows exceeded `AodConstraints::num_rows`.
    AodRowCapacityExceeded {
        /// Observed distinct row count.
        active_rows: usize,
        /// Maximum supported AOD rows.
        max_rows: usize,
    },

    /// Number of distinct active AOD columns exceeded `AodConstraints::num_cols`.
    AodColCapacityExceeded {
        /// Observed distinct column count.
        active_cols: usize,
        /// Maximum supported AOD columns.
        max_cols: usize,
    },

    /// Duplicate atom entry appeared inside a single batch.
    DuplicateAtomInBatch {
        /// Duplicated atom.
        atom: LogicalQubitId,
    },

    /// Coordinate contained NaN or infinity.
    InvalidCoordinate {
        /// Offending atom.
        atom: LogicalQubitId,
        /// Failure detail.
        reason: String,
    },

    /// Atom start coordinate did not match tracked position from previous step.
    TrajectoryDiscontinuity {
        /// Offending atom.
        atom: LogicalQubitId,
        /// Expected coordinate (`um`).
        expected: SiteCoordinate,
        /// Observed start coordinate (`um`).
        actual: SiteCoordinate,
    },

    /// Move coordinate fell outside declared zone bounds.
    ZoneBoundsViolated {
        /// Offending atom.
        atom: LogicalQubitId,
        /// Declared zone ID.
        zone_id: ZoneId,
        /// Out-of-bounds coordinate (`um`).
        coord: SiteCoordinate,
    },

    /// Zone atom occupancy exceeded declared `ZoneDescriptor::capacity`.
    ZoneCapacityExceeded {
        /// Over-capacity zone ID.
        zone_id: ZoneId,
        /// Observed occupancy.
        occupancy: usize,
        /// Declared capacity.
        capacity: usize,
    },

    /// Target does not declare a `ZonedArchitecture`.
    NotZonedTarget {
        /// Target name.
        target: String,
    },

    /// Summary ledger or placement invariant mismatch.
    PlanInvariantViolation {
        /// Failure detail.
        reason: String,
    },
}

impl fmt::Display for AodViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// Counts distinct 1D coordinates clustered within `COORD_EPS` deterministically.
fn count_distinct_coords(mut vals: Vec<f64>) -> usize {
    if vals.is_empty() {
        return 0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let mut distinct = 1usize;
    let mut last = vals[0];
    for &v in &vals[1..] {
        if (v - last).abs() > COORD_EPS {
            distinct += 1;
            last = v;
        }
    }
    distinct
}

/// Validates one parallel [`AodMoveBatch`] against `aod` constraints and live `atom_positions`.
///
/// Enforces:
/// 1. Finite coordinates and unique moving atoms per batch.
/// 2. Start-coordinate continuity with `atom_positions` (for atoms present in the map).
/// 3. Distinct active AOD row/column counts `<= aod.num_rows` / `aod.num_cols`.
/// 4. Strict non-crossing, non-merging, non-splitting row/column product-grid order.
/// 5. No destination collisions and `min_spacing_um` compliance at both endpoints (when `Some`).
/// 6. `max_shuttling_speed_um_per_us` compliance **only** when both speed and `duration_ns`
///    are `Some` (Explicit Unknown Principle: never fabricates missing duration or speed).
pub fn validate_aod_batch(
    batch: &AodMoveBatch,
    aod: &AodConstraints,
    atom_positions: &BTreeMap<LogicalQubitId, SiteCoordinate>,
) -> Result<(), Vec<AodViolation>> {
    let mut violations = Vec::new();
    let mut seen_atoms = BTreeSet::new();

    for m in &batch.moves {
        if !seen_atoms.insert(m.atom) {
            violations.push(AodViolation::DuplicateAtomInBatch { atom: m.atom });
        }
        if !m.start.x_um.is_finite() || !m.start.y_um.is_finite() {
            violations.push(AodViolation::InvalidCoordinate {
                atom: m.atom,
                reason: "non-finite start coordinate".to_string(),
            });
            continue;
        }
        if !m.end.x_um.is_finite() || !m.end.y_um.is_finite() {
            violations.push(AodViolation::InvalidCoordinate {
                atom: m.atom,
                reason: "non-finite end coordinate".to_string(),
            });
            continue;
        }
        if let Some(&expected) = atom_positions.get(&m.atom) {
            let d = (m.start.x_um - expected.x_um).hypot(m.start.y_um - expected.y_um);
            if d > COORD_EPS {
                violations.push(AodViolation::TrajectoryDiscontinuity {
                    atom: m.atom,
                    expected,
                    actual: m.start,
                });
            }
        }
    }

    if !batch.moves.is_empty() {
        let start_rows = count_distinct_coords(batch.moves.iter().map(|m| m.start.y_um).collect());
        let end_rows = count_distinct_coords(batch.moves.iter().map(|m| m.end.y_um).collect());
        let active_rows = start_rows.max(end_rows);
        if active_rows > aod.num_rows {
            violations.push(AodViolation::AodRowCapacityExceeded {
                active_rows,
                max_rows: aod.num_rows,
            });
        }

        let start_cols = count_distinct_coords(batch.moves.iter().map(|m| m.start.x_um).collect());
        let end_cols = count_distinct_coords(batch.moves.iter().map(|m| m.end.x_um).collect());
        let active_cols = start_cols.max(end_cols);
        if active_cols > aod.num_cols {
            violations.push(AodViolation::AodColCapacityExceeded {
                active_cols,
                max_cols: aod.num_cols,
            });
        }
    }

    let check_row_order = !aod.allow_row_crossing || aod.preserve_order;
    let check_col_order = !aod.allow_col_crossing || aod.preserve_order;

    for i in 0..batch.moves.len() {
        let a = &batch.moves[i];
        if let (Some(max_speed), Some(dur_ns)) =
            (aod.max_shuttling_speed_um_per_us, batch.duration_ns)
        {
            let dist = a.distance_um();
            if dist > COORD_EPS {
                if !dur_ns.is_finite() || dur_ns <= 0.0 {
                    violations.push(AodViolation::SpeedExceeded {
                        atom: a.atom,
                        distance_um: dist,
                        duration_ns: dur_ns,
                        implied_speed_um_per_us: f64::INFINITY,
                        max_speed_um_per_us: max_speed,
                    });
                } else {
                    let implied = dist / (dur_ns / 1_000.0);
                    if implied > max_speed + COORD_EPS {
                        violations.push(AodViolation::SpeedExceeded {
                            atom: a.atom,
                            distance_um: dist,
                            duration_ns: dur_ns,
                            implied_speed_um_per_us: implied,
                            max_speed_um_per_us: max_speed,
                        });
                    }
                }
            }
        }

        for b in &batch.moves[(i + 1)..] {
            let end_dist = (a.end.x_um - b.end.x_um).hypot(a.end.y_um - b.end.y_um);
            if end_dist <= COORD_EPS {
                violations.push(AodViolation::DestinationCollision {
                    atom_a: a.atom,
                    atom_b: b.atom,
                    coord: a.end,
                });
            }

            if let Some(min_sp) = aod.min_spacing_um {
                let start_dist = (a.start.x_um - b.start.x_um).hypot(a.start.y_um - b.start.y_um);
                if start_dist + COORD_EPS < min_sp {
                    violations.push(AodViolation::MinSpacingViolated {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        distance_um: start_dist,
                        min_spacing_um: min_sp,
                        endpoint: "start".to_string(),
                    });
                }
                if end_dist + COORD_EPS < min_sp {
                    violations.push(AodViolation::MinSpacingViolated {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        distance_um: end_dist,
                        min_spacing_um: min_sp,
                        endpoint: "end".to_string(),
                    });
                }
            }

            if check_row_order {
                let sy_diff = a.start.y_um - b.start.y_um;
                let ey_diff = a.end.y_um - b.end.y_um;
                let sy_eq = sy_diff.abs() <= COORD_EPS;
                let ey_eq = ey_diff.abs() <= COORD_EPS;
                if (sy_diff < -COORD_EPS && ey_diff > COORD_EPS)
                    || (sy_diff > COORD_EPS && ey_diff < -COORD_EPS)
                {
                    violations.push(AodViolation::RowCrossing {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        start_y_a: a.start.y_um,
                        start_y_b: b.start.y_um,
                        end_y_a: a.end.y_um,
                        end_y_b: b.end.y_um,
                    });
                } else if sy_eq && !ey_eq {
                    violations.push(AodViolation::RowMergeOrSplit {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        reason: "row split".to_string(),
                    });
                } else if !sy_eq && ey_eq {
                    violations.push(AodViolation::RowMergeOrSplit {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        reason: "row merge".to_string(),
                    });
                }
            }

            if check_col_order {
                let sx_diff = a.start.x_um - b.start.x_um;
                let ex_diff = a.end.x_um - b.end.x_um;
                let sx_eq = sx_diff.abs() <= COORD_EPS;
                let ex_eq = ex_diff.abs() <= COORD_EPS;
                if (sx_diff < -COORD_EPS && ex_diff > COORD_EPS)
                    || (sx_diff > COORD_EPS && ex_diff < -COORD_EPS)
                {
                    violations.push(AodViolation::ColumnCrossing {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        start_x_a: a.start.x_um,
                        start_x_b: b.start.x_um,
                        end_x_a: a.end.x_um,
                        end_x_b: b.end.x_um,
                    });
                } else if sx_eq && !ex_eq {
                    violations.push(AodViolation::ColumnMergeOrSplit {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        reason: "column split".to_string(),
                    });
                } else if !sx_eq && ex_eq {
                    violations.push(AodViolation::ColumnMergeOrSplit {
                        atom_a: a.atom,
                        atom_b: b.atom,
                        reason: "column merge".to_string(),
                    });
                }
            }
        }
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// Independently validates an entire [`ShuttlingPlan`] against `target`'s
/// [`crate::target::ZonedArchitecture`] (`ADR-0013`).
pub fn validate_shuttling_plan(
    plan: &ShuttlingPlan,
    target: &Target,
) -> Result<(), Vec<AodViolation>> {
    let Some(zoned) = target.zoned_architecture() else {
        return Err(vec![AodViolation::NotZonedTarget {
            target: target.name().to_string(),
        }]);
    };
    let Some(aod) = zoned.aod.as_ref() else {
        return Err(vec![AodViolation::PlanInvariantViolation {
            reason: format!(
                "target '{}' zoned_architecture lacks AOD constraints",
                target.name()
            ),
        }]);
    };

    let mut violations = Vec::new();
    let mut atom_positions: BTreeMap<LogicalQubitId, SiteCoordinate> = BTreeMap::new();
    let mut atom_sites = plan.initial_placement.clone();

    // Check initial placement bijectivity and coordinates.
    let mut used_sites = BTreeSet::new();
    for (&atom, &site) in &plan.initial_placement {
        if !used_sites.insert(site) {
            violations.push(AodViolation::PlanInvariantViolation {
                reason: format!("duplicate initial physical site {site}"),
            });
        }
        if let Some(&coord) = zoned.site_coordinates.get(&site) {
            atom_positions.insert(atom, coord);
        } else {
            violations.push(AodViolation::InvalidCoordinate {
                atom,
                reason: format!("missing site coordinate for initial site {site}"),
            });
        }
    }

    let mut counted_moves = 0usize;
    let mut counted_batches = 0usize;

    for stage in &plan.stages {
        for batch in &stage.batches {
            counted_batches += 1;
            counted_moves += batch.moves.len();

            if let Err(mut batch_errs) = validate_aod_batch(batch, aod, &atom_positions) {
                violations.append(&mut batch_errs);
            }

            // Check declared zone bounds for every move endpoint.
            for m in &batch.moves {
                if let Some(fz) = zoned.zones.get(&m.from_zone) {
                    if let Some(rect) = fz.bounds {
                        if !rect.contains(m.start) {
                            violations.push(AodViolation::ZoneBoundsViolated {
                                atom: m.atom,
                                zone_id: m.from_zone,
                                coord: m.start,
                            });
                        }
                    }
                } else {
                    violations.push(AodViolation::PlanInvariantViolation {
                        reason: format!("move references unknown from_zone {}", m.from_zone),
                    });
                }

                if let Some(tz) = zoned.zones.get(&m.to_zone) {
                    if let Some(rect) = tz.bounds {
                        if !rect.contains(m.end) {
                            violations.push(AodViolation::ZoneBoundsViolated {
                                atom: m.atom,
                                zone_id: m.to_zone,
                                coord: m.end,
                            });
                        }
                    }
                } else {
                    violations.push(AodViolation::PlanInvariantViolation {
                        reason: format!("move references unknown to_zone {}", m.to_zone),
                    });
                }

                atom_positions.insert(m.atom, m.end);
                atom_sites.insert(m.atom, m.to_site);
            }

            // Check zone capacities after this batch.
            let mut zone_occ: BTreeMap<ZoneId, usize> = BTreeMap::new();
            for &site in atom_sites.values() {
                if let Some(zid) = zoned.zone_of(site) {
                    *zone_occ.entry(zid).or_insert(0) += 1;
                }
            }
            for (&zid, &occ) in &zone_occ {
                if let Some(cap) = zoned.zones[&zid].capacity {
                    if occ > cap {
                        violations.push(AodViolation::ZoneCapacityExceeded {
                            zone_id: zid,
                            occupancy: occ,
                            capacity: cap,
                        });
                    }
                }
            }
        }

        // Verify stage placement bijection matches tracked sites.
        if stage.placement_after != atom_sites {
            violations.push(AodViolation::PlanInvariantViolation {
                reason: format!(
                    "stage {} placement_after does not match tracked moves",
                    stage.stage_index
                ),
            });
        }
    }

    if atom_sites != plan.final_placement {
        violations.push(AodViolation::PlanInvariantViolation {
            reason: "final_placement does not match tracked final atom positions".to_string(),
        });
    }
    if counted_moves != plan.total_moves {
        violations.push(AodViolation::PlanInvariantViolation {
            reason: format!(
                "total_moves mismatch: plan reports {}, actual {counted_moves}",
                plan.total_moves
            ),
        });
    }
    if counted_batches != plan.total_batches {
        violations.push(AodViolation::PlanInvariantViolation {
            reason: format!(
                "total_batches mismatch: plan reports {}, actual {counted_batches}",
                plan.total_batches
            ),
        });
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}
