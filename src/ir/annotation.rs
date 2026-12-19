//! Timing-region (`BoxOp`) and stretch-delay annotations for QccIR (ADR-0010).
//!
//! Enforces strict structural equality across duration unit, numeric value,
//! stretch identifier/weight, and all metadata attributes so timing regions with
//! distinct units (e.g. `100 ns` vs `100 dt`) or attributes never compare equal.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Duration unit for QccIR timing-region and delay annotations.
///
/// Named `IrDurationUnit` to remain distinct from [`crate::target::timing::DurationUnit`]
/// at the crate root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum IrDurationUnit {
    /// Absolute nanoseconds (`ns`).
    Ns,
    /// Hardware sample / clock steps (`dt`).
    Dt,
}

impl fmt::Display for IrDurationUnit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ns => write!(f, "ns"),
            Self::Dt => write!(f, "dt"),
        }
    }
}

/// Duration specification attached to a [`BoxAnnotation`].
///
/// Uses strict structural equality: `Fixed(100.0, Ns) != Fixed(100.0, Dt)` and
/// `Fixed(...) != Stretch(...)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DurationSpec {
    /// Fixed positive duration with explicit time unit.
    Fixed {
        /// Finite strictly positive duration value (`> 0.0`).
        value: f64,
        /// Explicit duration unit (`Ns` or `Dt`).
        unit: IrDurationUnit,
    },
    /// Symbolic elastic stretch duration resolved during scheduling.
    Stretch {
        /// Non-empty unique stretch identifier within the circuit.
        id: String,
        /// Finite strictly positive relative stretch weight (`> 0.0`).
        weight: f64,
    },
}

impl DurationSpec {
    /// Constructs a fixed duration specification.
    pub fn fixed(value: f64, unit: IrDurationUnit) -> Self {
        Self::Fixed { value, unit }
    }

    /// Constructs a stretch duration specification.
    pub fn stretch(id: impl Into<String>, weight: f64) -> Self {
        Self::Stretch {
            id: id.into(),
            weight,
        }
    }

    /// Validates that fixed durations are finite and strictly positive, and
    /// stretch durations have a non-empty identifier and finite strictly positive weight.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Fixed { value, unit } => {
                if !value.is_finite() || *value <= 0.0 {
                    return Err(format!(
                        "fixed duration must be finite and > 0.0, got {value} {unit}"
                    ));
                }
                Ok(())
            }
            Self::Stretch { id, weight } => {
                if id.trim().is_empty() {
                    return Err("stretch duration id cannot be empty".to_string());
                }
                if !weight.is_finite() || *weight <= 0.0 {
                    return Err(format!(
                        "stretch weight for '{id}' must be finite and > 0.0, got {weight}"
                    ));
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for DurationSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed { value, unit } => write!(f, "{value}{unit}"),
            Self::Stretch { id, weight } => write!(f, "stretch({id}, w={weight})"),
        }
    }
}

/// Annotation describing an opaque timing region (`BoxOp`) or stretch-delay boundary.
///
/// Equality compares `label`, `duration` (both numeric value and unit, or stretch id/weight),
/// and every entry in `attributes` (avoiding the classic Qiskit 2.1 `BoxOp` equality bug).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoxAnnotation {
    /// Semantic label for this box or delay region (e.g. `"dd_xy4"`, `"delay"`).
    pub label: String,
    /// Optional fixed or elastic duration specification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<DurationSpec>,
    /// Deterministic sorted metadata key-value attributes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, String>,
}

impl BoxAnnotation {
    /// Creates a new box annotation with the given label and no duration or attributes.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            duration: None,
            attributes: BTreeMap::new(),
        }
    }

    /// Attaches a [`DurationSpec`] to this annotation.
    pub fn with_duration(mut self, duration: DurationSpec) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Inserts a key-value metadata attribute.
    pub fn with_attribute(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attributes.insert(key.into(), value.into());
        self
    }

    /// Validates this annotation's duration specification, if present.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(dur) = &self.duration {
            dur.validate()?;
        }
        Ok(())
    }
}

impl fmt::Display for BoxAnnotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "box[{}]", self.label)?;
        if let Some(dur) = &self.duration {
            write!(f, "({dur})")?;
        }
        if !self.attributes.is_empty() {
            write!(f, " {{")?;
            for (i, (k, v)) in self.attributes.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{k}={v}")?;
            }
            write!(f, "}}")?;
        }
        Ok(())
    }
}
