//! Whole-reading lattice search: forward Viterbi costs and backward A* N-best.
//! Each word is one node; alternatives are never discarded just because another
//! word with the same right context has a cheaper partial text path.
use crate::dictionary::Dictionary;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};

const BEAM: usize = 64;
const MAX_STATES: usize = 150_000;
const UNKNOWN_COST: i64 = 10_000;

/// A dictionary-interpretable result. Reading offsets count Unicode characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub boundary_before: bool,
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
}

fn edge(dict: &Dictionary, prev: &Node, next: &Node, eos: bool) -> i64 {
    let mut cost = i64::from(dict.matrix[prev.right * dict.left_count + next.left]);
    if let Some(seg) = &dict.segmenter {
        if eos {
            cost += seg.suffix(prev.right);
        } else if prev.start == 0 && prev.end == 0 {
            // BOS
            cost += seg.prefix(next.left);
        } else if seg.boundary(prev.right, next.left) {
            cost += seg.suffix(prev.right) + seg.prefix(next.left);
        }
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
}

/// Rank a focused normal segment by the cheapest full path through surrounding
/// segments and exact fixed words. Unsupported fixed words are hard barriers,
/// not invented POS IDs. Other normal segments remain free during ranking.
pub(crate) fn contextual_candidates(
    dict: &Dictionary,
    parts: &[ContextPart<'_>],
    focus: usize,
    limit: usize,
) -> Option<Vec<String>> {
    if focus >= parts.len() || parts[focus].fixed_surface.is_some() {
        return None;
    }
    let supported = |part: &ContextPart<'_>| {
        part.fixed_surface.is_none_or(|surface| {
            dict.words
                .get(part.reading)
                .is_some_and(|words| words.iter().any(|w| w.surface == surface))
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
    Some(search(dict, &reading, limit, None, &constraints))
}

pub(super) fn candidates(dict: &Dictionary, reading: &str, limit: usize) -> Vec<String> {
    candidates_with_boundary(dict, reading, limit, None)
}

/// `split` is a character offset in the reading. Never let one node span it;
/// if the segmenter is present, accept only an actual segment boundary there.
pub(super) fn candidates_with_boundary(
    dict: &Dictionary,
    reading: &str,
    limit: usize,
    split: Option<usize>,
) -> Vec<String> {
    search(dict, reading, limit, split, &Constraints::default())
}

fn search(
    dict: &Dictionary,
    reading: &str,
    limit: usize,
    split: Option<usize>,
    constraints: &Constraints<'_>,
) -> Vec<String> {
    search_paths(dict, reading, limit, split, constraints, None)
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

pub(crate) fn paths(dict: &Dictionary, reading: &str, limit: usize) -> Vec<Candidate> {
    search_paths(dict, reading, limit, None, &Constraints::default(), None)
}

/// Search the product of the reading lattice and a byte-prefix automaton.
/// Bytes, rather than chars, also support a BPE token ending inside UTF-8.
pub(crate) fn with_prefix(dict: &Dictionary, reading: &str, prefix: &[u8]) -> Option<Candidate> {
    search_paths(
        dict,
        reading,
        2,
        None,
        &Constraints::default(),
        Some(prefix),
    )
    .into_iter()
    .next()
}

pub(crate) fn exact_path(dict: &Dictionary, reading: &str, surface: &str) -> Option<Candidate> {
    let constraints = Constraints {
        exact: true,
        ..Default::default()
    };
    search_paths(
        dict,
        reading,
        2,
        None,
        &constraints,
        Some(surface.as_bytes()),
    )
    .into_iter()
    .next()
}

pub(crate) fn protected_paths(
    dict: &Dictionary,
    input: &crate::restructure::Prepared,
    limit: usize,
    prefix: Option<&[u8]>,
) -> Vec<Candidate> {
    let constraints = Constraints {
        protected: Some(input),
        ..Default::default()
    };
    search_paths(dict, &input.reading, limit, None, &constraints, prefix)
}

fn search_paths(
    dict: &Dictionary,
    reading: &str,
    limit: usize,
    split: Option<usize>,
    constraints: &Constraints<'_>,
    prefix: Option<&[u8]>,
) -> Vec<Candidate> {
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
    if limit == 1 || length > 256 {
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
                if let Some(words) = dict
                    .words
                    .get(&reading[positions[start]..positions[fixed.end]])
                {
                    for word in words.iter().filter(|word| word.surface == fixed.surface) {
                        ending[fixed.end].push(nodes.len());
                        nodes.push(Node {
                            start,
                            end: fixed.end,
                            surface: fixed.surface.into(),
                            left: word.left,
                            right: word.right,
                            cost: i64::from(word.cost),
                            forward: i64::MAX,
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
            if positions[end] - positions[start] > dict.max_reading {
                break;
            }
            if let Some(words) = dict.words.get(&reading[positions[start]..positions[end]]) {
                for word in words {
                    ending[end].push(nodes.len());
                    nodes.push(Node {
                        start,
                        end,
                        surface: word.surface.clone(),
                        left: word.left,
                        right: word.right,
                        cost: i64::from(word.cost),
                        forward: i64::MAX,
                    });
                }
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
    });
    if let Some(best) = ending[length]
        .iter()
        .map(|&prev| nodes[prev].forward + edge(dict, &nodes[prev], &nodes[eos], true))
        .min()
    {
        nodes[eos].forward = best;
    } else {
        return vec![literal()];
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
                        pieces.push(Piece {
                            start: node.start - base,
                            end: node.end - base,
                            text: node.surface.clone(),
                            boundary_before: dict
                                .segmenter
                                .as_ref()
                                .is_none_or(|seg| seg.boundary(nodes[previous].right, node.left)),
                        });
                    }
                }
                previous = states[id].node;
                cursor = states[id].next;
            }
            if (surface != fallback || constraints.protected.is_some())
                && unique.insert(surface.clone())
            {
                result.push(Candidate {
                    text: surface,
                    pieces,
                });
            }
            if result.len() >= limit.saturating_sub(1) {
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
        pieces.push(Piece {
            start: node.start,
            end: node.end,
            text: node.surface.clone(),
            boundary_before: dict
                .segmenter
                .as_ref()
                .is_none_or(|seg| seg.boundary(nodes[steps[prev].node].right, node.left)),
        });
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
    fn n_best_shares_context_and_kana_is_last() {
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
        assert_eq!(
            dic.candidates("かな", 4),
            vec!["甲名", "課名", "仮名", "かな"]
        );
        assert_eq!(dic.candidates("かな", 1), vec!["かな"]);
        let forced = dic.candidates_with_boundary("かな", 6, 1);
        assert!(!forced.contains(&"仮名".to_owned())); // a node must not straddle the split.
        assert_eq!(&forced[..2], &["甲名", "課名"]);
        assert_eq!(dic.candidates("かない", 4)[0], "甲名い"); // unknown arc exists beside dictionary nodes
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
}
