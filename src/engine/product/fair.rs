use super::{Automaton, Backlink, Component, ModelStates, Product};
use crate::{CheckError, Fairness, Lasso, Model, Step};

enum Waypoint {
    Visit(usize),
    Take(Backlink),
}

impl<A: Clone + Eq> Product<A> {
    pub(super) fn fair_witness<M: Model<Action = A>>(
        &self,
        model: &M,
        states: &ModelStates<M::State>,
        automaton: &Automaton<&M::Atom>,
        fairness: &[Fairness<M::Atom, A>],
    ) -> Result<Option<Lasso<M::State, A>>, CheckError> {
        let mut active = vec![true; self.vertices.len()];
        let mut remove = Vec::new();
        loop {
            let witness = self.find_accepting_component(
                automaton,
                |id| active[id],
                |anchor, component| {
                    let waypoints =
                        self.fair_waypoints(model, states, fairness, &component, &mut remove)?;
                    Some(
                        self.fair_cycle(anchor, &component, waypoints)
                            .and_then(|cycle| self.witness(states, anchor, cycle)),
                    )
                },
            );
            if let Some(witness) = witness {
                return witness.map(Some);
            }
            if remove.is_empty() {
                return Ok(None);
            }

            // Removing enabling vertices can split an SCC and strand other required edges.
            // Recompute the SCCs while keeping the original parents for the reachable prefix.
            for id in remove.drain(..) {
                active[id] = false;
            }
        }
    }

    fn fair_waypoints<M: Model<Action = A>>(
        &self,
        model: &M,
        states: &ModelStates<M::State>,
        fairness: &[Fairness<M::Atom, A>],
        component: &Component<'_>,
        remove: &mut Vec<usize>,
    ) -> Option<Vec<Waypoint>> {
        let mut waypoints = Vec::new();
        for assumption in fairness {
            match assumption {
                Fairness::Justice(atom) => {
                    let &id = component
                        .members
                        .iter()
                        .find(|&&id| model.holds(&states.values[self.vertices[id].model], atom))?;
                    waypoints.push(Waypoint::Visit(id));
                }
                Fairness::Weak(action) | Fairness::Strong(action) => {
                    if let Some(link) = self.taking_edge(component, action) {
                        waypoints.push(Waypoint::Take(link));
                    } else if matches!(assumption, Fairness::Weak(_)) {
                        let &id = component
                            .members
                            .iter()
                            .find(|&&id| self.action_disabled(id, action))?;
                        waypoints.push(Waypoint::Visit(id));
                    } else {
                        // Without an internal taking edge, strong fairness excludes every
                        // enabling vertex from the repeating cycle.
                        let previous = remove.len();
                        remove.extend(
                            component
                                .members
                                .iter()
                                .copied()
                                .filter(|&id| !self.action_disabled(id, action)),
                        );
                        if remove.len() != previous {
                            return None;
                        }
                    }
                }
            }
        }
        Some(waypoints)
    }

    fn taking_edge(&self, component: &Component<'_>, action: &A) -> Option<Backlink> {
        component.members.iter().find_map(|&source| {
            let edge = self.vertices[source].outgoing.iter().position(|edge| {
                component.contains(edge.target)
                    && matches!(&edge.step, Step::Action(taken) if taken == action)
            })?;
            Some(Backlink { source, edge })
        })
    }

    fn action_disabled(&self, id: usize, action: &A) -> bool {
        // A vertex in a cyclic SCC passed its guard and has an automaton successor.
        // Its full outgoing list therefore represents every model action, even if a
        // destination is outside this SCC, has been removed, or fails a later guard.
        self.vertices[id]
            .outgoing
            .iter()
            .all(|edge| !matches!(&edge.step, Step::Action(enabled) if enabled == action))
    }

    fn fair_cycle(
        &self,
        anchor: usize,
        component: &Component<'_>,
        waypoints: Vec<Waypoint>,
    ) -> Result<Vec<Backlink>, CheckError> {
        let mut cycle = Vec::new();
        let mut current = anchor;
        for waypoint in waypoints {
            match waypoint {
                Waypoint::Visit(id) => {
                    cycle.extend(self.route(current, id, component)?);
                    current = id;
                }
                Waypoint::Take(link) => {
                    cycle.extend(self.route(current, link.source, component)?);
                    cycle.push(link);
                    current = self.vertices[link.source].outgoing[link.edge].target;
                }
            }
        }
        if cycle.is_empty() {
            return self.cycle(anchor, component);
        }
        cycle.extend(self.route(current, anchor, component)?);
        Ok(cycle)
    }
}
