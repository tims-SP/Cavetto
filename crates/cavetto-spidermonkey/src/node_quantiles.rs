//! Weighted Harrell–Davis quantiles for Node's histogram.qrde().
//! Spec: docs/specs/node-compat.md. Runs on the existing bounded task pool.
use super::node_binary::{empty, TaskResult};
use serde_json::{json, Value};
use statrs::distribution::{Binomial, DiscreteCDF};
use statrs::function::{
    beta::{checked_beta_reg, ln_beta},
    erf::erfc,
};
use std::f64::consts::{PI, SQRT_2};

const INVALID: &str = "ERR_INVALID_ARG_VALUE: invalid distribution";

pub(super) fn ranks(args: &Value) -> TaskResult {
    let count = args[0].as_u64().ok_or(INVALID)?;
    let p = args[1].as_f64().ok_or(INVALID)?;
    let confidence = args[2].as_f64().ok_or(INVALID)?;
    let distribution = Binomial::new(p, count).map_err(|_| INVALID)?;
    let tail = (1.0 - confidence) / 2.0;
    let search = |upper: bool| {
        let mut lo = 0;
        let mut hi = count;
        while lo < hi {
            let middle = lo + (hi - lo) / 2;
            let right = if upper {
                distribution.cdf(middle) < 1.0 - tail
            } else {
                distribution.cdf(middle) <= tail
            };
            if right {
                lo = middle + 1;
            } else {
                hi = middle;
            }
        }
        lo
    };
    empty(json!([
        search(false),
        count.min(search(true).saturating_add(1))
    ]))
}

struct Cell {
    end: u64,
    count: u64,
    lower: f64,
    upper: f64,
}

// Integrate both probability and x(1-x) times density at the cell boundary.
// A second-order Edgeworth expansion avoids loss of precision for large
// shape parameters. Evaluate the upper tail directly by reflection.
fn boundary(a: f64, b: f64, x: f64, log_norm: f64) -> (f64, f64) {
    if x <= 0.0 {
        return (0.0, 0.0);
    }
    if x >= 1.0 {
        return (1.0, 0.0);
    }
    let n = a + b;
    let mu = a / n;
    let sd = (mu * (1.0 - mu) / (n + 1.0)).sqrt();
    let z = (x - mu) / sd;
    if a * b / n < 25_000.0 {
        let front = (a * x.ln() + b * (-x).ln_1p() - log_norm).exp();
        let cdf = checked_beta_reg(a, b, x).unwrap_or(0.0);
        return (cdf.clamp(0.0, 1.0), front);
    }
    let normal = 0.5 * erfc(-z / SQRT_2);
    if z.abs() >= 8.0 {
        return (normal, 0.0);
    }
    let pdf = (-z * z / 2.0).exp() / (2.0 * PI).sqrt();
    let skew = 2.0 * (b - a) * (n + 1.0).sqrt() / ((n + 2.0) * (a * b).sqrt());
    let kurtosis =
        6.0 * ((a - b).powi(2) * (n + 1.0) / (a * b) - (n + 2.0)) / ((n + 2.0) * (n + 3.0));
    // Probabilists' Hermite polynomials.
    let mut h = [1.0; 7];
    h[1] = z;
    for k in 2..=6 {
        h[k] = z * h[k - 1] - (k - 1) as f64 * h[k - 2];
    }
    let correction =
        |i: usize| skew * h[i] / 6.0 + kurtosis * h[i + 1] / 24.0 + skew * skew * h[i + 3] / 72.0;
    let front = x * (1.0 - x) * pdf * (1.0 + correction(3)).max(0.0) / sd;
    ((normal - pdf * correction(2)).clamp(0.0, 1.0), front)
}

fn estimate(cells: &[Cell], total: u64, p: f64) -> f64 {
    let n = total as f64;
    let a = (n + 1.0) * p;
    let b = (n + 1.0) * (1.0 - p);
    let norm = ln_beta(a, b);
    let mut prev = 0.0;
    let mut survival = false;
    let mut last_front = 0.0;
    let mut quantile = 0.0;
    let spread = 12.0 * (p * (1.0 - p) / (n + 2.0)).sqrt();
    let start = if a * b / (a + b) >= 25_000.0 {
        cells.partition_point(|c| c.end as f64 / n < p - spread)
    } else {
        0
    };
    for cell in &cells[start..] {
        let rank = cell.end as f64 / n;
        let upper = rank > p;
        let (prob, front) = if upper {
            boundary(b, a, (total - cell.end) as f64 / n, norm)
        } else {
            boundary(a, b, rank, norm)
        };
        if upper && !survival {
            prev = 1.0 - prev;
            survival = true;
        }
        let mass = if upper { prev - prob } else { prob - prev };
        let mass = mass.max(0.0);
        prev = prob;
        if cell.upper == cell.lower {
            quantile += cell.lower * mass;
        } else {
            // Integrate the linear inverse CDF over just this bucket.
            let left = (cell.end - cell.count) as f64 / n;
            let width = cell.count as f64 / n;
            let moment = ((p - left) * mass + (last_front - front) / (n + 1.0)) / width;
            quantile += cell.lower * mass + (cell.upper - cell.lower) * moment.clamp(0.0, mass);
        }
        last_front = front;
        if survival && prob == 0.0 {
            break;
        }
    }
    quantile
}

pub(super) fn qrde(args: &Value, input: &[u8]) -> TaskResult {
    let ps = args[0].as_array().ok_or(INVALID)?;
    let mode = args[1].as_str().ok_or(INVALID)?;
    if !(2..=1001).contains(&ps.len()) || input.len() % 24 != 0 || input.is_empty() {
        return Err(INVALID.into());
    }
    let mut cells = Vec::with_capacity(input.len() / 24);
    let mut total = 0_u64;
    for (index, chunk) in input.chunks_exact(24).enumerate() {
        let word = |offset| -> Result<u64, &str> {
            Ok(u64::from_le_bytes(
                chunk[offset..offset + 8].try_into().map_err(|_| INVALID)?,
            ))
        };
        let mid = f64::from_bits(word(0)?);
        let resolution = f64::from_bits(word(8)?);
        let count = word(16)?;
        if count == 0 || !mid.is_finite() || !resolution.is_finite() || resolution < 1.0 {
            return Err(INVALID.into());
        }
        total = total.checked_add(count).ok_or(INVALID)?;
        let widen = count > 1 && (mode == "all" || (mode == "hdr" && resolution > 1.0));
        let pad = if widen { resolution * 0.5 } else { 0.0 };
        let lower = if index == 0 && input.len() > 24 {
            mid
        } else {
            mid - pad
        };
        let upper = if index > 0 && (index + 1) * 24 == input.len() {
            mid
        } else {
            mid + pad
        };
        cells.push(Cell {
            lower,
            upper,
            count,
            end: total,
        });
    }
    let first = cells[0].lower;
    let last = cells[cells.len() - 1].upper;
    if last < first {
        return Err(INVALID.into());
    }
    let mut output = vec![first];
    let mut corrections = 0_u32;
    let mut previous = first;
    for v in &ps[1..ps.len() - 1] {
        let p = v.as_f64().filter(|v| *v > 0.0 && *v < 1.0).ok_or(INVALID)?;
        let q = estimate(&cells, total, p).clamp(first, last);
        if q < previous {
            corrections += 1;
        }
        previous = previous.max(q);
        output.push(previous);
    }
    output.push(last);
    empty(json!({"quantiles":output,"corrections":corrections}))
}
