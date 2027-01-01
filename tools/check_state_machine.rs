//! Exercise Tokimori through a temporary consumer built by check_state_machine.py.

use std::io::{self, BufRead};

use tokimori::{atom, check, check_response, find_state, Model, Step, Verdict};

struct Graph([u8; 3]);

impl Model for Graph {
    type State = u8;
    type Action = [u8; 2];
    type Atom = u8;

    fn initial(&self) -> Vec<u8> {
        vec![0]
    }

    fn successors(&self, from: &u8) -> Vec<([u8; 2], u8)> {
        (0..3)
            .filter(|&to| self.0[usize::from(*from)] & (1 << to) != 0)
            .map(|to| ([*from, to], to))
            .collect()
    }

    fn holds(&self, state: &u8, proposition: &u8) -> bool {
        state == proposition
    }
}

fn read_graph(line: &str) -> Result<Graph, String> {
    let rows: Vec<_> = line
        .split_whitespace()
        .map(str::parse::<u8>)
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    let rows: [u8; 3] = rows.try_into().map_err(|_| "expected three rows")?;
    if rows.iter().any(|&row| row > 7) {
        return Err("row contains an edge outside the graph".into());
    }
    Ok(Graph(rows))
}

// All values in this format are integers, booleans, or fixed JSON tokens.
fn encode(verdict: Verdict<u8, [u8; 2]>) -> String {
    let Verdict::Violated(lasso) = verdict else {
        return "null".into();
    };
    let steps: Vec<_> = lasso
        .path
        .steps
        .iter()
        .map(|step| match step {
            Step::Action(edge) => format!("{edge:?}"),
            Step::Stutter => "null".into(),
        })
        .collect();
    format!(
        "{{\"states\":{:?},\"steps\":[{}],\"loop_start\":{}}}",
        lasso.path.states,
        steps.join(","),
        lasso.loop_start,
    )
}

fn report(graph: &Graph, index: usize) -> Result<(), String> {
    let context = format!("graph {index} {:?}", graph.0);
    let labels = [0, 1, 2].map(|state| [0, 1, 2].map(|atom| graph.holds(&state, &atom)));
    let mut reachable = [false; 3];
    let mut trigger_length = None;
    for (state, found) in reachable.iter_mut().enumerate() {
        let path = find_state(graph, state as u8)
            .map_err(|error| format!("{context}, reachability of s{state}: {error:?}"))?;
        *found = path.is_some();
        if let Some(path) = path {
            path.replay(graph).map_err(|error| {
                format!("{context}, replay reachability of s{state}: {error:?}")
            })?;
            if path.states.last() != Some(&(state as u8)) {
                return Err(format!(
                    "{context}: reachability path did not end at s{state}"
                ));
            }
            if state == 1 {
                trigger_length = Some(path.steps.len());
            }
        }
    }

    let inevitable = check(graph, &atom(2).eventually())
        .map_err(|error| format!("{context}, inevitable: {error:?}"))?;
    let leads_to = check(graph, &atom(1).implies(atom(2).eventually()).globally())
        .map_err(|error| format!("{context}, leads_to: {error:?}"))?;

    let response = check_response(graph, 1, 2)
        .map_err(|error| format!("{context}, check_response: {error:?}"))?;
    if matches!(&response.verdict, Verdict::Holds) != matches!(&leads_to, Verdict::Holds) {
        return Err(format!("{context}: response verdict disagrees with check"));
    }
    if let Some(path) = &response.trigger_path {
        path.replay(graph)
            .map_err(|error| format!("{context}, replay response trigger: {error:?}"))?;
        if path.states.last() != Some(&1) {
            return Err(format!(
                "{context}: response trigger path did not end at s1"
            ));
        }
    }
    if response.trigger_path.as_ref().map(|path| path.steps.len()) != trigger_length {
        return Err(format!(
            "{context}: response trigger path disagrees with find_state"
        ));
    }

    for (property, verdict) in [
        ("inevitable", &inevitable),
        ("leads_to", &leads_to),
        ("check_response", &response.verdict),
    ] {
        if let Verdict::Violated(lasso) = verdict {
            lasso
                .replay(graph)
                .map_err(|error| format!("{context}, replay {property}: {error:?}"))?;
        }
    }

    println!(
        "{{\"index\":{index},\"rows\":{:?},\"labels\":{labels:?},\"reachable\":{reachable:?},\"inevitable\":{},\"leads_to\":{}}}",
        graph.0,
        encode(inevitable),
        encode(leads_to),
    );
    Ok(())
}

fn main() -> Result<(), String> {
    for (index, line) in io::stdin().lock().lines().enumerate() {
        let line = line.map_err(|error| format!("graph {index}: {error}"))?;
        let graph =
            read_graph(&line).map_err(|error| format!("graph {index} ({line}): {error}"))?;
        report(&graph, index)?;
    }
    Ok(())
}
