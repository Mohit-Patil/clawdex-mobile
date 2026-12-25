//! Ids that the bridge makes.

use crate::core::model::Ms;

/// `<prefix>_<ULID>`: 48 bits of time and 80 random ones, in letters that cannot be mistaken for
/// each other. An id that was made later sorts behind the earlier ones.
pub fn new_id(prefix: &str, now: Ms) -> String {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut random = [0; 16];
    getrandom::fill(&mut random).expect("the system has random numbers");
    let time = now as u128 & ((1 << 48) - 1);
    let number = time << 80 | u128::from_be_bytes(random) >> 48;
    let letter = |place: u32| LETTERS[(number >> (5 * place)) as usize & 31] as char;
    let ulid: String = (0..26).rev().map(letter).collect();
    format!("{prefix}_{ulid}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_holds_the_time_it_was_made_and_is_never_the_same() {
        // The time and its ten letters are the example of the ULID specification.
        let first = new_id("t", 1_469_918_176_385);
        assert_eq!((&first[..12], first.len()), ("t_01ARYZ6S41", 28));
        assert_ne!(first, new_id("t", 1_469_918_176_385));
        assert!(first < new_id("t", 1_469_918_176_386));
    }
}
