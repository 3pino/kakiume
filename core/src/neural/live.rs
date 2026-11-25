//! Live conversion of long input. Evaluating the whole reading on every key makes
//! the model slower the more is typed, so it only sees the clauses that cover the
//! end of the reading, with a little converted text before them as context.
//! What lies before the window keeps the text decided by an earlier key.
use super::Options;
use crate::restructure::Prepared;
use crate::search::{Candidate, Piece};

/// A piece of a decided path, and whether a clause starts at it.
#[derive(Clone, Debug)]
pub(super) struct Decided {
    start: usize,
    text: String,
    clause: bool,
}

/// The last decided path of an input group.
#[derive(Clone, Debug)]
pub(super) struct Memo {
    reading: String,
    pieces: Vec<Decided>,
}

fn decided(prepared: &Prepared, path: &Candidate) -> Vec<Decided> {
    path.pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| Decided {
            start: piece.start,
            text: piece.text.clone(),
            clause: index == 0 || (piece.boundary_before && prepared.boundary(piece.start)),
        })
        .collect()
}

impl Memo {
    pub(super) fn new(prepared: &Prepared, path: &Candidate) -> Self {
        Self {
            reading: prepared.reading.clone(),
            pieces: decided(prepared, path),
        }
    }
}

/// The last `count` characters of `text`.
pub(super) fn tail(text: &str, count: usize) -> &str {
    let skip = text.chars().count().saturating_sub(count);
    text.char_indices()
        .nth(skip)
        .map_or("", |(at, _)| &text[at..])
}

/// What the model is asked about a long reading.
pub(super) struct Window {
    /// The end of the reading, from a clause start.
    pub reading: String,
    /// The draft for `reading`.
    pub text: String,
    /// The draft's pieces, positioned within `reading`.
    pub pieces: Vec<Piece>,
    /// Converted text before the window: whole clauses, at least
    /// `live_context` characters when there is that much.
    pub left: String,
    /// The text before the window that the result must keep.
    pub before: String,
    /// `before` differs from the dictionary's own path, so the result has to be
    /// searched under it even when the model has no correction.
    pub anchored: bool,
}

/// The window of `best`, or `None` when the model should read all of it.
/// `earlier` is the converted text of the groups before this one.
pub(super) fn window(
    options: &Options,
    prepared: &Prepared,
    best: &Candidate,
    memo: Option<&Memo>,
    earlier: &str,
) -> Option<Window> {
    let length = prepared.reading.chars().count();
    if options.live_window == 0 || length <= options.live_window {
        return None;
    }
    let own = decided(prepared, best);
    // The clause that contains the character `live_window` from the end.
    let at = own
        .iter()
        .rposition(|piece| piece.clause && piece.start + options.live_window <= length)?;
    if at == 0 {
        return None;
    }
    let start = own[at].start;
    let mut before: Vec<Decided> = own[..at].to_vec();
    if let Some(memo) = memo {
        let same = memo
            .reading
            .chars()
            .zip(prepared.reading.chars())
            .take_while(|(a, b)| a == b)
            .count();
        // The latest clause start both paths share, at the window's own start if
        // they do: up to there the earlier decision stands, from there on the new path.
        let joint = (1..=at).rev().find_map(|index| {
            let piece = &own[index];
            if !piece.clause || piece.start > same {
                return None;
            }
            let kept = memo
                .pieces
                .iter()
                .position(|old| old.clause && old.start == piece.start)?;
            Some((index, kept))
        });
        if let Some((index, kept)) = joint {
            before = memo.pieces[..kept]
                .iter()
                .chain(&own[index..at])
                .cloned()
                .collect();
        }
    }
    let kept: String = before.iter().map(|piece| piece.text.as_str()).collect();
    let anchored = own[..at]
        .iter()
        .map(|piece| piece.text.as_str())
        .collect::<String>()
        != kept;
    let mut left = String::new();
    if options.live_context > 0 {
        let mut chars = 0;
        let mut from = None;
        for (index, piece) in before.iter().enumerate().rev() {
            chars += piece.text.chars().count();
            if piece.clause && chars >= options.live_context {
                from = Some(index);
                break;
            }
        }
        // Not enough in this group: the groups before it make up the rest.
        let rest = if from.is_none() {
            tail(earlier, options.live_context.saturating_sub(chars))
        } else {
            ""
        };
        left.push_str(rest);
        for piece in &before[from.unwrap_or(0)..] {
            left.push_str(&piece.text);
        }
    }
    let pieces: Vec<Piece> = best.pieces[at..]
        .iter()
        .map(|piece| Piece {
            start: piece.start - start,
            end: piece.end - start,
            ..piece.clone()
        })
        .collect();
    Some(Window {
        reading: prepared.reading.chars().skip(start).collect(),
        text: pieces.iter().map(|piece| piece.text.as_str()).collect(),
        pieces,
        left,
        before: kept,
        anchored,
    })
}
