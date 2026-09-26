//! Whole-reading lattice search: forward Viterbi costs and backward A* N-best.
//! Each word is one node; alternatives are never discarded just because another
//! word with the same right context has a cheaper partial text path.
use crate::conversion::Dictionary;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

const BEAM: usize = 64;
const MAX_STATES: usize = 150_000;
const UNKNOWN_COST: i64 = 10_000;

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
    if reading.is_empty() || limit == 0 {
        return Vec::new();
    }
    if limit == 1 {
        return vec![reading.into()];
    }
    let mut positions: Vec<usize> = reading.char_indices().map(|(i, _)| i).collect();
    positions.push(reading.len());
    let length = positions.len() - 1;
    let split = split.filter(|&point| point > 0 && point < length);
    if length > 256 {
        return vec![reading.into()];
    }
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
        for end in start + 1..=length {
            if split.is_some_and(|point| start < point && end > point) {
                break;
            }
            if positions[end] - positions[start] > dict.max_reading {
                break;
            }
            if let Some(words) = dict.words.get(&reading[positions[start]..positions[end]]) {
                // Identical surface and context IDs have the same outgoing costs.
                let mut best = HashMap::new();
                for word in words {
                    let key = (word.surface.as_str(), word.left, word.right);
                    best.entry(key)
                        .and_modify(|cost: &mut i32| *cost = (*cost).min(word.cost))
                        .or_insert(word.cost);
                }
                let mut best: Vec<_> = best.into_iter().collect();
                best.sort_by(|a, b| a.0.cmp(&b.0));
                for ((surface, left, right), cost) in best {
                    ending[end].push(nodes.len());
                    nodes.push(Node {
                        start,
                        end,
                        surface: surface.into(),
                        left,
                        right,
                        cost: i64::from(cost),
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
                && !split.is_some_and(|point| end == point)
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
        return vec![reading.into()];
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
            let mut cursor = current.next;
            while let Some(id) = cursor {
                surface.push_str(&nodes[states[id].node].surface);
                cursor = states[id].next;
            }
            if surface != reading && unique.insert(surface.clone()) {
                result.push(surface);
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
    if unique.insert(reading.into()) {
        result.push(reading.into());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversion::Word;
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
