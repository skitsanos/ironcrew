//! Conservative work accounting for Lua 5.4's native byte-pattern matcher.
//! A match starts at one position with ^, or at every subject position. At
//! each quantified item, the C matcher may try every remaining length, and
//! each such attempt can visit the rest of the pattern again.
use mlua::{Error, Result};

pub(super) const MAX_SUBJECT_BYTES: usize = 1024 * 1024;
pub(super) const MAX_PATTERN_BYTES: usize = 4096;
pub(super) const MAX_PATTERN_WORK: usize = 16 * 1024 * 1024;

pub(super) fn work_limit() -> Error {
    Error::runtime("Lua string pattern work limit exceeded")
}

pub(super) fn check_size(subject_bytes: usize, pattern_bytes: usize) -> Result<()> {
    if subject_bytes > MAX_SUBJECT_BYTES || pattern_bytes > MAX_PATTERN_BYTES {
        return Err(Error::runtime(
            "Lua string patterns allow at most 1 MiB of subject and 4096 pattern bytes",
        ));
    }
    Ok(())
}

pub(super) fn estimate(
    subject_bytes: usize,
    pattern: &[u8],
    allow_anchor: bool,
    literal: bool,
) -> Result<usize> {
    let positions = subject_bytes + 1;
    if literal {
        return bounded(positions.saturating_mul(pattern.len() + 1));
    }

    let anchored = allow_anchor && pattern.starts_with(b"^");
    let mut pattern = if anchored { &pattern[1..] } else { pattern };
    let starts = if anchored { 1 } else { positions };
    let mut branches = 1usize;
    let mut work = 1usize;
    while let Some(&first) = pattern.first() {
        let (width, match_cost, quantifiable) = match pattern {
            [b'%', b'b', ..] => (pattern.len().min(4), positions, false),
            [b'%', b'0'..=b'9', ..] => (2, positions, false),
            [b'%', b'f', b'[', ..] => {
                let width = 2 + bracket_width(&pattern[2..]);
                (width, width * 3, false)
            }
            [b'%', _, ..] => (2, 2, true),
            [b'[', ..] => {
                let width = bracket_width(pattern);
                (width, width * 2, true)
            }
            [b'(', b')', ..] => (2, 1, false),
            [b'(' | b')', ..] => (1, 1, false),
            [b'$'] => (1, 1, false),
            _ => (1, 1, first != b'%'),
        };
        let mut item_cost = match_cost + 1;
        pattern = &pattern[width..];
        let choices = if quantifiable {
            match pattern.first() {
                Some(b'*' | b'+' | b'-') => {
                    // Greedy expansion checks the whole run before it tries
                    // each suffix. Minimal matching instead interleaves them.
                    item_cost = item_cost.saturating_mul(positions);
                    pattern = &pattern[1..];
                    positions
                }
                Some(b'?') => {
                    pattern = &pattern[1..];
                    2
                }
                _ => 1,
            }
        } else {
            1
        };
        work = work.saturating_add(branches.saturating_mul(item_cost));
        branches = branches.saturating_mul(choices);
        bounded(work.saturating_mul(starts))?;
    }
    bounded(work.saturating_add(branches).saturating_mul(starts))
}

fn bounded(work: usize) -> Result<usize> {
    if work > MAX_PATTERN_WORK {
        Err(work_limit())
    } else {
        Ok(work)
    }
}

// Lua accepts ']' as the first class character and skips percent escapes.
fn bracket_width(pattern: &[u8]) -> usize {
    let mut cursor = if pattern.get(1) == Some(&b'^') { 2 } else { 1 };
    while cursor < pattern.len() {
        cursor += if pattern[cursor] == b'%' { 2 } else { 1 };
        if pattern.get(cursor) == Some(&b']') {
            return cursor + 1;
        }
    }
    pattern.len()
}
