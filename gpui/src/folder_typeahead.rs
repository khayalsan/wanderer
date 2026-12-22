//! Pure filename-prefix matching for a caller's current visible row order.
//!
//! This is the bounded ASCII-letter slice of 1.5 canvas typeahead. It
//! neither decides which keystrokes are text nor reads or selects files.
//! An index is a visual position only, never a file-action receipt.

use std::time::{Duration, Instant};

pub const MAX_VISIBLE_ROWS: usize = 16_384;
pub const MAX_PREFIX_BYTES: usize = 32;
pub const PREFIX_TIMEOUT: Duration = Duration::from_millis(750);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rejected {
    NonLetter,
    TooManyRows,
    InvalidFocus,
    PrefixTooLong,
}

#[derive(Default, Debug)]
pub struct Typeahead {
    prefix: [u8; MAX_PREFIX_BYTES],
    len: usize,
    last_at: Option<Instant>,
}

impl Typeahead {
    /// The caller must reset when the owning pane, tab, folder, exact
    /// projection/order, or continuous file-canvas focus changes. The
    /// matcher has no knowledge of that ownership or UI lifecycle.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Try one ASCII letter from the caller. `visible_name` exposes the
    /// immutable, public, sorted/filtered projection in displayed order;
    /// `focus` is the previous visual index in that same projection.
    ///
    /// Wrap once after focus, preferring the full accumulated prefix over
    /// any newest-letter-only match. A valid miss still remembers the newest
    /// letter. At 750ms or later the old prefix is ignored (no timer).
    /// Rejected or empty inputs leave the buffer untouched; over-limit input
    /// never scans a partial projection or silently truncates a prefix.
    pub fn push<'a>(
        &mut self,
        letter: char,
        now: Instant,
        len: usize,
        focus: Option<usize>,
        visible_name: impl Fn(usize) -> &'a str,
    ) -> Result<Option<usize>, Rejected> {
        if !letter.is_ascii_alphabetic() {
            return Err(Rejected::NonLetter);
        }
        if len > MAX_VISIBLE_ROWS {
            return Err(Rejected::TooManyRows);
        }
        if focus.is_some_and(|index| index >= len) {
            return Err(Rejected::InvalidFocus);
        }
        if len == 0 {
            return Ok(None);
        }

        let continued_len = if self
            .last_at
            .and_then(|at| now.checked_duration_since(at))
            .is_some_and(|elapsed| elapsed < PREFIX_TIMEOUT)
        {
            self.len
        } else {
            0
        };
        let newest = letter.to_ascii_lowercase() as u8;
        let mut prefix = self.prefix;
        *prefix
            .get_mut(continued_len)
            .ok_or(Rejected::PrefixTooLong)? = newest;
        let prefix_len = continued_len + 1;
        let start = focus.map_or(0, |index| (index + 1) % len);

        let mut full = None;
        let mut fallback = None;
        for index in (start..len).chain(0..start) {
            let name = visible_name(index).as_bytes();
            if name
                .get(..prefix_len)
                .is_some_and(|bytes| bytes.eq_ignore_ascii_case(&prefix[..prefix_len]))
            {
                full = Some(index);
                break;
            }
            if fallback.is_none()
                && name
                    .first()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&newest))
            {
                fallback = Some(index);
            }
        }

        if full.is_some() {
            self.prefix = prefix;
            self.len = prefix_len;
        } else {
            self.prefix[0] = newest;
            self.len = 1;
        }
        self.last_at = Some(now);
        Ok(full.or(fallback))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn input(
        matcher: &mut Typeahead,
        names: &[&str],
        focus: Option<usize>,
        letter: char,
        now: Instant,
    ) -> Result<Option<usize>, Rejected> {
        matcher.push(letter, now, names.len(), focus, |i| names[i])
    }

    #[test]
    fn ordered_wrap_and_full_prefix_ahead_of_newest_letter_hit() {
        let names = ["alpha", "B-first", "aBBA", "abSecond", "A-tail"];
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        assert_eq!(input(&mut matcher, &names, Some(4), 'A', now), Ok(Some(0)));
        // The earlier B-only hit loses to the accumulated AB prefix.
        assert_eq!(input(&mut matcher, &names, Some(0), 'b', now), Ok(Some(2)));
        // A current focused row is visited last, so it can be the only match.
        assert_eq!(input(&mut matcher, &names, Some(2), 'b', now), Ok(Some(2)));
        assert_eq!(input(&mut matcher, &names, Some(2), 'A', now), Ok(Some(2)));
    }

    #[test]
    fn falls_back_to_newest_without_skipping_wrap_and_remembers_a_miss() {
        let names = ["alpha", "Tea", "xray", "T-other"];
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        assert_eq!(input(&mut matcher, &names, None, 'a', now), Ok(Some(0)));
        assert_eq!(input(&mut matcher, &names, Some(2), 'T', now), Ok(Some(3)));
        assert_eq!(input(&mut matcher, &names, Some(3), 'e', now), Ok(Some(1)));
        assert_eq!(input(&mut matcher, &names, Some(1), 'x', now), Ok(Some(2)));
        assert_eq!(input(&mut matcher, &names, Some(2), 'q', now), Ok(None));
        assert_eq!(&matcher.prefix[..matcher.len], b"q");
        assert_eq!(input(&mut matcher, &names, Some(2), 't', now), Ok(Some(3)));
    }

    #[test]
    fn precise_lazy_expiry_backwards_clock_and_scope_reset() {
        let names = ["Alpha", "beta", "ABBA"];
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        let seeded = |matcher: &mut Typeahead| {
            assert_eq!(input(matcher, &names, None, 'a', now), Ok(Some(0)));
        };
        seeded(&mut matcher);
        assert_eq!(
            input(
                &mut matcher,
                &names,
                Some(0),
                'b',
                now + PREFIX_TIMEOUT - Duration::from_nanos(1)
            ),
            Ok(Some(2))
        );
        matcher.reset();
        seeded(&mut matcher);
        assert_eq!(
            input(&mut matcher, &names, Some(0), 'b', now + PREFIX_TIMEOUT),
            Ok(Some(1))
        );
        // An out-of-order supplied monotonic timestamp cannot revive an old input.
        matcher.reset();
        assert_eq!(
            input(&mut matcher, &names, None, 'a', now + PREFIX_TIMEOUT),
            Ok(Some(0))
        );
        assert_eq!(input(&mut matcher, &names, Some(0), 'b', now), Ok(Some(1)));
        matcher.reset();
        seeded(&mut matcher);
        matcher.reset();
        assert_eq!(input(&mut matcher, &names, Some(0), 'b', now), Ok(Some(1)));
    }

    #[test]
    fn refused_or_empty_input_does_not_read_names_or_change_buffer() {
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        assert_eq!(input(&mut matcher, &["Alpha"], None, 'a', now), Ok(Some(0)));
        let read = |_| -> &'static str { panic!("rejected view was inspected") };
        assert_eq!(
            matcher.push('a', now, MAX_VISIBLE_ROWS + 1, None, read),
            Err(Rejected::TooManyRows)
        );
        assert_eq!(
            matcher.push('a', now, 3, Some(3), read),
            Err(Rejected::InvalidFocus)
        );
        assert_eq!(matcher.push('b', now, 0, None, read), Ok(None));
        for letter in ['é', 'Ａ', '7', ' ', '.', '\n', '\u{0}'] {
            assert_eq!(
                matcher.push(letter, now, 3, None, read),
                Err(Rejected::NonLetter)
            );
        }
        assert_eq!(&matcher.prefix[..matcher.len], b"a");
        assert_eq!(matcher.last_at, Some(now));

        let inspected = Cell::new(0);
        assert_eq!(
            matcher.push('z', now, MAX_VISIBLE_ROWS, Some(0), |index| {
                inspected.set(inspected.get() + 1);
                if index == 0 {
                    "Zulu (last in wrapped scan)"
                } else {
                    "alpha"
                }
            }),
            Ok(Some(0))
        );
        assert_eq!(inspected.get(), MAX_VISIBLE_ROWS);
    }

    #[test]
    fn excess_prefix_does_not_scan_and_can_expire() {
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        let name = "A".repeat(MAX_PREFIX_BYTES + 2);
        for _ in 0..MAX_PREFIX_BYTES {
            assert_eq!(
                input(&mut matcher, &[&name], Some(0), 'a', now),
                Ok(Some(0))
            );
        }
        let read = |_| -> &'static str { panic!("oversized prefix inspected a name") };
        assert_eq!(
            matcher.push('a', now, 1, None, read),
            Err(Rejected::PrefixTooLong)
        );
        assert_eq!(matcher.len, MAX_PREFIX_BYTES);
        assert_eq!(
            input(&mut matcher, &["Beta"], None, 'B', now + PREFIX_TIMEOUT),
            Ok(Some(0))
        );
        assert_eq!(&matcher.prefix[..matcher.len], b"b");
    }

    #[test]
    fn ascii_prefix_does_not_rewrite_non_ascii_filenames() {
        let now = Instant::now();
        let mut matcher = Typeahead::default();
        let names = ["Kite", "résumé", "rEadme", "Readme日本語"];
        assert_eq!(input(&mut matcher, &names, None, 'k', now), Ok(None));
        assert_eq!(input(&mut matcher, &names, None, 'R', now), Ok(Some(1)));
        assert_eq!(input(&mut matcher, &names, Some(1), 'e', now), Ok(Some(2)));
        assert_eq!(input(&mut matcher, &names, Some(2), 'a', now), Ok(Some(3)));
    }
}
