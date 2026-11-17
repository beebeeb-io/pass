//! Password generator: 8-40 chars (default 20), four class toggles, at least one char per enabled class.

use rand::rngs::OsRng;
use rand::seq::SliceRandom;
use rand::Rng;

pub const MIN_LEN: usize = 8;
pub const MAX_LEN: usize = 40;
pub const DEFAULT_LEN: usize = 20;

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?/~";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneratorError {
    LengthOutOfRange,
    NoClassEnabled,
}

impl std::fmt::Display for GeneratorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LengthOutOfRange => write!(f, "length must be {MIN_LEN}-{MAX_LEN}"),
            Self::NoClassEnabled => write!(f, "enable at least one character class"),
        }
    }
}
impl std::error::Error for GeneratorError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneratorOptions {
    pub length: usize,
    pub lowercase: bool,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self { length: DEFAULT_LEN, lowercase: true, uppercase: true, digits: true, symbols: true }
    }
}

impl GeneratorOptions {
    fn classes(&self) -> Result<Vec<&'static str>, GeneratorError> {
        if !(MIN_LEN..=MAX_LEN).contains(&self.length) {
            return Err(GeneratorError::LengthOutOfRange);
        }
        let c: Vec<&'static str> = [
            (self.lowercase, LOWER),
            (self.uppercase, UPPER),
            (self.digits, DIGITS),
            (self.symbols, SYMBOLS),
        ]
        .into_iter()
        .filter_map(|(on, s)| on.then_some(s))
        .collect();
        if c.is_empty() { Err(GeneratorError::NoClassEnabled) } else { Ok(c) }
    }

    /// Entropy in bits of the unconstrained draw: `length * log2(pool)`. The at-least-one-per-class
    /// rule lowers the true figure by a small amount; this is the nominal value shown to users.
    pub fn entropy_bits(&self) -> Result<f64, GeneratorError> {
        let pool: usize = self.classes()?.iter().map(|s| s.len()).sum();
        Ok(self.length as f64 * (pool as f64).log2())
    }

    pub fn generate(&self) -> Result<String, GeneratorError> {
        self.generate_with(&mut OsRng)
    }

    pub fn generate_with<R: Rng + ?Sized>(&self, rng: &mut R) -> Result<String, GeneratorError> {
        let classes = self.classes()?;
        let pool: Vec<char> = classes.iter().flat_map(|s| s.chars()).collect();
        let mut out: Vec<char> = Vec::with_capacity(self.length);
        for c in &classes {
            let cs: Vec<char> = c.chars().collect();
            out.push(cs[rng.gen_range(0..cs.len())]);
        }
        while out.len() < self.length {
            out.push(pool[rng.gen_range(0..pool.len())]);
        }
        out.shuffle(rng);
        Ok(out.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_20_and_has_every_class() {
        for _ in 0..200 {
            let p = GeneratorOptions::default().generate().unwrap();
            assert_eq!(p.chars().count(), 20);
            assert!(p.chars().any(|c| LOWER.contains(c)));
            assert!(p.chars().any(|c| UPPER.contains(c)));
            assert!(p.chars().any(|c| DIGITS.contains(c)));
            assert!(p.chars().any(|c| SYMBOLS.contains(c)));
        }
    }

    #[test]
    fn single_class_and_min_length() {
        let o = GeneratorOptions { length: 8, lowercase: false, uppercase: false, digits: true, symbols: false };
        for _ in 0..50 {
            assert!(o.generate().unwrap().chars().all(|c| c.is_ascii_digit()));
        }
        // all four classes at the minimum length still satisfy every class
        let o = GeneratorOptions { length: 8, ..Default::default() };
        for _ in 0..200 {
            let p = o.generate().unwrap();
            assert!(p.chars().any(|c| SYMBOLS.contains(c)) && p.chars().any(|c| DIGITS.contains(c)));
        }
    }

    #[test]
    fn rejects_bad_options() {
        let o = GeneratorOptions { length: 7, ..Default::default() };
        assert_eq!(o.generate(), Err(GeneratorError::LengthOutOfRange));
        let o = GeneratorOptions { length: 41, ..Default::default() };
        assert_eq!(o.generate(), Err(GeneratorError::LengthOutOfRange));
        let o = GeneratorOptions { lowercase: false, uppercase: false, digits: false, symbols: false, ..Default::default() };
        assert_eq!(o.generate(), Err(GeneratorError::NoClassEnabled));
    }

    #[test]
    fn entropy() {
        let o = GeneratorOptions { length: 10, lowercase: false, uppercase: false, digits: true, symbols: false };
        assert!((o.entropy_bits().unwrap() - 10.0 * 10f64.log2()).abs() < 1e-9);
        let d = GeneratorOptions::default().entropy_bits().unwrap();
        assert!(d > 120.0 && d < 135.0, "{d}");
    }
}
