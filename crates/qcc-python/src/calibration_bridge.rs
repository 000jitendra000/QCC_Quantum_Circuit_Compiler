//! Calibration ingestion bridge for `crates/qcc-python/` (`V4-S03.P101`).
//!
//! Converts structured Python calibration dictionaries (produced by `target_bridge.py` or
//! directly by callers) into validated QCC [`TargetCalibration`], optional [`TimingModel`],
//! and [`Provenance`] records while strictly enforcing the Explicit Unknown Principle:
//! absent/`None` metrics remain `None` / `MetricValue::Absent`, never coerced to `0.0`.

use std::collections::BTreeSet;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use qcc::target::{
    MetricKind, MetricValue, OperationDuration, PhysicalQubitId, Provenance, QubitCalibration,
    Target, TargetCalibration, TargetOpId, TimingModel, TupleCalibration,
};

/// Parsed calibration attachment ready to be applied to a QCC [`Target`].
pub struct ParsedCalibration {
    pub calibration: TargetCalibration,
    pub timing: Option<TimingModel>,
    pub provenance: Option<Provenance>,
}

fn extract_opt_f64(dict: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<f64>> {
    match dict.get_item(key)? {
        None => Ok(None),
        Some(obj) if obj.is_none() => Ok(None),
        Some(obj) => {
            let val: f64 = obj.extract().map_err(|_| {
                PyValueError::new_err(format!("calibration field '{key}' must be float or None"))
            })?;
            if !val.is_finite() {
                return Err(PyValueError::new_err(format!(
                    "calibration field '{key}' must be finite, got {val}"
                )));
            }
            Ok(Some(val))
        }
    }
}

fn extract_opt_string(dict: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<String>> {
    match dict.get_item(key)? {
        None => Ok(None),
        Some(obj) if obj.is_none() => Ok(None),
        Some(obj) => {
            let s: String = obj.extract().map_err(|_| {
                PyValueError::new_err(format!("calibration field '{key}' must be str or None"))
            })?;
            if s.trim().is_empty() {
                Ok(None)
            } else {
                Ok(Some(s))
            }
        }
    }
}

fn validate_probability(val: f64, context: &str) -> PyResult<()> {
    if !val.is_finite() || !(0.0..=1.0).contains(&val) {
        return Err(PyValueError::new_err(format!(
            "invalid {context}: {val} (expected finite value in [0.0, 1.0])"
        )));
    }
    Ok(())
}

fn validate_positive(val: f64, context: &str) -> PyResult<()> {
    if !val.is_finite() || val <= 0.0 {
        return Err(PyValueError::new_err(format!(
            "invalid {context}: {val} (expected finite value > 0.0)"
        )));
    }
    Ok(())
}

fn validate_non_negative(val: f64, context: &str) -> PyResult<()> {
    if !val.is_finite() || val < 0.0 {
        return Err(PyValueError::new_err(format!(
            "invalid {context}: {val} (expected finite value >= 0.0)"
        )));
    }
    Ok(())
}

/// Parses a Python calibration dictionary into validated QCC calibration/timing structures.
///
/// Expected optional keys:
/// - `source: str | None`
/// - `timestamp_utc: str | None`
/// - `qubits: dict[int, dict[str, float | None]]` (`t1_us`, `t2_us`, `readout_error`,
///   `readout_duration_ns`, `frequency_ghz` / `frequency_hz`)
/// - `tuples: list[dict[str, Any]]` (`op`, `qubits`, `duration_ns`, `error`)
/// - `zz_crosstalk_hz: dict[tuple[int, int], float]`
pub fn parse_calibration_dict(
    cal_obj: &Bound<'_, PyAny>,
    num_physical_qubits: usize,
    declared_ops: &BTreeSet<TargetOpId>,
) -> PyResult<ParsedCalibration> {
    let dict = cal_obj
        .cast::<PyDict>()
        .map_err(|_| PyValueError::new_err("calibration must be a dict or None"))?;

    let source = extract_opt_string(dict, "source")?;
    let timestamp_utc = extract_opt_string(dict, "timestamp_utc")?;
    let provenance = source.map(|src| {
        let mut p = Provenance::new(src);
        if let Some(ts) = timestamp_utc {
            p = p.with_timestamp(ts);
        }
        p
    });
    let metric_kind = provenance.as_ref().map(|_| MetricKind::Measured);

    let mut cal = TargetCalibration::new();
    let mut timing = TimingModel::new();
    let mut has_any_timing = false;

    if let Some(qubits_obj) = dict.get_item("qubits")? {
        if !qubits_obj.is_none() {
            let q_dict = qubits_obj
                .cast::<PyDict>()
                .map_err(|_| PyValueError::new_err("calibration['qubits'] must be a dict"))?;
            for (k, v) in q_dict.iter() {
                let q_idx: usize = k.extract().map_err(|_| {
                    PyValueError::new_err("calibration['qubits'] keys must be non-negative ints")
                })?;
                if q_idx >= num_physical_qubits {
                    return Err(PyValueError::new_err(format!(
                        "calibration qubit index {q_idx} out of bounds for {num_physical_qubits} physical qubits"
                    )));
                }
                let q_entry = v.cast::<PyDict>().map_err(|_| {
                    PyValueError::new_err(format!("calibration['qubits'][{q_idx}] must be a dict"))
                })?;

                let t1_us = extract_opt_f64(q_entry, "t1_us")?;
                let t2_us = extract_opt_f64(q_entry, "t2_us")?;
                let readout_error = extract_opt_f64(q_entry, "readout_error")?;
                let readout_duration_ns = extract_opt_f64(q_entry, "readout_duration_ns")?;
                let frequency_ghz = match extract_opt_f64(q_entry, "frequency_ghz")? {
                    Some(ghz) => Some(ghz),
                    None => extract_opt_f64(q_entry, "frequency_hz")?.map(|hz| hz * 1e-9),
                };

                if let Some(t1) = t1_us {
                    validate_positive(t1, &format!("t1_us on qubit {q_idx}"))?;
                }
                if let Some(t2) = t2_us {
                    validate_positive(t2, &format!("t2_us on qubit {q_idx}"))?;
                }
                if let Some(ro_err) = readout_error {
                    validate_probability(ro_err, &format!("readout_error on qubit {q_idx}"))?;
                }
                if let Some(ro_dur) = readout_duration_ns {
                    validate_non_negative(
                        ro_dur,
                        &format!("readout_duration_ns on qubit {q_idx}"),
                    )?;
                }
                if let Some(freq) = frequency_ghz {
                    validate_positive(freq, &format!("frequency_ghz on qubit {q_idx}"))?;
                }

                let pid = PhysicalQubitId::new(q_idx as u32);
                let has_val = t1_us.is_some()
                    || t2_us.is_some()
                    || readout_error.is_some()
                    || readout_duration_ns.is_some()
                    || frequency_ghz.is_some();
                if has_val {
                    let qcal = QubitCalibration {
                        t1: t1_us,
                        t2: t2_us,
                        readout_error,
                        readout_duration: readout_duration_ns,
                        frequency: frequency_ghz,
                        provenance: provenance.clone(),
                        metric_kind,
                    };
                    cal.set_qubit(pid, qcal);
                }

                if let Some(ro_dur) = readout_duration_ns {
                    if declared_ops.contains(&TargetOpId::new("measure")) {
                        timing.set_tuple_duration(
                            "measure",
                            [pid],
                            OperationDuration::known_ns(ro_dur),
                        );
                        has_any_timing = true;
                    }
                }
            }
        }
    }

    if let Some(tuples_obj) = dict.get_item("tuples")? {
        if !tuples_obj.is_none() {
            let entries: Vec<Bound<'_, PyAny>> = tuples_obj
                .try_iter()
                .map_err(|_| PyValueError::new_err("calibration['tuples'] must be iterable"))?
                .collect::<PyResult<_>>()?;
            for (idx, item) in entries.iter().enumerate() {
                let t_dict = item.cast::<PyDict>().map_err(|_| {
                    PyValueError::new_err(format!("calibration['tuples'][{idx}] must be a dict"))
                })?;
                let raw_op: String = t_dict
                    .get_item("op")?
                    .ok_or_else(|| {
                        PyValueError::new_err(format!(
                            "calibration['tuples'][{idx}] missing required 'op' key"
                        ))
                    })?
                    .extract()
                    .map_err(|_| {
                        PyValueError::new_err(format!(
                            "calibration['tuples'][{idx}]['op'] must be str"
                        ))
                    })?;
                let op_name = raw_op.trim().to_ascii_lowercase();

                let raw_qubits: Vec<usize> = t_dict
                    .get_item("qubits")?
                    .ok_or_else(|| {
                        PyValueError::new_err(format!(
                            "calibration['tuples'][{idx}] missing required 'qubits' key"
                        ))
                    })?
                    .extract()
                    .map_err(|_| {
                        PyValueError::new_err(format!(
                            "calibration['tuples'][{idx}]['qubits'] must be list[int]"
                        ))
                    })?;
                for &q in &raw_qubits {
                    if q >= num_physical_qubits {
                        return Err(PyValueError::new_err(format!(
                            "calibration tuple '{op_name}' qubit {q} out of bounds for {num_physical_qubits} physical qubits"
                        )));
                    }
                }

                let duration_ns = extract_opt_f64(t_dict, "duration_ns")?;
                let error = extract_opt_f64(t_dict, "error")?;

                // Validate bounds even for non-native operations so malformed inputs fail closed.
                if let Some(dur) = duration_ns {
                    validate_non_negative(
                        dur,
                        &format!("duration_ns for '{op_name}' {raw_qubits:?}"),
                    )?;
                }
                if let Some(err) = error {
                    validate_probability(err, &format!("error for '{op_name}' {raw_qubits:?}"))?;
                }

                let op_id = TargetOpId::new(&op_name);
                if !declared_ops.contains(&op_id) {
                    continue;
                }

                let pids: Vec<PhysicalQubitId> = raw_qubits
                    .iter()
                    .map(|&q| PhysicalQubitId::new(q as u32))
                    .collect();

                if duration_ns.is_some() || error.is_some() {
                    let mut tcal = TupleCalibration::new();
                    if let Some(dur) = duration_ns {
                        tcal = tcal.with_duration(dur);
                    }
                    if let Some(err) = error {
                        tcal = tcal.with_error(err);
                    }
                    if let Some(prov) = &provenance {
                        tcal = tcal.with_provenance(prov.clone());
                    }
                    if let Some(kind) = metric_kind {
                        tcal = tcal.with_metric_kind(kind);
                    }
                    cal.set_tuple(op_id.clone(), pids.iter().copied(), tcal);
                }

                if let Some(dur) = duration_ns {
                    timing.set_tuple_duration(op_id, pids, OperationDuration::known_ns(dur));
                    has_any_timing = true;
                }
            }
        }
    }

    if let Some(xt_obj) = dict.get_item("zz_crosstalk_hz")? {
        if !xt_obj.is_none() {
            let xt_dict = xt_obj.cast::<PyDict>().map_err(|_| {
                PyValueError::new_err("calibration['zz_crosstalk_hz'] must be a dict")
            })?;
            for (k, v) in xt_dict.iter() {
                if v.is_none() {
                    continue;
                }
                let (a, b): (usize, usize) = k.extract().map_err(|_| {
                    PyValueError::new_err(
                        "calibration['zz_crosstalk_hz'] keys must be (int, int) pairs",
                    )
                })?;
                if a == b {
                    return Err(PyValueError::new_err(format!(
                        "zz_crosstalk_hz self-pair ({a}, {b}) is invalid"
                    )));
                }
                if a >= num_physical_qubits || b >= num_physical_qubits {
                    return Err(PyValueError::new_err(format!(
                        "zz_crosstalk_hz pair ({a}, {b}) out of bounds for {num_physical_qubits} physical qubits"
                    )));
                }
                let hz: f64 = v
                    .extract()
                    .map_err(|_| PyValueError::new_err("zz_crosstalk_hz values must be float"))?;
                if !hz.is_finite() {
                    return Err(PyValueError::new_err(format!(
                        "zz_crosstalk_hz value for ({a}, {b}) must be finite, got {hz}"
                    )));
                }
                let metric = if let Some(prov) = &provenance {
                    MetricValue::Measured {
                        value: hz,
                        provenance: prov.clone(),
                    }
                } else {
                    MetricValue::Estimated {
                        value: hz,
                        provenance: None,
                    }
                };
                cal.set_zz_crosstalk(
                    PhysicalQubitId::new(a as u32),
                    PhysicalQubitId::new(b as u32),
                    metric,
                );
            }
        }
    }

    Ok(ParsedCalibration {
        calibration: cal,
        timing: has_any_timing.then_some(timing),
        provenance,
    })
}

/// Attaches an optional parsed Python calibration dictionary to `target` and re-validates it.
pub fn attach_optional_calibration(
    target: &mut Target,
    calibration: Option<&Bound<'_, PyAny>>,
) -> PyResult<()> {
    let Some(cal_obj) = calibration else {
        return Ok(());
    };
    if cal_obj.is_none() {
        return Ok(());
    }

    let declared_ops: BTreeSet<TargetOpId> = target.operations.keys().cloned().collect();
    let parsed = parse_calibration_dict(cal_obj, target.num_qubits, &declared_ops)?;
    target.calibration = Some(parsed.calibration);
    if let Some(timing) = parsed.timing {
        target.timing = Some(timing);
    }
    if let Some(prov) = parsed.provenance {
        target.provenance = Some(prov);
    }

    target
        .validate()
        .map_err(|e| PyValueError::new_err(format!("invalid target calibration: {e}")))?;
    Ok(())
}
