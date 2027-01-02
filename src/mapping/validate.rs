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
        Subject::Field(name) => write!(f, "field `{name}`"),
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

/// Escapes line breaks and other control characters in caller-supplied text.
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
    for declaration in &inventory.declarations {
        validator.declaration(declaration);
    }
    validator.inventory_contents(inventory);

    validator.nonblank("model", mapping.model, Context::default());
    validator.reviewed_sources(&inventory.sources, &mapping.sources);
    for binding in &mapping.tests {
        validator.test(binding);
    }
    for binding in &mapping.assumptions {
        validator.assumption(binding);
    }
    for binding in &mapping.facts {
        validator.fact(binding);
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

/// A predicate or action row: its subject, source name and Rust expression.
type Row<'a> = (Subject<'a>, &'a str, &'a str);

struct Validator<'i, 'a> {
    /// The first declaration with each ID, and every declaration with a blank ID.
    declarations: Vec<&'i Declaration<'a>>,
    by_id: HashMap<&'a str, &'i Declaration<'a>>,
    /// The revision of the first source with each file.
    revisions: HashMap<&'a str, &'a str>,
    /// For each target ID, the assumptions that apply to it in inventory order.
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

    fn nonblank(&mut self, field: &'static str, value: &str, context: Context<'a>) {
        if blank(value) {
            self.report(Category::Invalid, Subject::Field(field), context);
        }
    }

    fn reviewable(&mut self, id: &str, location: Location<'_>, text: &str, context: Context<'a>) {
        self.nonblank("id", id, context);
        self.nonblank("file", location.file, context);
        if location.line == 0 {
            self.report(Category::Invalid, Subject::Field("line"), context);
        }
        self.nonblank("text", text, context);
    }

    fn property_fields(&mut self, property: &Property<'a>, context: Context<'a>) {
        let field = if let Property::Formula { text, .. } = property {
            self.nonblank("formula", text, context);
            "predicates"
        } else {
            "predicate"
        };
        for predicate in predicates(property) {
            self.nonblank(field, predicate, context);
        }
    }

    fn assumption_fields(&mut self, assumption: Assumption<'a>, context: Context<'a>) {
        let field = match assumption {
            Assumption::Justice(_) => "predicate",
            Assumption::Weak(_) | Assumption::Strong(_) => "action",
        };
        self.nonblank(field, target(assumption), context);
    }

    // Inventory rules.

    fn inventory_sources(&mut self, sources: &[Source<'a>]) {
        let mut seen = HashSet::new();
        for source in sources {
            self.source_fields(source);
            if !blank(source.file) && !seen.insert(source.file) {
                self.report(
                    Category::Duplicate,
                    Subject::Source(source.file),
                    Context::default(),
                );
            }
        }
    }

    fn source_fields(&mut self, source: &Source<'a>) {
        self.nonblank("file", source.file, Context::default());
        self.nonblank("revision", source.revision, Context::default());
    }

    fn declaration(&mut self, declaration: &Declaration<'a>) {
        let context = declaration_context(declaration);
        self.reviewable(
            declaration.id,
            declaration.location,
            declaration.text,
            context,
        );
        self.meaning_fields(&declaration.meaning, context);

        let first = self.by_id.get(declaration.id);
        if first.is_some_and(|first| !ptr::eq(*first, declaration)) {
            self.report(Category::Duplicate, Subject::Declaration, context);
            return;
        }
        let file = declaration.location.file;
        if !blank(file) && !self.revisions.contains_key(file) {
            self.report(Category::Unknown, Subject::Source(file), context);
        }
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

    fn meaning_fields(&mut self, meaning: &Meaning<'a>, context: Context<'a>) {
        match meaning {
            Meaning::Property { property, .. } => self.property_fields(property, context),
            Meaning::Assumption {
                assumption,
                applies_to,
            } => {
                self.assumption_fields(*assumption, context);
                for id in applies_to {
                    self.nonblank("applies_to", id, context);
                }
            }
            Meaning::Fact { role } => self.nonblank("role", role, context),
            Meaning::Unsupported { reason } => self.nonblank("reason", reason, context),
        }
    }

    fn formula_predicates(&mut self, predicates: &[&'a str], context: Context<'a>) {
        if predicates.is_empty() {
            self.report(Category::Missing, Subject::Field("predicates"), context);
        }
        let mut seen = HashSet::new();
        for predicate in present(predicates) {
            if !seen.insert(predicate) {
                self.report(Category::Duplicate, Subject::Predicate(predicate), context);
            }
        }
    }

    fn applies_to(&mut self, ids: &[&'a str], context: Context<'a>) {
        if ids.is_empty() {
            self.report(Category::Missing, Subject::Field("applies_to"), context);
        }
        let mut seen = HashSet::new();
        for id in present(ids) {
            if !seen.insert(id) {
                self.report(Category::Duplicate, Subject::AppliesTo(id), context);
            } else if !matches!(
                self.by_id.get(id).map(|declaration| &declaration.meaning),
                Some(Meaning::Property { .. } | Meaning::Unsupported { .. })
            ) {
                self.report(Category::Unknown, Subject::AppliesTo(id), context);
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
        for source in reviewed {
            self.source_fields(source);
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

    fn test(&mut self, binding: &TestBinding<'a>) {
        let context = Context {
            test: named(binding.test),
            ..self.binding_context(&binding.declaration)
        };
        self.reviewed_fields(&binding.declaration, context);
        for id in &binding.requirement_ids {
            self.nonblank("requirement_ids", id, context);
        }
        self.nonblank("test", binding.test, context);
        self.property_fields(&binding.property, context);
        self.nonblank("formula", binding.formula, context);
        for id in &binding.assumptions {
            self.nonblank("assumptions", id, context);
        }

        let declared = self.bind(&binding.declaration, context, |meaning| match meaning {
            Meaning::Property { property, scope } => Some((property, *scope)),
            _ => None,
        });
        if let Some((property, scope)) = declared {
            self.checked_property(binding, property, scope, context);
            self.requirement_ids(&binding.requirement_ids, context);
            self.supplied_assumptions(binding, context);
        }
    }

    fn assumption(&mut self, binding: &AssumptionBinding<'a>) {
        let context = self.binding_context(&binding.declaration);
        self.reviewed_fields(&binding.declaration, context);
        self.assumption_fields(binding.assumption, context);

        let declared = self.bind(&binding.declaration, context, |meaning| match meaning {
            Meaning::Assumption { assumption, .. } => Some(*assumption),
            _ => None,
        });
        if declared.is_some_and(|declared| !same_assumption(declared, binding.assumption)) {
            let subject = Subject::Assumption(binding.declaration.id);
            self.report(Category::Mismatched, subject, context);
        }
    }

    fn fact(&mut self, binding: &FactBinding<'a>) {
        let context = self.binding_context(&binding.declaration);
        self.reviewed_fields(&binding.declaration, context);
        self.nonblank("correspondence", binding.correspondence, context);
        self.bind(&binding.declaration, context, |meaning| {
            matches!(meaning, Meaning::Fact { .. }).then_some(())
        });
    }

    fn binding_context(&self, reviewed: &Reviewed<'a>) -> Context<'a> {
        Context {
            declaration: named(reviewed.id),
            location: self.by_id.get(reviewed.id).map(|d| d.location),
            test: None,
        }
    }

    fn reviewed_fields(&mut self, reviewed: &Reviewed<'a>, context: Context<'a>) {
        self.reviewable(reviewed.id, reviewed.location, reviewed.text, context);
    }

    /// Applies M3 to M5. Returns the declared meaning if the remaining rules apply.
    fn bind<T>(
        &mut self,
        reviewed: &Reviewed<'a>,
        context: Context<'a>,
        meaning_of_kind: impl Fn(&'i Meaning<'a>) -> Option<T>,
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
        let Some(meaning) = meaning_of_kind(&declaration.meaning) else {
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
        Some(meaning)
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

    fn requirement_ids(&mut self, ids: &[&'a str], context: Context<'a>) {
        let subject = Subject::Field("requirement_ids");
        if ids.is_empty() {
            self.report(Category::Missing, subject, context);
        }
        let mut seen = HashSet::new();
        for id in present(ids) {
            if !seen.insert(id) {
                self.report(Category::Duplicate, subject, context);
            }
        }
    }

    fn supplied_assumptions(&mut self, binding: &TestBinding<'a>, context: Context<'a>) {
        let applicable = self
            .applicable
            .get(binding.declaration.id)
            .cloned()
            .unwrap_or_default();
        let mut seen = HashSet::new();
        for id in present(&binding.assumptions) {
            let category = if !seen.insert(id) {
                Category::Duplicate
            } else {
                match self.by_id.get(id).map(|declaration| &declaration.meaning) {
                    None => Category::Unknown,
                    Some(Meaning::Unsupported { .. }) => continue,
                    Some(_) if applicable.contains(&id) => continue,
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
        for row in mappings {
            for (field, value) in [
                ("predicate", row.predicate),
                ("atom", row.atom),
                ("observation", row.observation),
            ] {
                self.nonblank(field, value, Context::default());
            }
        }
        let rows: Vec<Row<'a>> = mappings
            .iter()
            .map(|row| (Subject::Predicate(row.predicate), row.predicate, row.atom))
            .collect();
        let uses = self.uses(|subject| matches!(subject, Subject::Predicate(_)));
        self.rows(&rows, &uses);
    }

    fn actions(&mut self, mappings: &[ActionMapping<'a>]) {
        for row in mappings {
            for (field, value) in [
                ("action", row.action),
                ("rust", row.rust),
                ("enabled", row.enabled),
                ("taken", row.taken),
            ] {
                self.nonblank(field, value, Context::default());
            }
        }
        let rows: Vec<Row<'a>> = mappings
            .iter()
            .map(|row| (Subject::Action(row.action), row.action, row.rust))
            .collect();
        let uses = self.uses(|subject| matches!(subject, Subject::Action(_)));
        self.rows(&rows, &uses);
        self.shared_actions(&rows, &uses);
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
    fn rows(&mut self, rows: &[Row<'a>], uses: &[(Subject<'a>, Context<'a>)]) {
        let mut expressions = HashMap::<_, Vec<_>>::new();
        for &(subject, _, expression) in rows {
            expressions.entry(subject).or_default().push(expression);
        }
        for &(subject, context) in uses {
            let category = match expressions.get(&subject).map(Vec::as_slice) {
                None => Category::Missing,
                Some([_]) => continue,
                Some(several) if differ(several) => Category::Ambiguous,
                Some(_) => Category::Duplicate,
            };
            self.report(category, subject, context);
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

    /// Applies M13. The first row with a Rust expression determines its source action.
    fn shared_actions(&mut self, rows: &[Row<'a>], uses: &[(Subject<'a>, Context<'a>)]) {
        let mut owners = HashMap::new();
        for &(subject, name, expression) in rows {
            if blank(name) || blank(expression) || *owners.entry(expression).or_insert(name) == name
            {
                continue;
            }
            for &(used, context) in uses {
                if used == subject {
                    self.report(Category::Ambiguous, subject, context);
                }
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
    let (left_names, right_names) = (predicates(left), predicates(right));
    match (left, right) {
        (Property::Formula { text: left, .. }, Property::Formula { text: right, .. }) => {
            agree(left, right) && same_names(&left_names, &right_names)
        }
        _ => {
            discriminant(left) == discriminant(right)
                && left_names
                    .iter()
                    .zip(&right_names)
                    .all(|(left, right)| agree(left, right))
        }
    }
}

/// Compares predicate lists as sets. A list with a blank entry is incomplete and not compared.
fn same_names(left: &[&str], right: &[&str]) -> bool {
    left.iter().chain(right).any(|name| blank(name))
        || left.iter().collect::<HashSet<_>>() == right.iter().collect::<HashSet<_>>()
}
