//! Expand opt-in source macros before runtime transformations.
use crate::{lexer, ObfuscationError};
use darklua_core::{
    nodes::*,
    process::{NodeProcessor, NodeVisitor, Scope, ScopeVisitor},
    Parser,
};
use std::collections::{HashSet, VecDeque};

const HEADER: &str = "--!ro:macros";
const NATIVE_MARKER: usize = usize::MAX;

pub(crate) struct ExpandedMacros {
    pub block: Block,
    pub count: usize,
    pub native_functions: usize,
}

pub(crate) fn expand(source: &str) -> Result<Option<ExpandedMacros>, ObfuscationError> {
    if !source.contains(HEADER) {
        return Ok(None);
    }
    let tokens = lexer::lex(source).map_err(|error| ObfuscationError(error.to_string()))?;
    let enabled = tokens
        .iter()
        .take_while(|token| matches!(token.kind, lexer::Kind::Comment | lexer::Kind::Directive))
        .any(|token| token.kind == lexer::Kind::Directive && token.text.trim_end() == HEADER);
    if !enabled {
        return Ok(None);
    }

    let mut block = Parser::default()
        .preserve_tokens()
        .parse(source)
        .map_err(|error| ObfuscationError(error.to_string()))?;
    let mut macros = Macros::default();
    ScopeVisitor::visit_block(&mut block, &mut macros);
    if let Some(error) = macros.error {
        return Err(error);
    }
    struct Restore<'a>(&'a mut VecDeque<TypeFunctionStatement>);
    impl NodeProcessor for Restore<'_> {}
    impl NodeVisitor<Restore<'_>> for Restore<'_> {
        fn visit_type_function(function: &mut TypeFunctionStatement, restore: &mut Restore<'_>) {
            *function = restore.0.pop_front().expect("saved type function");
        }
    }
    Restore::visit_block(&mut block, &mut Restore(&mut macros.type_functions));
    Ok(Some(ExpandedMacros {
        block,
        count: macros.count,
        native_functions: macros.native_functions,
    }))
}

// The marker is AST token metadata. Dense and readable generators omit it.
// It survives cloning a native closure or moving it across transformation passes.
fn mark_native(block: &mut Block) {
    let marker = Token::new_with_line(0, 0, NATIVE_MARKER);
    if let Some(tokens) = block.mutate_tokens() {
        tokens.final_token = Some(marker);
    } else {
        block.set_tokens(BlockTokens {
            semicolons: Vec::new(),
            last_semicolon: None,
            final_token: Some(marker),
        });
    }
}

pub(crate) fn is_native(block: &Block) -> bool {
    block
        .get_tokens()
        .and_then(|tokens| tokens.final_token.as_ref())
        .and_then(Token::get_line_number)
        == Some(NATIVE_MARKER)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Macro {
    Native,
    Obfuscated,
    Line,
    Version,
}

#[derive(Default)]
struct Macros {
    scopes: Vec<HashSet<String>>,
    count: usize,
    native_functions: usize,
    error: Option<ObfuscationError>,
    type_functions: VecDeque<TypeFunctionStatement>,
}

impl Macros {
    fn resolve(&self, identifier: &Identifier) -> Option<Macro> {
        let name = identifier.get_name();
        let kind = match name.as_str() {
            "RO_NO_VIRTUALIZE" | "CTN_NO_VIRTUALIZE" | "LPH_NO_VIRTUALIZE" | "MV_OMIT" => {
                Macro::Native
            }
            "RO_OBFUSCATED" | "CTN_OBFUSCATED" | "LPH_OBFUSCATED" | "MV_OBFUSCATED" => {
                Macro::Obfuscated
            }
            "RO_LINE" | "CTN_LINE" | "LPH_LINE" | "MV_LINE" => Macro::Line,
            "RO_VERSION" => Macro::Version,
            _ => return None,
        };
        (!self.scopes.iter().any(|scope| scope.contains(name))).then_some(kind)
    }

    fn error(&mut self, identifier: &Identifier, message: &str) {
        let line = identifier.get_token().and_then(Token::get_line_number);
        self.error.get_or_insert_with(|| {
            let location = line.map_or_else(String::new, |line| format!(" at line {line}"));
            ObfuscationError(format!(
                "macro {}{location}: {message}",
                identifier.get_name()
            ))
        });
    }

    fn expand_identifier(&mut self, identifier: &Identifier) -> Option<Expression> {
        let value = match self.resolve(identifier)? {
            Macro::Native => {
                self.error(
                    identifier,
                    "expected a direct call with one function literal",
                );
                return None;
            }
            Macro::Obfuscated => true.into(),
            Macro::Line => {
                let Some(line) = identifier.get_token().and_then(Token::get_line_number) else {
                    self.error(identifier, "source line is unavailable");
                    return None;
                };
                (line as f64).into()
            }
            Macro::Version => StringExpression::from_value(env!("CARGO_PKG_VERSION")).into(),
        };
        self.count += 1;
        Some(value)
    }

    fn call_macro(&self, call: &FunctionCall) -> Option<(Macro, Identifier)> {
        if call.get_method().is_some() {
            return None;
        }
        let Prefix::Identifier(identifier) = call.get_prefix() else {
            return None;
        };
        Some((self.resolve(identifier)?, identifier.clone()))
    }

    fn expand_call(&mut self, call: &FunctionCall) -> Option<Expression> {
        let (kind, identifier) = self.call_macro(call)?;
        if kind != Macro::Native {
            self.error(
                &identifier,
                "read this macro as a value without parentheses",
            );
            return None;
        }
        if let Arguments::Tuple(arguments) = call.get_arguments() {
            let mut values = arguments.iter_values();
            if let (Some(Expression::Function(function)), None) = (values.next(), values.next()) {
                let mut function = function.clone();
                mark_native(function.mutate_block());
                self.count += 1;
                self.native_functions += 1;
                return Some(Expression::Function(function));
            }
        }
        self.error(&identifier, "expected exactly one function literal");
        None
    }

    fn build_condition(&self, expression: &Expression) -> Option<bool> {
        match expression {
            Expression::Identifier(identifier)
                if self.resolve(identifier) == Some(Macro::Obfuscated) =>
            {
                Some(true)
            }
            Expression::Parenthese(value) => self.build_condition(value.inner_expression()),
            Expression::Unary(value) if value.operator() == UnaryOperator::Not => self
                .build_condition(value.get_expression())
                .map(|value| !value),
            _ => None,
        }
    }
}

impl Scope for Macros {
    fn push(&mut self) {
        self.scopes.push(HashSet::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn insert(&mut self, identifier: &mut String) {
        self.scopes
            .last_mut()
            .expect("active scope")
            .insert(identifier.clone());
    }

    fn insert_self(&mut self) {}

    fn insert_local(&mut self, identifier: &mut String, _: Option<&mut Expression>) {
        self.insert(identifier);
    }

    fn insert_local_function(&mut self, function: &mut FunctionAssignment) {
        self.insert(function.mutate_identifier().mutate_name());
    }
}

impl NodeProcessor for Macros {
    fn process_statement(&mut self, statement: &mut Statement) {
        if let Statement::Call(call) = statement {
            if let Some((_, identifier)) = self.call_macro(call) {
                self.error(&identifier, "use the macro's result in an expression");
            }
        }
        let Statement::If(conditional) = statement else {
            return;
        };
        if !conditional
            .iter_branches()
            .any(|branch| self.build_condition(branch.get_condition()).is_some())
        {
            return;
        }
        let mut branches = Vec::new();
        let mut otherwise = conditional.get_else_block().cloned();
        for branch in conditional.iter_branches() {
            match self.build_condition(branch.get_condition()) {
                Some(value) => {
                    self.count += 1;
                    if value {
                        otherwise = Some(branch.get_block().clone());
                        break;
                    }
                }
                None => branches.push(branch.clone()),
            }
        }
        *statement = if branches.is_empty() {
            DoStatement::new(otherwise.unwrap_or_default()).into()
        } else {
            IfStatement::new(branches, otherwise).into()
        };
    }

    fn process_expression(&mut self, expression: &mut Expression) {
        let replacement = match expression {
            Expression::Identifier(identifier) => self.expand_identifier(identifier),
            Expression::Call(call) => self.expand_call(call),
            _ => None,
        };
        if let Some(replacement) = replacement {
            *expression = replacement;
        }
    }

    fn process_prefix_expression(&mut self, prefix: &mut Prefix) {
        let replacement = match prefix {
            Prefix::Identifier(identifier) => self.expand_identifier(identifier),
            Prefix::Call(call) => self.expand_call(call),
            _ => None,
        };
        if let Some(replacement) = replacement {
            *prefix = ParentheseExpression::new(replacement).into();
        }
    }

    fn process_variable(&mut self, variable: &mut Variable) {
        if let Variable::Identifier(identifier) = variable {
            if self.resolve(identifier).is_some() {
                self.error(
                    identifier,
                    "this global name is reserved in macro-enabled source",
                );
            }
        }
    }

    fn process_type_function(&mut self, function: &mut TypeFunctionStatement) {
        let placeholder = TypeFunctionStatement::from_name(
            function.get_identifier().get_name().as_str(),
            Block::default(),
        );
        self.type_functions
            .push_back(std::mem::replace(function, placeholder));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Obfuscator, Preset};

    #[test]
    fn directives_are_opt_in_and_bad_arguments_do_not_fall_back() {
        let engine = Obfuscator::new(Preset::Light.config().with_seed(42));
        let raw = engine.obfuscate_with_report("return RO_LINE").unwrap();
        assert_eq!(raw.report.macros_expanded, 0);
        assert!(raw.code.contains("RO_LINE"));

        let error = engine
            .obfuscate("--!ro:macros\nreturn LPH_NO_VIRTUALIZE(17)")
            .unwrap_err();
        assert!(error.0.contains("LPH_NO_VIRTUALIZE at line 2"), "{error}");
    }

    #[test]
    fn accepts_migration_aliases_and_keeps_types_untouched() {
        let source = "--!ro:macros\ntype function identity(RO_LINE) return RO_LINE end\nlocal f=MV_OMIT(function()end)\nlocal g=LPH_NO_VIRTUALIZE(function()end)\nreturn CTN_LINE,LPH_LINE,MV_LINE,RO_VERSION";
        let expanded = expand(source).unwrap().unwrap();
        assert_eq!(expanded.count, 6);
        assert_eq!(expanded.native_functions, 2);
        let rendered = crate::syntax::generate(&expanded.block, true);
        assert!(rendered.contains("return RO_LINE"));
        assert!(rendered.contains(env!("CARGO_PKG_VERSION")));
    }
}
