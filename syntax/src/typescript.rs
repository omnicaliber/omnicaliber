//! TypeScript and TSX extraction. Oxc spans index the original UTF-8 source.
use crate::declarations::{CollectionWrites, collection_mutator};
use crate::{
    Comment, Declaration, Declarations, Extraction, ExtractionError, Fragment, Kind, Language,
    LiteralKind, LiteralPart, Value, comments, literals,
};
use oxc_allocator::Allocator;
use oxc_ast::{
    AstKind,
    ast::{self, BindingPattern, Expression, Statement, VariableDeclarationKind},
};
use oxc_ast_visit::Visit;
use oxc_parser::{Parser, ParserReturn};
use oxc_span::{GetSpan, SourceType, Span};
use std::ops::Range;

fn range(span: Span) -> Range<usize> {
    span.start as usize..span.end as usize
}

#[derive(Clone, Copy)]
enum Purpose {
    Comments,
    Declarations,
}

fn parse<'a>(allocator: &'a Allocator, source: &'a str, language: Language) -> ParserReturn<'a> {
    let dialect = match language {
        Language::Tsx => SourceType::tsx(),
        Language::TypeScriptDefinition => SourceType::d_ts(),
        _ => SourceType::ts(),
    };
    Parser::new(allocator, source, dialect).parse()
}

fn diagnostics(
    parsed: &ParserReturn<'_>,
    language: Language,
    purpose: Purpose,
) -> Vec<ExtractionError> {
    // Oxc reports TS1038 while parsing but keeps the declaration and its comments.
    let allow_nested_declare = matches!(purpose, Purpose::Comments)
        && language == Language::TypeScriptDefinition
        && !parsed.panicked;
    let mut errors: Vec<_> = parsed
        .diagnostics
        .iter()
        .filter(|error| {
            !(allow_nested_declare
                && error.code.scope.as_deref() == Some("TS")
                && error.code.number.as_deref() == Some("1038"))
        })
        .map(|error| {
            let label = error
                .labels
                .iter()
                .find(|label| label.primary())
                .or_else(|| error.labels.first());
            ExtractionError {
                message: format!("parse error: {error}"),
                span: label.map(|label| {
                    let start = label.offset() as usize;
                    start..start + label.len() as usize
                }),
            }
        })
        .collect();
    if parsed.panicked && errors.is_empty() {
        errors.push(
            "TypeScript parser stopped before completing the file"
                .to_owned()
                .into(),
        );
    }
    errors
}

#[derive(Default)]
struct Contexts {
    following: std::collections::BTreeMap<u32, Span>,
    method_bodies: Vec<Span>,
    functions: Vec<Span>,
    statements: Vec<Span>,
}

impl<'a> Visit<'a> for Contexts {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        // Oxc nests a function starting at the parameter list inside the
        // method. Only the outer span includes its name and modifiers.
        let method = match kind {
            AstKind::MethodDefinition(method) => Some(method.value.span),
            AstKind::ObjectProperty(property) if property.method => Some(property.value.span()),
            AstKind::Function(function) if self.method_bodies.last() == Some(&function.span) => {
                return;
            }
            _ => None,
        };
        if let Some(body) = method {
            self.method_bodies.push(body);
        }
        let function =
            method.is_some() || kind.is_function_like() || matches!(kind, AstKind::Class(_));
        if function || kind.is_statement() || kind.is_declaration() {
            let span = kind.span();
            if function || kind.is_declaration() {
                self.following.entry(span.start).or_insert(span);
            }
            if function {
                self.functions.push(span);
            }
            self.statements.push(span);
        }
    }

    fn leave_node(&mut self, kind: AstKind<'a>) {
        if matches!(kind, AstKind::MethodDefinition(_))
            || matches!(kind, AstKind::ObjectProperty(property) if property.method)
        {
            self.method_bodies.pop();
        }
    }
}

pub(crate) fn comments(source: &str, language: Language, maximum: usize) -> Extraction {
    let allocator = Allocator::default();
    read_comments(
        source,
        language,
        maximum,
        &parse(&allocator, source, language),
    )
}

pub(crate) fn both(source: &str, language: Language, maximum: usize) -> (Extraction, Declarations) {
    let allocator = Allocator::default();
    let parsed = parse(&allocator, source, language);
    (
        read_comments(source, language, maximum, &parsed),
        read_declarations(source, language, &parsed),
    )
}

fn read_comments(
    source: &str,
    language: Language,
    maximum: usize,
    parsed: &ParserReturn<'_>,
) -> Extraction {
    let program = &parsed.program;
    let mut errors = diagnostics(parsed, language, Purpose::Comments);
    let mut contexts = Contexts::default();
    if maximum > 0 && !program.comments.is_empty() {
        contexts.visit_program(program);
    }
    let data = source.as_bytes();
    // Oxc visits parents before children. Sweep the ordered comments once,
    // keeping the innermost function and the last statement that ended.
    let mut functions = contexts.functions.into_iter().peekable();
    let mut parents: Vec<Span> = Vec::new();
    let mut previous = None;
    contexts.statements.sort_unstable_by_key(|span| span.end);
    let mut statements = contexts.statements.into_iter().peekable();
    let mut result = Vec::new();
    for comment in &program.comments {
        let span = range(comment.span);
        while let Some(function) = functions.next_if(|f| f.start <= comment.span.start) {
            parents.push(function);
        }
        while parents.last().is_some_and(|f| f.end <= comment.span.start) {
            parents.pop();
        }
        while let Some(statement) = statements.next_if(|s| s.end <= comment.span.start) {
            previous = Some(statement);
        }
        let parent = parents.last().copied();
        let standalone =
            comments::is_blank(&data[comments::line_start(data, span.start)..span.start]);
        let candidate = if standalone {
            contexts
                .following
                .get(&comment.attached_to)
                .copied()
                .or(parent)
        } else {
            parent.or_else(|| {
                previous.filter(|s| comments::is_blank(&data[s.end as usize..span.start]))
            })
        };
        let (context, context_complete) = candidate.map_or((None, false), |candidate| {
            comments::bounded(data, range(candidate), maximum, errors.is_empty())
        });
        result.push(Comment {
            documentation: comments::is_documentation(&data[span.clone()]),
            fragments: comments::body_fragments(source, span.clone(), &mut errors),
            span,
            context,
            context_complete,
        });
    }
    comments::group(data, result, errors)
}

pub(crate) fn declarations(source: &str, language: Language) -> Declarations {
    let allocator = Allocator::default();
    read_declarations(source, language, &parse(&allocator, source, language))
}

fn lexical_scope(kind: AstKind<'_>) -> bool {
    matches!(
        kind,
        AstKind::BlockStatement(_)
            | AstKind::CatchClause(_)
            | AstKind::ForStatement(_)
            | AstKind::ForInStatement(_)
            | AstKind::ForOfStatement(_)
    )
}

fn nested_body(kind: AstKind<'_>) -> bool {
    kind.is_function_like() || matches!(kind, AstKind::Class(_) | AstKind::TSModuleDeclaration(_))
}

fn target_member<'a, 'b>(
    target: &'b ast::SimpleAssignmentTarget<'a>,
) -> Option<&'b ast::MemberExpression<'a>> {
    target
        .as_member_expression()
        .or_else(|| target.get_expression()?.get_member_expr())
}

fn collection_write(kind: AstKind<'_>) -> Option<(&ast::IdentifierReference<'_>, bool)> {
    let member = match kind {
        AstKind::AssignmentExpression(expr) => {
            target_member(expr.left.as_simple_assignment_target()?)?
        }
        AstKind::ForInStatement(stmt) => target_member(
            stmt.left
                .as_assignment_target()?
                .as_simple_assignment_target()?,
        )?,
        AstKind::ForOfStatement(stmt) => target_member(
            stmt.left
                .as_assignment_target()?
                .as_simple_assignment_target()?,
        )?,
        AstKind::UpdateExpression(expr) => target_member(&expr.argument)?,
        AstKind::UnaryExpression(expr) if expr.operator.is_delete() => {
            expr.argument.get_member_expr()?
        }
        AstKind::CallExpression(expr) => {
            let member = expr.callee.get_member_expr()?;
            if !collection_mutator(member.static_property_name()?) {
                return None;
            }
            member
        }
        _ => return None,
    };
    let mut object = member.object();
    while let Some(parent) = object.get_member_expr() {
        object = parent.object();
    }
    Some((
        object.get_inner_expression().get_identifier_reference()?,
        matches!(kind, AstKind::CallExpression(_)),
    ))
}

#[derive(Default)]
struct Bindings<'a> {
    pending: Vec<&'a Expression<'a>>,
    nesting: usize,
    updates: CollectionWrites,
    expression_depth: usize,
    incomplete: bool,
    occurrences: std::collections::BTreeMap<String, usize>,
    constants: std::collections::BTreeMap<String, usize>,
}

fn track_flow(updates: &mut CollectionWrites, kind: AstKind<'_>) {
    let (name, value) = match kind {
        AstKind::VariableDeclarator(variable) => {
            let (BindingPattern::BindingIdentifier(id), Some(value)) =
                (&variable.id, &variable.init)
            else {
                return;
            };
            (id.name.as_str(), value)
        }
        AstKind::AssignmentExpression(expr) if expr.operator.is_assign() => {
            let ast::AssignmentTarget::AssignmentTargetIdentifier(id) = &expr.left else {
                return;
            };
            (id.name.as_str(), &expr.right)
        }
        AstKind::IfStatement(stmt) => {
            updates.branch(
                range(stmt.consequent.span()),
                stmt.alternate.as_ref().map(|other| range(other.span())),
            );
            return;
        }
        AstKind::ConditionalExpression(expr) => {
            updates.branch(
                range(expr.consequent.span()),
                Some(range(expr.alternate.span())),
            );
            return;
        }
        _ => {
            let body = match kind {
                AstKind::ForStatement(stmt) => {
                    updates.for_loop(
                        range(stmt.body.span()),
                        stmt.update.as_ref().map(|expr| range(expr.span())),
                    );
                    return;
                }
                AstKind::SwitchStatement(stmt) => {
                    let cases = stmt.cases.iter().map(|arm| {
                        (
                            range(arm.span),
                            arm.consequent
                                .iter()
                                .any(|s| matches!(s, Statement::BreakStatement(_))),
                        )
                    });
                    updates.cases(
                        cases,
                        stmt.span.end as usize,
                        stmt.cases.iter().any(|arm| arm.test.is_none()),
                    );
                    return;
                }
                AstKind::ForOfStatement(stmt) => stmt.body.span(),
                AstKind::ForInStatement(stmt) => stmt.body.span(),
                AstKind::WhileStatement(stmt) => stmt.body.span(),
                AstKind::LogicalExpression(expr) => expr.right.span(),
                _ => return,
            };
            updates.branch(range(body), None);
            return;
        }
    };
    updates.bind(
        kind.span().end as usize,
        name,
        value.get_identifier_reference().map(|id| id.name.as_str()),
    );
}

impl<'a> Visit<'a> for Bindings<'a> {
    fn enter_node(&mut self, kind: AstKind<'a>) {
        if self.nesting == 0 {
            if lexical_scope(kind) {
                self.updates.enter();
            }
            let binding = match kind {
                AstKind::VariableDeclarator(variable)
                    if variable.kind != VariableDeclarationKind::Var =>
                {
                    Some(&variable.id)
                }
                AstKind::CatchParameter(parameter) => Some(&parameter.pattern),
                _ => None,
            };
            if let Some(binding) = binding {
                for id in binding.get_binding_identifiers() {
                    self.updates.shadow(id.name.as_str());
                }
            }
            let id = match kind {
                AstKind::Function(function) if function.is_declaration() => function.id.as_ref(),
                AstKind::Class(class) if class.is_declaration() => class.id.as_ref(),
                _ => None,
            };
            if let Some(id) = id {
                self.updates.shadow(id.name.as_str());
            }
            track_flow(&mut self.updates, kind);
            if let Some((id, call)) = collection_write(kind) {
                self.updates.record(
                    id.name.as_str(),
                    range(id.span),
                    range(kind.span()),
                    call,
                    Vec::new(),
                );
            }
        }
        if nested_body(kind) {
            self.nesting += 1;
        }
    }

    fn leave_node(&mut self, kind: AstKind<'a>) {
        if nested_body(kind) {
            self.nesting -= 1;
        }
        if self.nesting == 0 && lexical_scope(kind) {
            self.updates.leave();
        }
    }

    fn visit_switch_cases(&mut self, cases: &oxc_allocator::Vec<'a, ast::SwitchCase<'a>>) {
        // Case bindings share a scope that excludes the discriminant.
        self.updates.enter();
        oxc_ast_visit::walk::walk_switch_cases(self, cases);
        self.updates.leave();
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        if self.expression_depth >= 64 {
            self.incomplete = true;
            if self.nesting == 0 {
                self.pending.push(self.alloc(expression));
            }
            return;
        }
        self.expression_depth += 1;
        oxc_ast_visit::walk::walk_expression(self, expression);
        // Resume deep module expressions before leaving the enclosing lexical scope.
        if self.expression_depth == 1 {
            while let Some(deferred) = self.pending.pop() {
                oxc_ast_visit::walk::walk_expression(self, deferred);
            }
        }
        self.expression_depth -= 1;
    }

    fn visit_simple_assignment_target(&mut self, target: &ast::SimpleAssignmentTarget<'a>) {
        let name = match target {
            ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => Some(id.name.as_str()),
            _ => match target
                .get_expression()
                .map(Expression::get_inner_expression)
            {
                Some(Expression::Identifier(id)) => Some(id.name.as_str()),
                _ => None,
            },
        };
        if let Some(name) = name {
            *self.occurrences.entry(name.to_owned()).or_default() += 1;
        }
        oxc_ast_visit::walk::walk_simple_assignment_target(self, target);
    }

    fn visit_assignment_target_property_identifier(
        &mut self,
        target: &ast::AssignmentTargetPropertyIdentifier<'a>,
    ) {
        *self
            .occurrences
            .entry(target.binding.name.to_string())
            .or_default() += 1;
        oxc_ast_visit::walk::walk_assignment_target_property_identifier(self, target);
    }

    fn visit_binding_identifier(&mut self, binding: &ast::BindingIdentifier<'a>) {
        *self
            .occurrences
            .entry(binding.name.to_string())
            .or_default() += 1;
    }
}

fn read_declarations(source: &str, language: Language, parsed: &ParserReturn<'_>) -> Declarations {
    let program = &parsed.program;
    let mut errors = diagnostics(parsed, language, Purpose::Declarations);
    let mut declarations = Vec::new();
    let mut bindings = Bindings::default();
    bindings.visit_program(program);
    let mut writes = std::mem::take(&mut bindings.updates).finish();
    for write in &mut writes {
        *bindings.occurrences.entry(write.name.clone()).or_default() += 1;
        write.leading_comments =
            leading_comments(source, &program.comments, write.span.start, &mut errors);
    }
    let mut writes = writes.into_iter().peekable();
    for statement in &program.body {
        while writes
            .peek()
            .is_some_and(|write| write.span.start < statement.span().start as usize)
        {
            declarations.extend(writes.next());
        }
        let variables = match statement {
            Statement::VariableDeclaration(variables) => variables,
            Statement::ExportNamedDeclaration(export) => {
                let Some(ast::Declaration::VariableDeclaration(variables)) = &export.declaration
                else {
                    continue;
                };
                variables
            }
            _ => continue,
        };
        let kind = match variables.kind {
            VariableDeclarationKind::Const => Kind::Constant,
            VariableDeclarationKind::Let | VariableDeclarationKind::Var => Kind::Variable,
            _ => continue,
        };
        let span = range(statement.span());
        let leading = leading_comments(source, &program.comments, span.start, &mut errors);
        for variable in &variables.declarations {
            let BindingPattern::BindingIdentifier(name) = &variable.id else {
                continue;
            };
            let name_span = range(name.span);
            declarations.push(Declaration {
                name: name.name.to_string(),
                name_span,
                kind,
                span: span.clone(),
                value_span: variable.init.as_ref().map(|value| range(value.span())),
                value: variable.init.as_ref().map_or_else(
                    || Value::not_evaluable("no value"),
                    |value| evaluate(source, value),
                ),
                operator: None,
                operand: Vec::new(),
                parts: literal_parts(source, variable.init.as_ref(), &bindings),
                leading_comments: leading.clone(),
            });
            if !bindings.incomplete
                && kind == Kind::Constant
                && bindings.occurrences.get(name.name.as_str()) == Some(&1)
            {
                bindings
                    .constants
                    .insert(name.name.to_string(), declarations.len() - 1);
            }
        }
    }
    declarations.extend(writes);
    Declarations {
        declarations,
        errors: crate::error_messages(source, errors),
    }
}

fn reference(mut expr: &Expression<'_>) -> Option<String> {
    let mut segments = Vec::new();
    loop {
        match expr.get_inner_expression() {
            Expression::Identifier(name) => {
                segments.push(name.name.as_str());
                segments.reverse();
                return Some(segments.join("."));
            }
            Expression::StaticMemberExpression(member) if !member.optional => {
                segments.push(member.property.name.as_str());
                expr = &member.object;
            }
            _ => return None,
        }
    }
}

fn literal_parts(
    source: &str,
    init: Option<&Expression<'_>>,
    bindings: &Bindings<'_>,
) -> Vec<LiteralPart> {
    let mut parts = Vec::new();
    let Some(expr) = init else { return parts };
    let inner = expr.get_inner_expression();
    if let Expression::NewExpression(new) = inner
        && matches!(&new.callee, Expression::Identifier(id) if id.name == "Set")
        && !bindings.incomplete
        && !bindings.occurrences.contains_key("Set")
        && let [argument] = new.arguments.as_slice()
        && let Some(array) = argument.as_expression()
        && matches!(array.get_inner_expression(), Expression::ArrayExpression(_))
    {
        collect_parts(source, array, None, None, 32, &mut parts);
        parts[0].kind = LiteralKind::Set;
        parts[0].span = range(expr.span());
    } else if matches!(
        inner,
        Expression::ArrayExpression(_)
            | Expression::ObjectExpression(_)
            | Expression::Identifier(_)
            | Expression::StaticMemberExpression(_)
    ) {
        collect_parts(source, expr, None, None, 32, &mut parts);
    }
    for part in &mut parts {
        if let LiteralKind::Reference { name, binding } = &mut part.kind {
            *binding = bindings.constants.get(name).copied();
        }
    }
    parts
}

fn collect_parts(
    source: &str,
    expr: &Expression<'_>,
    parent: Option<usize>,
    key: Option<String>,
    depth: usize,
    parts: &mut Vec<LiteralPart>,
) {
    let inner = expr.get_inner_expression();
    let kind = match inner {
        Expression::ArrayExpression(_) if depth > 0 => LiteralKind::Array,
        Expression::ObjectExpression(_) if depth > 0 => LiteralKind::Object,
        Expression::ArrayExpression(_) | Expression::ObjectExpression(_) => {
            LiteralKind::Leaf(Value::not_evaluable("literal nesting limit"))
        }
        Expression::Identifier(_) | Expression::StaticMemberExpression(_) => reference(inner)
            .map_or_else(
                || LiteralKind::Leaf(evaluate(source, inner)),
                |name| LiteralKind::Reference {
                    name,
                    binding: None,
                },
            ),
        _ => LiteralKind::Leaf(evaluate(source, inner)),
    };
    let index = Some(parts.len());
    parts.push(LiteralPart {
        span: range(expr.span()),
        parent,
        key_span: None,
        computed_key: None,
        key,
        kind,
    });
    if depth == 0 {
        return;
    }
    let unknown = |span, kind| LiteralPart {
        span: range(span),
        parent: index,
        key_span: None,
        computed_key: None,
        key: None,
        kind,
    };
    match inner {
        Expression::ArrayExpression(array) => {
            for item in &array.elements {
                if let Some(value) = item.as_expression() {
                    collect_parts(source, value, index, None, depth - 1, parts);
                } else {
                    parts.push(unknown(
                        item.span(),
                        if item.is_spread() {
                            LiteralKind::Spread
                        } else {
                            LiteralKind::Leaf(Value::not_evaluable("array hole"))
                        },
                    ));
                }
            }
        }
        Expression::ObjectExpression(object) => {
            for item in &object.properties {
                if let ast::ObjectPropertyKind::ObjectProperty(property) = item
                    && !property.method
                    && property.kind == ast::PropertyKind::Init
                {
                    let key = if property.computed {
                        None
                    } else {
                        property.key.static_name().map(std::borrow::Cow::into_owned)
                    };
                    let start = parts.len();
                    collect_parts(source, &property.value, index, key, depth - 1, parts);
                    if property.computed {
                        parts[start].computed_key = Some((
                            range(property.key.span()),
                            property.key.as_expression().and_then(reference),
                        ));
                    } else if parts[start].key.is_some() {
                        parts[start].key_span = Some(range(property.key.span()));
                    }
                } else if matches!(item, ast::ObjectPropertyKind::SpreadProperty(_)) {
                    parts.push(unknown(item.span(), LiteralKind::Spread));
                } else {
                    parts.push(unknown(
                        item.span(),
                        LiteralKind::Leaf(Value::not_evaluable("dynamic object property")),
                    ));
                }
            }
        }
        _ => {}
    }
}

fn leading_comments(
    source: &str,
    comments: &[ast::Comment],
    mut boundary: usize,
    errors: &mut Vec<ExtractionError>,
) -> Vec<Fragment> {
    let end = comments.partition_point(|comment| comment.span.end as usize <= boundary);
    let mut start = end;
    for comment in comments[..end].iter().rev() {
        let span = range(comment.span);
        let gap = &source.as_bytes()[span.end..boundary];
        let prefix =
            &source.as_bytes()[comments::line_start(source.as_bytes(), span.start)..span.start];
        if !comments::is_blank(gap)
            || gap.split(|&b| b == b'\n').count() > 2
            || !comments::is_blank(prefix)
        {
            break;
        }
        boundary = span.start;
        start -= 1;
    }
    comments[start..end]
        .iter()
        .flat_map(|comment| comments::body_fragments(source, range(comment.span), errors))
        .collect()
}

fn evaluate(source: &str, value: &Expression<'_>) -> Value {
    let value = value.get_inner_expression();
    let text = &source[range(value.span())];
    match value {
        Expression::NumericLiteral(_) | Expression::BigIntLiteral(_) => {
            literals::javascript_number(text)
        }
        Expression::StringLiteral(_) => literals::javascript_string(text),
        Expression::TemplateLiteral(template) if template.expressions.is_empty() => {
            literals::javascript_template(text)
        }
        Expression::TemplateLiteral(_) => {
            Value::not_evaluable("template literal with substitutions")
        }
        Expression::BooleanLiteral(boolean) => Value::Boolean(boolean.value),
        Expression::NullLiteral(_) => Value::Null,
        Expression::UnaryExpression(unary) if text.starts_with('-') => {
            evaluate(source, &unary.argument).negate()
        }
        Expression::UnaryExpression(unary) if text.starts_with('+') => {
            match evaluate(source, &unary.argument) {
                number @ Value::Number(_) => number,
                Value::NotEvaluable(reason) => Value::NotEvaluable(reason),
                _ => Value::not_evaluable("expression"),
            }
        }
        Expression::Identifier(_) if text == "undefined" => Value::not_evaluable("undefined"),
        Expression::Identifier(_) | Expression::StaticMemberExpression(_) => {
            Value::not_evaluable(format!("reference to `{text}`"))
        }
        _ => Value::not_evaluable("expression"),
    }
}

#[cfg(test)]
mod tests {
    use crate::{DEFAULT_CONTEXT_BYTES, Language, extract_comments, extract_declarations};

    #[test]
    fn deep_module_writes_respect_block_scope() {
        let chain = " && enabled".repeat(500);
        let source = format!(
            "const MENU = []; {{ const MENU = []; MENU.pop(){chain}; }} MENU.push(1){chain};"
        );
        let result = extract_declarations(&source, Language::TypeScript);
        let [_, write] = result.declarations.as_slice() else {
            panic!("{result:?}")
        };
        assert_eq!(&source[write.span.clone()], "MENU.push(1)");
    }

    #[test]
    fn deep_expressions_disable_resolution_without_losing_declarations() {
        for chain in [".x".repeat(10_000), " + x".repeat(10_000)] {
            let source = format!("const A = 1; const B = [A]; const C = new Set([1]); x{chain};");
            let result = extract_declarations(&source, Language::TypeScript);
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            let [_, list, set] = result.declarations.as_slice() else {
                panic!("missing declarations")
            };
            assert!(matches!(
                list.parts[1].kind,
                crate::LiteralKind::Reference { binding: None, .. }
            ));
            assert_eq!(set.parts, []);
        }
    }

    #[test]
    fn valid_typescript_keeps_comments_on_both_sides() {
        for code in [
            r#"const a = f<typeof import("x")>("x",);"#,
            r#"const b = f<typeof import("x")>();"#,
            "class R<out T> {}",
            r"const s = String.raw`\uXXXX`;",
        ] {
            let source = format!("// café\r\n{code}\r\n// end");
            for language in [Language::TypeScript, Language::Tsx] {
                let result = extract_comments(&source, language, DEFAULT_CONTEXT_BYTES);
                assert!(result.errors.is_empty(), "{code}: {:?}", result.errors);
                let [before, after] = result.comments.as_slice() else {
                    panic!("{result:?}")
                };
                assert_eq!(&source[before.span.clone()], "// café");
                assert_eq!(&source[after.span.clone()], "// end");
                assert_eq!(&source[before.context.clone().unwrap_or_default()], code);
                assert!(before.context_complete);
                let declarations = extract_declarations(&source, language);
                assert_eq!(declarations.errors, Vec::<String>::new(), "{code}");
                if code.starts_with("const") {
                    let declaration = &declarations.declarations[0];
                    assert_eq!(&source[declaration.span.clone()], code);
                    assert_eq!(declaration.leading_comments[0].text, "café");
                }
            }
        }
    }

    #[test]
    fn nested_declare_keeps_class_context_only_in_definition_comments() {
        let class = "declare class Widget {}";
        let source = format!("declare module 'vendor' {{\n// reason\n{class}\n}}");
        let language = Language::TypeScriptDefinition;
        let result = extract_comments(&source, language, DEFAULT_CONTEXT_BYTES);
        assert!(result.errors.is_empty(), "{result:?}");
        let comment = &result.comments[0];
        assert!(comment.context_complete);
        assert_eq!(&source[comment.context.clone().unwrap_or_default()], class);
        assert_eq!(extract_declarations(&source, language).errors.len(), 1);
        let ordinary = extract_comments(&source, Language::TypeScript, DEFAULT_CONTEXT_BYTES);
        assert_eq!(ordinary.errors.len(), 1);
    }

    #[test]
    fn declaration_mode_requires_a_definition_suffix() {
        for path in ["abc.d.ts", "abc.D.MTS", "abc.d.cts"] {
            let language = Language::from_path(path);
            assert_eq!(language, Some(Language::TypeScriptDefinition));
        }
        let source = "const n: number;";
        let result = extract_declarations(source, Language::TypeScriptDefinition);
        assert_eq!(result.errors, Vec::<String>::new());
        assert_ne!(
            extract_declarations(source, Language::TypeScript)
                .errors
                .len(),
            0
        );
    }

    #[test]
    fn malformed_templates_and_expressions_remain_incomplete() {
        for code in [r"const s = `\uXXXX`;", "const x = ;"] {
            let source = format!("// reason\n{code}");
            let result = extract_comments(&source, Language::TypeScript, 200);
            assert_ne!(result.errors.len(), 0);
            assert_eq!(result.comments[0].fragments[0].text, "reason");
            assert!(!result.comments[0].context_complete);
            let declarations = extract_declarations(&source, Language::TypeScript);
            assert!(declarations.errors[0].contains("at 2:"), "{declarations:?}");
        }
    }

    #[test]
    fn contexts_preserve_utf8_and_ignore_strings() {
        let source =
            "function f() { const s = '// fake'; // inline\n}\n// one\n// two\nconst é = 1;";
        let result = extract_comments(source, Language::TypeScript, 200);
        let [inline, leading] = result.comments.as_slice() else {
            panic!("{result:?}")
        };
        assert_eq!(
            &source[inline.context.clone().unwrap_or_default()],
            "function f() { const s = '// fake'; // inline\n}"
        );
        assert_eq!(leading.fragments.len(), 2);
        let short = extract_comments(source, Language::TypeScript, 7);
        assert_eq!(
            &source[short.comments[1].context.clone().unwrap_or_default()],
            "const "
        );
        assert!(!short.comments[1].context_complete);
    }

    #[test]
    fn statements_inside_functions_keep_the_function_as_context() {
        let source = "function f(x: number) {\n// reason\nreturn x;\n}";
        let result = extract_comments(source, Language::TypeScript, DEFAULT_CONTEXT_BYTES);
        assert_eq!(result.comments[0].context, Some(0..source.len()));
        assert!(result.comments[0].context_complete);
    }

    #[test]
    fn method_context_includes_modifiers_and_preserves_nested_functions() {
        let nested = "function inner() { return 1; // nested\n}";
        let method = format!("async load() {{ {nested}\nreturn inner(); // method\n}}");
        let source = format!("class C {{ {method} }}");
        let result = extract_comments(&source, Language::TypeScript, DEFAULT_CONTEXT_BYTES);
        let contexts = result
            .comments
            .iter()
            .map(|comment| &source[comment.context.clone().unwrap_or_default()])
            .collect::<Vec<_>>();
        assert_eq!(contexts, [nested, method.as_str()]);
    }
}
