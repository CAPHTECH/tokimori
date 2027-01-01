//! Exercise Tokimori through a temporary consumer built by check_state_machine.py.

use std::io::{self, BufRead};

use tokimori::xiryu::{export_trace, ExportError, MappingLocation};
use tokimori::{
    atom, check, check_response, check_response_fair_with_options, check_with_options, find_state,
    CheckOptions, FairTrigger, FairVerdict, Formula, Lasso, Model, Path, Step, TerminalSemantics,
    Verdict,
};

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
fn encode_steps(path: &Path<u8, [u8; 2]>) -> String {
    path.steps
        .iter()
        .map(|step| match step {
            Step::Action(edge) => format!("{edge:?}"),
            Step::Stutter => "null".into(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn encode_lasso(lasso: &Lasso<u8, [u8; 2]>) -> String {
    format!(
        "{{\"states\":{:?},\"steps\":[{}],\"loop_start\":{}}}",
        lasso.path.states,
        encode_steps(&lasso.path),
        lasso.loop_start,
    )
}

fn encode(verdict: &Verdict<u8, [u8; 2]>) -> String {
    match verdict {
        Verdict::Holds => "null".into(),
        Verdict::Violated(lasso) => encode_lasso(lasso),
    }
}

fn encode_fair_verdict(verdict: &FairVerdict<u8, [u8; 2]>) -> String {
    let (status, witness) = match verdict {
        FairVerdict::Holds => ("VERIFIED", "null".into()),
        FairVerdict::Violated(lasso) => ("VIOLATION", encode_lasso(lasso)),
        FairVerdict::NoFairExecutions => ("VACUOUS", "null".into()),
    };
    format!("{{\"status\":\"{status}\",\"witness\":{witness}}}")
}

fn encode_fair_trigger(trigger: &FairTrigger<u8, [u8; 2]>) -> String {
    let (status, witness) = match trigger {
        FairTrigger::Unreachable => ("unreachable", "null".into()),
        FairTrigger::ReachableWithoutFairContinuation(path) => (
            "no_continuation",
            format!(
                "{{\"states\":{:?},\"steps\":[{}]}}",
                path.states,
                encode_steps(path),
            ),
        ),
        FairTrigger::ReachableOnFairExecution(lasso) => ("on_fair_execution", encode_lasso(lasso)),
    };
    format!("{{\"status\":\"{status}\",\"witness\":{witness}}}")
}

fn encode_export(graph: &Graph, verdict: &Verdict<u8, [u8; 2]>) -> Result<String, ExportError> {
    let Verdict::Violated(lasso) = verdict else {
        return Ok("null".into());
    };
    match export_trace(
        graph,
        lasso,
        |state| vec![format!("s{state}")],
        |from, step, to| match step {
            Step::Action(edge) if *edge == [*from, *to] => vec![format!("t{from}{to}")],
            _ => Vec::new(),
        },
    ) {
        Ok(trace) => Ok(format!("{{\"trace\":{trace}}}")),
        Err(ExportError::MissingMapping(MappingLocation::Step(index))) => {
            Ok(format!("{{\"missing_step\":{index}}}"))
        }
        Err(error) => Err(error),
    }
}

fn encode_infinite_results(
    graph: &Graph,
    inevitable: &Formula<u8>,
    leads_to: &Formula<u8>,
    context: &str,
) -> Result<String, String> {
    let options = CheckOptions {
        terminal: TerminalSemantics::InfinitePathsOnly,
        ..CheckOptions::default()
    };
    let inevitable = check_with_options(graph, inevitable, options.clone())
        .map_err(|error| format!("{context}, infinite-path inevitable: {error:?}"))?;
    let leads_to = check_with_options(graph, leads_to, options.clone())
        .map_err(|error| format!("{context}, infinite-path leads_to: {error:?}"))?;
    let response = check_response_fair_with_options(graph, 1, 2, &[], options)
        .map_err(|error| format!("{context}, infinite-path fair response: {error:?}"))?;
    Ok(format!(
        "{{\"inevitable\":{},\"leads_to\":{},\"response\":{},\"trigger\":{}}}",
        encode_fair_verdict(&inevitable),
        encode_fair_verdict(&leads_to),
        encode_fair_verdict(&response.verdict),
        encode_fair_trigger(&response.trigger),
    ))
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

    let inevitable_formula = atom(2).eventually();
    let leads_to_formula = atom(1).implies(atom(2).eventually()).globally();
    let inevitable = check(graph, &inevitable_formula)
        .map_err(|error| format!("{context}, inevitable: {error:?}"))?;
    let leads_to = check(graph, &leads_to_formula)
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

    if let Verdict::Violated(lasso) = &response.verdict {
        // The closing state duplicates the loop entry. A response occurs eventually
        // from any trigger if the cycle contains s2; otherwise only a later prefix
        // occurrence of s2 can discharge a trigger.
        let word = &lasso.path.states[..lasso.path.steps.len()];
        let after_last_goal = word
            .iter()
            .rposition(|&state| state == 2)
            .map_or(0, |i| i + 1);
        if after_last_goal > lasso.loop_start || !word[after_last_goal..].contains(&1) {
            return Err(format!(
                "{context}: check_response counterexample satisfies leads_to"
            ));
        }
    }

    let inevitable_export = encode_export(graph, &inevitable)
        .map_err(|error| format!("{context}, export inevitable: {error:?}"))?;
    let leads_to_export = encode_export(graph, &leads_to)
        .map_err(|error| format!("{context}, export leads_to: {error:?}"))?;
    let infinite =
        encode_infinite_results(graph, &inevitable_formula, &leads_to_formula, &context)?;
    println!(
        concat!(
            "{{\"index\":{},\"rows\":{:?},\"labels\":{:?},\"reachable\":{:?},",
            "\"inevitable\":{},\"leads_to\":{},\"exports\":{{\"inevitable\":{},\"leads_to\":{}}},",
            "\"infinite\":{}}}"
        ),
        index,
        graph.0,
        labels,
        reachable,
        encode(&inevitable),
        encode(&leads_to),
        inevitable_export,
        leads_to_export,
        infinite,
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
