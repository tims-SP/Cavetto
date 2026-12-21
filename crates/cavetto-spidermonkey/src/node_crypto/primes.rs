//! Node prime APIs. RustCrypto owns candidate generation and primality testing.
use super::{body, empty, fill, number, TaskResult, MAX_BINARY};
use crypto_bigint::{BoxedUint, Gcd, NonZero};
use crypto_primes::{
    fips::{self, FipsOptions},
    hazmat::{random_odd_integer, SetBits, SieveFactory, SmallFactorsSieveFactory},
    is_prime, Flavor,
};
use rand::{rngs::StdRng, SeedableRng};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn rng() -> Result<StdRng, String> {
    let mut seed = [0; 32];
    fill(&mut seed)?;
    Ok(StdRng::from_seed(seed))
}

const BUDGET: &str = "ERR_CRYPTO_OPERATION_FAILED: prime operation exceeded worker budget";
fn check_time(start: Instant) -> Result<(), String> {
    if start.elapsed() > Duration::from_secs(30) {
        Err(BUDGET.into())
    } else {
        Ok(())
    }
}

pub(super) fn check(args: &Value, raw: &[u8]) -> TaskResult {
    let mut rounds = number(&args[0], 0, i32::MAX as u64)?;
    if raw.is_empty() {
        return empty(json!(false));
    }
    let start = Instant::now();
    let candidate = BoxedUint::from_be_slice_vartime(raw);
    if !is_prime(Flavor::Any, &candidate) {
        return empty(json!(false));
    }
    // Keep the standard provider checks even for small explicit round counts.
    if rounds != 0 && candidate.bit_width_vartime() > 2 {
        let mut rng = rng()?;
        while rounds > 0 {
            check_time(start)?;
            let n = rounds.min(16);
            if !fips::is_prime(
                &mut rng,
                Flavor::Any,
                &candidate,
                FipsOptions::with_mr_iterations(n),
            ) {
                return empty(json!(false));
            }
            rounds -= n;
        }
    }
    empty(json!(true))
}

pub(super) fn generate(args: &Value, add: &[u8], rem: &[u8]) -> TaskResult {
    let bits = number(&args[0], 1, (MAX_BINARY * 8) as u64)? as u32;
    let safe = args[1].as_bool().ok_or("EINVAL: prime flavor")?;
    let flavor = if safe { Flavor::Safe } else { Flavor::Any };
    let constrained = args[2] == true;
    if !constrained && safe && matches!(bits, 4 | 5) {
        return Err("ERR_CRYPTO_OPERATION_FAILED: bits too small".into());
    }
    let preset = if constrained {
        SetBits::Msb
    } else {
        SetBits::TwoMsb
    };
    let mut source = SmallFactorsSieveFactory::<BoxedUint>::new(flavor, bits, preset)
        .map_err(|_| "ERR_CRYPTO_OPERATION_FAILED: bits too small")?;
    let residue = if constrained {
        let modulus = BoxedUint::from_be_slice_vartime(add);
        if modulus.bit_width_vartime() > bits {
            return Err("ERR_OUT_OF_RANGE: invalid options.add".into());
        }
        if modulus.bit_width_vartime() == 0 {
            return Err("ERR_CRYPTO_OPERATION_FAILED: div by zero".into());
        }
        let value = BoxedUint::from_be_slice_vartime(rem);
        if value >= modulus {
            return Err("ERR_OUT_OF_RANGE: invalid options.rem".into());
        }
        if modulus.gcd_vartime(&value).bit_width_vartime() != 1 {
            return Err("ERR_OUT_OF_RANGE: invalid options.rem".into());
        }
        let modulus = NonZero::new(modulus)
            .into_option()
            .ok_or("ERR_OUT_OF_RANGE: invalid options.add")?;
        Some((modulus, value))
    } else {
        None
    };
    let mut rng = rng()?;
    let start = Instant::now();
    if let Some((modulus, expected)) = &residue {
        // Large moduli make direct filtering impractical. Draw fresh candidates
        // from the provider, align to the requested residue, and reject overflow.
        if modulus.bit_width_vartime() > 8 {
            let width = std::num::NonZeroU32::new(bits).ok_or(BUDGET)?;
            loop {
                check_time(start)?;
                let raw = random_odd_integer::<BoxedUint, _>(&mut rng, width, SetBits::Msb)
                    .map_err(|_| BUDGET)?
                    .get();
                let base = raw.wrapping_sub(raw.rem_vartime(modulus));
                let aligned = base.wrapping_add(expected);
                if aligned >= base
                    && aligned.bit_width_vartime() == bits
                    && is_prime(flavor, &aligned)
                {
                    return body(aligned.to_be_bytes_trimmed_vartime().into_vec());
                }
            }
        }
    }
    loop {
        check_time(start)?;
        let candidates = source
            .make_sieve(&mut rng, None)
            .map_err(|_| BUDGET)?
            .ok_or(BUDGET)?;
        for candidate in candidates {
            check_time(start)?;
            if let Some((modulus, expected)) = &residue {
                if candidate.rem_vartime(modulus) != *expected {
                    continue;
                }
            }
            if is_prime(flavor, &candidate) {
                return body(candidate.to_be_bytes_trimmed_vartime().into_vec());
            }
        }
    }
}
