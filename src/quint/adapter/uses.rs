//! Finds which selected properties use which assumptions.

use std::mem;

/// The uses between definitions, where each definition is an index.
pub(super) struct Uses {
    /// The definitions that each one names.
    pub(super) successors: Vec<Vec<usize>>,
    /// The selected definitions in source order.
    pub(super) roots: Vec<usize>,
}

impl Uses {
    /// Marks the roots and all definitions that they use, directly or through others.
    pub(super) fn used(&self) -> Vec<bool> {
        let mut seen = vec![false; self.successors.len()];
        postorder(&self.successors, &self.roots, &mut seen);
        seen
    }

    /// Lists the roots that use each assumption, in source order. Other lists stay empty.
    ///
    /// An assumption uses no other definition. Quint rejects definitions that use themselves, so
    /// this ignores a use that closes a cycle.
    pub(super) fn roots_by_assumption(mut self, is_assumption: &[bool]) -> Vec<Vec<usize>> {
        self.skip_aliases(is_assumption);
        let count = self.successors.len();
        let assumptions: Vec<_> = (0..count).filter(|index| is_assumption[*index]).collect();
        // The search repeats for every 64 starting points, so it starts from the smaller side.
        if self.roots.len() <= assumptions.len() {
            return starts_by_end(&self.successors, &self.roots, is_assumption);
        }

        let mut users = vec![Vec::new(); count];
        for (index, successors) in self.successors.iter().enumerate() {
            for &successor in successors {
                users[successor].push(index);
            }
        }
        let mut is_root = vec![false; count];
        for &root in &self.roots {
            is_root[root] = true;
        }
        let used = starts_by_end(&users, &assumptions, &is_root);
        let mut lists = vec![Vec::new(); count];
        for &root in &self.roots {
            for &assumption in &used[root] {
                lists[assumption].push(root);
            }
        }
        lists
    }

    /// Replaces each use of a definition that leads to one place by a use of that place, and drops
    /// uses that lead to no assumption. Long chains then cost nothing for each root.
    fn skip_aliases(&mut self, is_assumption: &[bool]) {
        let count = self.successors.len();
        let order = postorder(&self.successors, &self.roots, &mut vec![false; count]);
        let mut targets = vec![None; count];
        for index in order {
            let mut reached: Vec<_> = self.successors[index]
                .iter()
                .filter_map(|successor| targets[*successor])
                .collect();
            reached.sort_unstable();
            reached.dedup();
            targets[index] = match reached[..] {
                _ if is_assumption[index] => Some(index),
                [] => None,
                [target] => Some(target),
                _ => Some(index),
            };
            self.successors[index] = reached;
        }
    }
}

/// For each end, lists the starts that lead to it, in their order.
fn starts_by_end(successors: &[Vec<usize>], starts: &[usize], is_end: &[bool]) -> Vec<Vec<usize>> {
    let mut lists = vec![Vec::new(); successors.len()];
    let mut seen = vec![false; successors.len()];
    // Each bit stands for one start of the batch.
    let mut masks = vec![0_u64; successors.len()];
    for batch in starts.chunks(64) {
        let order = postorder(successors, batch, &mut seen);
        for (bit, start) in batch.iter().enumerate() {
            masks[*start] |= 1 << bit;
        }
        for &index in order.iter().rev() {
            seen[index] = false;
            let mut mask = mem::take(&mut masks[index]);
            for &successor in &successors[index] {
                masks[successor] |= mask;
            }
            while is_end[index] && mask != 0 {
                lists[index].push(batch[mask.trailing_zeros() as usize]);
                mask &= mask - 1;
            }
        }
    }
    lists
}

/// Lists everything reachable from the roots, with each definition after those that it uses.
fn postorder(successors: &[Vec<usize>], roots: &[usize], seen: &mut [bool]) -> Vec<usize> {
    let mut order = Vec::new();
    let mut pending = Vec::new();
    for &root in roots {
        if !mem::replace(&mut seen[root], true) {
            pending.push((root, 0));
        }
        while let Some((index, next)) = pending.pop() {
            let Some(&successor) = successors[index].get(next) else {
                order.push(index);
                continue;
            };
            pending.push((index, next + 1));
            if !mem::replace(&mut seen[successor], true) {
                pending.push((successor, 0));
            }
        }
    }
    order
}
