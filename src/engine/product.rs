use std::collections::{HashMap, VecDeque};

use crate::{CheckError, Lasso, Limits, Model, Path, Resource, SearchStats, Step, Verdict};

use super::{automaton::Automaton, ensure_room, ModelStates};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Backlink {
    source: usize,
    edge: usize,
}

struct Edge<A> {
    target: usize,
    step: Step<A>,
}

struct Vertex<A> {
    model: usize,
    automaton: usize,
    parent: Option<Backlink>,
    outgoing: Vec<Edge<A>>,
    incoming: Vec<usize>,
}

struct Product<A> {
    vertices: Vec<Vertex<A>>,
    ids: HashMap<(usize, usize), usize>,
    edge_count: usize,
}

#[cfg(test)]
fn check<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    limits: &Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    check_with_stats(
        model,
        states,
        automaton,
        limits,
        &mut SearchStats::default(),
    )
}

pub(super) fn check_with_stats<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    limits: &Limits,
    stats: &mut SearchStats,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    let mut product = Product {
        vertices: Vec::new(),
        ids: HashMap::new(),
        edge_count: 0,
    };
    let built = product.build(model, states, automaton, limits, stats);
    stats.product_states = product.vertices.len();
    stats.product_edges = product.edge_count;
    built?;

    match product.accepting_component(automaton) {
        Some((anchor, components)) => product
            .witness(states, anchor, &components)
            .map(Verdict::Violated),
        None => Ok(Verdict::Holds),
    }
}

impl<A: Clone> Product<A> {
    fn build<M: Model<Action = A>>(
        &mut self,
        model: &M,
        states: &mut ModelStates<M::State>,
        automaton: &Automaton<&M::Atom>,
        limits: &Limits,
        stats: &mut SearchStats,
    ) -> Result<(), CheckError> {
        for initial in 0..states.values.len() {
            for &automaton_state in &automaton.initial {
                self.register(initial, automaton_state, None, limits)?;
            }
        }

        let mut source = 0;
        while source < self.vertices.len() {
            let vertex = &self.vertices[source];
            let model_id = vertex.model;
            let state = &states.values[model_id];
            let node = &automaton.states[vertex.automaton];
            if node
                .guard
                .iter()
                .all(|&(atom, positive)| model.holds(state, atom) == positive)
                && !node.successors.is_empty()
            {
                let successors = model.successors(state);
                stats.model_transitions += successors.len();
                if successors.is_empty() {
                    self.connect(source, model_id, &node.successors, Step::Stutter, limits)?;
                }
                for (action, target) in successors {
                    let model_id = states.register(target)?;
                    self.connect(
                        source,
                        model_id,
                        &node.successors,
                        Step::Action(action),
                        limits,
                    )?;
                }
            }
            source += 1;
        }
        Ok(())
    }

    fn register(
        &mut self,
        model: usize,
        automaton: usize,
        parent: Option<Backlink>,
        limits: &Limits,
    ) -> Result<usize, CheckError> {
        if let Some(&id) = self.ids.get(&(model, automaton)) {
            return Ok(id);
        }
        let id = self.vertices.len();
        ensure_room(id, limits.product_states, Resource::ProductStates)?;
        self.ids.insert((model, automaton), id);
        self.vertices.push(Vertex {
            model,
            automaton,
            parent,
            outgoing: Vec::new(),
            incoming: Vec::new(),
        });
        Ok(id)
    }

    fn connect(
        &mut self,
        source: usize,
        model: usize,
        successors: &[usize],
        step: Step<A>,
        limits: &Limits,
    ) -> Result<(), CheckError> {
        for &automaton in successors {
            ensure_room(
                self.edge_count,
                limits.product_edges,
                Resource::ProductEdges,
            )?;
            // The BFS parent points to the edge added next. Distinct actions may reach the same destination.
            let edge = self.vertices[source].outgoing.len();
            let target =
                self.register(model, automaton, Some(Backlink { source, edge }), limits)?;
            self.vertices[source].outgoing.push(Edge {
                target,
                step: step.clone(),
            });
            self.vertices[target].incoming.push(source);
            self.edge_count += 1;
        }
        Ok(())
    }

    fn finish_order(&self) -> Vec<usize> {
        let mut order = Vec::new();
        let mut seen = vec![false; self.vertices.len()];
        for root in 0..self.vertices.len() {
            if std::mem::replace(&mut seen[root], true) {
                continue;
            }
            let mut stack = vec![(root, 0)];
            while let Some((vertex, edge)) = stack.last_mut() {
                if let Some(outgoing) = self.vertices[*vertex].outgoing.get(*edge) {
                    *edge += 1;
                    if !std::mem::replace(&mut seen[outgoing.target], true) {
                        stack.push((outgoing.target, 0));
                    }
                } else {
                    order.push(*vertex);
                    stack.pop();
                }
            }
        }
        order
    }

    fn accepting_component<P>(
        &self,
        automaton: &Automaton<P>,
    ) -> Option<(usize, Vec<Option<usize>>)> {
        let mut components = vec![None; self.vertices.len()];
        for root in self.finish_order().into_iter().rev() {
            if components[root].is_some() {
                continue;
            }
            let mut size = 0;
            let mut accepting = None;
            let mut stack = vec![root];
            components[root] = Some(root);
            while let Some(id) = stack.pop() {
                size += 1;
                let vertex = &self.vertices[id];
                if automaton.states[vertex.automaton].accepting {
                    accepting = Some(id);
                }
                for &source in &vertex.incoming {
                    if components[source].is_none() {
                        components[source] = Some(root);
                        stack.push(source);
                    }
                }
            }
            if let Some(anchor) = accepting {
                if size > 1
                    || self.vertices[anchor]
                        .outgoing
                        .iter()
                        .any(|edge| edge.target == anchor)
                {
                    return Some((anchor, components));
                }
            }
        }
        None
    }

    fn witness<S: Clone>(
        &self,
        states: &ModelStates<S>,
        anchor: usize,
        components: &[Option<usize>],
    ) -> Result<Lasso<S, A>, CheckError> {
        let (root, mut edges) = backtrack(anchor, |id| self.vertices[id].parent);
        let loop_start = edges.len();
        // Join the prefix and cycle at the same product vertex before projecting to model states.
        edges.extend(self.cycle(anchor, components)?);

        let mut current = root;
        let mut path = Path {
            states: vec![states.values[self.vertices[root].model].clone()],
            steps: Vec::with_capacity(edges.len()),
        };
        for link in edges {
            if link.source != current {
                return Err(CheckError::InvalidWitness);
            }
            let edge = self.vertices[current]
                .outgoing
                .get(link.edge)
                .ok_or(CheckError::InvalidWitness)?;
            current = edge.target;
            path.steps.push(edge.step.clone());
            path.states
                .push(states.values[self.vertices[current].model].clone());
        }
        if current != anchor || loop_start >= path.steps.len() {
            return Err(CheckError::InvalidWitness);
        }
        Ok(Lasso { path, loop_start })
    }

    fn cycle(
        &self,
        anchor: usize,
        components: &[Option<usize>],
    ) -> Result<Vec<Backlink>, CheckError> {
        let component = components[anchor];
        let (edge, first) = self.vertices[anchor]
            .outgoing
            .iter()
            .enumerate()
            .find(|(_, edge)| components[edge.target] == component)
            .ok_or(CheckError::InvalidWitness)?;
        let first_link = Backlink {
            source: anchor,
            edge,
        };
        if first.target == anchor {
            return Ok(vec![first_link]);
        }
        let mut parents = vec![None; self.vertices.len()];
        parents[first.target] = Some(first_link);
        let mut queue = VecDeque::from([first.target]);
        while let Some(source) = queue.pop_front() {
            for (edge, outgoing) in self.vertices[source].outgoing.iter().enumerate() {
                let target = outgoing.target;
                let link = Backlink { source, edge };
                if target == anchor {
                    let (_, mut cycle) = backtrack(source, |id| parents[id]);
                    cycle.push(link);
                    return Ok(cycle);
                }
                if components[target] == component && parents[target].is_none() {
                    parents[target] = Some(link);
                    queue.push_back(target);
                }
            }
        }
        Err(CheckError::InvalidWitness)
    }
}

fn backtrack(
    mut target: usize,
    parent: impl Fn(usize) -> Option<Backlink>,
) -> (usize, Vec<Backlink>) {
    let mut edges = Vec::new();
    while let Some(link) = parent(target) {
        edges.push(link);
        target = link.source;
    }
    edges.reverse();
    (target, edges)
}
