use std::collections::{HashMap, VecDeque};

use crate::{
    CheckError, CheckOptions, Fairness, Lasso, Limits, Model, Path, Resource, SearchStats, Step,
    TerminalSemantics,
};

use super::{automaton::Automaton, ensure_room, ModelStates, Violation};

#[cfg(test)]
use crate::Verdict;

mod fair;
mod minimize;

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

struct Component<'a> {
    root: usize,
    members: &'a [usize],
    assigned: &'a [Option<usize>],
}

impl Component<'_> {
    fn contains(&self, vertex: usize) -> bool {
        self.assigned[vertex] == Some(self.root)
    }
}

#[cfg(test)]
fn check<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    limits: &Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError> {
    let options = CheckOptions {
        terminal: TerminalSemantics::Stutter,
        limits: limits.clone(),
    };
    find_violation(
        model,
        states,
        automaton,
        &options,
        &mut SearchStats::default(),
    )
    .map(|witness| witness.map_or(Verdict::Holds, Verdict::Violated))
}

pub(super) fn find_violation<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    options: &CheckOptions,
    stats: &mut SearchStats,
) -> Result<Violation<M>, CheckError> {
    let product = Product::build_with_stats(model, states, automaton, options, stats)?;
    product
        .find_accepting_component(
            automaton,
            |_| true,
            |anchor, component| {
                Some(
                    product
                        .cycle(anchor, &component)
                        .and_then(|cycle| product.witness(states, anchor, cycle)),
                )
            },
        )
        .transpose()
}

pub(super) fn find_minimized_violation<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    options: &CheckOptions,
    stats: &mut SearchStats,
) -> Result<Violation<M>, CheckError> {
    let product = Product::build_with_stats(model, states, automaton, options, stats)?;
    product.shortest_witness(states, automaton)
}

pub(super) fn find_fair_violation<M: Model>(
    model: &M,
    states: &mut ModelStates<M::State>,
    automaton: &Automaton<&M::Atom>,
    options: &CheckOptions,
    stats: &mut SearchStats,
    fairness: &[Fairness<M::Atom, M::Action>],
) -> Result<Violation<M>, CheckError>
where
    M::Action: Eq,
{
    let product = Product::build_with_stats(model, states, automaton, options, stats)?;
    product.fair_witness(model, states, automaton, fairness)
}

impl<A: Clone> Product<A> {
    fn build_with_stats<M: Model<Action = A>>(
        model: &M,
        states: &mut ModelStates<M::State>,
        automaton: &Automaton<&M::Atom>,
        options: &CheckOptions,
        stats: &mut SearchStats,
    ) -> Result<Self, CheckError> {
        let mut product = Self {
            vertices: Vec::new(),
            ids: HashMap::new(),
            edge_count: 0,
        };
        let built = product.build(model, states, automaton, options, stats);
        stats.product_states = product.vertices.len();
        stats.product_edges = product.edge_count;
        built?;
        // The vertex index is only needed while building the graph.
        product.ids = HashMap::new();
        Ok(product)
    }

    fn build<M: Model<Action = A>>(
        &mut self,
        model: &M,
        states: &mut ModelStates<M::State>,
        automaton: &Automaton<&M::Atom>,
        options: &CheckOptions,
        stats: &mut SearchStats,
    ) -> Result<(), CheckError> {
        let limits = &options.limits;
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
                if successors.is_empty() && options.terminal == TerminalSemantics::Stutter {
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

    fn finish_order(&self, active: &impl Fn(usize) -> bool) -> Vec<usize> {
        let mut order = Vec::new();
        let mut seen = vec![false; self.vertices.len()];
        let mut stack = Vec::new();
        for root in 0..self.vertices.len() {
            if !active(root) || std::mem::replace(&mut seen[root], true) {
                continue;
            }
            stack.push((root, 0));
            while let Some((vertex, edge)) = stack.last_mut() {
                if let Some(outgoing) = self.vertices[*vertex].outgoing.get(*edge) {
                    *edge += 1;
                    if active(outgoing.target)
                        && !std::mem::replace(&mut seen[outgoing.target], true)
                    {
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

    fn find_accepting_component<P, T>(
        &self,
        automaton: &Automaton<P>,
        active: impl Fn(usize) -> bool,
        mut visit: impl FnMut(usize, Component<'_>) -> Option<T>,
    ) -> Option<T> {
        let mut components = vec![None; self.vertices.len()];
        let mut stack = Vec::new();
        let mut members = Vec::new();
        for root in self.finish_order(&active).into_iter().rev() {
            if components[root].is_some() {
                continue;
            }
            let mut accepting = None;
            members.clear();
            stack.push(root);
            components[root] = Some(root);
            while let Some(id) = stack.pop() {
                members.push(id);
                let vertex = &self.vertices[id];
                if automaton.states[vertex.automaton].accepting {
                    accepting = Some(id);
                }
                for &source in &vertex.incoming {
                    if active(source) && components[source].is_none() {
                        components[source] = Some(root);
                        stack.push(source);
                    }
                }
            }
            let Some(anchor) = accepting else {
                continue;
            };
            if members.len() == 1
                && self.vertices[anchor]
                    .outgoing
                    .iter()
                    .all(|edge| edge.target != anchor)
            {
                continue;
            }
            let component = Component {
                root,
                members: &members,
                assigned: &components,
            };
            if let Some(result) = visit(anchor, component) {
                return Some(result);
            }
        }
        None
    }

    fn witness<S: Clone>(
        &self,
        states: &ModelStates<S>,
        anchor: usize,
        cycle: Vec<Backlink>,
    ) -> Result<Lasso<S, A>, CheckError> {
        let (root, mut edges) = backtrack(anchor, |id| self.vertices[id].parent);
        let loop_start = edges.len();
        // Join the prefix and cycle at the same product vertex before projecting to model states.
        edges.extend(cycle);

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

    fn cycle(&self, anchor: usize, component: &Component<'_>) -> Result<Vec<Backlink>, CheckError> {
        let (edge, first) = self.vertices[anchor]
            .outgoing
            .iter()
            .enumerate()
            .find(|(_, edge)| component.contains(edge.target))
            .ok_or(CheckError::InvalidWitness)?;
        let mut cycle = vec![Backlink {
            source: anchor,
            edge,
        }];
        cycle.extend(self.route(first.target, anchor, component)?);
        Ok(cycle)
    }

    fn route(
        &self,
        start: usize,
        end: usize,
        component: &Component<'_>,
    ) -> Result<Vec<Backlink>, CheckError> {
        if start == end {
            return Ok(Vec::new());
        }
        let mut parents = vec![None; self.vertices.len()];
        let mut queue = VecDeque::from([start]);
        while let Some(source) = queue.pop_front() {
            for (edge, outgoing) in self.vertices[source].outgoing.iter().enumerate() {
                let target = outgoing.target;
                let link = Backlink { source, edge };
                if target == end {
                    let (_, mut route) = backtrack(source, |id| parents[id]);
                    route.push(link);
                    return Ok(route);
                }
                if target != start && component.contains(target) && parents[target].is_none() {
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
