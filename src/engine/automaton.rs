use std::{
    collections::{hash_map::Entry, BTreeSet, HashMap},
    hash::Hash,
};

use crate::{CheckError, Formula, FormulaNode, Resource, SearchStats};

use super::ensure_room;

type FormulaId = usize;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node<P> {
    Constant(bool),
    Literal(P, bool),
    And(FormulaId, FormulaId),
    Or(FormulaId, FormulaId),
    Next(FormulaId),
    Until(FormulaId, FormulaId),
    Release(FormulaId, FormulaId),
}

struct Formulas<P> {
    nodes: Vec<Node<P>>,
    ids: HashMap<Node<P>, FormulaId>,
    untils: Vec<(FormulaId, FormulaId)>,
}

impl<P: Copy + Eq + Hash> Formulas<P> {
    fn intern(&mut self, node: Node<P>) -> FormulaId {
        let id = self.nodes.len();
        match self.ids.entry(node) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                entry.insert(id);
                self.nodes.push(node);
                if let Node::Until(_, rhs) = node {
                    self.untils.push((id, rhs));
                }
                id
            }
        }
    }
}

struct PendingFormula<'a, P> {
    formula: &'a Formula<P>,
    negated: bool,
    first_child: usize,
    normalized: FormulaId,
}

impl<'a, P> PendingFormula<'a, P> {
    fn new(formula: &'a Formula<P>, negated: bool) -> Self {
        Self {
            formula,
            negated,
            first_child: 0,
            normalized: 0,
        }
    }
}

impl<'a, P: Eq + Hash> Formulas<&'a P> {
    fn normalize(&mut self, formula: &'a Formula<P>, negated: bool) -> FormulaId {
        let mut pending = vec![PendingFormula::new(formula, negated)];
        let mut current = 0;
        while current < pending.len() {
            let formula = pending[current].formula;
            let negated = pending[current].negated;
            pending[current].first_child = pending.len();
            match &formula.node {
                FormulaNode::Not(inner) => pending.push(PendingFormula::new(inner, !negated)),
                FormulaNode::Next(inner)
                | FormulaNode::Eventually(inner)
                | FormulaNode::Globally(inner) => pending.push(PendingFormula::new(inner, negated)),
                FormulaNode::Implies(lhs, rhs) => {
                    pending.push(PendingFormula::new(lhs, !negated));
                    pending.push(PendingFormula::new(rhs, negated));
                }
                FormulaNode::And(lhs, rhs)
                | FormulaNode::Or(lhs, rhs)
                | FormulaNode::Until(lhs, rhs)
                | FormulaNode::WeakUntil(lhs, rhs)
                | FormulaNode::Release(lhs, rhs) => {
                    pending.push(PendingFormula::new(lhs, negated));
                    pending.push(PendingFormula::new(rhs, negated));
                }
                FormulaNode::Truth | FormulaNode::Falsity | FormulaNode::Atom(_) => {}
            }
            current += 1;
        }

        // Children appear after their parents, so the reverse walk can use normalized child IDs.
        for index in (0..pending.len()).rev() {
            let entry = &pending[index];
            let negated = entry.negated;
            let child = |offset: usize| pending[entry.first_child + offset].normalized;
            let node = match &entry.formula.node {
                FormulaNode::Truth => Node::Constant(!negated),
                FormulaNode::Falsity => Node::Constant(negated),
                FormulaNode::Atom(atom) => Node::Literal(atom, !negated),
                FormulaNode::Not(_) => {
                    pending[index].normalized = child(0);
                    continue;
                }
                FormulaNode::And(..) | FormulaNode::Or(..) => {
                    let conjunction =
                        matches!(&entry.formula.node, FormulaNode::And(..)) != negated;
                    boolean(conjunction, child(0), child(1))
                }
                FormulaNode::Implies(..) => boolean(negated, child(0), child(1)),
                FormulaNode::Next(_) => Node::Next(child(0)),
                FormulaNode::Eventually(_) | FormulaNode::Globally(_) => {
                    let until =
                        matches!(&entry.formula.node, FormulaNode::Eventually(_)) != negated;
                    let lhs = self.intern(Node::Constant(until));
                    temporal(until, lhs, child(0))
                }
                FormulaNode::Until(..) | FormulaNode::Release(..) => {
                    let until = matches!(&entry.formula.node, FormulaNode::Until(..)) != negated;
                    temporal(until, child(0), child(1))
                }
                FormulaNode::WeakUntil(..) => {
                    // p W q = q R (p ∨ q). Negation dualizes R and ∨.
                    let combined = self.intern(boolean(negated, child(0), child(1)));
                    temporal(negated, child(1), combined)
                }
            };
            pending[index].normalized = self.intern(node);
        }
        pending[0].normalized
    }
}

fn boolean<P>(conjunction: bool, lhs: FormulaId, rhs: FormulaId) -> Node<P> {
    if conjunction {
        Node::And(lhs, rhs)
    } else {
        Node::Or(lhs, rhs)
    }
}

fn temporal<P>(until: bool, lhs: FormulaId, rhs: FormulaId) -> Node<P> {
    if until {
        Node::Until(lhs, rhs)
    } else {
        Node::Release(lhs, rhs)
    }
}

pub(super) struct Automaton<P> {
    pub(super) initial: Vec<usize>,
    pub(super) states: Vec<State<P>>,
}

pub(super) struct State<P> {
    pub(super) guard: Vec<(P, bool)>,
    pub(super) accepting: bool,
    pub(super) successors: Vec<usize>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct Tableau {
    now: BTreeSet<FormulaId>,
    next: BTreeSet<FormulaId>,
}

#[derive(Clone, Default)]
struct Branch {
    todo: Vec<FormulaId>,
    tableau: Tableau,
}

struct Builder<P> {
    formulas: Formulas<P>,
    ids: HashMap<(Tableau, usize), usize>,
    states: Vec<State<P>>,
    pending: Vec<(BTreeSet<FormulaId>, usize)>,
    limit: Option<usize>,
}

impl<'a, P: Eq + Hash> Automaton<&'a P> {
    #[cfg(test)]
    pub(super) fn from_negated(
        formula: &'a Formula<P>,
        limit: Option<usize>,
    ) -> Result<Self, CheckError> {
        Self::from_negated_with_stats(formula, limit, &mut SearchStats::default())
    }

    pub(super) fn from_negated_with_stats(
        formula: &'a Formula<P>,
        limit: Option<usize>,
        stats: &mut SearchStats,
    ) -> Result<Self, CheckError> {
        let mut formulas = Formulas {
            nodes: Vec::new(),
            ids: HashMap::new(),
            untils: Vec::new(),
        };
        let root = formulas.normalize(formula, true);
        let mut builder = Builder {
            formulas,
            ids: HashMap::new(),
            states: Vec::new(),
            pending: Vec::new(),
            limit,
        };
        let initial = builder.build(root);
        stats.automaton_states = builder.states.len();
        Ok(Self {
            initial: initial?,
            states: builder.states,
        })
    }
}

impl<P: Copy + Eq + Hash> Builder<P> {
    fn build(&mut self, root: FormulaId) -> Result<Vec<usize>, CheckError> {
        let initial = self.expand(vec![root], 0)?;
        let mut current = 0;
        while current < self.states.len() {
            let (obligations, waiting) = std::mem::take(&mut self.pending[current]);
            self.states[current].successors =
                self.expand(obligations.into_iter().collect(), waiting)?;
            current += 1;
        }
        Ok(initial)
    }

    fn expand(&mut self, todo: Vec<FormulaId>, waiting: usize) -> Result<Vec<usize>, CheckError> {
        let mut branches = vec![Branch {
            todo,
            ..Branch::default()
        }];
        let mut complete = Vec::new();
        'branch: while let Some(mut branch) = branches.pop() {
            while let Some(id) = branch.todo.pop() {
                if !branch.tableau.now.insert(id) {
                    continue;
                }
                match self.formulas.nodes[id] {
                    Node::Constant(true) => {}
                    Node::Constant(false) => continue 'branch,
                    Node::Literal(atom, positive) => {
                        let opposite = self.formulas.ids.get(&Node::Literal(atom, !positive));
                        if opposite.is_some_and(|opposite| branch.tableau.now.contains(opposite)) {
                            continue 'branch;
                        }
                    }
                    Node::And(lhs, rhs) => branch.todo.extend([rhs, lhs]),
                    Node::Or(lhs, rhs) => {
                        let mut alternative = branch.clone();
                        alternative.todo.push(rhs);
                        branches.push(alternative);
                        branch.todo.push(lhs);
                    }
                    Node::Next(inner) => {
                        branch.tableau.next.insert(inner);
                    }
                    Node::Until(lhs, rhs) => {
                        let mut postponed = branch.clone();
                        postponed.todo.push(lhs);
                        postponed.tableau.next.insert(id);
                        branches.push(postponed);
                        branch.todo.push(rhs);
                    }
                    Node::Release(lhs, rhs) => {
                        branch.todo.push(rhs);
                        let mut continued = branch.clone();
                        continued.tableau.next.insert(id);
                        branches.push(continued);
                        branch.todo.push(lhs);
                    }
                }
            }
            complete.push(self.register(branch.tableau, waiting)?);
        }
        complete.sort_unstable();
        complete.dedup();
        Ok(complete)
    }

    fn register(&mut self, tableau: Tableau, waiting: usize) -> Result<usize, CheckError> {
        let entry = match self.ids.entry((tableau, waiting)) {
            Entry::Occupied(entry) => return Ok(*entry.get()),
            Entry::Vacant(entry) => entry,
        };
        let id = self.states.len();
        ensure_room(id, self.limit, Resource::AutomatonStates)?;
        let (tableau, _) = entry.key();
        let guard = tableau
            .now
            .iter()
            .filter_map(|&id| match self.formulas.nodes[id] {
                Node::Literal(atom, positive) => Some((atom, positive)),
                _ => None,
            })
            .collect();
        // Advance the acceptance set index only when the source state belongs to the current set.
        let (accepting, next_waiting) = match self.formulas.untils.get(waiting) {
            None => (true, 0),
            Some((until, rhs)) if !tableau.now.contains(until) || tableau.now.contains(rhs) => {
                (waiting == 0, (waiting + 1) % self.formulas.untils.len())
            }
            Some(_) => (false, waiting),
        };
        self.pending.push((tableau.next.clone(), next_waiting));
        self.states.push(State {
            guard,
            accepting,
            successors: Vec::new(),
        });
        entry.insert(id);
        Ok(id)
    }
}
