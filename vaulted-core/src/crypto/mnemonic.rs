use bip39::Mnemonic;
use rand::TryRngCore;
use rand::rngs::OsRng;
use zeroize::Zeroizing;

pub enum WordCount {
    Twelve,
    TwentyFour,
}

/// Generate a BIP39 mnemonic from OS-backed entropy.
///
/// Returns `Zeroizing<String>` so the phrase is wiped on drop. Callers must not
/// clone or log the returned string — doing so leaks key material past the
/// zeroizing boundary.
pub fn generate_mnemonic(word_count: WordCount) -> Result<Zeroizing<String>, bip39::Error> {
    let entropy_len = match word_count {
        WordCount::Twelve => 16,
        WordCount::TwentyFour => 32,
    };

    let mut entropy = Zeroizing::new(vec![0u8; entropy_len]);
    // OsRng → BCryptGenRandom on Windows; do not substitute a userspace PRNG.
    OsRng
        .try_fill_bytes(&mut entropy)
        .expect("OS RNG should not fail");

    let mnemonic = Mnemonic::from_entropy(&entropy)?;
    Ok(Zeroizing::new(mnemonic.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_word_mnemonic_has_correct_length() {
        let phrase = generate_mnemonic(WordCount::Twelve).expect("Mnemonic generation failed");
        let word_count = phrase.split_whitespace().count();
        assert_eq!(word_count, 12);
    }

    #[test]
    fn twentyfour_word_mnemonic_has_correct_length() {
        let phrase = generate_mnemonic(WordCount::TwentyFour).expect("Mnemonic generation failed");
        let word_count = phrase.split_whitespace().count();
        assert_eq!(word_count, 24);
    }

    #[test]
    fn two_mnemonics_are_never_identical() {
        let a = generate_mnemonic(WordCount::TwentyFour).unwrap();
        let b = generate_mnemonic(WordCount::TwentyFour).unwrap();
        assert_ne!(*a, *b, "RNG produced identical mnemonics — broken entropy source");
    }
}
