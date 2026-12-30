//! Ids: how the bridge makes its own, and what those of the agents tell.

use crate::{acp::profile::TimeFromId, clock::now, core::model::Ms};
use std::sync::OnceLock;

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

/// The id of this run of the bridge. Counters and the marks of pages mean nothing in another one.
pub fn instance() -> &'static str {
    static INSTANCE: OnceLock<String> = OnceLock::new();
    INSTANCE.get_or_init(|| new_id("in", now()))
}

/// OpenCode's ids hold this many bits of the time in milliseconds: they start again after two years.
const TIME_ROUND: Ms = 1 << 36;

/// When an agent made this id, if its ids tell. `seen_at` is any time at which the id was there, at
/// most two years later.
pub fn made_at(rule: TimeFromId, id: &str, seen_at: Ms) -> Option<Ms> {
    let number = |digits: &str| i64::from_str_radix(digits, 16).ok();
    match rule {
        // The time in 8 and 4 digits, then the version of the UUID.
        TimeFromId::UuidV7 => {
            let is_v7 = id.len() == 36 && id.get(13..15) == Some("-7");
            number(&id.get(..13).filter(|_| is_v7)?.replace('-', ""))
        }
        // The time, then 12 bits of a counter. An id of a session is inverted, so that the newest
        // one sorts first.
        TimeFromId::OpenCode => {
            let (kind, digits) = id.split_once('_')?;
            let bits = number(digits.get(..12)?)? >> 12;
            let bits = if kind == "ses" { !bits } else { bits };
            // The clocks of two computers differ by a little.
            let latest = seen_at + 60_000;
            Some(latest - (latest - bits).rem_euclid(TIME_ROUND))
        }
        TimeFromId::None => None,
    }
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
        assert_eq!(instance(), instance());
    }

    #[test]
    fn recorded_ids_tell_when_they_were_made() {
        let time = |text: &str| {
            let time = chrono::DateTime::parse_from_rfc3339(text).unwrap();
            time.timestamp_millis()
        };
        let seen = [
            time("2026-12-25T00:47:18.892Z"),
            time("2028-12-01T00:00:00.000Z"),
        ];
        for seen_at in seen {
            for (rule, id, made) in [
                // The title of this session says .892.
                (
                    TimeFromId::OpenCode,
                    "ses_d55555e96ffeU2VBGjkO052rJH",
                    "2026-12-25T00:47:18.889Z",
                ),
                (
                    TimeFromId::OpenCode,
                    "msg_2aaaa969d0014lITunnIQEYVPp",
                    "2026-12-25T00:47:16.125Z",
                ),
                (
                    TimeFromId::UuidV7,
                    "01a2aa9d-3860-7b80-ad8e-d2dd9f0163cd",
                    "2026-12-25T00:32:40.032Z",
                ),
            ] {
                assert_eq!(made_at(rule, id, seen_at), Some(time(made)), "{id}");
            }
        }
    }

    #[test]
    fn an_id_of_another_kind_tells_nothing() {
        let ids = [
            "",
            "_",
            "ses_",
            "ses_d5555",
            "ses_no-digits-here",
            "ses_\u{20ac}\u{20ac}\u{20ac}\u{20ac}\u{20ac}",
            "01a2aa9d-3860-4b80-ad8e-d2dd9f0163cd",
            "01a2aa9d-3860-7b80",
            "not-digits-7-at-all-but-36-characters",
        ];
        for id in ids {
            for rule in [TimeFromId::UuidV7, TimeFromId::OpenCode, TimeFromId::None] {
                assert_eq!(made_at(rule, id, 1_798_190_400_000), None, "{id}");
            }
        }
    }
}
