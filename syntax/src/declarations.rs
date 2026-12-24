//! Named declarations with typed literal values and original-byte evidence.
use crate::{
    Fragment, Language,
    comments::{body_fragments, is_comment},
    literals::{self, Value},
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use tree_sitter::Node;

/// The declaration form that introduced a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A Rust `const` or a JavaScript/TypeScript `const`.
    Constant,
    /// A Rust `static`.
    Static,
    /// A JavaScript/TypeScript `let` or `var`, or a Python assignment.
    Variable,
    /// A key in a configuration file, named by its dotted key path.
    Key,
}

impl Kind {
    /// Canonical name used on the wire.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Constant => "constant",
            Self::Static => "static",
            Self::Variable => "variable",
            Self::Key => "key",
        }
    }
}

/// An initializer occurrence in source order. A parent indexes an earlier part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiteralPart {
    /// Original expression or unsupported syntax.
    pub span: Range<usize>,
    /// Enclosing array or object, absent for the root.
    pub parent: Option<usize>,
    /// Static object property name.
    pub key: Option<String>,
    /// Original static key token, including string delimiters.
    pub key_span: Option<Range<usize>>,
    /// Computed property expression and its name when it is a simple path.
    pub computed_key: Option<(Range<usize>, Option<String>)>,
    /// Container or scalar syntax.
    pub kind: LiteralKind,
}

/// Literal containers retain duplicate keys and unsupported elements in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiteralKind {
    /// Array elements follow in source order.
    Array,
    /// Set elements in source order, including repeated entries.
    Set,
    /// Object properties follow in source order.
    Object,
    /// An array spread has unknown length.
    Spread,
    /// A scalar or an unsupported expression.
    Leaf(Value),
    /// Bare or dotted name with an optional earlier constant in this snapshot.
    Reference {
        /// Decoded name, independent of whether the binding is known.
        name: String,
        /// Index in the source file's declarations.
        binding: Option<usize>,
    },
}

/// One named declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// Declared name; configuration keys use their dotted key path.
    pub name: String,
    /// Declaration form.
    pub kind: Kind,
    /// Original byte range of the whole declaration statement.
    pub span: Range<usize>,
    /// Original byte range of the name, or the receiver for a write through an alias.
    pub name_span: Range<usize>,
    /// Original byte range of the value expression, when one exists.
    pub value_span: Option<Range<usize>>,
    /// Typed literal value, or why it cannot be evaluated.
    pub value: Value,
    /// Sequence or mapping initializer in preorder, including its root.
    pub parts: Vec<LiteralPart>,
    /// Assignment operator for a possible write with an unknown result.
    pub operator: Option<String>,
    /// Right operand syntax, separate from the resulting value.
    pub operand: Vec<LiteralPart>,
    /// Body text of the comments directly above the declaration, with no blank
    /// line between them, in source order.
    pub leading_comments: Vec<Fragment>,
}

/// Every declaration in one snapshot, with the reasons extraction is incomplete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declarations {
    /// Declarations in source order.
    pub declarations: Vec<Declaration>,
    /// Parse errors; recovered declarations survive them, but the extraction
    /// is incomplete.
    pub errors: Vec<String>,
}

/// Extract declarations from one immutable snapshot.
///
/// Rust `const` and `static` items are read at any depth. JavaScript and
/// TypeScript `const`, `let`, and `var` declarations and Python writes are
/// read at module scope. Common collection mutators count as possible writes.
/// Skip destructuring patterns. Keep recovered declarations after parse errors.
#[must_use]
pub fn extract_declarations(source: &str, language: Language) -> Declarations {
    if matches!(
        language,
        Language::TypeScript | Language::TypeScriptDefinition | Language::Tsx
    ) {
        return crate::typescript::declarations(source, language);
    }
    from_tree(source, language, language.parse(source.as_bytes()).as_ref())
}

pub(crate) fn from_tree(
    source: &str,
    language: Language,
    parsed: Result<&tree_sitter::Tree, &String>,
) -> Declarations {
    let tree = match parsed {
        Ok(tree) => tree,
        Err(error) => {
            return Declarations {
                declarations: Vec::new(),
                errors: vec![error.clone()],
            };
        }
    };
    let root = tree.root_node();
    let mut result = Declarations::default();
    let mut errors = Vec::new();
    let mut stack = Vec::new();
    if root.has_error() {
        stack.push(root);
    }
    while let Some(node) = stack.pop() {
        if node.is_error() || node.is_missing() {
            errors.push(crate::ExtractionError::tree_error(node));
        }
        let mut cursor = node.walk();
        stack.extend(
            node.children(&mut cursor)
                .collect::<Vec<_>>()
                .into_iter()
                .rev(),
        );
    }
    if root.has_error() && errors.is_empty() {
        result
            .errors
            .push("parser reported incomplete syntax".into());
    }
    let reader = Reader {
        source,
        language,
        comment_errors: std::cell::RefCell::default(),
    };
    match language {
        Language::Rust => reader.rust(root, &mut result.declarations),
        Language::JavaScript => {
            reader.javascript(root, &mut result.declarations);
            reader.javascript_writes(root, &mut result.declarations);
        }
        Language::TypeScript | Language::TypeScriptDefinition | Language::Tsx => {
            unreachable!("Oxc handles TypeScript")
        }
        Language::Python => reader.python(root, &mut result.declarations),
    }
    errors.extend(reader.comment_errors.into_inner());
    result.errors.extend(crate::error_messages(source, errors));
    result
        .declarations
        .sort_by_key(|declaration| declaration.span.start);
    result
}

fn named_children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = node.walk();
    let children: Vec<_> = node
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .collect();
    children.into_iter()
}

fn ungroup(mut node: Node<'_>) -> Option<Node<'_>> {
    while node.kind() == "parenthesized_expression" {
        node = named_children(node).next()?;
    }
    Some(node)
}

fn python_assignment_target(mut target: Node<'_>) -> Option<(Node<'_>, bool)> {
    let mut item = false;
    loop {
        match target.kind() {
            "identifier" => return Some((target, item)),
            "subscript" => {
                item = true;
                target = target.child_by_field_name("value")?;
                continue;
            }
            "tuple_pattern" | "parenthesized_expression" => {}
            _ => return None,
        }
        // A comma distinguishes unpacking from grouping, even with one name.
        let mut cursor = target.walk();
        if target
            .children(&mut cursor)
            .any(|child| child.kind() == ",")
        {
            return None;
        }
        target = named_children(target).next()?;
    }
}

pub(crate) fn collection_mutator(method: &str) -> bool {
    matches!(
        method,
        "copyWithin"
            | "fill"
            | "pop"
            | "push"
            | "reverse"
            | "shift"
            | "sort"
            | "splice"
            | "unshift"
            | "add"
            | "clear"
            | "delete"
            | "set"
    )
}

#[derive(Clone, Eq, PartialEq, Hash)]
struct Binding {
    name: String,
    scope: usize,
}

impl From<&str> for Binding {
    fn from(name: &str) -> Self {
        Self {
            name: name.into(),
            scope: 0,
        }
    }
}

enum Event {
    Bind(Binding, Option<Binding>),
    Write(Binding, Box<Declaration>),
    Branch,
    Alternative,
    Join(usize),
}

// A new assignment can give the same name a different object.
type Origins = BTreeSet<(String, usize)>;
type Changes = HashMap<Binding, Origins>;

#[derive(Default)]
struct Flow {
    current: Changes,
    branches: Vec<(Changes, Option<Changes>)>,
}

impl Flow {
    fn origins(&self, binding: &Binding) -> Option<&Origins> {
        self.current.get(binding).or_else(|| {
            self.branches
                .iter()
                .rev()
                .find_map(|(before, _)| before.get(binding))
        })
    }

    fn join(&mut self) {
        let Some((before, first)) = self.branches.pop() else {
            return;
        };
        let second = std::mem::replace(&mut self.current, before);
        let first = first.unwrap_or_default();
        let mut merged = Changes::new();
        for name in first.keys().chain(second.keys()) {
            let previous = self.origins(name);
            let mut origins = first.get(name).or(previous).cloned().unwrap_or_default();
            if let Some(other) = second.get(name).or(previous) {
                origins.extend(other.iter().cloned());
            }
            merged.insert(name.clone(), origins);
        }
        self.current.extend(merged);
    }
}

#[derive(Default)]
pub(crate) struct CollectionWrites {
    events: Vec<(usize, Event)>,
    scopes: Vec<(usize, HashSet<String>)>,
    next_scope: usize,
    increments: Vec<(Range<usize>, Range<usize>)>,
}

impl CollectionWrites {
    pub(crate) fn enter(&mut self) {
        self.scopes.push((self.events.len(), HashSet::new()));
    }

    pub(crate) fn shadow(&mut self, name: &str) {
        if let Some((_, names)) = self.scopes.last_mut() {
            names.insert(name.to_owned());
        }
    }

    pub(crate) fn leave(&mut self) {
        // Resolve both sides after seeing the entire block, including later declarations.
        if let Some((start, names)) = self.scopes.pop()
            && !names.is_empty()
        {
            self.next_scope += 1;
            let resolve = |binding: &mut Binding| {
                if binding.scope == 0 && names.contains(&binding.name) {
                    binding.scope = self.next_scope;
                }
            };
            for (_, event) in &mut self.events[start..] {
                match event {
                    Event::Bind(target, source) => {
                        resolve(target);
                        if let Some(source) = source {
                            resolve(source);
                        }
                    }
                    Event::Write(target, _) => resolve(target),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn branch(&mut self, body: Range<usize>, alternative: Option<Range<usize>>) {
        self.events.push((body.start, Event::Branch));
        if let Some(other) = alternative {
            self.events.push((other.start, Event::Alternative));
            self.events.push((other.end, Event::Join(body.start)));
        } else {
            self.events.push((body.end, Event::Join(body.start)));
        }
    }

    pub(crate) fn cases(
        &mut self,
        cases: impl Iterator<Item = (Range<usize>, bool)>,
        end: usize,
        exhaustive: bool,
    ) {
        let mut cases = cases.peekable();
        while let Some((arm, exits)) = cases.next() {
            if exhaustive && cases.peek().is_none() {
                break;
            }
            // Fallthrough adds a path to the next case. A break keeps the arms separate.
            let alternative = if exits {
                cases.peek().map(|(next, _)| next.start..end)
            } else {
                None
            };
            self.branch(arm, alternative);
        }
    }

    pub(crate) fn for_loop(&mut self, body: Range<usize>, increment: Option<Range<usize>>) {
        if let Some(update) = increment {
            self.increments.push((update, body.clone()));
        }
        self.branch(body, None);
    }

    fn order_increments(&mut self) {
        // Locate every range before moving nested loops. Only the increment runs after the body.
        let mut moves = Vec::new();
        for (update, body) in &self.increments {
            let start = self.events.partition_point(|(pos, _)| *pos < update.start);
            let middle = self.events.partition_point(|(pos, _)| *pos <= update.end);
            if start == middle {
                continue;
            }
            let end = self.events.partition_point(|(pos, event)| {
                *pos < body.end
                    || (*pos == body.end
                        && match event {
                            Event::Bind(..) => true,
                            Event::Join(start) => *start > body.start,
                            _ => false,
                        })
            });
            if middle <= end {
                moves.push((start, middle, end));
            }
        }
        moves.sort_unstable();
        for (start, middle, end) in moves.into_iter().rev() {
            self.events[start..end].rotate_left(middle - start);
        }
    }

    pub(crate) fn bind(&mut self, end: usize, name: &str, source: Option<&str>) {
        self.events
            .push((end, Event::Bind(name.into(), source.map(Binding::from))));
    }

    fn write(&mut self, declaration: Declaration) {
        self.events.push((
            declaration.span.start,
            Event::Write(declaration.name.as_str().into(), Box::new(declaration)),
        ));
    }

    pub(crate) fn finish(mut self) -> Vec<Declaration> {
        // Apply bindings after their right operands and before closing the branch.
        self.events.sort_by_key(|(position, event)| {
            (
                *position,
                match event {
                    Event::Bind(..) => 0,
                    Event::Join(_) => 1,
                    Event::Alternative => 2,
                    Event::Branch => 3,
                    Event::Write(..) => 4,
                },
                std::cmp::Reverse(if let Event::Join(start) = event {
                    *start
                } else {
                    0
                }),
            )
        });
        self.order_increments();
        let mut flow = Flow::default();
        let mut writes = Vec::new();
        for (position, event) in self.events {
            match event {
                Event::Branch => flow
                    .branches
                    .push((std::mem::take(&mut flow.current), None)),
                Event::Alternative => {
                    if let Some((_, first)) = flow.branches.last_mut() {
                        *first = Some(std::mem::take(&mut flow.current));
                    }
                }
                Event::Join(_) => flow.join(),
                Event::Bind(target, source) => {
                    let origins = match source {
                        Some(source) => flow.origins(&source).cloned().unwrap_or_default(),
                        None if target.scope == 0 => {
                            BTreeSet::from([(target.name.clone(), position)])
                        }
                        None => Origins::new(),
                    };
                    flow.current.insert(target, origins);
                }
                Event::Write(receiver, write) => {
                    let mut emitted = HashSet::new();
                    if let Some(origins) = flow.origins(&receiver) {
                        for origin in origins {
                            let name = origin.0.as_str();
                            if (receiver.scope != 0 || name != receiver.name)
                                && flow
                                    .origins(&name.into())
                                    .is_some_and(|live| live.contains(origin))
                                && emitted.insert(name)
                            {
                                writes.push(Declaration {
                                    name: name.into(),
                                    ..(*write).clone()
                                });
                            }
                        }
                    }
                    if receiver.scope == 0 {
                        writes.push(*write);
                    }
                }
            }
        }
        writes.sort_by_key(|write| write.span.start);
        writes
    }

    pub(crate) fn record(
        &mut self,
        name: &str,
        name_span: Range<usize>,
        span: Range<usize>,
        call: bool,
        leading_comments: Vec<Fragment>,
    ) {
        self.write(Declaration {
            name: name.to_owned(),
            name_span,
            span,
            kind: Kind::Variable,
            value: Value::not_evaluable(if call {
                "possible mutating call"
            } else {
                "property update"
            }),
            value_span: None,
            operator: None,
            operand: Vec::new(),
            parts: Vec::new(),
            leading_comments,
        });
    }
}

struct Reader<'a> {
    source: &'a str,
    language: Language,
    /// Failures reading leading comment text; they make the result incomplete.
    comment_errors: std::cell::RefCell<Vec<crate::ExtractionError>>,
}

impl Reader<'_> {
    fn text(&self, node: Node<'_>) -> &str {
        &self.source[node.byte_range()]
    }

    fn rust(&self, root: Node<'_>, declarations: &mut Vec<Declaration>) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            let kind = match node.kind() {
                "const_item" => Some(Kind::Constant),
                "static_item" => Some(Kind::Static),
                _ => None,
            };
            if let (Some(kind), Some(name)) = (kind, node.child_by_field_name("name"))
                && self.text(name) != "_"
            {
                declarations.push(self.declaration(
                    node,
                    name,
                    node.child_by_field_name("value"),
                    kind,
                ));
            }
            let mut cursor = node.walk();
            stack.extend(node.named_children(&mut cursor));
        }
    }

    fn javascript(&self, root: Node<'_>, declarations: &mut Vec<Declaration>) {
        let mut cursor = root.walk();
        for statement in root.named_children(&mut cursor) {
            let declaration = if statement.kind() == "export_statement" {
                statement.child_by_field_name("declaration")
            } else {
                Some(statement)
            };
            let Some(declaration) = declaration else {
                continue;
            };
            let kind = match declaration.kind() {
                "lexical_declaration" => match declaration
                    .child_by_field_name("kind")
                    .map(|kind| self.text(kind))
                {
                    Some("const") => Kind::Constant,
                    _ => Kind::Variable,
                },
                "variable_declaration" => Kind::Variable,
                _ => continue,
            };
            let mut declarators = declaration.walk();
            for declarator in declaration.named_children(&mut declarators) {
                if declarator.kind() != "variable_declarator" {
                    continue;
                }
                let Some(name) = declarator
                    .child_by_field_name("name")
                    .filter(|name| name.kind() == "identifier")
                else {
                    continue;
                };
                declarations.push(self.declaration(
                    statement,
                    name,
                    declarator.child_by_field_name("value"),
                    kind,
                ));
            }
        }
    }

    fn track_flow(&self, node: Node<'_>, writes: &mut CollectionWrites) {
        let field = |name| node.child_by_field_name(name);
        let (target, value) = match node.kind() {
            "variable_declarator" => (field("name"), field("value")),
            "assignment_expression" | "assignment" => (field("left"), field("right")),
            "if_statement" if self.language == Language::Python => {
                // Python stores elif clauses as siblings. Each starts a nested alternative.
                let mut arms = std::iter::once(node)
                    .chain(
                        named_children(node)
                            .filter(|arm| matches!(arm.kind(), "elif_clause" | "else_clause")),
                    )
                    .peekable();
                while let Some(current) = arms.next() {
                    if let Some(body) = current.child_by_field_name("consequence") {
                        let alternative =
                            arms.peek().map(|other| other.start_byte()..node.end_byte());
                        writes.branch(body.byte_range(), alternative);
                    }
                }
                return;
            }
            "if_statement" | "ternary_expression" => {
                if let Some(body) = field("consequence") {
                    let alternative =
                        field("alternative").map(|other| other.start_byte()..node.end_byte());
                    writes.branch(body.byte_range(), alternative);
                }
                return;
            }
            "switch_body" | "match_statement" => {
                let container = field("body").unwrap_or(node);
                let exhaustive = named_children(container).any(|arm| {
                    arm.kind() == "switch_default"
                        || (arm.kind() == "case_clause"
                            && arm.child_by_field_name("guard").is_none()
                            && arm
                                .named_child(0)
                                .is_some_and(|pattern| self.text(pattern) == "_"))
                });
                let cases = named_children(container)
                    .filter(|arm| {
                        matches!(arm.kind(), "switch_case" | "switch_default" | "case_clause")
                    })
                    .map(|arm| {
                        (
                            arm.byte_range(),
                            arm.kind() == "case_clause"
                                || named_children(arm)
                                    .any(|child| child.kind() == "break_statement"),
                        )
                    });
                writes.cases(cases, node.end_byte(), exhaustive);
                return;
            }
            "for_statement" => {
                if let Some(body) = field("body") {
                    writes.for_loop(
                        body.byte_range(),
                        field("increment").map(|n| n.byte_range()),
                    );
                }
                return;
            }
            "for_in_statement" | "while_statement" => {
                if let Some(body) = field("body") {
                    writes.branch(body.byte_range(), None);
                }
                return;
            }
            "binary_expression"
                if field("operator")
                    .is_some_and(|op| matches!(self.text(op), "&&" | "||" | "??")) =>
            {
                if let Some(right) = field("right") {
                    writes.branch(right.byte_range(), None);
                }
                return;
            }
            _ => return,
        };
        let target = if self.language == Language::Python {
            target
                .and_then(python_assignment_target)
                .and_then(|(name, item)| (!item).then_some(name))
        } else {
            target
                .and_then(ungroup)
                .filter(|n| n.kind() == "identifier")
        };
        if let (Some(target), Some(value)) = (target, value) {
            let source = ungroup(value)
                .filter(|n| n.kind() == "identifier")
                .map(|n| self.text(n));
            writes.bind(node.end_byte(), self.text(target), source);
        }
    }

    fn javascript_writes(&self, root: Node<'_>, declarations: &mut Vec<Declaration>) {
        let mut writes = CollectionWrites::default();
        let mut pending = vec![Some(root)];
        while let Some(next) = pending.pop() {
            let Some(node) = next else {
                writes.leave();
                continue;
            };
            match node.kind() {
                "function_declaration" | "generator_function_declaration" | "class_declaration" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        writes.shadow(self.text(name));
                    }
                    continue;
                }
                "function_expression"
                | "generator_function"
                | "arrow_function"
                | "method_definition"
                | "class" => continue,
                "statement_block" | "switch_body" | "for_statement" | "for_in_statement"
                | "catch_clause" => {
                    writes.enter();
                    pending.push(None);
                    let binding = if node.kind() == "catch_clause" {
                        node.child_by_field_name("parameter")
                    } else if node
                        .child_by_field_name("kind")
                        .is_some_and(|kind| self.text(kind) != "var")
                    {
                        node.child_by_field_name("left")
                    } else {
                        None
                    };
                    if let Some(binding) = binding {
                        self.javascript_shadow(binding, &mut writes);
                    }
                }
                "lexical_declaration" => {
                    for binding in
                        named_children(node).filter_map(|decl| decl.child_by_field_name("name"))
                    {
                        self.javascript_shadow(binding, &mut writes);
                    }
                }
                _ => {}
            }
            self.track_flow(node, &mut writes);
            if let Some((name, call)) = self.javascript_write(node) {
                let statement = node
                    .parent()
                    .filter(|parent| parent.kind() == "expression_statement")
                    .unwrap_or(node);
                writes.record(
                    self.text(name),
                    name.byte_range(),
                    node.byte_range(),
                    call,
                    self.leading_comments(statement),
                );
            }
            pending.extend(named_children(node).map(Some));
        }
        declarations.extend(writes.finish());
    }

    fn javascript_shadow(&self, binding: Node<'_>, writes: &mut CollectionWrites) {
        let mut pending = vec![binding];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "identifier" | "shorthand_property_identifier_pattern" => {
                    writes.shadow(self.text(node));
                }
                "pair_pattern" => pending.extend(node.child_by_field_name("value")),
                "assignment_pattern" | "object_assignment_pattern" => {
                    pending.extend(node.child_by_field_name("left"));
                }
                _ => pending.extend(named_children(node)),
            }
        }
    }

    fn javascript_write<'a>(&self, node: Node<'a>) -> Option<(Node<'a>, bool)> {
        let call = node.kind() == "call_expression";
        let target = match node.kind() {
            "call_expression" => node.child_by_field_name("function")?,
            "assignment_expression" | "augmented_assignment_expression" | "for_in_statement" => {
                node.child_by_field_name("left")?
            }
            "update_expression" => node.child_by_field_name("argument")?,
            "unary_expression" if self.text(node.child_by_field_name("operator")?) == "delete" => {
                node.child_by_field_name("argument")?
            }
            _ => return None,
        };
        let target = ungroup(target)?;
        if call {
            let method = if let Some(property) = target.child_by_field_name("property") {
                self.text(property).to_owned()
            } else {
                let index = ungroup(target.child_by_field_name("index")?)?;
                if index.kind() != "string" {
                    return None;
                }
                let Value::String(method) = literals::javascript_string(self.text(index)) else {
                    return None;
                };
                method
            };
            if !collection_mutator(&method) {
                return None;
            }
        }
        let mut object = ungroup(target.child_by_field_name("object")?)?;
        while matches!(object.kind(), "member_expression" | "subscript_expression") {
            object = ungroup(object.child_by_field_name("object")?)?;
        }
        (object.kind() == "identifier").then_some((object, call))
    }

    fn python(&self, root: Node<'_>, declarations: &mut Vec<Declaration>) {
        let mut writes = CollectionWrites::default();
        let mut pending: Vec<_> = named_children(root).collect();
        while let Some(statement) = pending.pop() {
            self.track_flow(statement, &mut writes);
            match statement.kind() {
                "expression_statement" => {}
                "if_statement" | "elif_clause" | "else_clause" | "for_statement"
                | "while_statement" | "try_statement" | "except_clause" | "finally_clause"
                | "with_statement" | "match_statement" | "case_clause" | "block" => {
                    pending.extend(named_children(statement));
                    continue;
                }
                _ => continue,
            }
            let Some(assignment) = statement.named_child(0) else {
                continue;
            };
            self.track_flow(assignment, &mut writes);
            if let Some(call) = ungroup(assignment)
                && call.kind() == "call"
                && !statement
                    .children(&mut statement.walk())
                    .any(|child| child.kind() == ",")
                && let Some(method) = call.child_by_field_name("function").and_then(ungroup)
                && method.kind() == "attribute"
                && let Some(attr) = method.child_by_field_name("attribute")
                && matches!(
                    self.text(attr),
                    "append"
                        | "extend"
                        | "insert"
                        | "remove"
                        | "pop"
                        | "clear"
                        | "reverse"
                        | "sort"
                        | "update"
                        | "setdefault"
                        | "popitem"
                        | "add"
                        | "discard"
                        | "difference_update"
                        | "intersection_update"
                        | "symmetric_difference_update"
                )
                && let Some((name, _)) = method
                    .child_by_field_name("object")
                    .and_then(python_assignment_target)
            {
                writes.write(Declaration {
                    value: Value::not_evaluable("possible mutating call"),
                    ..self.declaration(statement, name, None, Kind::Variable)
                });
                continue;
            }
            if !matches!(assignment.kind(), "assignment" | "augmented_assignment") {
                continue;
            }
            let Some((name, item)) = assignment
                .child_by_field_name("left")
                .and_then(python_assignment_target)
            else {
                continue;
            };
            let right = assignment.child_by_field_name("right");
            let reason = if item {
                Some("subscript assignment")
            } else if statement.parent() != Some(root) {
                Some("conditional assignment")
            } else if assignment.kind() == "augmented_assignment" {
                Some("augmented assignment")
            } else {
                None
            };
            let declaration = if let Some(reason) = reason {
                Declaration {
                    operator: Some(
                        assignment
                            .child_by_field_name("operator")
                            .map_or("=", |op| self.text(op))
                            .to_owned(),
                    ),
                    operand: self.python_parts(right, true),
                    value: Value::not_evaluable(reason),
                    value_span: right.map(|node| node.byte_range()),
                    ..self.declaration(statement, name, None, Kind::Variable)
                }
            } else {
                self.declaration(statement, name, right, Kind::Variable)
            };
            if item || assignment.kind() == "augmented_assignment" {
                writes.write(declaration);
            } else {
                declarations.push(declaration);
            }
        }
        declarations.extend(writes.finish());
    }

    fn declaration(
        &self,
        statement: Node<'_>,
        name: Node<'_>,
        value: Option<Node<'_>>,
        kind: Kind,
    ) -> Declaration {
        Declaration {
            operator: None,
            operand: Vec::new(),
            parts: self.python_parts(value, false),
            name: self.text(name).to_owned(),
            kind,
            span: statement.byte_range(),
            name_span: name.byte_range(),
            value_span: value.map(|value| value.byte_range()),
            value: value.map_or_else(
                || Value::not_evaluable("no value"),
                |value| self.evaluate(value),
            ),
            leading_comments: self.leading_comments(statement),
        }
    }

    fn python_parts(&self, value: Option<Node<'_>>, operand: bool) -> Vec<LiteralPart> {
        let mut parts = Vec::new();
        if self.language == Language::Python
            && let Some(value) = value
        {
            self.collect_python(value, None, None, 32, &mut parts);
            if !operand && matches!(parts.first().map(|p| &p.kind), Some(LiteralKind::Leaf(_))) {
                parts.clear();
            }
        }
        parts
    }

    fn python_reference(&self, mut node: Node<'_>) -> Option<String> {
        let mut segments = Vec::new();
        loop {
            match node.kind() {
                "identifier" => {
                    segments.push(self.text(node));
                    segments.reverse();
                    return Some(segments.join("."));
                }
                "attribute" => {
                    segments.push(self.text(node.child_by_field_name("attribute")?));
                    node = node.child_by_field_name("object")?;
                }
                "parenthesized_expression" => node = named_children(node).next()?,
                _ => return None,
            }
        }
    }

    fn collect_python(
        &self,
        mut node: Node<'_>,
        parent: Option<usize>,
        key: Option<String>,
        depth: usize,
        parts: &mut Vec<LiteralPart>,
    ) {
        let span = node.byte_range();
        while node.kind() == "parenthesized_expression" {
            let Some(inner) = named_children(node).next() else {
                break;
            };
            node = inner;
        }
        let kind = match node.kind() {
            "list" | "tuple" | "expression_list" | "dictionary" | "set" if depth == 0 => {
                LiteralKind::Leaf(Value::not_evaluable("literal nesting limit"))
            }
            "list" | "tuple" | "expression_list" => LiteralKind::Array,
            "dictionary" => LiteralKind::Object,
            "set" => LiteralKind::Set,
            "list_splat" | "parenthesized_list_splat" | "dictionary_splat" => LiteralKind::Spread,
            "identifier" | "attribute" => self.python_reference(node).map_or_else(
                || LiteralKind::Leaf(self.evaluate(node)),
                |name| LiteralKind::Reference {
                    name,
                    binding: None,
                },
            ),
            _ => LiteralKind::Leaf(self.evaluate(node)),
        };
        let index = Some(parts.len());
        let container = matches!(
            kind,
            LiteralKind::Array | LiteralKind::Object | LiteralKind::Set
        );
        parts.push(LiteralPart {
            span,
            parent,
            key_span: None,
            computed_key: None,
            key,
            kind,
        });
        if !container {
            return;
        }
        for child in named_children(node) {
            if node.kind() != "dictionary" {
                self.collect_python(child, index, None, depth - 1, parts);
            } else if let Some(key) = child.child_by_field_name("key")
                && let Some(value) = child.child_by_field_name("value")
            {
                if let Value::String(name) = self.evaluate(key) {
                    let start = parts.len();
                    self.collect_python(value, index, Some(name), depth - 1, parts);
                    parts[start].key_span = Some(key.byte_range());
                } else {
                    let start = parts.len();
                    self.collect_python(value, index, None, depth - 1, parts);
                    parts[start].computed_key =
                        Some((key.byte_range(), self.python_reference(key)));
                }
            } else if child.kind() == "dictionary_splat" {
                self.collect_python(child, index, None, depth - 1, parts);
            } else {
                parts.push(LiteralPart {
                    span: child.byte_range(),
                    parent: index,
                    key_span: None,
                    computed_key: None,
                    key: None,
                    kind: LiteralKind::Leaf(Value::not_evaluable("dynamic dictionary key")),
                });
            }
        }
    }

    fn joined_string(&self, node: Node<'_>) -> Value {
        let mut joined = String::new();
        for child in named_children(node) {
            if child.kind() != "string" {
                return Value::not_evaluable("unsupported string component");
            }
            match self.python_string(child) {
                Value::String(text) => joined.push_str(&text),
                unknown => return unknown,
            }
        }
        Value::String(joined)
    }

    fn evaluate(&self, node: Node<'_>) -> Value {
        let text = self.text(node);
        let inner = || {
            named_children(node).next().map_or_else(
                || Value::not_evaluable("expression"),
                |inner| self.evaluate(inner),
            )
        };
        let signed = || {
            let operand = node
                .child_by_field_name("argument")
                .or_else(|| node.named_child(0));
            match (text.trim_start().as_bytes().first(), operand) {
                (Some(b'-'), Some(operand)) => self.evaluate(operand).negate(),
                (Some(b'+'), Some(operand)) if self.language != Language::Rust => {
                    match self.evaluate(operand) {
                        number @ Value::Number(_) => number,
                        Value::NotEvaluable(reason) => Value::NotEvaluable(reason),
                        _ => Value::not_evaluable("expression"),
                    }
                }
                _ => Value::not_evaluable("expression"),
            }
        };
        let reference = || Value::not_evaluable(format!("reference to `{text}`"));
        match (self.language, node.kind()) {
            (Language::Rust, "integer_literal" | "float_literal") => literals::rust_number(text),
            (Language::Rust, "boolean_literal") => Value::Boolean(text == "true"),
            (Language::Rust, "string_literal" | "raw_string_literal") => {
                literals::rust_string(text)
            }
            (Language::Rust, "char_literal") => Value::not_evaluable("character literal"),
            (Language::Rust, "negative_literal") => match node.named_child(0) {
                Some(literal) => self.evaluate(literal).negate(),
                None => Value::not_evaluable("expression"),
            },
            (Language::Rust, "identifier" | "scoped_identifier" | "field_expression")
            | (Language::JavaScript, "identifier" | "member_expression")
            | (Language::Python, "identifier" | "attribute") => reference(),
            (_, "unary_expression" | "unary_operator") => signed(),
            (_, "parenthesized_expression") => inner(),
            (Language::JavaScript, kind) => match kind {
                "number" => literals::javascript_number(text),
                "string" => literals::javascript_string(text),
                "template_string" => {
                    let mut cursor = node.walk();
                    if node
                        .named_children(&mut cursor)
                        .any(|child| child.kind() == "template_substitution")
                    {
                        Value::not_evaluable("template literal with substitutions")
                    } else {
                        literals::javascript_template(text)
                    }
                }
                "true" => Value::Boolean(true),
                "false" => Value::Boolean(false),
                "null" => Value::Null,
                "undefined" => Value::not_evaluable("undefined"),
                // Type assertions do not change the runtime value.
                "as_expression" | "satisfies_expression" | "non_null_expression" => inner(),
                _ => Value::not_evaluable("expression"),
            },
            (Language::Python, kind) => match kind {
                "integer" | "float" => literals::python_number(text),
                "string" => self.python_string(node),
                "concatenated_string" => self.joined_string(node),
                "true" => Value::Boolean(true),
                "false" => Value::Boolean(false),
                "none" => Value::Null,
                "assignment" => Value::not_evaluable("chained assignment"),
                _ => Value::not_evaluable("expression"),
            },
            _ => Value::not_evaluable("expression"),
        }
    }

    fn python_string(&self, node: Node<'_>) -> Value {
        let mut cursor = node.walk();
        let children: Vec<_> = node.children(&mut cursor).collect();
        if children.iter().any(|child| child.kind() == "interpolation") {
            return Value::not_evaluable("formatted string");
        }
        let (Some(start), Some(end)) = (
            children.iter().find(|child| child.kind() == "string_start"),
            children.iter().find(|child| child.kind() == "string_end"),
        ) else {
            return Value::not_evaluable("expression");
        };
        let opening = self.text(*start);
        let prefix = opening.trim_end_matches(['"', '\'']);
        literals::python_string(prefix, &self.source[start.end_byte()..end.start_byte()])
    }

    /// Comments directly above `statement`, skipping Rust attributes between
    /// them, with no blank line and no code on the comment's own line.
    fn leading_comments(&self, statement: Node<'_>) -> Vec<Fragment> {
        let data = self.source.as_bytes();
        let mut boundary_row = statement.start_position().row;
        let mut comments = Vec::new();
        let mut current = statement.prev_sibling();
        while let Some(node) = current {
            let end = node.end_position();
            let end_row = if end.column == 0 && node.end_byte() > node.start_byte() {
                end.row.saturating_sub(1)
            } else {
                end.row
            };
            if boundary_row.saturating_sub(end_row) > 1 {
                break;
            }
            if node.kind() == "attribute_item" && self.language == Language::Rust {
                boundary_row = node.start_position().row;
            } else if is_comment(node)
                && data[line_start(data, node.start_byte())..node.start_byte()]
                    .iter()
                    .all(|byte| matches!(byte, b' ' | b'\t'))
            {
                comments.push(node);
                boundary_row = node.start_position().row;
            } else {
                break;
            }
            current = node.prev_sibling();
        }
        let mut errors = Vec::new();
        let fragments = comments
            .into_iter()
            .rev()
            .flat_map(|node| body_fragments(self.source, node.byte_range(), &mut errors))
            .collect();
        self.comment_errors.borrow_mut().extend(errors);
        fragments
    }
}

fn line_start(data: &[u8], offset: usize) -> usize {
    data[..offset]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1)
}

#[cfg(test)]
mod tests {
    use super::{Declaration, Kind, Value, extract_declarations};
    use crate::Language;

    fn only(source: &str, language: Language) -> Declaration {
        let result = extract_declarations(source, language);
        assert_eq!(result.errors, Vec::<String>::new(), "{source}");
        let [declaration] = result.declarations.as_slice() else {
            panic!("expected one declaration: {result:?}");
        };
        declaration.clone()
    }

    fn comment_text(declaration: &Declaration) -> Vec<&str> {
        declaration
            .leading_comments
            .iter()
            .map(|fragment| fragment.text.as_str())
            .collect()
    }

    #[test]
    fn rust_constants_with_leading_comments_and_attributes() {
        let source = "// omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES\n#[allow(dead_code)]\npub const MAX_UPLOAD_BYTES: u64 = 10_000_000;\n";
        let declaration = only(source, Language::Rust);
        assert_eq!(declaration.name, "MAX_UPLOAD_BYTES");
        assert_eq!(declaration.kind, Kind::Constant);
        assert_eq!(declaration.value, Value::Number("10000000".into()));
        assert_eq!(&source[declaration.name_span.clone()], "MAX_UPLOAD_BYTES");
        assert_eq!(
            &source[declaration.value_span.clone().unwrap_or_default()],
            "10_000_000"
        );
        assert_eq!(
            comment_text(&declaration),
            ["omnicaliber-sync: /web/src/limits.ts#MAX_UPLOAD_BYTES"]
        );
        for fragment in &declaration.leading_comments {
            assert_eq!(&source[fragment.span.clone()], fragment.text);
        }
    }

    #[test]
    fn rust_values_and_nested_items() {
        let source = "static NAME: &str = \"a\\tb\";\nconst NEG: i32 = -5;\nconst PRODUCT: u64 = 10 * 1024;\nconst OTHER: u64 = NAME;\nimpl S { const INNER: bool = true; }\nconst _: () = ();\n";
        let result = extract_declarations(source, Language::Rust);
        let values: Vec<_> = result
            .declarations
            .iter()
            .map(|declaration| (declaration.name.as_str(), declaration.value.clone()))
            .collect();
        assert_eq!(
            values,
            [
                ("NAME", Value::String("a\tb".into())),
                ("NEG", Value::Number("-5".into())),
                ("PRODUCT", Value::NotEvaluable("expression".into())),
                ("OTHER", Value::NotEvaluable("reference to `NAME`".into())),
                ("INNER", Value::Boolean(true)),
            ]
        );
        assert_eq!(result.declarations[0].kind, Kind::Static);
    }

    #[test]
    fn blank_lines_and_trailing_comments_do_not_lead() {
        let source = "// detached\n\nconst A: u8 = 1;\nfn f() {} // trailing\nconst B: u8 = 2;\n";
        let result = extract_declarations(source, Language::Rust);
        assert!(
            result
                .declarations
                .iter()
                .all(|declaration| declaration.leading_comments.is_empty()),
            "{result:?}"
        );
    }

    #[test]
    fn alias_writes_follow_case_entry_and_loop_execution_order() {
        for language in [Language::JavaScript, Language::TypeScript, Language::Tsx] {
            let source = "let MENU = [], a = MENU, b = [], c = MENU;
                switch (x) { case 1: a = []; break; case 2: a.push(1); }
                switch (x) { case 1: b = MENU; case 2: b.push(2); }
                switch (x) { case 1: c = []; break; }
                c.push(3);
                for (; ready; c = []) { c.push(4); break; }
                c.push(5);
                for (; ready; b.push(6)) { b = []; }
                switch (x) { case 1: a = []; break; default: a = []; }
                a.push(7);";
            assert_alias_writes(
                source,
                language,
                &[
                    "a.push(1)",
                    "b.push(2)",
                    "c.push(3)",
                    "c.push(4)",
                    "c.push(5)",
                ],
            );
        }
        let source = "MENU = []
(a) = MENU
match x:
    case 1:
        a = []
    case 2:
        a.append(1)
match x:
    case 1:
        a = []
    case _:
        a = []
a.append(3)
a = MENU
(a) = []
a.append(2)";
        assert_alias_writes(source, Language::Python, &["a.append(1)"]);
    }

    #[test]
    fn aliases_follow_the_object_until_either_name_changes() {
        for language in [Language::JavaScript, Language::TypeScript, Language::Tsx] {
            let source = r#"
                let MENU = ["home"];
                let a = (MENU);
                const b = a;
                a.includes("home");
                const copy = [...MENU]; copy.push(0);
                { const a = []; a.push(0); }
                { const MENU = []; a = MENU; a.push(0); }
                a = MENU;
                if (flag) { a = []; a.push(0); } else { a.extra = true; }
                a.push(1);
                a = []; a.push(0);
                b.push(2);
                MENU = []; b.push(0);
            "#;
            assert_alias_writes(
                source,
                language,
                &["a.extra = true", "a.push(1)", "b.push(2)"],
            );
        }
        let source = r#"MENU = ["home"]
a = (MENU)
b = a
copy = MENU.copy()
copy.append(0)
a[0]
def local(a):
    a.append(0)
if flag:
    a = []
    a.append(0)
elif other:
    a = []
else:
    a["extra"] = True
a.append(1)
a = []
a.append(0)
b.append(2)
b += [3]
MENU = []
b.append(0)
"#;
        assert_alias_writes(
            source,
            Language::Python,
            &[
                r#"a["extra"] = True"#,
                "a.append(1)",
                "b.append(2)",
                "b += [3]",
            ],
        );
    }

    fn assert_alias_writes(source: &str, language: Language, expected: &[&str]) {
        let result = extract_declarations(source, language);
        assert!(result.errors.is_empty(), "{result:?}");
        let writes: Vec<_> = result
            .declarations
            .iter()
            .filter(|d| d.name == "MENU" && &source[d.name_span.clone()] != "MENU")
            .map(|d| &source[d.span.clone()])
            .collect();
        assert_eq!(writes, expected, "{language:?}");
    }

    #[test]
    fn module_collection_writes_keep_the_root_and_ignore_shadowed_names() {
        let source = r#"
            const MENU = ["home"];
            MENU.length; MENU[0]; MENU.includes("home"); MENU[push]();
            function f(MENU) { MENU.push(1); }
            const callback = () => MENU.pop();
            class Local { run() { MENU.sort(); } }
            { const MENU = []; MENU.push(2); }
            { const {MENU} = other; MENU.pop(); }
            for (const MENU of lists) MENU.splice(1);
            try {} catch (MENU) { MENU.clear(); }
            for (MENU.extra of items) {}
            for (MENU[i] in items) {}
            switch (MENU.active = value) { default: const MENU = []; MENU.push(1); }
            if (flag) MENU.extra = true;
            (MENU)[i] += 2;
            MENU[0].count++;
            delete MENU.old;
            enabled && MENU.push(3);
            if (flag) { MENU[0]["splice"](1); }
            const size = MENU.unshift(4);
        "#;
        for language in [Language::JavaScript, Language::TypeScript, Language::Tsx] {
            let result = extract_declarations(source, language);
            assert!(result.errors.is_empty(), "{result:?}");
            let writes: Vec<_> = result
                .declarations
                .iter()
                .filter(|d| d.kind == Kind::Variable)
                .collect();
            assert_eq!(
                writes
                    .iter()
                    .map(|d| &source[d.span.clone()])
                    .collect::<Vec<_>>(),
                [
                    "for (MENU.extra of items) {}",
                    "for (MENU[i] in items) {}",
                    "MENU.active = value",
                    "MENU.extra = true",
                    "(MENU)[i] += 2",
                    "MENU[0].count++",
                    "delete MENU.old",
                    "MENU.push(3)",
                    r#"MENU[0]["splice"](1)"#,
                    "MENU.unshift(4)"
                ],
                "{language:?}"
            );
            for write in writes {
                assert_eq!(&source[write.name_span.clone()], "MENU");
                assert_eq!(write.name, "MENU");
                assert!(matches!(write.value, Value::NotEvaluable(_)));
                assert!(write.parts.is_empty() && write.value_span.is_none());
            }
        }
    }

    #[test]
    fn writes_invalidate_only_the_affected_constant_reference() {
        let result = extract_declarations(
            "const MENU = []; MENU!.push(1); const OTHER = 1; const BOTH = [MENU, OTHER];",
            Language::TypeScript,
        );
        let [_, _, _, both] = result.declarations.as_slice() else {
            panic!("{result:?}")
        };
        assert!(matches!(
            both.parts[1].kind,
            crate::LiteralKind::Reference { binding: None, .. }
        ));
        assert!(matches!(
            both.parts[2].kind,
            crate::LiteralKind::Reference {
                binding: Some(2),
                ..
            }
        ));
    }

    #[test]
    fn typescript_module_scope_declarations() {
        let source = "// omnicaliber-sync: /server/src/limits.rs#MAX_UPLOAD_BYTES\nexport const MAX_UPLOAD_BYTES = 10_000_000;\nlet mode = 'a' as const;\nvar empty;\nconst { a } = b;\nconst template = `x${y}`;\nconst ratio: number = -(0.5);\nfunction f() { const local = 1; }\n";
        let result = extract_declarations(source, Language::TypeScript);
        assert_eq!(result.errors, Vec::<String>::new());
        let values: Vec<_> = result
            .declarations
            .iter()
            .map(|declaration| {
                (
                    declaration.name.as_str(),
                    declaration.kind,
                    declaration.value.clone(),
                )
            })
            .collect();
        assert_eq!(
            values,
            [
                (
                    "MAX_UPLOAD_BYTES",
                    Kind::Constant,
                    Value::Number("10000000".into())
                ),
                ("mode", Kind::Variable, Value::String("a".into())),
                (
                    "empty",
                    Kind::Variable,
                    Value::NotEvaluable("no value".into())
                ),
                (
                    "template",
                    Kind::Constant,
                    Value::NotEvaluable("template literal with substitutions".into())
                ),
                ("ratio", Kind::Constant, Value::Number("-0.5".into())),
            ]
        );
        assert_eq!(
            comment_text(&result.declarations[0]),
            ["omnicaliber-sync: /server/src/limits.rs#MAX_UPLOAD_BYTES"]
        );
        let source =
            "/** Limit. */\nexport const LIMIT = 1 satisfies number;\nconst view = <div/>;";
        let result = extract_declarations(source, Language::Tsx);
        assert_eq!(result.declarations.len(), 2, "{result:?}");
        assert_eq!(comment_text(&result.declarations[0]), ["Limit. "]);
    }

    #[test]
    fn python_grouping_and_concatenation() {
        let result = extract_declarations(
            "A = ('ab')\nB = ('a' # join\n 'b')\nC = ('a' f'b')\nD = b'a' b'b'\n",
            Language::Python,
        );
        assert!(result.errors.is_empty(), "{result:?}");
        let declarations = result.declarations;
        assert_eq!(declarations[0].value, Value::String("ab".into()));
        assert_eq!(declarations[0].value, declarations[1].value);
        for decl in &declarations[2..] {
            assert!(matches!(decl.value, Value::NotEvaluable(_)));
        }
    }

    #[test]
    fn python_mutators_invalidate_the_receiver_without_guessing_its_value() {
        let source = r#"MENU = [("P", "/p")]
MENU.append(("Gone", "/gone"))
if enabled:
    (DATA)["links"].extend(MENU)
TABLE.update(other)
IDS.add(1)
TABLE.get("key")
print(MENU)
def local():
    MENU.clear()
"#;
        let result = extract_declarations(source, Language::Python);
        assert!(result.errors.is_empty(), "{result:?}");
        let [initial, updates @ ..] = result.declarations.as_slice() else {
            panic!("{result:?}");
        };
        assert_ne!(initial.parts, []);
        assert_eq!(updates.len(), 4);
        for (update, name) in updates.iter().zip(["MENU", "DATA", "TABLE", "IDS"]) {
            assert_eq!(&source[update.name_span.clone()], name);
            assert_eq!(update.value, Value::not_evaluable("possible mutating call"));
            assert!(update.parts.is_empty() && update.operand.is_empty());
            assert!(update.operator.is_none() && update.value_span.is_none());
        }
    }

    #[test]
    fn python_mutations_allow_grouping_but_exclude_tuple_expressions() {
        let source = r"(A.append(link))
((B.append))(link)
C.append(link), other()
other(), D.append(link)
E.append(link),
(F.append(link),)
";
        let result = extract_declarations(source, Language::Python);
        assert!(result.errors.is_empty(), "{result:?}");
        assert_eq!(
            result
                .declarations
                .iter()
                .map(|write| write.name.as_str())
                .collect::<Vec<_>>(),
            ["A", "B"]
        );
    }

    #[test]
    fn python_augmented_assignments_keep_operand_evidence() {
        let source = "(é) = 1\n# scale\n((é)) *= 3\né += (4,)\n(a,) = (1,)\n(b, c) = (2, 3)\nx.y += 5\nx[0] += 6\ndef f():\n    local += 7\n";
        let result = extract_declarations(source, Language::Python);
        assert_eq!(result.errors, Vec::<String>::new());
        let [first, scale, append, item] = result.declarations.as_slice() else {
            panic!("{result:?}");
        };
        assert_eq!(first.value, Value::Number("1".into()));
        assert_eq!(item.name, "x");
        assert_eq!(item.value, Value::not_evaluable("subscript assignment"));
        assert_eq!(comment_text(scale), ["scale"]);
        for (update, statement, operand) in
            [(scale, "((é)) *= 3", "3"), (append, "é += (4,)", "(4,)")]
        {
            assert_eq!(&source[update.span.clone()], statement);
            assert_eq!(&source[update.name_span.clone()], "é");
            assert_eq!(
                update.value_span.clone().map(|span| &source[span]),
                Some(operand)
            );
            assert_eq!(
                update.value,
                Value::NotEvaluable("augmented assignment".into())
            );
            assert_eq!(update.parts, []);
        }
    }

    #[test]
    fn python_possible_writes_preserve_order_and_scope() {
        let source = r#"MENU = ("home",)
if enabled:
    MENU = ("admin",)
elif other:
    if nested:
        MENU += more
else:
    (DATA)["links"][0] = "new"
class Local:
    MENU = 1
def change():
    DATA[0] = "local"
"#;
        let result = extract_declarations(source, Language::Python);
        assert!(result.errors.is_empty(), "{result:?}");
        let [initial, branch, nested, item] = result.declarations.as_slice() else {
            panic!("{result:?}");
        };
        assert_ne!(initial.parts, []);
        for update in [branch, nested] {
            assert_eq!(update.name, "MENU");
            assert_eq!(update.value, Value::not_evaluable("conditional assignment"));
            assert_eq!(update.parts, []);
        }
        assert_eq!(&source[item.name_span.clone()], "DATA");
        assert_eq!(item.value, Value::not_evaluable("subscript assignment"));
        assert_eq!(
            &source[item.value_span.clone().unwrap_or_default()],
            r#""new""#
        );
        assert_eq!(item.parts, []);
    }

    #[test]
    fn python_module_assignments() {
        let source = "# omnicaliber-sync: /limits.json#upload.max_bytes\nMAX_BYTES: int = 10_000_000\nNAME = 'a\\x41'\nRAW = r'\\d'\nJOINED = 'a' 'b'\nEMPTY = None\nFLAG = True\nA = B = 1\ndef f():\n    LOCAL = 1\n";
        let result = extract_declarations(source, Language::Python);
        assert_eq!(result.errors, Vec::<String>::new());
        let values: Vec<_> = result
            .declarations
            .iter()
            .map(|declaration| (declaration.name.as_str(), declaration.value.clone()))
            .collect();
        assert_eq!(
            values,
            [
                ("MAX_BYTES", Value::Number("10000000".into())),
                ("NAME", Value::String("aA".into())),
                ("RAW", Value::String("\\d".into())),
                ("JOINED", Value::String("ab".into())),
                ("EMPTY", Value::Null),
                ("FLAG", Value::Boolean(true)),
                ("A", Value::NotEvaluable("chained assignment".into())),
            ]
        );
        assert_eq!(
            comment_text(&result.declarations[0]),
            ["omnicaliber-sync: /limits.json#upload.max_bytes"]
        );
    }

    #[test]
    fn parse_errors_keep_recovered_declarations() {
        let result = extract_declarations("const A: u8 = 1;\nfn f( {", Language::Rust);
        assert_ne!(result.errors.len(), 0);
        assert_eq!(result.declarations[0].name, "A");
    }
}
