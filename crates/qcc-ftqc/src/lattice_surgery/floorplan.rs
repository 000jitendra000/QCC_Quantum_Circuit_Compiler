//! 2D lattice-surgery patch floorplans for rotated surface and color codes
//! (`ADR-0015`, `V4-S08.P131.T01`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::error::FtqcError;

/// 2D integer coordinate on the logical tile grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GridCoord {
    /// Zero-based row index (increasing South).
    pub row: usize,
    /// Zero-based column index (increasing East).
    pub col: usize,
}

impl GridCoord {
    /// Creates a new grid coordinate.
    #[inline]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }

    /// Manhattan distance `|r1 - r2| + |c1 - c2|`.
    #[inline]
    pub const fn manhattan(self, other: Self) -> usize {
        self.row.abs_diff(other.row) + self.col.abs_diff(other.col)
    }

    /// Returns the in-bounds 4-neighbor in direction `dir`, if any.
    #[inline]
    pub fn step(self, dir: EdgeDir, rows: usize, cols: usize) -> Option<Self> {
        match dir {
            EdgeDir::North => self.row.checked_sub(1).map(|r| Self::new(r, self.col)),
            EdgeDir::South => (self.row + 1 < rows).then_some(Self::new(self.row + 1, self.col)),
            EdgeDir::West => self.col.checked_sub(1).map(|c| Self::new(self.row, c)),
            EdgeDir::East => (self.col + 1 < cols).then_some(Self::new(self.row, self.col + 1)),
        }
    }

    /// Returns all in-bounds `(direction, neighbor)` pairs in deterministic order.
    pub fn neighbors(self, rows: usize, cols: usize) -> Vec<(EdgeDir, Self)> {
        let mut out = Vec::with_capacity(4);
        for dir in EdgeDir::ALL {
            if let Some(n) = self.step(dir, rows, cols) {
                out.push((dir, n));
            }
        }
        out
    }
}

/// Cardinal edge direction around a logical tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EdgeDir {
    /// Row - 1 edge.
    North,
    /// Row + 1 edge.
    South,
    /// Col + 1 edge.
    East,
    /// Col - 1 edge.
    West,
}

impl EdgeDir {
    /// All four cardinal directions in fixed deterministic order.
    pub const ALL: [EdgeDir; 4] = [Self::North, Self::South, Self::East, Self::West];

    /// Index into `[bool; 4]` boundary masks.
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::North => 0,
            Self::South => 1,
            Self::East => 2,
            Self::West => 3,
        }
    }
}

/// Logical QEC code family modeled by the 2D floorplan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CodeFamily {
    /// Rotated surface code: directional `X` and `Z` patch boundaries.
    Surface,
    /// 2D color code: all-Pauli (`X`, `Y`, `Z`) boundaries on every edge.
    Color,
}

/// Role assigned to each tile in the 2D floorplan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PatchKind {
    /// Logical data qubit patch.
    Data,
    /// Free routing ancilla corridor tile.
    RoutingAncilla,
    /// Magic-state distillation factory output tile.
    MagicStateFactory,
    /// Idle / blocked unavailable tile.
    Idle,
}

/// Boundary orientation metadata for a logical data patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataPatchSpec {
    /// Logical qubit ID hosted on this patch.
    pub logical_qubit: usize,
    /// Initial grid coordinate.
    pub coord: GridCoord,
    /// Code family (`Surface` or `Color`).
    pub code_family: CodeFamily,
    /// `[North, South, East, West]` edges exposing logical `X`.
    pub x_edges: [bool; 4],
    /// `[North, South, East, West]` edges exposing logical `Z`.
    pub z_edges: [bool; 4],
}

impl DataPatchSpec {
    /// Standard rotated surface patch: `North/South = Z`, `East/West = X`.
    pub const fn surface_standard(logical_qubit: usize, coord: GridCoord) -> Self {
        Self {
            logical_qubit,
            coord,
            code_family: CodeFamily::Surface,
            x_edges: [false, false, true, true],
            z_edges: [true, true, false, false],
        }
    }

    /// 90-degree rotated surface patch: `North/South = X`, `East/West = Z`.
    pub const fn surface_rotated(logical_qubit: usize, coord: GridCoord) -> Self {
        Self {
            logical_qubit,
            coord,
            code_family: CodeFamily::Surface,
            x_edges: [true, true, false, false],
            z_edges: [false, false, true, true],
        }
    }

    /// Color-code patch: all 4 edges expose both `X` and `Z` (and therefore `Y`).
    pub const fn color(logical_qubit: usize, coord: GridCoord) -> Self {
        Self {
            logical_qubit,
            coord,
            code_family: CodeFamily::Color,
            x_edges: [true, true, true, true],
            z_edges: [true, true, true, true],
        }
    }

    /// Returns a copy placed at `new_coord`.
    #[inline]
    pub const fn moved_to(self, new_coord: GridCoord) -> Self {
        Self {
            coord: new_coord,
            ..self
        }
    }

    /// Returns `true` iff `dir` exposes logical `X`.
    #[inline]
    pub const fn exposes_x(self, dir: EdgeDir) -> bool {
        self.x_edges[dir.index()]
    }

    /// Returns `true` iff `dir` exposes logical `Z`.
    #[inline]
    pub const fn exposes_z(self, dir: EdgeDir) -> bool {
        self.z_edges[dir.index()]
    }
}

/// Custom JSON-friendly serializer for `BTreeMap<GridCoord, PatchKind>` using `"row,col"` keys.
mod tile_map_serde {
    use std::collections::BTreeMap;

    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{GridCoord, PatchKind};

    pub fn serialize<S>(
        map: &BTreeMap<GridCoord, PatchKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let string_map: BTreeMap<String, PatchKind> = map
            .iter()
            .map(|(coord, &kind)| (format!("{},{}", coord.row, coord.col), kind))
            .collect();
        string_map.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<BTreeMap<GridCoord, PatchKind>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let string_map = BTreeMap::<String, PatchKind>::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for (key, kind) in string_map {
            let mut parts = key.split(',');
            let r_str = parts
                .next()
                .ok_or_else(|| D::Error::custom(format!("invalid tile key '{key}'")))?;
            let c_str = parts
                .next()
                .ok_or_else(|| D::Error::custom(format!("invalid tile key '{key}'")))?;
            if parts.next().is_some() {
                return Err(D::Error::custom(format!("invalid tile key '{key}'")));
            }
            let row = r_str
                .parse::<usize>()
                .map_err(|e| D::Error::custom(format!("bad row in '{key}': {e}")))?;
            let col = c_str
                .parse::<usize>()
                .map_err(|e| D::Error::custom(format!("bad col in '{key}': {e}")))?;
            out.insert(GridCoord::new(row, col), kind);
        }
        Ok(out)
    }
}

/// Complete deterministic 2D lattice-surgery floorplan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatticeFloorplan {
    /// Human-readable floorplan identifier.
    pub name: String,
    /// Number of tile rows.
    pub rows: usize,
    /// Number of tile columns.
    pub cols: usize,
    /// Default code family of data patches.
    pub code_family: CodeFamily,
    /// Explicit role of every `(row, col)` tile in deterministic order.
    #[serde(with = "tile_map_serde")]
    pub tiles: BTreeMap<GridCoord, PatchKind>,
    /// Logical qubit -> data patch metadata.
    pub data_patches: BTreeMap<usize, DataPatchSpec>,
    /// Ordered magic-state factory tile coordinates.
    pub factory_coords: Vec<GridCoord>,
}

impl LatticeFloorplan {
    /// Builds a compact single-row data floorplan (`3 x (2*n + 3)`) with full 4-side routing
    /// corridors around every logical data patch and 1 magic-state factory on the East edge.
    pub fn compact(num_qubits: usize, code_family: CodeFamily) -> Result<Self, FtqcError> {
        if num_qubits == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "floorplan requires at least 1 logical qubit".to_string(),
            ));
        }
        let rows = 3usize;
        let cols = 2 * num_qubits + 3;
        let mut tiles = BTreeMap::new();
        for r in 0..rows {
            for c in 0..cols {
                tiles.insert(GridCoord::new(r, c), PatchKind::RoutingAncilla);
            }
        }
        let mut data_patches = BTreeMap::new();
        for q in 0..num_qubits {
            let coord = GridCoord::new(1, 2 * q + 1);
            tiles.insert(coord, PatchKind::Data);
            let spec = match code_family {
                CodeFamily::Surface => DataPatchSpec::surface_standard(q, coord),
                CodeFamily::Color => DataPatchSpec::color(q, coord),
            };
            data_patches.insert(q, spec);
        }
        let factory = GridCoord::new(1, cols - 1);
        tiles.insert(factory, PatchKind::MagicStateFactory);

        let fp = Self {
            name: format!("compact_{num_qubits}q_{code_family:?}"),
            rows,
            cols,
            code_family,
            tiles,
            data_patches,
            factory_coords: vec![factory],
        };
        fp.validate()?;
        Ok(fp)
    }

    /// Builds a two-row standard floorplan (`5 x (2*ceil(n/2) + 3)`) with full 4-side routing
    /// corridors and up to 2 magic-state factories for higher concurrent `VDP` throughput.
    pub fn standard(num_qubits: usize, code_family: CodeFamily) -> Result<Self, FtqcError> {
        if num_qubits == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "floorplan requires at least 1 logical qubit".to_string(),
            ));
        }
        let data_cols = num_qubits.div_ceil(2).max(1);
        let rows = 5usize;
        let cols = 2 * data_cols + 3;
        let mut tiles = BTreeMap::new();
        for r in 0..rows {
            for c in 0..cols {
                tiles.insert(GridCoord::new(r, c), PatchKind::RoutingAncilla);
            }
        }
        let mut data_patches = BTreeMap::new();
        for q in 0..num_qubits {
            let row = if q % 2 == 0 { 1 } else { 3 };
            let col = 2 * (q / 2) + 1;
            let coord = GridCoord::new(row, col);
            tiles.insert(coord, PatchKind::Data);
            let spec = match code_family {
                CodeFamily::Surface => DataPatchSpec::surface_standard(q, coord),
                CodeFamily::Color => DataPatchSpec::color(q, coord),
            };
            data_patches.insert(q, spec);
        }
        let mut factory_coords = vec![GridCoord::new(1, cols - 1)];
        tiles.insert(factory_coords[0], PatchKind::MagicStateFactory);
        if num_qubits >= 2 {
            let f2 = GridCoord::new(3, cols - 1);
            tiles.insert(f2, PatchKind::MagicStateFactory);
            factory_coords.push(f2);
        }

        let fp = Self {
            name: format!("standard_{num_qubits}q_{code_family:?}"),
            rows,
            cols,
            code_family,
            tiles,
            data_patches,
            factory_coords,
        };
        fp.validate()?;
        Ok(fp)
    }

    /// Total tile count (`rows * cols`).
    #[inline]
    pub const fn total_tiles(&self) -> usize {
        self.rows * self.cols
    }

    /// Validates bounds, non-overlapping patch coordinates, and role consistency fail-closed.
    pub fn validate(&self) -> Result<(), FtqcError> {
        if self.rows == 0 || self.cols == 0 {
            return Err(FtqcError::LatticeSurgeryError(
                "floorplan dimensions must be >= 1".to_string(),
            ));
        }
        if self.tiles.len() != self.rows * self.cols {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "tile map has {} entries, expected {}",
                self.tiles.len(),
                self.rows * self.cols
            )));
        }
        for &coord in self.tiles.keys() {
            if coord.row >= self.rows || coord.col >= self.cols {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "tile {coord:?} out of bounds ({}x{})",
                    self.rows, self.cols
                )));
            }
        }
        let mut seen_data = BTreeSet::new();
        for (&q, spec) in &self.data_patches {
            if q != spec.logical_qubit {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "data_patches key {q} mismatches logical_qubit {}",
                    spec.logical_qubit
                )));
            }
            if spec.coord.row >= self.rows || spec.coord.col >= self.cols {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "data patch q{q} at {:?} out of bounds",
                    spec.coord
                )));
            }
            if !seen_data.insert(spec.coord) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "overlapping data patches at {:?}",
                    spec.coord
                )));
            }
            if self.tiles.get(&spec.coord) != Some(&PatchKind::Data) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "data patch q{q} at {:?} is not marked PatchKind::Data",
                    spec.coord
                )));
            }
        }
        let data_tile_count = self
            .tiles
            .values()
            .filter(|&&k| k == PatchKind::Data)
            .count();
        if data_tile_count != self.data_patches.len() {
            return Err(FtqcError::LatticeSurgeryError(format!(
                "floorplan marks {data_tile_count} Data tiles but defines {} data_patches",
                self.data_patches.len()
            )));
        }
        let mut seen_fac = BTreeSet::new();
        for &fc in &self.factory_coords {
            if !seen_fac.insert(fc) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "duplicate factory coordinate {fc:?}"
                )));
            }
            if self.tiles.get(&fc) != Some(&PatchKind::MagicStateFactory) {
                return Err(FtqcError::LatticeSurgeryError(format!(
                    "factory coordinate {fc:?} is not marked PatchKind::MagicStateFactory"
                )));
            }
        }
        Ok(())
    }
}
