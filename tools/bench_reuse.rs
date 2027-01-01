//! Compare ordinary LTL checks with and without a shared successor cache.

use std::cell::Cell;
use std::env;
use std::hint::black_box;
use std::time::Instant;

use tokimori::{atom, check_with_stats, CachedModel, Formula, Model, SearchReport, Verdict};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Atom {
    End,
    Midpoint,
}

struct Progress {
    last: usize,
    work_rounds: usize,
    calls: Cell<usize>,
}

impl Model for Progress {
    type State = usize;
    type Action = usize;
    type Atom = Atom;

    fn initial(&self) -> Vec<usize> {
        vec![0]
    }

    fn successors(&self, &state: &usize) -> Vec<(usize, usize)> {
        self.calls.set(self.calls.get() + 1);
        if self.work_rounds > 0 {
            // Add deterministic CPU work while leaving the graph identical.
            let mut value = black_box(state);
            for _ in 0..self.work_rounds {
                value = value.rotate_left(13).wrapping_mul(5).wrapping_add(1);
            }
            black_box(value);
        }
        (state + 1..=self.last.min(state.saturating_add(4)))
            .map(|target| (target, target))
            .collect()
    }

    fn holds(&self, &state: &usize, atom: &Atom) -> bool {
        match atom {
            Atom::End => state == self.last,
            Atom::Midpoint => state == self.last / 2,
        }
    }
}

type Report = SearchReport<Verdict<usize, usize>>;

fn checks<M: Model<State = usize, Action = usize, Atom = Atom>>(
    model: &M,
    properties: &[Formula<Atom>; 4],
) -> [Report; 4] {
    properties
        .each_ref()
        .map(|formula| check_with_stats(model, formula, Default::default()))
}

fn require_verdicts(reports: &[Report; 4]) {
    for (index, (report, expect_holds)) in
        reports.iter().zip([true, true, false, false]).enumerate()
    {
        let verdict = report.result.as_ref().expect("check failed");
        assert_eq!(
            matches!(verdict, Verdict::Holds),
            expect_holds,
            "unexpected verdict for property {}",
            index + 1,
        );
    }
}

fn verify(model: &Progress, properties: &[Formula<Atom>; 4]) {
    let uncached = checks(model, properties);
    let uncached_calls = model.calls.replace(0);
    let cached = CachedModel::new(model);
    let reused = checks(&cached, properties);
    let cached_calls = model.calls.get();
    let cached_states = cached.cached_states();
    assert_eq!(uncached, reused, "cache changed the ordinary reports");
    assert_eq!(cached_calls, model.last + 1, "expected one call per state");
    assert_eq!(cached_states, cached_calls);
    assert!(uncached_calls > cached_calls, "expected successor reuse");
    require_verdicts(&uncached);

    for reports in [&uncached, &reused] {
        for (index, report) in reports.iter().enumerate() {
            if let Ok(Verdict::Violated(lasso)) = &report.result {
                lasso
                    .replay(model)
                    .expect("counterexample failed to replay");
                let states = &lasso.path.states;
                match index {
                    2 => assert!(states.contains(&model.last), "the end must be visited"),
                    3 => assert!(
                        !states.contains(&(model.last / 2)),
                        "the midpoint must be skipped",
                    ),
                    _ => unreachable!(),
                }
            }
        }
    }
    println!("{uncached_calls} {cached_calls} {cached_states}");
}

// Match benchmark.py's use of the child's VmHWM on Linux and wait4 on macOS.
#[cfg(target_os = "linux")]
fn peak_rss_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("cannot read process status");
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse().ok())
        .expect("cannot read peak RSS from process status")
}

#[cfg(not(target_os = "linux"))]
fn peak_rss_kib() -> u64 {
    0
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [mode, states, work_rounds] = args.as_slice() else {
        panic!("expected MODE STATES WORK_ROUNDS");
    };
    let states: usize = states.parse().expect("invalid state count");
    assert!(states >= 4, "at least four states are required");
    let model = Progress {
        last: states - 1,
        work_rounds: work_rounds.parse().expect("invalid work rounds"),
        calls: Cell::new(0),
    };
    let properties = [
        atom(Atom::End).eventually(),
        atom(Atom::End).implies(atom(Atom::End).next()).globally(),
        atom(Atom::End).not().globally(),
        atom(Atom::Midpoint).eventually(),
    ];
    if mode == "verify" {
        verify(&model, &properties);
        return;
    }
    assert!(matches!(mode.as_str(), "uncached" | "cached"));

    let started = Instant::now();
    let cached = (mode == "cached").then(|| CachedModel::new(&model));
    let reports = match &cached {
        Some(cached) => checks(cached, &properties),
        None => checks(&model, &properties),
    };
    let elapsed = started.elapsed();
    require_verdicts(&reports);
    println!(
        "holds,holds,violated,violated {} {} {} {}",
        elapsed.as_nanos(),
        peak_rss_kib(),
        model.calls.get(),
        cached.as_ref().map_or(0, CachedModel::cached_states),
    );
}
