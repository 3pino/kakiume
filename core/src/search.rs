//! Whole-reading lattice search: forward Viterbi costs and backward A* N-best.
//! Each word is one node; alternatives are never discarded just because another
//! word with the same right context has a cheaper partial text path.
use crate::dictionary::Dictionary;
use crate::learning::{Index, Shape};
use crate::userdict::Words;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

const BEAM: usize = 64;
const MAX_STATES: usize = 16_384;
const UNKNOWN_COST: i64 = 10_000;

/// The dictionary plus the conversion history. All searches share the same
/// costs, so a zenz prefix repair still sees learned words after the prefix.
#[derive(Clone, Copy)]
pub(crate) struct Lexicon<'a> {
    pub dict: &'a Dictionary,
    pub learned: Option<&'a Index>,
    /// Registered words, searched like dictionary words.
    pub user: Option<&'a Words>,
    /// The clause (reading, surface) right before the searched reading, when
    /// known: learned pairs that follow it apply to the first clause.
    pub before: Option<(&'a str, &'a str)>,
}
impl<'a> From<&'a Dictionary> for Lexicon<'a> {
    fn from(dict: &'a Dictionary) -> Self {
        Self {
            dict,
            learned: None,
            user: None,
            before: None,
        }
    }
}

/// A dictionary-interpretable result. Reading offsets count Unicode characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub boundary_before: bool,
    // Lattice node data: context IDs and the word cost used by this path.
    pub left: usize,
    pub right: usize,
    pub cost: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub text: String,
    pub pieces: Vec<Piece>,
}

impl Candidate {
    fn literal(reading: &str) -> Self {
        Self {
            text: reading.into(),
            pieces: vec![Piece {
                start: 0,
                end: reading.chars().count(),
                text: reading.into(),
                boundary_before: true,
                left: 0,
                right: 0,
                cost: UNKNOWN_COST,
            }],
        }
    }
}

struct Node {
    start: usize,
    end: usize,
    surface: String,
    left: usize,
    right: usize,
    cost: i64,
    forward: i64,
    // A learned clause pair: two clauses in one node, reported as two pieces.
    split: Option<Split>,
}

struct Split {
    reading: usize,
    surface: usize,
    first: Shape,
    second: Shape,
}

// Appends the pieces of a node; `base` is the reading offset of the result.
fn push_pieces(pieces: &mut Vec<Piece>, node: &Node, base: usize, boundary_before: bool) {
    let Some(split) = &node.split else {
        pieces.push(Piece {
            start: node.start - base,
            end: node.end - base,
            text: node.surface.clone(),
            boundary_before,
            left: node.left,
            right: node.right,
            cost: node.cost,
        });
        return;
    };
    let middle = node.start + split.reading - base;
    pieces.push(Piece {
        start: node.start - base,
        end: middle,
        text: node.surface[..split.surface].to_owned(),
        boundary_before,
        left: split.first.left,
        right: split.first.right,
        cost: split.first.cost,
    });
    pieces.push(Piece {
        start: middle,
        end: node.end - base,
        text: node.surface[split.surface..].to_owned(),
        // The two were committed as separate clauses.
        boundary_before: true,
        left: split.second.left,
        right: split.second.right,
        cost: split.second.cost,
    });
}

// Connection between two words that are neither BOS nor EOS.
fn connection(dict: &Dictionary, right: usize, left: usize) -> i64 {
    let mut cost = i64::from(dict.matrix[right * dict.left_count + left]);
    if let Some(seg) = &dict.segmenter {
        if seg.boundary(right, left) {
            cost += seg.suffix(right) + seg.prefix(left);
        }
    }
    cost
}

fn edge(dict: &Dictionary, prev: &Node, next: &Node, eos: bool) -> i64 {
    let bos = prev.start == 0 && prev.end == 0;
    if !eos && !bos {
        return connection(dict, prev.right, next.left);
    }
    let mut cost = i64::from(dict.matrix[prev.right * dict.left_count + next.left]);
    if let Some(seg) = &dict.segmenter {
        cost += if eos {
            seg.suffix(prev.right)
        } else {
            seg.prefix(next.left)
        };
    }
    cost
}

struct State {
    node: usize,
    next: Option<usize>,
    backward: i64,
}

fn allowed_split(dict: &Dictionary, prev: &Node, next: &Node, split: Option<usize>) -> bool {
    if !split.is_some_and(|point| prev.end == point && next.start == point) {
        return true;
    }
    // Unknown nodes (context ID 0) do not have POS boundary data.
    prev.right == 0
        || next.left == 0
        || dict
            .segmenter
            .as_ref()
            .is_none_or(|seg| seg.boundary(prev.right, next.left))
}

/// A UI segment. Fixed parts have a reading for lookup but an immutable surface.
pub(crate) struct ContextPart<'a> {
    pub reading: &'a str,
    pub fixed_surface: Option<&'a str>,
}

struct FixedRange<'a> {
    start: usize,
    end: usize,
    surface: &'a str,
}

#[derive(Default)]
struct Constraints<'a> {
    cuts: Vec<usize>,
    fixed: Vec<FixedRange<'a>>,
    focus: Option<(usize, usize)>,
    protected: Option<&'a crate::restructure::Prepared>,
    exact: bool,
    resegment: Option<Resegment>,
}

struct Resegment {
    current_first_len: usize,
    max_cost_delta: i64,
}

/// Rank a focused normal segment by the cheapest full path through surrounding
/// segments and exact fixed words. Unsupported fixed words are hard barriers,
/// not invented POS IDs. Other normal segments remain free during ranking.
pub(crate) fn contextual_candidates<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    parts: &[ContextPart<'_>],
    focus: usize,
    limit: usize,
) -> Option<Vec<String>> {
    let lexicon = lexicon.into();
    let dict = lexicon.dict;
    if focus >= parts.len() || parts[focus].fixed_surface.is_some() {
        return None;
    }
    let supported = |part: &ContextPart<'_>| {
        part.fixed_surface.is_none_or(|surface| {
            dict.get_words(part.reading)
                .iter()
                .any(|w| w.surface == surface)
        })
    };
    let begin = (0..focus)
        .rev()
        .find(|i| !supported(&parts[*i]))
        .map_or(0, |i| i + 1);
    let end = (focus + 1..parts.len())
        .find(|i| !supported(&parts[*i]))
        .unwrap_or(parts.len());
    if !parts[begin..end]
        .iter()
        .any(|part| part.fixed_surface.is_some())
    {
        return None;
    }
    let mut reading = String::new();
    let mut constraints = Constraints::default();
    let mut offset = 0;
    for (index, part) in parts.iter().enumerate().take(end).skip(begin) {
        let next = offset + part.reading.chars().count();
        if next == offset {
            return None;
        }
        if index == focus {
            constraints.focus = Some((offset, next));
        }
        if let Some(surface) = part.fixed_surface {
            constraints.fixed.push(FixedRange {
                start: offset,
                end: next,
                surface,
            });
        }
        if offset > 0 {
            constraints.cuts.push(offset);
        }
        reading.push_str(part.reading);
        offset = next;
    }
    if offset > 256 {
        return None;
    }
    Some(search(lexicon, &reading, limit, None, &constraints))
}

pub(crate) fn candidates<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    limit: usize,
) -> Vec<String> {
    candidates_with_boundary(lexicon, reading, limit, None)
}

/// `split` is a character offset in the reading. Never let one node span it;
/// if the segmenter is present, accept only an actual segment boundary there.
pub(super) fn candidates_with_boundary<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    limit: usize,
    split: Option<usize>,
) -> Vec<String> {
    search(
        lexicon.into(),
        reading,
        limit,
        split,
        &Constraints::default(),
    )
}

fn search(
    lexicon: Lexicon<'_>,
    reading: &str,
    limit: usize,
    split: Option<usize>,
    constraints: &Constraints<'_>,
) -> Vec<String> {
    search_paths(lexicon, reading, limit, split, constraints, None)
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

pub(crate) fn paths<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    limit: usize,
) -> Vec<Candidate> {
    search_paths(
        lexicon.into(),
        reading,
        limit,
        None,
        &Constraints::default(),
        None,
    )
}

/// Search the product of the reading lattice and a byte-prefix automaton.
/// Bytes, rather than chars, also support a BPE token ending inside UTF-8.
pub(crate) fn with_prefix<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    prefix: &[u8],
) -> Option<Candidate> {
    search_paths(
        lexicon.into(),
        reading,
        2,
        None,
        &Constraints::default(),
        Some(prefix),
    )
    .into_iter()
    .next()
}

pub(crate) fn exact_path<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    surface: &str,
) -> Option<Candidate> {
    let constraints = Constraints {
        exact: true,
        ..Default::default()
    };
    search_paths(
        lexicon.into(),
        reading,
        2,
        None,
        &constraints,
        Some(surface.as_bytes()),
    )
    .into_iter()
    .next()
}

pub(crate) fn protected_paths<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    input: &crate::restructure::Prepared,
    limit: usize,
    prefix: Option<&[u8]>,
) -> Vec<Candidate> {
    let constraints = Constraints {
        protected: Some(input),
        ..Default::default()
    };
    search_paths(
        lexicon.into(),
        &input.reading,
        limit,
        None,
        &constraints,
        prefix,
    )
}

/// Searches whole-reading paths whose first clause differs in length from
/// `current_first_len`, keeping at most one cheapest tail per distinct first
/// clause surface within `max_cost_delta` of the best path.
pub(crate) fn resegment_paths<'a>(
    lexicon: impl Into<Lexicon<'a>>,
    reading: &str,
    current_first_len: usize,
    limit: usize,
    max_cost_delta: i64,
) -> Vec<Candidate> {
    if limit == 0 {
        return Vec::new();
    }
    let constraints = Constraints {
        resegment: Some(Resegment {
            current_first_len,
            max_cost_delta,
        }),
        ..Default::default()
    };
    search_paths(lexicon.into(), reading, limit, None, &constraints, None)
}

fn search_paths(
    lexicon: Lexicon<'_>,
    reading: &str,
    limit: usize,
    split: Option<usize>,
    constraints: &Constraints<'_>,
    prefix: Option<&[u8]>,
) -> Vec<Candidate> {
    let Lexicon {
        dict,
        learned,
        user,
        before,
    } = lexicon;
    let no_words = Words::default();
    let user = user.unwrap_or(&no_words);
    let learned = learned.filter(|index| !index.is_empty());
    // The known previous clause precedes the start of the searched reading;
    // a contextual search that starts at an earlier segment has it inside.
    let following = match (learned, before) {
        (Some(index), Some((reading, surface)))
            if constraints.focus.is_none_or(|(start, _)| start == 0) =>
        {
            index.following(reading, surface)
        }
        _ => &[],
    };
    // Registered words split into parts: the second part ranks first when its
    // first part is the clause right before.
    let user_following = match before {
        Some((reading, surface)) if constraints.focus.is_none_or(|(start, _)| start == 0) => {
            user.following(reading, surface)
        }
        _ => &[],
    };
    let max_reading = dict
        .max_reading
        .max(learned.map_or(0, |index| index.max_reading))
        .max(user.max_reading);
    if reading.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut positions: Vec<usize> = reading.char_indices().map(|(i, _)| i).collect();
    positions.push(reading.len());
    let length = positions.len() - 1;
    let fallback = constraints.protected.map_or_else(
        || {
            constraints.focus.map_or(reading, |(start, end)| {
                &reading[positions[start]..positions[end]]
            })
        },
        |input| input.literal(),
    );
    let literal = || {
        let mut candidate = Candidate::literal(fallback);
        if constraints.protected.is_some() {
            candidate.pieces[0].end = length;
        }
        candidate
    };
    if length > 256 && constraints.resegment.is_some() {
        return Vec::new();
    }
    if (limit == 1 && constraints.resegment.is_none()) || length > 256 {
        return if prefix.is_none_or(|prefix| {
            if constraints.exact {
                fallback.as_bytes() == prefix
            } else {
                fallback.as_bytes().starts_with(prefix)
            }
        }) {
            vec![literal()]
        } else {
            Vec::new()
        };
    }
    let split = split.filter(|&point| point > 0 && point < length);
    let crosses_cut = |start, end| {
        split.is_some_and(|point| start < point && end > point)
            || constraints
                .cuts
                .iter()
                .any(|point| start < *point && end > *point)
    };
    let mut nodes = vec![Node {
        start: 0,
        end: 0,
        surface: String::new(),
        left: 0,
        right: 0,
        cost: 0,
        forward: 0,
        split: None,
    }];
    let mut ending: Vec<Vec<usize>> = vec![Vec::new(); length + 1];
    ending[0].push(0);
    for start in 0..length {
        if let Some(fixed) = constraints
            .fixed
            .iter()
            .find(|fixed| fixed.start <= start && start < fixed.end)
        {
            if start == fixed.start {
                let key = &reading[positions[start]..positions[fixed.end]];
                {
                    let dict_words = dict.get_words(key);
                    let user_words = user.lookup(dict, key);
                    let words = dict_words.iter().chain(user_words.iter());
                    for word in words.filter(|word| word.surface == fixed.surface) {
                        ending[fixed.end].push(nodes.len());
                        nodes.push(Node {
                            start,
                            end: fixed.end,
                            surface: fixed.surface.into(),
                            left: word.left,
                            right: word.right,
                            cost: i64::from(word.cost),
                            forward: i64::MAX,
                            split: None,
                        });
                    }
                }
            }
            // No dictionary alternative or unknown arc can change this span.
            continue;
        }
        for end in start + 1..=length {
            if crosses_cut(start, end) {
                break;
            }
            if positions[end] - positions[start] > max_reading {
                break;
            }
            let key = &reading[positions[start]..positions[end]];
            let words = dict.get_words(key);
            let user_words = user.lookup(dict, key);
            let user_words = &*user_words;
            let history = learned.map_or(&[][..], |index| index.surfaces(key));
            let bonus = |surface: &str| {
                let pair = following
                    .iter()
                    .filter(|pair| start == 0 && pair.reading == key && pair.surface == surface)
                    .map(|pair| pair.bonus)
                    .sum::<i64>();
                let registered = if start == 0 {
                    user_following
                        .iter()
                        .filter(|next| next.reading == key && next.word.surface == surface)
                        .map(|_| Words::PAIR_BONUS)
                        .sum::<i64>()
                } else {
                    0
                };
                history
                    .iter()
                    .find(|(learned, _)| learned == surface)
                    .map_or(0, |(_, learned)| learned.bonus)
                    + pair
                    + registered
            };
            for word in words.iter().chain(user_words) {
                ending[end].push(nodes.len());
                nodes.push(Node {
                    start,
                    end,
                    surface: word.surface.clone(),
                    left: word.left,
                    right: word.right,
                    cost: i64::from(word.cost) - bonus(&word.surface),
                    forward: i64::MAX,
                    split: None,
                });
            }
            // The rest of a registered word right after its first part: its own
            // arc, unless the same surface is already a word of this reading.
            if start == 0 {
                for next in user_following.iter().filter(|next| next.reading == key) {
                    let present = words.iter().any(|w| w.surface == next.word.surface)
                        || user_words.iter().any(|w| w.surface == next.word.surface);
                    if !present {
                        ending[end].push(nodes.len());
                        nodes.push(Node {
                            start,
                            end,
                            surface: next.word.surface.clone(),
                            left: next.word.left,
                            right: next.word.right,
                            cost: i64::from(next.word.cost),
                            forward: i64::MAX,
                            split: None,
                        });
                    }
                }
            }
            // A learned surface that is not one dictionary word (a clause, or a
            // katakana / kana choice) is one node shaped like its dictionary path.
            for (surface, learned) in history {
                if !dict.allows_surface(key, surface) {
                    continue;
                }
                if words.iter().any(|word| &word.surface == surface)
                    || user_words.iter().any(|word| &word.surface == surface)
                {
                    continue;
                }
                let Some(shape) = learned.shape(dict, key, surface) else {
                    continue;
                };
                ending[end].push(nodes.len());
                nodes.push(Node {
                    start,
                    end,
                    surface: surface.clone(),
                    left: shape.left,
                    right: shape.right,
                    cost: shape.cost - bonus(surface),
                    forward: i64::MAX,
                    split: None,
                });
            }
            // A learned pair of clauses: the second clause gets the pair bonus
            // only when it directly follows the first one.
            for pair in learned.map_or(&[][..], |index| index.pairs(key)) {
                if !dict.allows_surface(&pair.before_reading, &pair.before_surface)
                    || !dict.allows_surface(&pair.reading, &pair.surface)
                {
                    continue;
                }
                let Some((first, second)) = pair.shapes(dict) else {
                    continue;
                };
                let index = learned.expect("pairs come from the index");
                let cost = first.cost + connection(dict, first.right, second.left) + second.cost
                    - index.bonus(&pair.before_reading, &pair.before_surface)
                    - index.bonus(&pair.reading, &pair.surface)
                    - pair.bonus
                    - following
                        .iter()
                        .filter(|previous| {
                            start == 0
                                && previous.reading == pair.before_reading
                                && previous.surface == pair.before_surface
                        })
                        .map(|previous| previous.bonus)
                        .sum::<i64>();
                ending[end].push(nodes.len());
                nodes.push(Node {
                    start,
                    end,
                    surface: format!("{}{}", pair.before_surface, pair.surface),
                    left: first.left,
                    right: second.right,
                    cost,
                    forward: i64::MAX,
                    split: Some(Split {
                        reading: pair.before_reading.chars().count(),
                        surface: pair.before_surface.len(),
                        first,
                        second,
                    }),
                });
            }
        }
        // Unknown character arcs coexist with dictionary entries, not just when lookup fails.
        // An ASCII run also gets a single arc even if a one-letter dictionary word exists.
        let mut unknown_ends = vec![start + 1];
        if reading[positions[start]..positions[start + 1]]
            .bytes()
            .all(|c| c.is_ascii_alphabetic())
        {
            let mut end = start + 1;
            while end < length
                && !crosses_cut(start, end + 1)
                && reading[positions[end]..positions[end + 1]]
                    .bytes()
                    .all(|c| c.is_ascii_alphabetic())
            {
                end += 1;
            }
            if end > start + 1 {
                unknown_ends.push(end);
            }
        }
        for end in unknown_ends {
            ending[end].push(nodes.len());
            nodes.push(Node {
                start,
                end,
                surface: reading[positions[start]..positions[end]].into(),
                left: 0,
                right: 0,
                cost: UNKNOWN_COST,
                forward: i64::MAX,
                split: None,
            });
        }
    }
    if let Some(input) = constraints.protected {
        for (start, end, surface) in input.fixed_arcs() {
            ending[end].push(nodes.len());
            nodes.push(Node {
                start,
                end,
                surface: surface.to_owned(),
                left: 0,
                right: 0,
                cost: UNKNOWN_COST,
                forward: i64::MAX,
                split: None,
            });
        }
        for entries in &mut ending {
            entries.retain(|&id| {
                id == 0 || input.accepts(nodes[id].start, nodes[id].end, &nodes[id].surface)
            });
        }
    }
    if let Some(prefix) = prefix {
        return prefix_path(dict, &nodes, &ending, prefix, constraints.exact)
            .into_iter()
            .collect();
    }
    if constraints.resegment.is_some() {
        // Keep only the cheapest normal word per (start, left, right) so homophones
        // cannot crowd the beam or A* queue ahead of alternative segmentations.
        for entries in &mut ending[1..] {
            entries.sort_by(|&a, &b| {
                nodes[a]
                    .start
                    .cmp(&nodes[b].start)
                    .then_with(|| nodes[a].left.cmp(&nodes[b].left))
                    .then_with(|| nodes[a].right.cmp(&nodes[b].right))
                    .then_with(|| nodes[a].split.is_some().cmp(&nodes[b].split.is_some()))
                    .then_with(|| nodes[a].cost.cmp(&nodes[b].cost))
                    .then_with(|| nodes[a].surface.cmp(&nodes[b].surface))
            });
            entries.dedup_by(|&mut a, &mut b| {
                nodes[a].split.is_none()
                    && nodes[b].split.is_none()
                    && (nodes[a].start, nodes[a].left, nodes[a].right)
                        == (nodes[b].start, nodes[b].left, nodes[b].right)
            });
        }
    }
    // Forward Viterbi. Beam-prune nodes at each end position but keep a
    // single-char unknown arc so a missing word never disconnects the lattice.
    for end in 1..=length {
        for &id in &ending[end] {
            let start = nodes[id].start;
            let best = ending[start]
                .iter()
                .filter_map(|&prev| {
                    if nodes[prev].forward == i64::MAX
                        || !allowed_split(dict, &nodes[prev], &nodes[id], split)
                    {
                        return None;
                    }
                    Some({
                        nodes[prev].forward
                            + nodes[id].cost
                            + edge(dict, &nodes[prev], &nodes[id], false)
                    })
                })
                .min();
            if let Some(cost) = best {
                nodes[id].forward = cost;
            }
        }
        ending[end].sort_by(|&a, &b| {
            nodes[a]
                .forward
                .cmp(&nodes[b].forward)
                .then_with(|| nodes[a].surface.cmp(&nodes[b].surface))
                .then_with(|| nodes[a].left.cmp(&nodes[b].left))
        });
        ending[end].retain(|&id| nodes[id].forward != i64::MAX);
        if ending[end].len() > BEAM {
            let unknown = ending[end].iter().copied().find(|&id| {
                nodes[id].end == nodes[id].start + 1 && nodes[id].left == 0 && nodes[id].right == 0
            });
            ending[end].truncate(BEAM);
            if let Some(id) = unknown {
                if !ending[end].contains(&id) {
                    ending[end][BEAM - 1] = id;
                }
            }
        }
    }
    let eos = nodes.len();
    nodes.push(Node {
        start: length,
        end: length,
        surface: String::new(),
        left: 0,
        right: 0,
        cost: 0,
        forward: i64::MAX,
        split: None,
    });
    if let Some(best) = ending[length]
        .iter()
        .map(|&prev| nodes[prev].forward + edge(dict, &nodes[prev], &nodes[eos], true))
        .min()
    {
        nodes[eos].forward = best;
    } else if constraints.resegment.is_some() {
        return Vec::new();
    } else {
        return vec![literal()];
    }

    if let Some(reseg) = &constraints.resegment {
        return resegment_candidates(dict, &nodes, &ending, length, eos, limit, split, reseg);
    }

    // An A* state is one node and an already chosen suffix. Forward costs are
    // an admissible exact-prefix heuristic, including boundary penalties.
    let mut states = vec![State {
        node: eos,
        next: None,
        backward: 0,
    }];
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((nodes[eos].forward, 0usize)));
    let mut result = Vec::new();
    let mut unique = HashSet::new();
    while let Some(Reverse((_, state_id))) = queue.pop() {
        let current = &states[state_id];
        if current.node == 0 {
            let mut surface = String::new();
            let mut pieces = Vec::new();
            let mut previous = 0;
            let mut cursor = current.next;
            while let Some(id) = cursor {
                let node = &nodes[states[id].node];
                if constraints
                    .focus
                    .is_none_or(|(start, end)| node.start >= start && node.end <= end)
                {
                    surface.push_str(&node.surface);
                    if node.end > node.start {
                        let base = constraints.focus.map_or(0, |(start, _)| start);
                        let boundary_before = dict
                            .segmenter
                            .as_ref()
                            .is_none_or(|seg| seg.boundary(nodes[previous].right, node.left));
                        push_pieces(&mut pieces, node, base, boundary_before);
                    }
                }
                previous = states[id].node;
                cursor = states[id].next;
            }
            // The reading itself ranks like any other path: a kana word
            // (そもそも, やはり) may be the best conversion. When no path
            // produces it, it is still appended as the fallback.
            if unique.insert(surface.clone()) {
                result.push(Candidate {
                    text: surface,
                    pieces,
                });
            }
            // One slot stays reserved for the fallback until a path produced it.
            let reserved = usize::from(!unique.contains(fallback));
            if result.len() >= limit.saturating_sub(reserved) {
                break;
            }
        } else {
            if states.len() >= MAX_STATES {
                break;
            }
            let node_id = current.node;
            let start = nodes[node_id].start;
            let from = if start == 0 {
                &ending[0]
            } else {
                &ending[start]
            };
            for &prev in from {
                if !allowed_split(dict, &nodes[prev], &nodes[node_id], split) {
                    continue;
                }
                let backward = states[state_id].backward
                    + nodes[node_id].cost
                    + edge(dict, &nodes[prev], &nodes[node_id], node_id == eos);
                let priority = backward + nodes[prev].forward;
                let next_id = states.len();
                states.push(State {
                    node: prev,
                    next: Some(state_id),
                    backward,
                });
                queue.push(Reverse((priority, next_id)));
                if states.len() >= MAX_STATES {
                    break;
                }
            }
        }
    }
    if unique.insert(fallback.into()) {
        result.push(literal());
    }
    result
}

/// Searches first-clause resegmentations without enumerating suffix combinations:
/// Backward Viterbi computes the exact minimum suffix cost after every node, then
/// a best-first search expands only within the first clause (`0..k`) until a
/// clause boundary is reached.
#[allow(clippy::too_many_arguments)]
fn resegment_candidates(
    dict: &Dictionary,
    nodes: &[Node],
    ending: &[Vec<usize>],
    length: usize,
    eos: usize,
    limit: usize,
    split: Option<usize>,
    reseg: &Resegment,
) -> Vec<Candidate> {
    const MAX_RESEGMENT_STATES: usize = 4_000;
    struct FirstPrefix {
        node: usize,
        prev: Option<usize>,
        cost: i64,
    }
    #[derive(Clone, Copy)]
    enum ResegStep {
        Extend(usize),
        Complete { prefix: usize, next: usize },
    }

    let mut starting = vec![Vec::new(); length + 1];
    for entries in &ending[1..=length] {
        for &id in entries {
            starting[nodes[id].start].push(id);
        }
    }
    let mut backward_after = vec![i64::MAX; nodes.len()];
    let mut best_next = vec![usize::MAX; nodes.len()];
    for &id in &ending[length] {
        backward_after[id] = edge(dict, &nodes[id], &nodes[eos], true);
        best_next[id] = eos;
    }
    for pos in (1..length).rev() {
        for &id in &ending[pos] {
            let mut best_cost = i64::MAX;
            let mut best = usize::MAX;
            for &next_id in &starting[pos] {
                let after = backward_after[next_id];
                if after == i64::MAX || !allowed_split(dict, &nodes[id], &nodes[next_id], split) {
                    continue;
                }
                let candidate = edge(dict, &nodes[id], &nodes[next_id], false)
                    .saturating_add(nodes[next_id].cost)
                    .saturating_add(after);
                if candidate < best_cost {
                    best_cost = candidate;
                    best = next_id;
                }
            }
            backward_after[id] = best_cost;
            best_next[id] = best;
        }
    }

    let cost_limit = nodes[eos].forward.saturating_add(reseg.max_cost_delta);
    let mut prefixes = Vec::new();
    let mut steps = Vec::new();
    let mut queue = BinaryHeap::new();
    let push_step = |cost: i64, step: ResegStep, steps: &mut Vec<ResegStep>, queue: &mut BinaryHeap<Reverse<(i64, usize)>>| {
        let id = steps.len();
        steps.push(step);
        queue.push(Reverse((cost, id)));
    };

    for &first_id in &starting[0] {
        let after = backward_after[first_id];
        if after == i64::MAX || !allowed_split(dict, &nodes[0], &nodes[first_id], split) {
            continue;
        }
        let cost = edge(dict, &nodes[0], &nodes[first_id], false).saturating_add(nodes[first_id].cost);
        let total = cost.saturating_add(after);
        if total > cost_limit {
            continue;
        }
        let prefix = prefixes.len();
        prefixes.push(FirstPrefix {
            node: first_id,
            prev: None,
            cost,
        });
        if let Some(split_node) = &nodes[first_id].split {
            if split_node.reading != reseg.current_first_len {
                push_step(
                    total,
                    ResegStep::Complete {
                        prefix,
                        next: best_next[first_id],
                    },
                    &mut steps,
                    &mut queue,
                );
            }
        } else if nodes[first_id].end == length {
            if length != reseg.current_first_len {
                push_step(
                    total,
                    ResegStep::Complete { prefix, next: eos },
                    &mut steps,
                    &mut queue,
                );
            }
        } else {
            push_step(total, ResegStep::Extend(prefix), &mut steps, &mut queue);
        }
    }

    let mut result = Vec::new();
    let mut unique = HashSet::new();
    while let Some(Reverse((priority, step_id))) = queue.pop() {
        if priority > cost_limit {
            break;
        }
        match steps[step_id] {
            ResegStep::Complete { prefix, next } => {
                let mut chain = Vec::new();
                let mut cur = Some(prefix);
                while let Some(idx) = cur {
                    chain.push(prefixes[idx].node);
                    cur = prefixes[idx].prev;
                }
                chain.reverse();
                let last = &nodes[*chain.last().unwrap()];
                let first_end = last.split.as_ref().map_or(last.end, |s| last.start + s.reading);
                if first_end == reseg.current_first_len {
                    continue;
                }
                let mut first_surface = String::new();
                for &id in &chain[..chain.len() - 1] {
                    first_surface.push_str(&nodes[id].surface);
                }
                if let Some(s) = &last.split {
                    first_surface.push_str(&last.surface[..s.surface]);
                } else {
                    first_surface.push_str(&last.surface);
                }
                if !unique.insert(first_surface) {
                    continue;
                }
                let mut surface = String::new();
                let mut pieces = Vec::new();
                let mut previous = 0;
                let mut push_node = |id: usize| {
                    let node = &nodes[id];
                    surface.push_str(&node.surface);
                    if node.end > node.start {
                        let boundary_before = dict
                            .segmenter
                            .as_ref()
                            .is_none_or(|seg| seg.boundary(nodes[previous].right, node.left));
                        push_pieces(&mut pieces, node, 0, boundary_before);
                    }
                    previous = id;
                };
                for &id in &chain {
                    push_node(id);
                }
                let mut cursor = next;
                while cursor != eos && cursor < nodes.len() {
                    push_node(cursor);
                    cursor = best_next[cursor];
                }
                result.push(Candidate {
                    text: surface,
                    pieces,
                });
                if result.len() >= limit {
                    break;
                }
            }
            ResegStep::Extend(prefix) => {
                if steps.len() >= MAX_RESEGMENT_STATES {
                    continue;
                }
                let last_id = prefixes[prefix].node;
                let pos = nodes[last_id].end;
                for &next_id in &starting[pos] {
                    let after = backward_after[next_id];
                    if after == i64::MAX
                        || !allowed_split(dict, &nodes[last_id], &nodes[next_id], split)
                    {
                        continue;
                    }
                    let step_cost = edge(dict, &nodes[last_id], &nodes[next_id], false)
                        .saturating_add(nodes[next_id].cost);
                    let next_cost = prefixes[prefix].cost.saturating_add(step_cost);
                    let total = next_cost.saturating_add(after);
                    if total > cost_limit {
                        continue;
                    }
                    let boundary_before = dict
                        .segmenter
                        .as_ref()
                        .is_none_or(|seg| seg.boundary(nodes[last_id].right, nodes[next_id].left));
                    if boundary_before {
                        if pos != reseg.current_first_len {
                            push_step(
                                total,
                                ResegStep::Complete {
                                    prefix,
                                    next: next_id,
                                },
                                &mut steps,
                                &mut queue,
                            );
                        }
                    } else {
                        let new_prefix = prefixes.len();
                        prefixes.push(FirstPrefix {
                            node: next_id,
                            prev: Some(prefix),
                            cost: next_cost,
                        });
                        if let Some(split_node) = &nodes[next_id].split {
                            if nodes[next_id].start + split_node.reading != reseg.current_first_len {
                                push_step(
                                    total,
                                    ResegStep::Complete {
                                        prefix: new_prefix,
                                        next: best_next[next_id],
                                    },
                                    &mut steps,
                                    &mut queue,
                                );
                            }
                        } else if nodes[next_id].end == length {
                            if length != reseg.current_first_len {
                                push_step(
                                    total,
                                    ResegStep::Complete {
                                        prefix: new_prefix,
                                        next: eos,
                                    },
                                    &mut steps,
                                    &mut queue,
                                );
                            }
                        } else {
                            push_step(total, ResegStep::Extend(new_prefix), &mut steps, &mut queue);
                        }
                    }
                    if steps.len() >= MAX_RESEGMENT_STATES {
                        break;
                    }
                }
            }
        }
    }
    result
}

fn prefix_path(
    dict: &Dictionary,
    nodes: &[Node],
    ending: &[Vec<usize>],
    prefix: &[u8],
    exact: bool,
) -> Option<Candidate> {
    use std::collections::HashMap;
    struct Step {
        node: usize,
        matched: usize,
        cost: i64,
        prev: Option<usize>,
    }
    let mut steps = vec![Step {
        node: 0,
        matched: 0,
        cost: 0,
        prev: None,
    }];
    let mut at = vec![Vec::new(); ending.len()];
    at[0].push(0);
    for end in 1..ending.len() {
        let mut best: HashMap<(usize, usize), usize> = HashMap::new();
        for &node_id in &ending[end] {
            let node = &nodes[node_id];
            for &prev_id in &at[node.start] {
                let prev = &steps[prev_id];
                if exact && node.surface.len() > prefix.len() - prev.matched {
                    continue;
                }
                let count = (prefix.len() - prev.matched).min(node.surface.len());
                if prefix[prev.matched..prev.matched + count] != node.surface.as_bytes()[..count] {
                    continue;
                }
                let matched = prev.matched + count;
                let cost = prev.cost + node.cost + edge(dict, &nodes[prev.node], node, false);
                let key = (node_id, matched);
                if best.get(&key).is_some_and(|&id| steps[id].cost <= cost) {
                    continue;
                }
                if steps.len() >= MAX_STATES {
                    return None;
                }
                let id = steps.len();
                steps.push(Step {
                    node: node_id,
                    matched,
                    cost,
                    prev: Some(prev_id),
                });
                best.insert(key, id);
            }
        }
        let mut ranked: Vec<_> = best.into_values().collect();
        ranked.sort_by_key(|&id| (steps[id].cost, steps[id].node, steps[id].matched));
        let mut counts = HashMap::<usize, usize>::new();
        ranked.retain(|&id| {
            let count = counts.entry(steps[id].matched).or_default();
            *count += 1;
            *count <= BEAM
        });
        at[end] = ranked;
    }
    let eos = Node {
        start: ending.len() - 1,
        end: ending.len() - 1,
        surface: String::new(),
        left: 0,
        right: 0,
        cost: 0,
        forward: 0,
        split: None,
    };
    let mut cursor = at
        .last()?
        .iter()
        .copied()
        .filter(|&id| steps[id].matched == prefix.len())
        .min_by_key(|&id| steps[id].cost + edge(dict, &nodes[steps[id].node], &eos, true))?;
    let mut pieces = Vec::new();
    while let Some(prev) = steps[cursor].prev {
        let node = &nodes[steps[cursor].node];
        let boundary_before = dict
            .segmenter
            .as_ref()
            .is_none_or(|seg| seg.boundary(nodes[steps[prev].node].right, node.left));
        let mut own = Vec::new();
        push_pieces(&mut own, node, 0, boundary_before);
        pieces.extend(own.into_iter().rev());
        cursor = prev;
    }
    pieces.reverse();
    Some(Candidate {
        text: pieces.iter().map(|piece| piece.text.as_str()).collect(),
        pieces,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::Word;
    use crate::segmenter::Segmenter;

    #[test]
    fn n_best_shares_context_and_kana_ranks_by_cost() {
        let mut dic = Dictionary::default();
        dic.left_count = 2;
        dic.matrix = vec![0; 4];
        dic.max_reading = 6;
        dic.words.insert(
            "か".into(),
            vec![
                Word {
                    surface: "甲".into(),
                    left: 1,
                    right: 1,
                    cost: 1,
                },
                Word {
                    surface: "課".into(),
                    left: 1,
                    right: 1,
                    cost: 2,
                },
            ],
        );
        dic.words.insert(
            "な".into(),
            vec![Word {
                surface: "名".into(),
                left: 1,
                right: 1,
                cost: 1,
            }],
        );
        dic.words.insert(
            "かな".into(),
            vec![
                Word {
                    surface: "かな".into(),
                    left: 1,
                    right: 1,
                    cost: 0,
                },
                Word {
                    surface: "仮名".into(),
                    left: 1,
                    right: 1,
                    cost: 4,
                },
            ],
        );
        // The kana word is the cheapest path and is not pushed to the end.
        assert_eq!(
            dic.candidates("かな", 4),
            vec!["かな", "甲名", "課名", "仮名"]
        );
        assert_eq!(dic.candidates("かな", 1), vec!["かな"]);
        let kanai = dic.candidates("かない", 4); // かな + unknown い: the reading is a real path, listed once.
        assert_eq!(kanai.iter().filter(|text| *text == "かない").count(), 1);
        assert_eq!(kanai.len(), 4);
        let forced = dic.candidates_with_boundary("かな", 6, 1);
        assert!(!forced.contains(&"仮名".to_owned())); // a node must not straddle the split.
        assert_eq!(&forced[..2], &["甲名", "課名"]);
        assert_eq!(dic.candidates("かない", 4)[1], "甲名い"); // unknown arc exists beside dictionary nodes
        dic.words.insert(
            "a".into(),
            vec![Word {
                surface: "亜".into(),
                left: 1,
                right: 1,
                cost: 1,
            }],
        );
        dic.words.insert(
            "き".into(),
            vec![Word {
                surface: "木".into(),
                left: 1,
                right: 1,
                cost: 1,
            }],
        );
        assert_eq!(dic.candidates("abき", 4)[0], "ab木"); // whole alphabet run coexists with "a".
        assert_eq!(dic.candidates_with_boundary("abき", 4, 2)[0], "ab木");
        assert!(dic
            .candidates_with_boundary("abき", 4, 1)
            .contains(&"ab木".to_owned())); // two unknown arcs still compose.
        let mut data = b"MSGM".to_vec();
        for value in [1u32, 2, 2, 2, 2, 1, 4] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0u16, 1, 0, 1] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.push(0); // right ID 1 -> left ID 1 is NOT a permitted boundary.
        for _ in 0..4 {
            data.extend_from_slice(&0u16.to_le_bytes());
        }
        dic.segmenter = Some(Segmenter::parse(data, 2).unwrap());
        assert!(dic.candidates("かな", 4).contains(&"甲名".into())); // unrestricted still connects.
        assert!(!dic
            .candidates_with_boundary("かな", 6, 1)
            .contains(&"甲名".into()));
        assert!(dic
            .candidates_with_boundary("かな", 6, 1)
            .contains(&"甲な".into())); // unknown at boundary remains possible.
    }

    #[test]
    fn latin_and_digit_words_can_be_left_out_of_the_dictionary() {
        let word = |surface: &str, cost| Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        };
        let build = || {
            let mut dic = Dictionary::default();
            dic.left_count = 2;
            dic.matrix = vec![0; 4];
            dic.max_reading = 6;
            dic.words.insert(
                "ぱそこん".into(),
                vec![word("PC", 1), word("パソコン", 2), word("3D", 3)],
            );
            dic.words
                .insert("いち".into(), vec![word("1", 1), word("一", 2)]);
            dic.words.insert("てぃー".into(), vec![word("T", 1)]);
            dic.words.insert("a1".into(), vec![word("a1", 1)]);
            dic
        };
        let surfaces = |dic: &Dictionary, reading: &str| -> Vec<String> {
            dic.words_of(reading)
                .into_iter()
                .map(|word| word.0)
                .collect()
        };
        let all = build();
        assert_eq!(surfaces(&all, "ぱそこん"), ["PC", "パソコン", "3D"]);
        let mut dic = build();
        dic.restrict_scripts(false, true);
        assert_eq!(surfaces(&dic, "ぱそこん"), ["パソコン"]);
        assert_eq!(surfaces(&dic, "いち"), ["1", "一"]); // digits stay allowed.
        assert!(!dic.words.contains_key("てぃー")); // a reading left with no word is gone.
        assert_eq!(surfaces(&dic, "a1"), ["a1"]); // the reading itself has the characters.
        let mut dic = build();
        dic.restrict_scripts(true, false);
        assert_eq!(surfaces(&dic, "ぱそこん"), ["PC", "パソコン"]);
        assert_eq!(surfaces(&dic, "いち"), ["一"]);
        // The search no longer produces a removed word.
        dic.restrict_scripts(false, false);
        assert!(!dic.candidates("ぱそこん", 20).contains(&"PC".into()));
    }

    #[test]
    fn resegment_paths_returns_cheapest_tail_per_distinct_first_clause() {
        let word = |surface: &str, cost| Word {
            surface: surface.into(),
            left: 1,
            right: 1,
            cost,
        };
        let mut dict = Dictionary::default();
        dict.left_count = 2;
        dict.matrix = vec![0; 4];
        for (reading, words) in [
            ("ここでは", vec![word("ここでは", 100), word("個々では", 150)]),
            ("きものを", vec![word("着物を", 100), word("木物を", 120)]),
            ("ここで", vec![word("ここで", 120)]),
            ("はきものを", vec![word("履物を", 130)]),
            // Alternate tail sharing the same first clause "ここで": should be deduped.
            ("はきもの", vec![word("履き物", 140)]),
            ("を", vec![word("を", 50)]),
            // Too expensive compared to best path (delta > 1_000): should be pruned.
            ("ここではき", vec![word("ここでは木", 5_000)]),
            ("ものを", vec![word("者を", 5_000)]),
        ] {
            dict.max_reading = dict.max_reading.max(reading.len());
            dict.words.insert(reading.into(), words);
        }
        // Current first clause length is 4 ("ここでは"): same-length heads and
        // duplicate first-clause surfaces ("ここで") are excluded, returning one cheapest tail.
        let alts = resegment_paths(&dict, "ここではきものを", 4, 4, 1_000);
        let texts: Vec<_> = alts.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["ここで履物を"]);

        // Dense tail ambiguity (8 clauses x 5 variants = 390,625 tail paths) still finds
        // the resegmented first clause without being drowned out by suffix combinations.
        let mut dense = Dictionary::default();
        dense.left_count = 2;
        dense.matrix = vec![0; 4];
        for (reading, surfs) in [
            ("あい", vec!["相", "愛"]),
            ("うお", vec!["魚", "飢お"]),
            ("あいう", vec!["藍雨"]),
            ("お", vec!["を", "尾"]),
            ("かか", vec!["科科", "蚊蚊", "花花", "可可", "歌歌"]),
            ("きき", vec!["危機", "機器", "記紀", "鬼気", "喜喜"]),
            ("くく", vec!["九九", "句句", "区区", "苦苦", "駆駆"]),
            ("けけ", vec!["毛毛", "家家", "気気", "化化", "仮仮"]),
            ("ここ", vec!["此処", "個々", "戸々", "孤々", "糊々"]),
            ("ささ", vec!["笹", "佐々", "些々", "差々", "沙々"]),
            ("しし", vec!["獅子", "四肢", "死屍", "志士", "私私"]),
            ("すす", vec!["煤", "錫", "寿々", "鈴", "進"]),
        ] {
            dense.max_reading = dense.max_reading.max(reading.len());
            dense.words.insert(
                reading.into(),
                surfs
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| word(s, 100 + i as i32 * 10))
                    .collect(),
            );
        }
        let alts = resegment_paths(
            &dense,
            "あいうおかかききくくけけここささししすす",
            2,
            3,
            1_000,
        );
        assert!(alts.iter().any(|c| c.text.starts_with("藍雨")));
    }
}
