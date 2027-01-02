use std::{
    collections::{hash_map::Entry, HashMap, HashSet},
    fmt::{self, Write},
    mem::discriminant,
    ptr,
};

use super::{
    ActionMapping, Assumption, AssumptionBinding, Category, Declaration, Diagnostic, FactBinding,
    Inventory, Location, Mapping, Meaning, PredicateMapping, Property, Reviewed, Scope, Source,
    Subject, TestBinding,
};

pub(super) fn display(diagnostic: &Diagnostic<'_>, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if let Some(Location { file, line }) = diagnostic.location {
        write!(f, "{}:{line}: ", OneLine(file))?;
    }
    f.write_str(category_name(diagnostic.category))?;
    f.write_char(' ')?;
    match diagnostic.subject {
        Subject::Field(name) => write!(f, "field `{}`", OneLine(name)),
        Subject::Row { list, index, field } => {
            write!(f, "`{}[{index}].{}`", OneLine(list), OneLine(field))
        }
        Subject::Source(file) => write!(f, "source `{}`", OneLine(file)),
        Subject::Declaration => f.write_str("declaration"),
        Subject::Binding => f.write_str("binding kind"),
        Subject::Property => f.write_str("property"),
        Subject::Terminal => f.write_str("terminal policy"),
        Subject::Idling => f.write_str("idling policy"),
        Subject::Assumption(id) => write!(f, "assumption `{}`", OneLine(id)),
        Subject::AppliesTo(id) => write!(f, "target property `{}`", OneLine(id)),
        Subject::Predicate(name) => write!(f, "predicate `{}`", OneLine(name)),
        Subject::Action(name) => write!(f, "action `{}`", OneLine(name)),
    }?;
    match (diagnostic.declaration, diagnostic.test) {
        (None, None) => Ok(()),
        (Some(id), None) => write!(f, " (declaration `{}`)", OneLine(id)),
        (None, Some(test)) => write!(f, " (test `{}`)", OneLine(test)),
        (Some(id), Some(test)) => write!(
            f,
            " (declaration `{}`, test `{}`)",
            OneLine(id),
            OneLine(test)
        ),
    }
}

fn category_name(category: Category) -> &'static str {
    match category {
        Category::Invalid => "invalid",
        Category::Missing => "missing",
        Category::Unknown => "unknown",
        Category::Duplicate => "duplicate",
        Category::Stale => "stale",
        Category::Ambiguous => "ambiguous",
        Category::Unsupported => "unsupported",
        Category::Mismatched => "mismatched",
    }
}

/// Escapes control characters and line separators, so that any text stays on one line.
struct OneLine<'a>(&'a str);

impl fmt::Display for OneLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
                write!(f, "{}", character.escape_default())?;
            } else {
                f.write_char(character)?;
            }
        }
        Ok(())
    }
}

pub(super) fn validate<'a>(
    inventory: &Inventory<'a>,
    mapping: &Mapping<'a>,
) -> Result<(), Vec<Diagnostic<'a>>> {
    let mut validator = Validator::new(inventory);

    validator.inventory_sources(&inventory.sources);
    for (index, declaration) in inventory.declarations.iter().enumerate() {
        validator.declaration(declaration, ("inventory.declarations", index));
    }
    validator.inventory_contents(inventory);

    if blank(mapping.model) {
        validator.report(
            Category::Invalid,
            Subject::Field("model"),
            Context::default(),
        );
    }
    validator.reviewed_sources(&inventory.sources, &mapping.sources);
    for (index, binding) in mapping.tests.iter().enumerate() {
        validator.test(binding, ("mapping.tests", index));
    }
    for (index, binding) in mapping.assumptions.iter().enumerate() {
        validator.assumption(binding, ("mapping.assumptions", index));
    }
    for (index, binding) in mapping.facts.iter().enumerate() {
        validator.fact(binding, ("mapping.facts", index));
    }
    validator.unbound_declarations();
    validator.predicates(&mapping.predicates);
    validator.actions(&mapping.actions);

    if validator.found.is_empty() {
        Ok(())
    } else {
        Err(validator.found)
    }
}

/// The declaration and test that a diagnostic affects.
#[derive(Clone, Copy, Default)]
struct Context<'a> {
    declaration: Option<&'a str>,
    location: Option<Location<'a>>,
    test: Option<&'a str>,
}

/// The list that holds an entry, and the entry's index.
type Position = (&'static str, usize);

/// A predicate or action row: its subject, source name and Rust expression.
type Row<'a> = (Subject<'a>, &'a str, &'a str);

struct Validator<'i, 'a> {
    /// The first declaration with each ID, and every declaration with a blank ID.
    declarations: Vec<&'i Declaration<'a>>,
    by_id: HashMap<&'a str, &'i Declaration<'a>>,
    /// The revision of the first source with each file.
    revisions: HashMap<&'a str, &'a str>,
    /// For each property ID, the assumptions that apply to it in inventory order.
    applicable: HashMap<&'a str, Vec<&'a str>>,
    /// The bound declarations, with the test name if there is one.
    bound: HashMap<&'a str, Option<&'a str>>,
    found: Vec<Diagnostic<'a>>,
}

impl<'i, 'a> Validator<'i, 'a> {
    fn new(inventory: &'i Inventory<'a>) -> Self {
        let mut revisions = HashMap::new();
        for source in inventory.sources.iter().filter(|s| !blank(s.file)) {
            revisions.entry(source.file).or_insert(source.revision);
        }

        let mut declarations = Vec::new();
        let mut by_id = HashMap::new();
        for declaration in &inventory.declarations {
            if blank(declaration.id) {
                declarations.push(declaration);
            } else if let Entry::Vacant(entry) = by_id.entry(declaration.id) {
                entry.insert(declaration);
                declarations.push(declaration);
            }
        }

        let mut applicable = HashMap::<_, Vec<_>>::new();
        for declaration in declarations.iter().filter(|d| !blank(d.id)) {
            if let Meaning::Assumption { applies_to, .. } = &declaration.meaning {
                for target in applies_to {
                    if target_problem(&by_id, target).is_some() {
                        continue;
                    }
                    let assumptions = applicable.entry(*target).or_default();
                    if assumptions.last() != Some(&declaration.id) {
                        assumptions.push(declaration.id);
                    }
                }
            }
        }

        Self {
            declarations,
            by_id,
            revisions,
            applicable,
            bound: HashMap::new(),
            found: Vec::new(),
        }
    }

    fn report(&mut self, category: Category, subject: Subject<'a>, context: Context<'a>) {
        self.found.push(Diagnostic {
            category,
            subject,
            declaration: context.declaration,
            location: context.location,
            test: context.test,
        });
    }

    /// Reports an invalid field. Without a declaration ID, the position identifies the entry.
    fn invalid(&mut self, field: &'static str, (list, index): Position, context: Context<'a>) {
        let subject = if context.declaration.is_some() {
            Subject::Field(field)
        } else {
            Subject::Row { list, index, field }
        };
        self.report(Category::Invalid, subject, context);
    }

    fn nonblank(
        &mut self,
        field: &'static str,
        values: &[&str],
        position: Position,
        context: Context<'a>,
    ) {
        for _ in values.iter().filter(|value| blank(value)) {
            self.invalid(field, position, context);
        }
    }

    fn source_fields(&mut self, source: &Source<'a>, position: Position) {
        self.nonblank("file", &[source.file], position, Context::default());
        self.nonblank("revision", &[source.revision], position, Context::default());
    }

    fn location_fields(
        &mut self,
        location: Location<'a>,
        position: Position,
        context: Context<'a>,
    ) {
        self.nonblank("file", &[location.file], position, context);
        if location.line == 0 {
            self.invalid("line", position, context);
        }
    }

    fn reviewed_fields(
        &mut self,
        reviewed: &Reviewed<'a>,
        position: Position,
        context: Context<'a>,
    ) {
        self.nonblank("id", &[reviewed.id], position, context);
        self.location_fields(reviewed.location, position, context);
        self.nonblank("text", &[reviewed.text], position, context);
    }

    fn meaning_fields(&mut self, meaning: &Meaning<'a>, position: Position, context: Context<'a>) {
        match meaning {
            Meaning::Property { property, .. } => self.property_fields(property, position, context),
            Meaning::Assumption {
                assumption,
                applies_to,
            } => {
                self.assumption_fields(*assumption, position, context);
                self.nonblank("applies_to", applies_to, position, context);
            }
            Meaning::Fact { role } => self.nonblank("role", &[role], position, context),
            Meaning::Unsupported { reason } => {
                self.nonblank("reason", &[reason], position, context);
            }
        }
    }

    fn property_fields(
        &mut self,
        property: &Property<'a>,
        position: Position,
        context: Context<'a>,
    ) {
        let field = if let Property::Formula { text, .. } = property {
            self.nonblank("formula", &[text], position, context);
            "predicates"
        } else {
            "predicate"
        };
        self.nonblank(field, &predicates(property), position, context);
    }

    fn assumption_fields(
        &mut self,
        assumption: Assumption<'a>,
        position: Position,
        context: Context<'a>,
    ) {
        let field = match assumption {
            Assumption::Justice(_) => "predicate",
            Assumption::Weak(_) | Assumption::Strong(_) => "action",
        };
        self.nonblank(field, &[target(assumption)], position, context);
    }

    /// Reports each later occurrence of a nonblank value.
    fn repeated(
        &mut self,
        values: &[&'a str],
        subject: impl Fn(&'a str) -> Subject<'a>,
        context: Context<'a>,
    ) {
        let mut seen = HashSet::new();
        for value in present(values) {
            if !seen.insert(value) {
                self.report(Category::Duplicate, subject(value), context);
            }
        }
    }

    // Inventory rules.

    fn inventory_sources(&mut self, sources: &[Source<'a>]) {
        let mut seen = HashSet::new();
        for (index, source) in sources.iter().enumerate() {
            self.source_fields(source, ("inventory.sources", index));
            if !blank(source.file) && !seen.insert(source.file) {
                self.report(
                    Category::Duplicate,
                    Subject::Source(source.file),
                    Context::default(),
                );
            }
        }
    }

    fn declaration(&mut self, declaration: &Declaration<'a>, position: Position) {
        let context = declaration_context(declaration);
        let requirement_ids = &declaration.requirement_ids;
        self.nonblank("id", &[declaration.id], position, context);
        self.nonblank("requirement_ids", requirement_ids, position, context);
        self.location_fields(declaration.location, position, context);
        self.nonblank("text", &[declaration.text], position, context);
        self.meaning_fields(&declaration.meaning, position, context);

        let first = self.by_id.get(declaration.id);
        if first.is_some_and(|first| !ptr::eq(*first, declaration)) {
            self.report(Category::Duplicate, Subject::Declaration, context);
            return;
        }
        let file = declaration.location.file;
        if !blank(file) && !self.revisions.contains_key(file) {
            self.report(Category::Unknown, Subject::Source(file), context);
        }
        self.repeated(
            requirement_ids,
            |_| Subject::Field("requirement_ids"),
            context,
        );
        match &declaration.meaning {
            Meaning::Property {
                property: Property::Formula { predicates, .. },
                ..
            } => self.formula_predicates(predicates, context),
            Meaning::Assumption { applies_to, .. } => self.applies_to(applies_to, context),
            Meaning::Unsupported { .. } => {
                self.report(Category::Unsupported, Subject::Declaration, context);
            }
            Meaning::Property { .. } | Meaning::Fact { .. } => {}
        }
    }

    fn formula_predicates(&mut self, predicates: &[&'a str], context: Context<'a>) {
        if predicates.is_empty() {
            self.report(Category::Missing, Subject::Field("predicates"), context);
        }
        self.repeated(predicates, Subject::Predicate, context);
    }

    fn applies_to(&mut self, ids: &[&'a str], context: Context<'a>) {
        if ids.is_empty() {
            self.report(Category::Missing, Subject::Field("applies_to"), context);
        }
        let mut seen = HashSet::new();
        for id in present(ids) {
            if !seen.insert(id) {
                self.report(Category::Duplicate, Subject::AppliesTo(id), context);
            } else if let Some(category) = target_problem(&self.by_id, id) {
                self.report(category, Subject::AppliesTo(id), context);
            }
        }
    }

    fn inventory_contents(&mut self, inventory: &Inventory<'a>) {
        let has_property = self
            .declarations
            .iter()
            .any(|declaration| matches!(declaration.meaning, Meaning::Property { .. }));
        for (field, present) in [
            ("sources", !inventory.sources.is_empty()),
            ("properties", has_property),
        ] {
            if !present {
                self.report(Category::Missing, Subject::Field(field), Context::default());
            }
        }
    }

    // Mapping rules.

    fn reviewed_sources(&mut self, current: &[Source<'a>], reviewed: &[Source<'a>]) {
        let mut seen = HashSet::new();
        for (index, source) in reviewed.iter().enumerate() {
            self.source_fields(source, ("mapping.sources", index));
            if blank(source.file) {
                continue;
            }
            let category = if !seen.insert(source.file) {
                Category::Duplicate
            } else {
                match self.revisions.get(source.file) {
                    None => Category::Unknown,
                    Some(revision) if !agree(revision, source.revision) => Category::Stale,
                    Some(_) => continue,
                }
            };
            self.report(category, Subject::Source(source.file), Context::default());
        }
        for source in current {
            if !blank(source.file) && seen.insert(source.file) {
                self.report(
                    Category::Missing,
                    Subject::Source(source.file),
                    Context::default(),
                );
            }
        }
    }

    fn test(&mut self, binding: &TestBinding<'a>, position: Position) {
        let context = Context {
            test: named(binding.test),
            ..self.binding_context(&binding.declaration)
        };
        self.reviewed_fields(&binding.declaration, position, context);
        self.nonblank(
            "requirement_ids",
            &binding.requirement_ids,
            position,
            context,
        );
        self.nonblank("test", &[binding.test], position, context);
        self.property_fields(&binding.property, position, context);
        self.nonblank("formula", &[binding.formula], position, context);
        self.nonblank("assumptions", &binding.assumptions, position, context);

        let declared = self.bind(
            &binding.declaration,
            context,
            |declaration| match &declaration.meaning {
                Meaning::Property { property, scope } => {
                    Some((property, *scope, &declaration.requirement_ids))
                }
                _ => None,
            },
        );
        if let Some((property, scope, requirement_ids)) = declared {
            self.checked_property(binding, property, scope, context);
            self.requirement_ids(requirement_ids, &binding.requirement_ids, context);
            self.supplied_assumptions(binding, context);
        }
    }

    fn assumption(&mut self, binding: &AssumptionBinding<'a>, position: Position) {
        let context = self.binding_context(&binding.declaration);
        self.reviewed_fields(&binding.declaration, position, context);
        self.assumption_fields(binding.assumption, position, context);

        let declared = self.bind(
            &binding.declaration,
            context,
            |declaration| match &declaration.meaning {
                Meaning::Assumption { assumption, .. } => Some(*assumption),
                _ => None,
            },
        );
        if declared.is_some_and(|declared| !same_assumption(declared, binding.assumption)) {
            let subject = Subject::Assumption(binding.declaration.id);
            self.report(Category::Mismatched, subject, context);
        }
    }

    fn fact(&mut self, binding: &FactBinding<'a>, position: Position) {
        let context = self.binding_context(&binding.declaration);
        self.reviewed_fields(&binding.declaration, position, context);
        self.nonblank(
            "correspondence",
            &[binding.correspondence],
            position,
            context,
        );
        self.bind(&binding.declaration, context, |declaration| {
            matches!(declaration.meaning, Meaning::Fact { .. }).then_some(())
        });
    }

    fn binding_context(&self, reviewed: &Reviewed<'a>) -> Context<'a> {
        Context {
            declaration: named(reviewed.id),
            location: self.by_id.get(reviewed.id).map(|d| d.location),
            test: None,
        }
    }

    /// Applies M3 to M5. `select` reads a declaration of the right kind. Returns what it read if
    /// the remaining rules apply.
    fn bind<T>(
        &mut self,
        reviewed: &Reviewed<'a>,
        context: Context<'a>,
        select: impl Fn(&'i Declaration<'a>) -> Option<T>,
    ) -> Option<T> {
        if blank(reviewed.id) {
            return None;
        }
        let Some(&declaration) = self.by_id.get(reviewed.id) else {
            self.report(Category::Unknown, Subject::Declaration, context);
            return None;
        };
        if matches!(declaration.meaning, Meaning::Unsupported { .. }) {
            return None;
        }
        let Some(declared) = select(declaration) else {
            self.report(Category::Mismatched, Subject::Binding, context);
            return None;
        };
        if let Entry::Vacant(entry) = self.bound.entry(reviewed.id) {
            entry.insert(context.test);
        } else {
            self.report(Category::Duplicate, Subject::Declaration, context);
            return None;
        }
        if stale(reviewed, declaration) {
            self.report(Category::Stale, Subject::Declaration, context);
        }
        Some(declared)
    }

    fn checked_property(
        &mut self,
        binding: &TestBinding<'a>,
        property: &Property<'a>,
        scope: Scope,
        context: Context<'a>,
    ) {
        for (subject, matches) in [
            (
                Subject::Property,
                same_property(property, &binding.property),
            ),
            (Subject::Terminal, scope.terminal == binding.scope.terminal),
            (Subject::Idling, scope.idling == binding.scope.idling),
        ] {
            if !matches {
                self.report(Category::Mismatched, subject, context);
            }
        }
    }

    fn requirement_ids(&mut self, recorded: &[&'a str], named: &[&'a str], context: Context<'a>) {
        let subject = Subject::Field("requirement_ids");
        if named.is_empty() {
            self.report(Category::Missing, subject, context);
            return;
        }
        self.repeated(named, |_| subject, context);
        if !recorded.is_empty() && !same_set(recorded, named) {
            self.report(Category::Mismatched, subject, context);
        }
    }

    fn supplied_assumptions(&mut self, binding: &TestBinding<'a>, context: Context<'a>) {
        let applicable = self
            .applicable
            .get(binding.declaration.id)
            .cloned()
            .unwrap_or_default();
        let required: HashSet<_> = applicable.iter().copied().collect();
        let mut seen = HashSet::new();
        for id in present(&binding.assumptions) {
            let category = if !seen.insert(id) {
                Category::Duplicate
            } else {
                match self.by_id.get(id).map(|declaration| &declaration.meaning) {
                    None => Category::Unknown,
                    Some(Meaning::Unsupported { .. }) => continue,
                    Some(_) if required.contains(id) => continue,
                    Some(_) => Category::Mismatched,
                }
            };
            self.report(category, Subject::Assumption(id), context);
        }
        for id in applicable {
            if !seen.contains(id) {
                self.report(Category::Missing, Subject::Assumption(id), context);
            }
        }
    }

    fn unbound_declarations(&mut self) {
        for declaration in self.declarations.clone() {
            if !blank(declaration.id)
                && !matches!(declaration.meaning, Meaning::Unsupported { .. })
                && !self.bound.contains_key(declaration.id)
            {
                let context = declaration_context(declaration);
                self.report(Category::Missing, Subject::Declaration, context);
            }
        }
    }

    fn predicates(&mut self, mappings: &[PredicateMapping<'a>]) {
        for (index, row) in mappings.iter().enumerate() {
            for (field, value) in [
                ("predicate", row.predicate),
                ("atom", row.atom),
                ("observation", row.observation),
            ] {
                self.nonblank(
                    field,
                    &[value],
                    ("mapping.predicates", index),
                    Context::default(),
                );
            }
        }
        let rows: Vec<Row<'a>> = mappings
            .iter()
            .map(|row| (Subject::Predicate(row.predicate), row.predicate, row.atom))
            .collect();
        let uses = self.uses(|subject| matches!(subject, Subject::Predicate(_)));
        self.rows(&rows, &uses, &row_problems(&rows));
    }

    fn actions(&mut self, mappings: &[ActionMapping<'a>]) {
        for (index, row) in mappings.iter().enumerate() {
            for (field, value) in [
                ("action", row.action),
                ("rust", row.rust),
                ("enabled", row.enabled),
                ("taken", row.taken),
            ] {
                self.nonblank(
                    field,
                    &[value],
                    ("mapping.actions", index),
                    Context::default(),
                );
            }
        }
        let rows: Vec<Row<'a>> = mappings
            .iter()
            .map(|row| (Subject::Action(row.action), row.action, row.rust))
            .collect();
        let uses = self.uses(|subject| matches!(subject, Subject::Action(_)));
        let problems = row_problems(&rows);
        self.rows(&rows, &uses, &problems);
        self.shared_actions(&rows, &uses, &problems);
    }

    /// Lists each declaration with each selected predicate or action that it uses.
    fn uses(&self, selected: impl Fn(Subject<'a>) -> bool) -> Vec<(Subject<'a>, Context<'a>)> {
        let mut uses = Vec::new();
        for declaration in &self.declarations {
            let mut context = declaration_context(declaration);
            context.test = self.bound.get(declaration.id).copied().flatten();
            let mut seen = HashSet::new();
            for subject in used_subjects(&declaration.meaning) {
                if selected(subject) && seen.insert(subject) {
                    uses.push((subject, context));
                }
            }
        }
        uses
    }

    /// Applies M11 and M12.
    fn rows(
        &mut self,
        rows: &[Row<'a>],
        uses: &[(Subject<'a>, Context<'a>)],
        problems: &HashMap<Subject<'a>, Option<Category>>,
    ) {
        for &(subject, context) in uses {
            let problem = problems.get(&subject).copied();
            if let Some(category) = problem.unwrap_or(Some(Category::Missing)) {
                self.report(category, subject, context);
            }
        }

        // An unsupported declaration may use any row.
        if self
            .declarations
            .iter()
            .any(|declaration| matches!(declaration.meaning, Meaning::Unsupported { .. }))
        {
            return;
        }
        let used: HashSet<_> = uses.iter().map(|(subject, _)| *subject).collect();
        for &(subject, name, _) in rows {
            if !blank(name) && !used.contains(&subject) {
                self.report(Category::Unknown, subject, Context::default());
            }
        }
    }

    /// Applies M13. The first row with a Rust expression determines its source action. An action
    /// already reported as ambiguous is not reported again.
    fn shared_actions(
        &mut self,
        rows: &[Row<'a>],
        uses: &[(Subject<'a>, Context<'a>)],
        problems: &HashMap<Subject<'a>, Option<Category>>,
    ) {
        let mut contexts = HashMap::<_, Vec<_>>::new();
        for &(subject, context) in uses {
            if problems.get(&subject) != Some(&Some(Category::Ambiguous)) {
                contexts.entry(subject).or_default().push(context);
            }
        }
        let mut owners = HashMap::new();
        for &(subject, name, expression) in rows {
            if blank(name) || blank(expression) || *owners.entry(expression).or_insert(name) == name
            {
                continue;
            }
            // Removing the contexts reports each action once.
            for context in contexts.remove(&subject).unwrap_or_default() {
                self.report(Category::Ambiguous, subject, context);
            }
        }
    }
}

fn blank(value: &str) -> bool {
    value.trim().is_empty()
}

fn named(value: &str) -> Option<&str> {
    (!blank(value)).then_some(value)
}

fn present<'s, 'a>(values: &'s [&'a str]) -> impl Iterator<Item = &'a str> + 's {
    values.iter().copied().filter(|value| !blank(value))
}

/// Compares two values. A blank value is reported as invalid and never disagrees.
fn agree(left: &str, right: &str) -> bool {
    blank(left) || blank(right) || left == right
}

/// Classifies the rows of each subject. `None` means that there is exactly one row.
fn row_problems<'a>(rows: &[Row<'a>]) -> HashMap<Subject<'a>, Option<Category>> {
    let mut expressions = HashMap::<_, Vec<_>>::new();
    for &(subject, _, expression) in rows {
        expressions.entry(subject).or_default().push(expression);
    }
    expressions
        .into_iter()
        .map(|(subject, expressions)| {
            let problem = match expressions.as_slice() {
                [_] => None,
                several if differ(several) => Some(Category::Ambiguous),
                _ => Some(Category::Duplicate),
            };
            (subject, problem)
        })
        .collect()
}

/// Returns whether two nonblank values are different.
fn differ(values: &[&str]) -> bool {
    let mut values = present(values);
    let first = values.next();
    values.any(|value| Some(value) != first)
}

fn declaration_context<'a>(declaration: &Declaration<'a>) -> Context<'a> {
    Context {
        declaration: named(declaration.id),
        location: Some(declaration.location),
        test: None,
    }
}

/// Returns what is wrong with an assumption's target, if anything.
fn target_problem(by_id: &HashMap<&str, &Declaration<'_>>, id: &str) -> Option<Category> {
    match by_id.get(id).map(|declaration| &declaration.meaning) {
        None => Some(Category::Unknown),
        Some(
            Meaning::Fact { .. }
            | Meaning::Assumption { .. }
            | Meaning::Property {
                property: Property::Reachable(_),
                ..
            },
        ) => Some(Category::Mismatched),
        Some(Meaning::Property { .. } | Meaning::Unsupported { .. }) => None,
    }
}

fn stale(reviewed: &Reviewed<'_>, current: &Declaration<'_>) -> bool {
    let (old, new) = (reviewed.location, current.location);
    if blank(old.file) || old.line == 0 || blank(reviewed.text) {
        return false;
    }
    !agree(old.file, new.file)
        || (new.line != 0 && old.line != new.line)
        || !agree(reviewed.text, current.text)
}

fn predicates<'a>(property: &Property<'a>) -> Vec<&'a str> {
    match property {
        Property::Always(predicate)
        | Property::Never(predicate)
        | Property::Eventually(predicate)
        | Property::InfinitelyOften(predicate)
        | Property::Reachable(predicate) => vec![predicate],
        Property::Response { trigger, response } => vec![trigger, response],
        Property::Formula { predicates, .. } => predicates.clone(),
    }
}

fn target(assumption: Assumption<'_>) -> &str {
    match assumption {
        Assumption::Justice(name) | Assumption::Weak(name) | Assumption::Strong(name) => name,
    }
}

fn used_subjects<'a>(meaning: &Meaning<'a>) -> Vec<Subject<'a>> {
    match meaning {
        Meaning::Property { property, .. } => present(&predicates(property))
            .map(Subject::Predicate)
            .collect(),
        Meaning::Assumption { assumption, .. } => named(target(*assumption))
            .map(|name| match assumption {
                Assumption::Justice(_) => Subject::Predicate(name),
                Assumption::Weak(_) | Assumption::Strong(_) => Subject::Action(name),
            })
            .into_iter()
            .collect(),
        Meaning::Fact { .. } | Meaning::Unsupported { .. } => vec![],
    }
}

fn same_assumption(left: Assumption<'_>, right: Assumption<'_>) -> bool {
    discriminant(&left) == discriminant(&right) && agree(target(left), target(right))
}

fn same_property(left: &Property<'_>, right: &Property<'_>) -> bool {
    let same_form = match (left, right) {
        (Property::Formula { text: left, .. }, Property::Formula { text: right, .. }) => {
            agree(left, right)
        }
        _ => discriminant(left) == discriminant(right),
    };
    let (left, right) = (predicates(left), predicates(right));
    same_form
        && left.len() == right.len()
        && left
            .iter()
            .zip(&right)
            .all(|(left, right)| agree(left, right))
}

/// Compares two lists as sets. Each blank entry matches one entry missing from its own list.
fn same_set(left: &[&str], right: &[&str]) -> bool {
    let blanks = |values: &[&str]| values.iter().filter(|value| blank(value)).count();
    let (left_blanks, right_blanks) = (blanks(left), blanks(right));
    let left: HashSet<_> = present(left).collect();
    let right: HashSet<_> = present(right).collect();
    left.len() + left_blanks == right.len() + right_blanks
        && left.difference(&right).count() <= right_blanks
}
