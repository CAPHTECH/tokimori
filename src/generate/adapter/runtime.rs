/// The private module at the end of every generated file.
pub(super) const RUNTIME: &str = r#"/// Reports each outcome with its evidence. This part is the same in every generated file.
#[allow(dead_code)]
mod tokimori_generated {
    use std::fmt::Debug;

    use ::tokimori::{
        find_state_with_limits, CheckError, FairTrigger, FairVerdict, Fairness, Lasso, Limits,
        Model, Path, ReplayError,
    };

    pub struct Evidence {
        pub requirements: &'static [&'static str],
        pub declaration: &'static str,
        pub location: &'static str,
        pub revision: &'static str,
        pub formula: &'static str,
    }

    impl Evidence {
        fn fail(&self, outcome: &str, execution: &str) -> ! {
            panic!(
                "{outcome}\n  declaration: {:?} at {:?}, revision {:?}\n  requirements: {:?}\n  \
                 formula: {:?}{execution}",
                self.declaration, self.location, self.revision, self.requirements, self.formula,
            )
        }

        /// Separates a search that did not finish from every verdict.
        pub fn completed<T>(&self, result: Result<T, CheckError>) -> T {
            result.unwrap_or_else(|error| self.fail(&format!("search error: {error:?}"), ""))
        }

        pub fn expect_holds<M>(&self, model: &M, verdict: FairVerdict<M::State, M::Action>)
        where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            match verdict {
                FairVerdict::Holds => {}
                FairVerdict::Violated(lasso) => {
                    self.fail("property violated", &self.lasso(model, &lasso))
                }
                FairVerdict::NoFairExecutions => self.fail("no eligible executions", ""),
            }
        }

        pub fn expect_reachable<M>(&self, model: &M, path: Option<Path<M::State, M::Action>>)
        where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            match path {
                Some(path) => drop(self.path(model, &path)),
                None => self.fail("target unreachable", ""),
            }
        }

        /// Compares the trigger evidence with the reviewed expectation, apart from the verdict.
        pub fn expect_trigger<M>(
            &self,
            model: &M,
            trigger: FairTrigger<M::State, M::Action>,
            expected: &str,
        ) where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            let (found, execution) = match &trigger {
                FairTrigger::Unreachable => ("Unreachable", String::new()),
                FairTrigger::ReachableWithoutFairContinuation(path) => {
                    ("ReachableWithoutFairContinuation", self.path(model, path))
                }
                FairTrigger::ReachableOnFairExecution(lasso) => {
                    ("ReachableOnFairExecution", self.lasso(model, lasso))
                }
            };
            if found != expected {
                let outcome = format!("unexpected trigger: {found} instead of {expected}");
                self.fail(&outcome, &execution);
            }
        }

        /// Requires a step that repeats each reachable state and takes none of the fair actions.
        pub fn expect_idling<M>(
            &self,
            model: &M,
            fairness: &[Fairness<M::Atom, M::Action>],
            limits: Limits,
        ) where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            let result = find_state_with_limits(&CannotIdle(model, fairness), (), limits);
            if let Some(path) = self.completed(result) {
                self.fail(
                    "missing idle step at the last state",
                    &self.path(model, &path),
                );
            }
        }

        fn path<M>(&self, model: &M, path: &Path<M::State, M::Action>) -> String
        where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            self.replayed(path.replay(model), "\n  replayed path:", path)
        }

        fn lasso<M>(&self, model: &M, lasso: &Lasso<M::State, M::Action>) -> String
        where
            M: Model,
            M::State: Debug,
            M::Action: Debug + PartialEq,
        {
            let title = format!(
                "\n  replayed execution, repeating from [{}]:",
                lasso.loop_start
            );
            self.replayed(lasso.replay(model), &title, &lasso.path)
        }

        fn replayed<S: Debug, A: Debug>(
            &self,
            replay: Result<(), ReplayError>,
            title: &str,
            path: &Path<S, A>,
        ) -> String {
            let mut text = title.to_string();
            for (index, state) in path.states.iter().enumerate() {
                text.push_str(&format!("\n    [{index}] {state:?}"));
                if let Some(step) = path.steps.get(index) {
                    text.push_str(&format!(" --{step:?}-->"));
                }
            }
            if let Err(error) = replay {
                self.fail(&format!("evidence does not replay: {error:?}"), &text);
            }
            text
        }
    }

    /// The same transitions, with one proposition for a state that cannot idle.
    struct CannotIdle<'m, M: Model>(&'m M, &'m [Fairness<M::Atom, M::Action>]);

    impl<M: Model> Model for CannotIdle<'_, M>
    where
        M::Action: PartialEq,
    {
        type State = M::State;
        type Action = M::Action;
        type Atom = ();

        fn initial(&self) -> Vec<M::State> {
            self.0.initial()
        }

        fn successors(&self, state: &M::State) -> Vec<(M::Action, M::State)> {
            self.0.successors(state)
        }

        fn holds(&self, state: &M::State, _: &()) -> bool {
            let fair = |action: &M::Action| {
                self.1.iter().any(|assumption| match assumption {
                    Fairness::Weak(fair) | Fairness::Strong(fair) => fair == action,
                    Fairness::Justice(_) => false,
                })
            };
            !self
                .successors(state)
                .iter()
                .any(|(action, next)| next == state && !fair(action))
        }
    }
}
"#;
