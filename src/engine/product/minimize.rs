use std::collections::VecDeque;

use crate::{CheckError, Lasso};

use super::{Automaton, Backlink, Component, ModelStates, Product};

#[derive(Clone, Copy, PartialEq, Eq)]
struct CyclePosition {
    vertex: usize,
    seen_acceptance: bool,
}

#[derive(Clone, Copy)]
struct CycleParent {
    entry: usize,
    source: CyclePosition,
    edge: usize,
}

impl<A: Clone> Product<A> {
    pub(super) fn shortest_witness<S: Clone, P>(
        &self,
        states: &ModelStates<S>,
        automaton: &Automaton<P>,
    ) -> Result<Option<Lasso<S, A>>, CheckError> {
        let mut depths = Vec::with_capacity(self.vertices.len());
        for vertex in &self.vertices {
            // Graph construction registers vertices in BFS order.
            let depth = vertex.parent.map_or(0, |parent| depths[parent.source] + 1);
            depths.push(depth);
        }
        let accepting: Vec<_> = self
            .vertices
            .iter()
            .map(|vertex| automaton.states[vertex.automaton].accepting)
            .collect();
        let mut parents = vec![[None; 2]; self.vertices.len()];
        let mut best = None;
        let mut best_length = usize::MAX;
        let error = self.find_accepting_component(
            automaton,
            |_| true,
            |_, component| {
                for &entry in component.members {
                    let depth = depths[entry];
                    if depth + 1 >= best_length {
                        continue;
                    }
                    let start = CyclePosition {
                        vertex: entry,
                        seen_acceptance: accepting[entry],
                    };
                    let max_length = best_length - depth - 1;
                    match self.shortest_cycle(
                        start,
                        &component,
                        &accepting,
                        max_length,
                        &mut parents,
                    ) {
                        Ok(Some(cycle)) => {
                            best_length = depth + cycle.len();
                            best = Some((entry, cycle));
                        }
                        Ok(None) => {}
                        Err(error) => return Some(error),
                    }
                }
                None
            },
        );
        if let Some(error) = error {
            return Err(error);
        }
        best.map(|(entry, cycle)| self.witness(states, entry, cycle))
            .transpose()
    }

    fn shortest_cycle(
        &self,
        start: CyclePosition,
        component: &Component<'_>,
        accepting: &[bool],
        max_length: usize,
        parents: &mut [[Option<CycleParent>; 2]],
    ) -> Result<Option<Vec<Backlink>>, CheckError> {
        if start.seen_acceptance {
            if let Some(edge) = self.vertices[start.vertex]
                .outgoing
                .iter()
                .position(|edge| edge.target == start.vertex)
            {
                return Ok(Some(vec![Backlink {
                    source: start.vertex,
                    edge,
                }]));
            }
        }
        if max_length == 1 {
            return Ok(None);
        }

        let mut queue = VecDeque::from([(start, 0)]);
        while let Some((source, depth)) = queue.pop_front() {
            let length = depth + 1;
            for (edge, outgoing) in self.vertices[source.vertex].outgoing.iter().enumerate() {
                if !component.contains(outgoing.target) {
                    continue;
                }
                let target = CyclePosition {
                    vertex: outgoing.target,
                    seen_acceptance: source.seen_acceptance || accepting[outgoing.target],
                };
                if target.vertex == start.vertex && target.seen_acceptance {
                    let closing = Backlink {
                        source: source.vertex,
                        edge,
                    };
                    return cycle_backlinks(start, source, closing, parents).map(Some);
                }
                let parent = &mut parents[target.vertex][usize::from(target.seen_acceptance)];
                // Each entry has its own search, so a previous entry's parents can be reused.
                if length < max_length
                    && target != start
                    && !parent.is_some_and(|parent| parent.entry == start.vertex)
                {
                    *parent = Some(CycleParent {
                        entry: start.vertex,
                        source,
                        edge,
                    });
                    queue.push_back((target, length));
                }
            }
        }
        Ok(None)
    }
}

fn cycle_backlinks(
    start: CyclePosition,
    mut source: CyclePosition,
    closing: Backlink,
    parents: &[[Option<CycleParent>; 2]],
) -> Result<Vec<Backlink>, CheckError> {
    let mut cycle = vec![closing];
    while source != start {
        let parent = parents[source.vertex][usize::from(source.seen_acceptance)]
            .ok_or(CheckError::InvalidWitness)?;
        cycle.push(Backlink {
            source: parent.source.vertex,
            edge: parent.edge,
        });
        source = parent.source;
    }
    cycle.reverse();
    Ok(cycle)
}
