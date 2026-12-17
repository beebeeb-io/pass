//! Password generator: 8-40 chars (default 20), four class toggles, at least one char per enabled class.

use rand::Rng;
use rand::rngs::OsRng;
use rand::seq::SliceRandom;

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
    WordsOutOfRange,
    SeparatorTooLong,
    PinLengthOutOfRange,
}

impl std::fmt::Display for GeneratorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LengthOutOfRange => write!(f, "length must be {MIN_LEN}-{MAX_LEN}"),
            Self::NoClassEnabled => write!(f, "enable at least one character class"),
            Self::WordsOutOfRange => write!(f, "words must be {MIN_WORDS}-{MAX_WORDS}"),
            Self::SeparatorTooLong => {
                write!(f, "separator is at most {MAX_SEPARATOR_CHARS} characters")
            }
            Self::PinLengthOutOfRange => write!(f, "PIN length must be {MIN_PIN}-{MAX_PIN}"),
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
    /// Leave out the look-alikes `l I 1 O 0 o`.
    pub avoid_ambiguous: bool,
}

/// Characters dropped when `avoid_ambiguous` is on.
pub const AMBIGUOUS: &str = "lI1O0o";

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: DEFAULT_LEN,
            lowercase: true,
            uppercase: true,
            digits: true,
            symbols: true,
            avoid_ambiguous: true,
        }
    }
}

impl GeneratorOptions {
    fn classes(&self) -> Result<Vec<Vec<char>>, GeneratorError> {
        if !(MIN_LEN..=MAX_LEN).contains(&self.length) {
            return Err(GeneratorError::LengthOutOfRange);
        }
        let c: Vec<Vec<char>> = [
            (self.lowercase, LOWER),
            (self.uppercase, UPPER),
            (self.digits, DIGITS),
            (self.symbols, SYMBOLS),
        ]
        .into_iter()
        .filter_map(|(on, s)| on.then_some(s))
        .map(|s| {
            s.chars()
                .filter(|ch| !(self.avoid_ambiguous && AMBIGUOUS.contains(*ch)))
                .collect::<Vec<char>>()
        })
        .collect();
        if c.is_empty() {
            Err(GeneratorError::NoClassEnabled)
        } else {
            Ok(c)
        }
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
        let pool: Vec<char> = classes.iter().flatten().copied().collect();
        let mut out: Vec<char> = Vec::with_capacity(self.length);
        for cs in &classes {
            out.push(cs[rng.gen_range(0..cs.len())]);
        }
        while out.len() < self.length {
            out.push(pool[rng.gen_range(0..pool.len())]);
        }
        out.shuffle(rng);
        Ok(out.into_iter().collect())
    }
}

// ---- passphrase (EFF large wordlist) and PIN ----

pub const MIN_WORDS: usize = 3;
pub const MAX_WORDS: usize = 12;
pub const MIN_PIN: usize = 4;
pub const MAX_PIN: usize = 12;
pub const MAX_SEPARATOR_CHARS: usize = 8;

static WORDLIST_RAW: &str = include_str!("../data/eff_large_wordlist.txt");

/// The 7776 EFF large words (dice prefix stripped).
pub fn wordlist() -> Vec<&'static str> {
    WORDLIST_RAW
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassphraseOptions {
    pub words: usize,
    pub separator: String,
    /// Capitalise the first letter of every word.
    pub capitalize: bool,
    /// Append one random digit (0-9) to the end.
    pub number: bool,
}

impl Default for PassphraseOptions {
    fn default() -> Self {
        Self {
            words: 5,
            separator: "-".into(),
            capitalize: false,
            number: false,
        }
    }
}

impl PassphraseOptions {
    fn check(&self) -> Result<(), GeneratorError> {
        if !(MIN_WORDS..=MAX_WORDS).contains(&self.words) {
            return Err(GeneratorError::WordsOutOfRange);
        }
        if self.separator.chars().count() > MAX_SEPARATOR_CHARS {
            return Err(GeneratorError::SeparatorTooLong);
        }
        Ok(())
    }

    /// `words * log2(7776)`, plus `log2(10)` for the number. Capitalising and the separator add nothing.
    pub fn entropy_bits(&self) -> Result<f64, GeneratorError> {
        self.check()?;
        let n = wordlist().len() as f64;
        Ok(self.words as f64 * n.log2() + if self.number { 10f64.log2() } else { 0.0 })
    }

    pub fn generate(&self) -> Result<String, GeneratorError> {
        self.generate_with(&mut OsRng)
    }

    pub fn generate_with<R: Rng + ?Sized>(&self, rng: &mut R) -> Result<String, GeneratorError> {
        self.check()?;
        let list = wordlist();
        let words: Vec<String> = (0..self.words)
            .map(|_| {
                let w = list[rng.gen_range(0..list.len())];
                if self.capitalize {
                    let mut c = w.chars();
                    c.next()
                        .map(|f| f.to_uppercase().chain(c).collect())
                        .unwrap_or_default()
                } else {
                    w.to_string()
                }
            })
            .collect();
        let mut out = words.join(&self.separator);
        if self.number {
            out.push(char::from(b'0' + rng.gen_range(0..10u8)));
        }
        Ok(out)
    }
}

/// `len` random decimal digits (4-12).
pub fn generate_pin(len: usize) -> Result<String, GeneratorError> {
    generate_pin_with(len, &mut OsRng)
}

pub fn generate_pin_with<R: Rng + ?Sized>(
    len: usize,
    rng: &mut R,
) -> Result<String, GeneratorError> {
    if !(MIN_PIN..=MAX_PIN).contains(&len) {
        return Err(GeneratorError::PinLengthOutOfRange);
    }
    Ok((0..len)
        .map(|_| char::from(b'0' + rng.gen_range(0..10u8)))
        .collect())
}

pub fn pin_entropy_bits(len: usize) -> Result<f64, GeneratorError> {
    if !(MIN_PIN..=MAX_PIN).contains(&len) {
        return Err(GeneratorError::PinLengthOutOfRange);
    }
    Ok(len as f64 * 10f64.log2())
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
        let o = GeneratorOptions {
            length: 8,
            lowercase: false,
            uppercase: false,
            digits: true,
            symbols: false,
            avoid_ambiguous: true,
        };
        for _ in 0..50 {
            assert!(o.generate().unwrap().chars().all(|c| c.is_ascii_digit()));
        }
        // all four classes at the minimum length still satisfy every class
        let o = GeneratorOptions {
            length: 8,
            ..Default::default()
        };
        for _ in 0..200 {
            let p = o.generate().unwrap();
            assert!(
                p.chars().any(|c| SYMBOLS.contains(c)) && p.chars().any(|c| DIGITS.contains(c))
            );
        }
    }

    #[test]
    fn avoids_lookalikes_by_default() {
        for _ in 0..500 {
            let p = GeneratorOptions::default().generate().unwrap();
            assert!(!p.chars().any(|c| AMBIGUOUS.contains(c)), "{p}");
        }
        let o = GeneratorOptions {
            avoid_ambiguous: false,
            ..Default::default()
        };
        let many: String = (0..300).map(|_| o.generate().unwrap()).collect();
        assert!(many.chars().any(|c| AMBIGUOUS.contains(c)));
        let a = GeneratorOptions::default().entropy_bits().unwrap();
        assert!(a < o.entropy_bits().unwrap());
    }

    #[test]
    fn rejects_bad_options() {
        let o = GeneratorOptions {
            length: 7,
            ..Default::default()
        };
        assert_eq!(o.generate(), Err(GeneratorError::LengthOutOfRange));
        let o = GeneratorOptions {
            length: 41,
            ..Default::default()
        };
        assert_eq!(o.generate(), Err(GeneratorError::LengthOutOfRange));
        let o = GeneratorOptions {
            lowercase: false,
            uppercase: false,
            digits: false,
            symbols: false,
            ..Default::default()
        };
        assert_eq!(o.generate(), Err(GeneratorError::NoClassEnabled));
    }

    #[test]
    fn entropy() {
        let o = GeneratorOptions {
            length: 10,
            lowercase: false,
            uppercase: false,
            digits: true,
            symbols: false,
            avoid_ambiguous: false,
        };
        assert!((o.entropy_bits().unwrap() - 10.0 * 10f64.log2()).abs() < 1e-9);
        let d = GeneratorOptions::default().entropy_bits().unwrap();
        assert!(d > 120.0 && d < 135.0, "{d}");
    }
}
