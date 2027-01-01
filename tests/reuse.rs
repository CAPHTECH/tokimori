use std::cell::{Cell, RefCell};

use tokimori::{
    check, check_fair_with_options, check_minimized, check_minimized_with_options,
    check_response_fair_with_options, check_with_options, check_with_stats, find_state,
    find_state_with_stats, find_terminal, CachedModel, CheckError, CheckOptions, FairTrigger,
    FairVerdict, Fairness, Formula, Limits, Model, Resource, Step, TerminalSemantics, Verdict,
};

#[derive(Default)]
struct TrackedModel {
    initial_calls: Cell<usize>,
    hold_calls: Cell<usize>,
    successor_calls: RefCell<[usize; 3]>,
}

impl Model for TrackedModel {
    type State = usize;
    type Action = u8;
    type Atom = usize;

    fn initial(&self) -> Vec<usize> {
        self.initial_calls.set(self.initial_calls.get() + 1);
        vec![0]
    }

    fn successors(&self, state: &usize) -> Vec<(u8, usize)> {
        self.successor_calls.borrow_mut()[*state] += 1;
        match state {
            0 => vec![(10, 2), (11, 1), (10, 2), (12, 1)],
            1 => vec![(13, 1)],
            _ => vec![],
        }
    }

    fn holds(&self, state: &usize, atom: &usize) -> bool {
        self.hold_calls.set(self.hold_calls.get() + 1);
        state == atom
    }
}

#[test]
fn successor_lists_are_lazy_ordered_owned_and_clearable() {
    let model = TrackedModel::default();
    let mut cached = CachedModel::new(&model);
    assert_eq!(cached.cached_states(), 0);
    assert_eq!(*model.successor_calls.borrow(), [0, 0, 0]);

    for _ in 0..2 {
        assert_eq!(cached.initial(), [0]);
        assert!(cached.holds(&0, &0));
    }
    assert_eq!(model.initial_calls.get(), 2);
    assert_eq!(model.hold_calls.get(), 2);
    assert_eq!(cached.cached_states(), 0);

    let expected = [(10, 2), (11, 1), (10, 2), (12, 1)];
    let mut list = cached.successors(&0);
    assert_eq!(list, expected);
    list.clear();
    assert_eq!(cached.successors(&0), expected);
    for _ in 0..2 {
        assert!(cached.successors(&2).is_empty());
    }
    assert_eq!(*model.successor_calls.borrow(), [1, 0, 1]);
    assert_eq!(cached.cached_states(), 2);

    cached.clear();
    assert_eq!(cached.cached_states(), 0);
    assert_eq!(*model.successor_calls.borrow(), [1, 0, 1]);
    assert!(cached.successors(&2).is_empty());
    assert_eq!(cached.successors(&0), expected);
    assert_eq!(*model.successor_calls.borrow(), [2, 0, 2]);
}

#[test]
fn cache_survives_an_error_without_reusing_search_budgets_or_statistics() {
    let model = TrackedModel::default();
    let original = TrackedModel::default();
    let cached = CachedModel::new(&model);
    let property = Formula::falsity();
    let limits = Limits {
        product_edges: Some(0),
        ..Limits::default()
    };
    let partial = check_with_stats(&cached, &property, limits.clone());
    assert_eq!(
        partial,
        check_with_stats(&original, &property, limits.clone())
    );
    assert_eq!(
        partial.result,
        Err(CheckError::LimitExceeded {
            resource: Resource::ProductEdges,
            limit: 0
        })
    );
    assert_eq!(partial.stats.model_transitions, 4);
    assert_eq!(*model.successor_calls.borrow(), [1, 0, 0]);
    assert_eq!(cached.cached_states(), 1);

    let full = check_with_stats(&cached, &property, Limits::default());
    assert_eq!(
        full,
        check_with_stats(&original, &property, Limits::default())
    );
    let Ok(Verdict::Violated(witness)) = full.result else {
        panic!("missing violation");
    };
    assert_eq!(witness.replay(&original), Ok(()));
    assert_eq!(*model.successor_calls.borrow(), [1, 1, 1]);
    assert_eq!(cached.cached_states(), 3);

    // A warm cache still observes the configured budget and the same partial statistics.
    assert_eq!(check_with_stats(&cached, &property, limits), partial);
    let path = find_state_with_stats(&cached, 1, Limits::default());
    assert_eq!(path, find_state_with_stats(&original, 1, Limits::default()));
    assert_eq!(path.stats.model_transitions, 4);
    let path = path.result.unwrap().unwrap();
    assert_eq!(path.states, [0, 1]);
    assert_eq!(path.steps, [Step::Action(11)]);
    assert_eq!(path.replay(&original), Ok(()));
    assert_eq!(witness.replay(&cached), Ok(()));
    assert_eq!(*model.successor_calls.borrow(), [1, 1, 1]);
}

#[test]
fn cached_results_match_fairness_diagnostics_and_terminal_policies() {
    let original = TrackedModel::default();
    let model = TrackedModel::default();
    let cached = CachedModel::new(&model);
    let property = Formula::falsity();
    let fairness = [Fairness::Strong(13), Fairness::Justice(1)];

    for terminal in [
        TerminalSemantics::Stutter,
        TerminalSemantics::InfinitePathsOnly,
    ] {
        let options = CheckOptions {
            terminal,
            ..CheckOptions::default()
        };
        let plain = check_with_options(&cached, &property, options.clone());
        assert_eq!(
            plain,
            check_with_options(&original, &property, options.clone())
        );
        let fair = check_fair_with_options(&cached, &property, &fairness, options.clone());
        assert_eq!(
            fair,
            check_fair_with_options(&original, &property, &fairness, options.clone())
        );
        let Ok(FairVerdict::Violated(witness)) = fair else {
            panic!("missing fair violation");
        };
        assert_eq!(witness.replay(&original), Ok(()));
        assert!(witness.path.steps[witness.loop_start..].contains(&Step::Action(13)));
        assert!(witness.path.states[witness.loop_start..].contains(&1));

        let report = check_response_fair_with_options(&cached, 2, 1, &fairness, options.clone());
        assert_eq!(
            report,
            check_response_fair_with_options(&original, 2, 1, &fairness, options)
        );
        let report = report.unwrap();
        assert_eq!(report.verdict, FairVerdict::Holds);
        let FairTrigger::ReachableWithoutFairContinuation(path) = report.trigger else {
            panic!("terminal trigger must be reachable without fair continuation");
        };
        assert_eq!(path.states, [0, 2]);
        assert_eq!(path.replay(&original), Ok(()));
    }

    let terminal = find_terminal(&cached, |state| *state == 2)
        .unwrap()
        .unwrap();
    assert_eq!(terminal.states, [0, 2]);
    assert_eq!(terminal.replay(&original), Ok(()));
    assert_eq!(*model.successor_calls.borrow(), [1, 1, 1]);
}

#[derive(Clone)]
struct CloneOnlyAction;

struct CloneOnlyModel;

impl Model for CloneOnlyModel {
    type State = ();
    type Action = CloneOnlyAction;
    type Atom = ();

    fn initial(&self) -> Vec<()> {
        vec![()]
    }

    fn successors(&self, _state: &()) -> Vec<(CloneOnlyAction, ())> {
        vec![(CloneOnlyAction, ())]
    }

    fn holds(&self, _state: &(), _atom: &()) -> bool {
        true
    }
}

#[test]
fn cache_and_minimized_search_accept_clone_only_actions() {
    let cached = CachedModel::new(&CloneOnlyModel);
    assert!(matches!(
        check(&cached, &Formula::falsity()),
        Ok(Verdict::Violated(_))
    ));
    assert!(matches!(
        check_minimized(&cached, &Formula::falsity()),
        Ok(Verdict::Violated(_))
    ));
    assert!(matches!(
        check_minimized_with_options(&cached, &Formula::falsity(), CheckOptions::default()),
        Ok(FairVerdict::Violated(_))
    ));
    assert!(matches!(find_state(&cached, ()), Ok(Some(_))));
    assert_eq!(cached.cached_states(), 1);
}
