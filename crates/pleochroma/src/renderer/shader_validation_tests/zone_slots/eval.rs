//! Runs a slot total of a validated unit on the CPU, for the few statements and operators those
//! two functions are written with.

use naga::{
    BinaryOperator, Block, Expression, Function, Handle, Literal, MathFunction, Module, Statement,
};

use super::super::zone_ir::path_of;

/// The most passes a loop may make before the run is given up.
const PASSES: usize = 64;

#[derive(Clone, Copy, Debug)]
enum Value {
    Float(f32),
    Uint(u32),
    Bool(bool),
}

impl Value {
    fn float(self) -> f32 {
        match self {
            Self::Float(value) => value,
            other => panic!("{other:?} is no float"),
        }
    }

    fn uint(self) -> u32 {
        match self {
            Self::Uint(value) => value,
            other => panic!("{other:?} is no unsigned integer"),
        }
    }

    fn of(literal: Literal) -> Self {
        match literal {
            Literal::F32(value) => Self::Float(value),
            Literal::U32(value) => Self::Uint(value),
            other => panic!("unexpected literal {other:?}"),
        }
    }
}

enum Flow {
    Next,
    Break,
    Return(f32),
}

struct Run<'a> {
    module: &'a Module,
    function: &'a Function,
    /// The one scalar argument a total takes, the channel.
    channel: u32,
    /// The value of element `index` of the array or member at `path`.
    memory: &'a dyn Fn(&str, u32) -> f32,
    locals: Vec<Value>,
}

impl Run<'_> {
    fn path(&self, expression: Handle<Expression>) -> String {
        path_of(self.module, self.function, expression)
            .expect("a read of named memory")
            .1
    }

    fn load(&self, pointer: Handle<Expression>) -> Value {
        match self.function.expressions[pointer] {
            Expression::LocalVariable(local) => self.locals[local.index()],
            Expression::Access { base, index } => Value::Float((self.memory)(
                &self.path(base),
                self.value(index).uint(),
            )),
            Expression::AccessIndex { base, index } => {
                Value::Float((self.memory)(&self.path(base), index))
            }
            ref other => panic!("unexpected load of {other:?}"),
        }
    }

    fn value(&self, expression: Handle<Expression>) -> Value {
        match self.function.expressions[expression] {
            Expression::Literal(literal) => Value::of(literal),
            Expression::Constant(constant) => {
                let init = self.module.constants[constant].init;
                match self.module.global_expressions[init] {
                    Expression::Literal(literal) => Value::of(literal),
                    ref other => panic!("unexpected constant {other:?}"),
                }
            }
            Expression::FunctionArgument(_) => Value::Uint(self.channel),
            Expression::Load { pointer } => self.load(pointer),
            Expression::AccessIndex { .. } => {
                Value::Float((self.memory)(&self.path(expression), 0))
            }
            Expression::Access { base, index } => Value::Float((self.memory)(
                &self.path(base),
                self.value(index).uint(),
            )),
            Expression::Binary { op, left, right } => {
                Self::binary(op, self.value(left), self.value(right))
            }
            Expression::Math {
                fun: MathFunction::Fma,
                arg,
                arg1: Some(second),
                arg2: Some(third),
                ..
            } => Value::Float(self.value(arg).float().mul_add(
                self.value(second).float(),
                self.value(third).float(),
            )),
            ref other => panic!("unexpected expression {other:?}"),
        }
    }

    fn binary(op: BinaryOperator, left: Value, right: Value) -> Value {
        match (op, left, right) {
            (BinaryOperator::Add, Value::Float(a), Value::Float(b)) => Value::Float(a + b),
            (BinaryOperator::Multiply, Value::Float(a), Value::Float(b)) => Value::Float(a * b),
            (BinaryOperator::Add, Value::Uint(a), Value::Uint(b)) => Value::Uint(a + b),
            (BinaryOperator::Subtract, Value::Uint(a), Value::Uint(b)) => {
                Value::Uint(a.wrapping_sub(b))
            }
            (BinaryOperator::Multiply, Value::Uint(a), Value::Uint(b)) => Value::Uint(a * b),
            (BinaryOperator::Less, Value::Uint(a), Value::Uint(b)) => Value::Bool(a < b),
            (BinaryOperator::Greater, Value::Uint(a), Value::Uint(b)) => Value::Bool(a > b),
            other => panic!("unexpected operation {other:?}"),
        }
    }

    fn block(&mut self, block: &Block) -> Flow {
        for statement in block {
            let flow = self.statement(statement);
            if !matches!(flow, Flow::Next) {
                return flow;
            }
        }
        Flow::Next
    }

    fn statement(&mut self, statement: &Statement) -> Flow {
        match *statement {
            Statement::Emit(_) => Flow::Next,
            Statement::Block(ref inner) => self.block(inner),
            Statement::Break => Flow::Break,
            Statement::Return { value: Some(value) } => Flow::Return(self.value(value).float()),
            Statement::Store { pointer, value } => {
                let Expression::LocalVariable(local) = self.function.expressions[pointer] else {
                    panic!("a total stores to its locals only");
                };
                self.locals[local.index()] = self.value(value);
                Flow::Next
            }
            Statement::If {
                condition,
                ref accept,
                ref reject,
            } => match self.value(condition) {
                Value::Bool(true) => self.block(accept),
                Value::Bool(false) => self.block(reject),
                other => panic!("{other:?} is no condition"),
            },
            Statement::Loop {
                ref body,
                ref continuing,
                ..
            } => {
                for _ in 0..PASSES {
                    match self.block(body) {
                        Flow::Next => {}
                        Flow::Break => return Flow::Next,
                        done @ Flow::Return(_) => return done,
                    }
                    let _ = self.block(continuing);
                }
                panic!("the loop does not end");
            }
            ref other => panic!("unexpected statement {other:?}"),
        }
    }
}

/// What `function` returns for the channel `channel` over `memory`.
pub(super) fn total(
    module: &Module,
    function: &Function,
    channel: u32,
    memory: &dyn Fn(&str, u32) -> f32,
) -> f32 {
    let mut run = Run {
        module,
        function,
        channel,
        memory,
        locals: Vec::new(),
    };
    run.locals = function
        .local_variables
        .iter()
        .map(|(_, local)| local.init.map_or(Value::Float(0.0), |init| run.value(init)))
        .collect();
    match run.block(&function.body) {
        Flow::Return(value) => value,
        Flow::Next | Flow::Break => panic!("the function returned nothing"),
    }
}
