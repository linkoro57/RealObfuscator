//! Compile supported bodies transactionally: a failed candidate keeps its native body.
//!
//! The compiler emits logical instructions. Encoding assigns physical locations;
//! runtime generation consumes the same descriptor schema to read them back.
mod bridge;
mod compiler;
mod encoding;
mod instruction;
mod literal_programs;
mod literals;
mod runtime;
mod scatter;
mod schema;
mod wire;

use self::{compiler::Program, instruction::Op, runtime::runtime, schema::Schema};
use crate::{
    config::{ObfuscationConfig, VmHardening},
    macros,
    names::{Names, Renamer},
    obfuscator::ObfuscationReport,
    syntax,
};
use darklua_core::{
    nodes::*,
    process::{NodePostProcessor, NodePostVisitor, NodeProcessor, NodeVisitor, ScopeVisitor},
    rules::{ContextBuilder, ConvertFunctionToAssign, FlawlessRule},
    Resources,
};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn environment_sensitive(block: &mut Block) -> bool {
    let mut capture = bridge::Capture {
        parameter: String::new(),
        bindings: Default::default(),
        masks: Vec::new(),
        cells: Default::default(),
        unsupported: false,
        nested_closure: false,
        introspection: false,
    };
    ScopeVisitor::visit_block(block, &mut capture);
    capture.introspection
}

fn recursive_method(function: &FunctionStatement) -> bool {
    let Some(method) = function.get_name().get_method() else {
        return false;
    };
    struct Search<'a> {
        method: &'a str,
        found: bool,
    }
    impl NodeProcessor for Search<'_> {
        fn process_function_call(&mut self, call: &mut FunctionCall) {
            if call
                .get_method()
                .is_some_and(|m| m.get_name() == self.method)
                && matches!(call.get_prefix(),Prefix::Identifier(id) if id.get_name()=="self")
            {
                self.found = true;
            }
        }
    }
    let mut search = Search {
        method: method.get_name(),
        found: false,
    };
    darklua_core::process::DefaultVisitor::visit_block(
        &mut function.get_block().clone(),
        &mut search,
    );
    search.found
}

pub(crate) struct FunctionVm<'a> {
    config: &'a ObfuscationConfig,
    hardening: VmHardening,
    names: &'a mut Names,
    report: &'a mut ObfuscationReport,
    runner: String,
    bank: String,
    programs: Vec<(u32, Program)>,
    schema: Schema,
    decoder: String,
    native_formatter: String,
    environment_sensitive: bool,
}

pub(crate) struct VmVisitor;
impl NodePostVisitor<FunctionVm<'_>> for VmVisitor {
    fn visit_type_function_statement(_: &mut TypeFunctionStatement, _: &mut FunctionVm<'_>) {}
    fn visit_type(_: &mut Type, _: &mut FunctionVm<'_>) {}

    fn visit_block(block: &mut Block, vm: &mut FunctionVm<'_>) {
        if macros::is_native(block) {
            return;
        }
        for statement in block.iter_mut_statements() {
            Self::visit_statement(statement, vm);
        }
        if let Some(statement) = block.mutate_last_statement() {
            Self::visit_last_statement(statement, vm);
        }
        vm.process_after_block(block);
    }
}

impl<'a> FunctionVm<'a> {
    pub fn runner(&self) -> &str {
        &self.runner
    }
    pub fn new(
        config: &'a ObfuscationConfig,
        hardening: VmHardening,
        names: &'a mut Names,
        report: &'a mut ObfuscationReport,
        environment_sensitive: bool,
    ) -> Self {
        let runner = names.fresh();
        let bank = names.fresh();
        let schema = if config.vm_scatter_data {
            Schema::sparse(&mut names.rng)
        } else {
            Schema::new(&mut names.rng)
        };
        let decoder = if config.vm_bind_strings {
            names.fresh()
        } else {
            String::new()
        };
        let native_formatter = if config.vm_native_string_fallback {
            names.fresh()
        } else {
            String::new()
        };
        Self {
            config,
            hardening,
            names,
            report,
            runner,
            bank,
            programs: Vec::new(),
            schema,
            decoder,
            native_formatter,
            environment_sensitive,
        }
    }
    /// Protect literals without compiling or wrapping the surrounding native code.
    pub fn bind_fallback_strings(&mut self, block: &mut Block) -> Result<(), &'static str> {
        if !self.config.vm_native_string_fallback {
            return Ok(());
        }
        let id = loop {
            let id = self.names.rng.range(1, 1 << 24) as u32;
            if self.programs.iter().all(|(existing, _)| *existing != id) {
                break id;
            }
        };
        let mut program = Program::default();
        // A valid entry for legacy bound envelopes; this is never a source body.
        program.code.push(instruction::Instruction {
            op: Op::Signal,
            a: 0,
            b: 0,
            c: 0,
        });
        literals::bind_fallback_strings(
            &mut program,
            block,
            &self.bank,
            id,
            &self.decoder,
            &self.schema,
            &self.native_formatter,
        );
        if program.constants.is_empty() {
            return Ok(());
        }
        if self.config.vm_literal_programs {
            self.report.vm_literal_instructions +=
                literal_programs::prepare(&mut program, &mut self.names.rng)?;
        }
        self.report.vm_native_bound_strings += program.constants.len();
        self.report.vm_native_literal_prototypes += 1;
        self.report.vm_instructions += program.code.len();
        self.programs.push((id, program));
        Ok(())
    }
    fn compile(
        &mut self,
        block: &mut Block,
        parameters: Vec<String>,
        variadic: bool,
        preserve_signature: bool,
    ) -> Option<Expression> {
        self.compile_target(block, parameters, variadic, false, preserve_signature)
    }

    fn preserve_signature<'b>(
        &self,
        explicit_types: bool,
        mut parameters: impl Iterator<Item = &'b TypedIdentifier>,
    ) -> bool {
        !self.config.strip_types
            && (!self.config.compatibility_fallback
                || explicit_types
                || parameters.any(|parameter| parameter.get_type().is_some()))
    }
    pub fn compile_chunk(&mut self, block: &mut Block) {
        if !self.config.virtualize_chunk {
            return;
        }
        if self
            .report
            .vm_fallback_reasons
            .contains_key("environment or stack introspection")
        {
            self.report.vm_chunk_fallback =
                Some("source contains native stack/environment introspection".into());
            return;
        }
        self.compile_target(block, Vec::new(), true, true, true);
    }
    fn compile_target(
        &mut self,
        block: &mut Block,
        parameters: Vec<String>,
        variadic: bool,
        chunk: bool,
        preserve_signature: bool,
    ) -> Option<Expression> {
        let native_reason = if macros::is_native(block) {
            Some("native macro")
        } else if self.environment_sensitive {
            Some("environment or stack introspection")
        } else if self.config.compatibility_fallback && preserve_signature && !chunk {
            Some("preserved function signature")
        } else {
            None
        };
        if let Some(reason) = native_reason {
            if chunk {
                self.report.vm_chunk_fallback = Some(reason.into());
            } else {
                self.report.vm_native_functions += 1;
                *self
                    .report
                    .vm_fallback_reasons
                    .entry(reason.into())
                    .or_default() += 1;
            }
            return None;
        }
        let mut program =
            match compiler::compile(block, &parameters, self.names.fresh(), self.names.fresh()) {
                Ok(program) => program,
                Err(reason) => {
                    if chunk {
                        self.report.vm_chunk_fallback = Some(reason.to_owned());
                    } else {
                        self.report.vm_native_functions += 1;
                        *self
                            .report
                            .vm_fallback_reasons
                            .entry(reason.to_owned())
                            .or_default() += 1;
                    }
                    return None;
                }
            };
        let id = loop {
            let id = self.names.rng.range(1, 1 << 24) as u32;
            if self.programs.iter().all(|(existing, _)| *existing != id) {
                break id;
            }
        };
        if self.config.vm_bind_strings {
            literals::bind_native_strings(
                &mut program,
                &self.bank,
                id,
                &self.decoder,
                &self.schema,
            );
        }
        if self.config.vm_literal_programs {
            match literal_programs::prepare(&mut program, &mut self.names.rng) {
                Ok(count) => self.report.vm_literal_instructions += count,
                Err(reason) => {
                    if chunk {
                        self.report.vm_chunk_fallback = Some(reason.into());
                    } else {
                        self.report.vm_native_functions += 1;
                        *self
                            .report
                            .vm_fallback_reasons
                            .entry(reason.into())
                            .or_default() += 1;
                    }
                    return None;
                }
            }
        }
        let external = program.external.join(",");
        let bridged_iteration = program
            .code
            .iter()
            .any(|instruction| instruction.op == Op::GenericFor);
        let factory = format!(
            "{}({}[{id}],{{{external}}},{},{variadic},{bridged_iteration})",
            self.runner,
            self.bank,
            parameters.len()
        );
        let replacement = if preserve_signature {
            let mut args = parameters;
            if variadic {
                args.push("...".into());
            }
            *block = syntax::generated(&format!("return {factory}({})", args.join(",")));
            None
        } else {
            let expression = syntax::generated(&format!("return {factory}"));
            let Some(LastStatement::Return(ret)) = expression.get_last_statement() else {
                unreachable!()
            };
            let value = ret.iter_expressions().next().unwrap().clone();
            Some(value)
        };
        if chunk {
            self.report.vm_chunks += 1;
        } else {
            self.report.vm_functions += 1;
        }
        self.report.vm_instructions += program.code.len();
        self.report.vm_fused_instructions += program.fused;
        self.report.vm_native_bridges += program.native_bridges;
        self.report.vm_iteration_bridges += program.iteration_bridges;
        self.report.vm_closure_bridges += program.closure_bridges;
        self.report.virtualized_statements += program.statements;
        self.programs.push((id, program));
        replacement
    }

    /// Build shared immutable descriptors and a diversified interpreter, separately
    /// so literal protection can process data without recursively virtualizing helpers.
    pub fn finish(self) -> (Block, Block) {
        if self.programs.is_empty() {
            return (Block::default(), Block::default());
        }
        let ops: BTreeSet<_> = self
            .programs
            .iter()
            .flat_map(|(_, p)| p.code.iter().map(|i| i.op.clone()))
            .collect();
        let aliases = self.hardening.opcode_aliases();
        let mut taken = BTreeSet::new();
        let mut codes = BTreeMap::<Op, Vec<u32>>::new();
        for op in ops {
            let mut ids = Vec::new();
            let mut roles = BTreeSet::new();
            for _ in 0..aliases {
                let id = loop {
                    let id = self.names.rng.range(257, 65536) as u32;
                    if !taken.contains(&id) && !roles.contains(&(id % 6)) {
                        taken.insert(id);
                        roles.insert(id % 6);
                        break id;
                    }
                };
                ids.push(id);
            }
            codes.insert(op, ids);
        }
        self.report.vm_opcode_variants += taken.len();
        let mut bank = Vec::with_capacity(self.programs.len());
        for (id, program) in &self.programs {
            let values = encoding::descriptor(
                program,
                &codes,
                self.config.vm_pack_bytecode,
                self.config.vm_bind_strings,
                &mut self.names.rng,
            );
            if self.config.vm_bind_strings {
                let bound = program
                    .constants
                    .iter()
                    .filter(|value| matches!(value, Expression::String(_)))
                    .count();
                self.report.vm_bound_strings += bound;
                if self.config.anti_tamper {
                    self.report.integrity_checks += bound;
                }
            }
            let fields = values
                .into_iter()
                .map(|(field, value)| {
                    TableIndexEntry::new(self.schema.slot(field) as f64, value).into()
                })
                .collect();
            bank.push(TableIndexEntry::new(*id as f64, TableExpression::new(fields)).into());
            if self.config.anti_tamper {
                self.report.integrity_checks += program.code.len();
            }
        }
        let bank = if self.config.vm_scatter_data {
            scatter::emit(
                &self.bank,
                TableExpression::new(bank),
                self.names,
                self.report,
            )
        } else {
            Block::from(
                VariableAssignment::from_variable(self.bank.as_str())
                    .with_value(TableExpression::new(bank)),
            )
        };
        let runtime = runtime(
            &self.runner,
            &self.schema,
            &codes,
            self.config,
            self.hardening,
            &self.decoder,
        );
        let runtime = if self.config.vm_native_string_fallback {
            format!("local {}=string.format;{runtime}", self.native_formatter)
        } else {
            runtime
        };
        let mut runtime = syntax::generated(&runtime);
        let mut renamer = Renamer::new(self.names);
        renamer.preserve_name(&self.runner);
        if self.config.vm_bind_strings {
            renamer.preserve_name(&self.decoder);
        }
        if self.config.vm_native_string_fallback {
            renamer.preserve_name(&self.native_formatter);
        }
        ScopeVisitor::visit_block(&mut runtime, &mut renamer);
        (bank, runtime)
    }
}

impl NodeProcessor for FunctionVm<'_> {}
impl NodePostProcessor for FunctionVm<'_> {
    fn process_after_expression(&mut self, expression: &mut Expression) {
        if let Expression::Function(function) = expression {
            let preserve_signature = self.preserve_signature(
                function.has_return_type()
                    || function.has_variadic_type()
                    || function.get_generic_parameters().is_some(),
                function.iter_parameters(),
            );
            let parameters = function
                .iter_parameters()
                .map(|p| p.get_name().to_owned())
                .collect();
            let variadic = function.is_variadic();
            if let Some(factory) = self.compile(
                function.mutate_block(),
                parameters,
                variadic,
                preserve_signature,
            ) {
                *expression = factory;
            }
        }
    }
    fn process_after_block(&mut self, block: &mut Block) {
        let mut output = Vec::new();
        for statement in block.take_statements() {
            match statement {
                Statement::LocalFunction(mut function) => {
                    let preserve_signature = self.preserve_signature(
                        function.has_return_type()
                            || function.has_variadic_type()
                            || function.get_generic_parameters().is_some(),
                        function.iter_parameters(),
                    );
                    let parameters = function
                        .iter_parameters()
                        .map(|p| p.get_name().to_owned())
                        .collect();
                    let variadic = function.is_variadic();
                    if let Some(factory) = self.compile(
                        function.mutate_block(),
                        parameters,
                        variadic,
                        preserve_signature,
                    ) {
                        let name = function.get_name().to_owned();
                        output.push(VariableAssignment::from_variable(name.as_str()).into());
                        output.push(
                            AssignStatement::new(vec![Variable::new(name)], vec![factory]).into(),
                        );
                    } else {
                        output.push(Statement::LocalFunction(function));
                    }
                }
                Statement::Function(mut function) => {
                    if !self.environment_sensitive && recursive_method(&function) {
                        self.report.vm_native_functions += 1;
                        *self
                            .report
                            .vm_fallback_reasons
                            .entry("recursive native method calls".into())
                            .or_default() += 1;
                        output.push(Statement::Function(function));
                    } else if self.preserve_signature(
                        function.has_return_type()
                            || function.has_variadic_type()
                            || function.get_generic_parameters().is_some(),
                        function.iter_parameters(),
                    ) {
                        let mut parameters = Vec::new();
                        if function.get_name().has_method() {
                            parameters.push("self".into());
                        }
                        parameters
                            .extend(function.iter_parameters().map(|p| p.get_name().to_owned()));
                        let variadic = function.is_variadic();
                        self.compile(function.mutate_block(), parameters, variadic, true);
                        output.push(Statement::Function(function));
                    } else {
                        let mut converted = Block::from(Statement::Function(function));
                        let resources = Resources::from_memory();
                        let context = ContextBuilder::new("function.luau", &resources, "").build();
                        ConvertFunctionToAssign::default()
                            .flawless_process(&mut converted, &context);
                        for mut statement in converted.take_statements() {
                            if let Statement::Assign(assignment) = &mut statement {
                                for value in assignment.iter_mut_values() {
                                    self.process_after_expression(value);
                                }
                            }
                            output.push(statement);
                        }
                    }
                }
                other => output.push(other),
            }
        }
        block.set_statements(output);
    }
}
