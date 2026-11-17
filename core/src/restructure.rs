//! Reading-aligned surface constraints for flexible fixed input. Only dictionary
//! paths are projected; generated model text never supplies an alignment.
use crate::{
    dictionary::Dictionary,
    input::{InputRun, InputText},
    search,
};

// Runs that may share a clause form one group; a group is searched as one
// reading. `merge` controls joining, `split` (in `Prepared::boundary`) where
// clause boundaries may fall inside a run.
pub(crate) fn groups(input: InputText) -> Vec<InputText> {
    let mut result: Vec<InputText> = Vec::new();
    for run in input.0 {
        let flexible = run.merge && run.alternatives.is_empty();
        if flexible
            && result
                .last()
                .is_some_and(|group| group.0.iter().all(|r| r.merge && r.alternatives.is_empty()))
        {
            result.last_mut().unwrap().append(run);
        } else {
            result.push(InputText(vec![run]));
        }
    }
    result
}

pub(crate) fn attributed(input: &InputText) -> bool {
    input
        .0
        .iter()
        .any(|run| run.fixed || !run.split || !run.merge)
}

struct Unit {
    start: usize,
    end: usize,
    run: InputRun,
}

pub(crate) struct Prepared {
    pub(crate) reading: String,
    literal: String,
    units: Vec<Unit>,
}

fn part(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end - start).collect()
}

impl Prepared {
    pub(crate) fn new(input: &InputText, dictionary: Option<&Dictionary>) -> Self {
        let mut this = Self {
            reading: String::new(),
            literal: input.text(),
            units: Vec::new(),
        };
        for run in &input.0 {
            let reading = run
                .reading
                .as_deref()
                .filter(|_| run.fixed)
                .unwrap_or(&run.text);
            let base = this.reading.chars().count();
            this.reading.push_str(reading);
            if !run.fixed {
                this.units.push(Unit {
                    start: base,
                    end: base + reading.chars().count(),
                    run: run.clone(),
                });
                continue;
            }
            let aligned = if reading == run.text {
                None
            } else {
                dictionary.and_then(|dict| search::exact_path(dict, reading, &run.text))
            };
            if reading == run.text {
                this.equal_units(run, reading, base);
            } else if let Some(path) = aligned {
                for piece in path.pieces {
                    let mut atom = run.clone();
                    atom.text = piece.text;
                    let read = part(reading, piece.start, piece.end);
                    atom.reading = Some(read.clone());
                    if read == atom.text {
                        this.equal_units(&atom, &read, base + piece.start);
                    } else {
                        this.units.push(Unit {
                            start: base + piece.start,
                            end: base + piece.end,
                            run: atom,
                        });
                    }
                }
            } else {
                // Unknown reading/surface alignment stays indivisible. It may
                // still join a neighbour, but cannot be split by guessing.
                let mut atom = run.clone();
                atom.reading = Some(reading.to_owned());
                this.units.push(Unit {
                    start: base,
                    end: base + reading.chars().count(),
                    run: atom,
                });
            }
        }
        this
    }

    fn equal_units(&mut self, run: &InputRun, reading: &str, base: usize) {
        for (i, ch) in reading.chars().enumerate() {
            let mut atom = run.clone();
            atom.text = ch.to_string();
            atom.reading = Some(ch.to_string());
            self.units.push(Unit {
                start: base + i,
                end: base + i + 1,
                run: atom,
            });
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.reading.chars().count()
    }
    pub(crate) fn literal(&self) -> &str {
        &self.literal
    }

    // Where a clause may end: not inside fixed text, nor inside text inserted
    // with `split = false`. Words of one clause may still be found inside.
    pub(crate) fn boundary(&self, at: usize) -> bool {
        !self
            .units
            .iter()
            .any(|u| (u.run.fixed || !u.run.split) && u.start < at && at < u.end)
    }

    // Where a lattice node may end: only fixed text is indivisible for words.
    fn node_boundary(&self, at: usize) -> bool {
        !self
            .units
            .iter()
            .any(|u| u.run.fixed && u.start < at && at < u.end)
    }

    pub(crate) fn slice(&self, start: usize, end: usize) -> Option<InputText> {
        if start > end || end > self.len() || !self.boundary(start) || !self.boundary(end) {
            return None;
        }
        let mut result = InputText::default();
        for unit in &self.units {
            if unit.end <= start || end <= unit.start {
                continue;
            }
            let mut run = unit.run.clone();
            if !run.fixed {
                run.text = part(
                    &run.text,
                    start.saturating_sub(unit.start),
                    end.min(unit.end) - unit.start,
                );
            }
            result.append(run);
        }
        Some(result)
    }

    // Rigid dictionary tokens with supplied readings provide fallback arcs as
    // well. Their POS ID is unknown; no artificial word/connection IDs are used.
    pub(crate) fn fixed_arcs(&self) -> impl Iterator<Item = (usize, usize, &str)> {
        self.units
            .iter()
            .filter(|u| u.run.fixed)
            .map(|u| (u.start, u.end, u.run.text.as_str()))
    }

    pub(crate) fn accepts(&self, start: usize, end: usize, surface: &str) -> bool {
        if !self.node_boundary(start) || !self.node_boundary(end) {
            return false;
        }
        // None is a nonempty free surface. Adjacent fixed atoms form one exact
        // literal, preserving every protected character and its ordering.
        let mut pattern: Vec<Option<String>> = Vec::new();
        for unit in &self.units {
            if unit.end <= start || end <= unit.start {
                continue;
            }
            if unit.run.fixed {
                if let Some(Some(last)) = pattern.last_mut() {
                    last.push_str(&unit.run.text);
                } else {
                    pattern.push(Some(unit.run.text.clone()));
                }
            } else if !matches!(pattern.last(), Some(None)) {
                pattern.push(None);
            }
        }
        if !pattern.iter().any(Option::is_some) {
            return true;
        }
        let mut reachable = vec![false; surface.len() + 1];
        reachable[0] = true;
        for token in pattern {
            let mut next = vec![false; surface.len() + 1];
            match token {
                Some(text) => {
                    for (at, _) in surface
                        .char_indices()
                        .chain(std::iter::once((surface.len(), '\0')))
                    {
                        if reachable[at] && surface[at..].starts_with(&text) {
                            next[at + text.len()] = true;
                        }
                    }
                }
                None => {
                    let mut seen = false;
                    for (at, ch) in surface.char_indices() {
                        seen |= reachable[at];
                        if seen {
                            next[at + ch.len_utf8()] = true;
                        }
                    }
                }
            }
            reachable = next;
        }
        reachable[surface.len()]
    }

    pub(crate) fn paths<'a>(
        &self,
        lexicon: impl Into<search::Lexicon<'a>>,
        limit: usize,
        prefix: Option<&[u8]>,
    ) -> Vec<search::Candidate> {
        let lexicon = lexicon.into();
        if self.units.iter().all(|unit| !unit.run.fixed) {
            return prefix.map_or_else(
                || search::paths(lexicon, &self.reading, limit),
                |prefix| {
                    search::with_prefix(lexicon, &self.reading, prefix)
                        .into_iter()
                        .collect()
                },
            );
        }
        search::protected_paths(lexicon, self, limit, prefix)
    }
}
