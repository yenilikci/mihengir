//! The nesting scan against the parser, on random sources.

use proptest::prelude::*;
use starlark_syntax::syntax::AstModule;
use starlark_syntax::syntax::ast::{
    AssignTarget, AstAssignTarget, AstExpr, AstStmt, Clause, Expr, Stmt,
};
use starlark_syntax::syntax::uniplate::Visit;

use crate::eval::DIALECT;
use crate::scan::scan;

/// Writes a source that parses. Each choice takes one byte, and zeros make
/// the simplest source, so the source ends soon after the bytes do.
struct Writer<'a> {
    choices: std::slice::Iter<'a, u8>,
    source: String,
    /// How many more expressions may nest in each other. Beyond that, each
    /// one is a number.
    expressions: usize,
}

/// The binary operators, from the weakest. `not` lies between `and` and the
/// comparisons, which do not chain.
const OPERATORS: &[&[&str]] = &[
    &[" or "],
    &[" and "],
    &[" == ", " < ", " in ", " not in "],
    &["|"],
    &["^"],
    &["&"],
    &["<<", ">>"],
    &["+", "-", " +\\\r\n "],
    &["*", "/", "//", "%"],
];
const COMPARISON: usize = 2;

impl Writer<'_> {
    fn pick(&mut self, options: usize) -> usize {
        usize::from(self.choices.next().copied().unwrap_or(0)) % options
    }

    fn one_of(&mut self, options: &[&str]) {
        let text = options[self.pick(options.len())];
        self.source.push_str(text);
    }

    fn put(&mut self, text: &str) {
        self.source.push_str(text);
    }

    /// Mostly none or a few, and now and then many.
    fn count(&mut self) -> usize {
        match self.pick(16) {
            0..=7 => 0,
            15 => self.pick(80),
            n => n - 7,
        }
    }

    /// `item`s with commas between them and perhaps one behind them.
    fn items(&mut self, at_least: usize, item: fn(&mut Self)) {
        let count = at_least + self.count();
        for _ in 0..count {
            item(self);
            self.one_of(&[", ", ",\n"]);
        }
        if count == 0 || self.pick(2) == 0 {
            item(self);
        }
    }

    /// Writes an expression, unless no more may nest.
    fn nest(&mut self, expression: fn(&mut Self)) {
        if self.expressions == 0 {
            return self.put("1");
        }
        self.expressions -= 1;
        expression(self);
        self.expressions += 1;
    }

    fn test(&mut self) {
        self.nest(Self::any_test);
    }

    /// An expression that is not a bare `lambda` or `if`.
    fn operand(&mut self) {
        self.nest(|writer| writer.binary(0));
    }

    fn any_test(&mut self) {
        match self.pick(8) {
            6 => {
                self.binary(0);
                self.put(" if ");
                self.binary(0);
                self.put(" else ");
                self.test();
            }
            7 => {
                self.one_of(&[
                    "lambda: ",
                    "lambda a, b: ",
                    "lambda a, *b, **c: ",
                    "lambda a=",
                ]);
                if self.source.ends_with('=') {
                    self.test();
                    self.put(", b=2: ");
                }
                self.test();
            }
            _ => self.binary(0),
        }
    }

    fn binary(&mut self, level: usize) {
        let Some(operators) = OPERATORS.get(level) else {
            return self.unary();
        };
        if level == COMPARISON {
            for _ in 0..self.count() {
                self.put("not ");
            }
        }
        self.binary(level + 1);
        let count = if level == COMPARISON {
            self.pick(8) / 7
        } else {
            self.count() * (self.pick(4) / 3)
        };
        for _ in 0..count {
            self.one_of(operators);
            self.binary(level + 1);
        }
    }

    fn unary(&mut self) {
        for _ in 0..self.count() {
            self.one_of(&["-", "+", "~"]);
        }
        self.atom();
        for _ in 0..self.count() {
            self.suffix();
        }
    }

    fn suffix(&mut self) {
        match self.pick(8) {
            0 => self.put(".a"),
            1 => self.put("()"),
            2 => self.put("[1]"),
            3 => {
                self.put("(");
                self.items(0, Self::test);
                self.put(")");
            }
            4 => {
                self.put("(y, a=");
                self.test();
                self.put(", *");
                self.test();
                self.put(", **");
                self.test();
                self.put(")");
            }
            5 => {
                self.put("[");
                self.test();
                self.put("]");
            }
            6 => {
                self.put("[");
                self.test();
                self.put(", ");
                self.test();
                self.put("]");
            }
            _ => {
                self.put("[");
                self.test();
                self.put(":");
                self.test();
                self.put(":");
                self.test();
                self.put("]");
            }
        }
    }

    fn pair(&mut self) {
        self.test();
        self.put(": ");
        self.test();
    }

    fn atom(&mut self) {
        match self.pick(12) {
            0..=3 => self.one_of(&["1 ", "y", "'(['", "2.5 ", "[]", "()", "{}"]),
            4 | 5 => {
                self.put("(");
                self.test();
                self.put(")");
            }
            6 => {
                self.put("(");
                self.items(1, Self::test);
                self.put(")");
            }
            7 => {
                self.put("[");
                self.items(0, Self::test);
                self.put("]");
            }
            8 => {
                self.put("{");
                self.items(0, Self::pair);
                self.put("}");
            }
            9 => {
                self.put("[");
                self.test();
                self.clauses();
                self.put("]");
            }
            10 => {
                self.put("{");
                self.pair();
                self.clauses();
                self.put("}");
            }
            _ => {
                self.put("f\"\"\"");
                for _ in 0..=self.count() {
                    if self.pick(2) == 0 {
                        self.put("{ ");
                        self.test();
                        self.put(" }");
                    } else {
                        self.put("({(");
                        self.test();
                        self.put(")!r}");
                    }
                }
                self.put("\"\"\"");
            }
        }
    }

    fn clauses(&mut self) {
        for _ in 0..=self.count() {
            self.put(" for ");
            self.targets();
            self.put(" in ");
            self.operand();
            for _ in 0..self.count() {
                self.put(" if ");
                self.operand();
            }
        }
    }

    fn target(&mut self) {
        match self.pick(8) {
            5 => {
                self.atom_in_parens();
                self.put(".a");
            }
            6 => {
                self.atom_in_parens();
                self.put("[");
                self.test();
                self.put("]");
            }
            7 => {
                self.put("(");
                self.items(1, Self::target);
                self.put(")");
            }
            _ => self.put("x"),
        }
    }

    fn atom_in_parens(&mut self) {
        self.put("(");
        self.test();
        self.put(")");
    }

    /// Targets without brackets, which cannot hold a line break.
    fn targets(&mut self) {
        self.target();
        for _ in 0..self.count() {
            self.put(", ");
            self.target();
        }
    }

    fn tests(&mut self) {
        self.test();
        for _ in 0..self.count() {
            self.put(", ");
            self.test();
        }
    }

    fn small_statement(&mut self) {
        match self.pick(5) {
            0 => {
                self.put("x = ");
                self.test();
            }
            1 => {
                self.targets();
                self.put(" = ");
                self.tests();
            }
            2 => {
                self.put("x += ");
                self.tests();
            }
            3 => self.test(),
            _ => self.put("pass"),
        }
    }

    fn line(&mut self) {
        self.small_statement();
        for _ in 0..self.count() {
            self.put("; ");
            self.small_statement();
        }
        self.one_of(&["\n", ";\n", " # (\n", "\r\n"]);
    }

    fn suite(&mut self, indent: usize) {
        self.put(":");
        if self.pick(2) == 0 {
            self.put(" ");
            self.line();
        } else {
            self.put("\n");
            for _ in 0..=self.count() {
                self.statement(indent + 1);
            }
        }
    }

    fn statement(&mut self, indent: usize) {
        let margin = " ".repeat(indent);
        self.put(&margin);
        match self.pick(8) {
            5 => {
                self.put("if ");
                self.test();
                self.suite(indent);
                for _ in 0..self.count() {
                    self.put(&margin);
                    self.put("elif ");
                    self.test();
                    self.suite(indent);
                }
                if self.pick(2) == 1 {
                    self.put(&margin);
                    self.put("else");
                    self.suite(indent);
                }
            }
            6 => {
                self.put("for ");
                self.targets();
                self.put(" in ");
                self.test();
                self.suite(indent);
            }
            7 => {
                self.put("def f(a, b=");
                self.test();
                self.put(", *c)");
                self.suite(indent);
            }
            _ => self.line(),
        }
    }
}

/// The number of nodes from the statement down to its deepest part.
fn statement_depth(statement: &AstStmt) -> usize {
    let mut deepest = match &**statement {
        Stmt::Assign(assign) => target_depth(&assign.lhs),
        Stmt::For(for_) => target_depth(&for_.var),
        _ => 0,
    };
    statement.visit_children(|child| {
        deepest = deepest.max(match child {
            Visit::Stmt(statement) => statement_depth(statement),
            Visit::Expr(expression) => expression_depth(expression),
        });
    });
    1 + deepest
}

fn expression_depth(expression: &AstExpr) -> usize {
    let mut deepest = 0;
    expression.visit_expr(|child| deepest = deepest.max(expression_depth(child)));
    if let Expr::ListComprehension(_, first, rest) | Expr::DictComprehension(_, first, rest) =
        &**expression
    {
        // The tree holds the clauses side by side, but the compiler nests
        // each `for` in the one before it, and the element in the last one.
        let loops =
            std::iter::once(&**first).chain(rest.iter().filter_map(|clause| match clause {
                Clause::For(for_) => Some(for_),
                Clause::If(_) => None,
            }));
        for for_ in loops.clone() {
            deepest = deepest.max(target_depth(&for_.var));
        }
        deepest += loops.count();
    }
    1 + deepest
}

fn target_depth(target: &AstAssignTarget) -> usize {
    1 + match &**target {
        AssignTarget::Tuple(parts) => parts.iter().map(target_depth).max().unwrap_or(0),
        AssignTarget::Index(parts) => expression_depth(&parts.0).max(expression_depth(&parts.1)),
        AssignTarget::Dot(object, _) => expression_depth(object),
        AssignTarget::Identifier(_) => 0,
    }
}

/// The depth of the syntax tree, on a stack that is large enough for it.
fn tree_depth(source: &str) -> Result<usize, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn_scoped(scope, || {
                AstModule::parse("random.star", source.to_owned(), &DIALECT)
                    .map(|module| statement_depth(module.statement()))
                    .map_err(|error| error.to_string())
            })
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "the parser panicked".to_owned())?
    })
}

/// Few different choices for each source. With all of them at once, every
/// source nests in many ways, and the scan's surplus in one hides what it
/// misses in another.
fn choices() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 1..6)
        .prop_flat_map(|few| prop::collection::vec(prop::sample::select(few), 1..400))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(5000))]

    /// The syntax tree does not show brackets that only group, so this does
    /// not check that they count.
    #[test]
    fn the_scan_never_counts_less_than_the_depth_of_the_tree(choices in choices(), expressions in prop::sample::select(vec![0, 1, 2, 4, usize::MAX])) {
        let mut writer = Writer { choices: choices.iter(), source: String::new(), expressions  };
        while !writer.choices.as_slice().is_empty() {
            writer.statement(0);
        }
        let source = writer.source;
        let depth = tree_depth(&source).map_err(TestCaseError::fail)?;
        prop_assert!(
            scan("random.star", &source, &DIALECT, depth - 1).too_deep_at.is_some(),
            "the tree is {depth} deep, and the scan counts less:\n{source}"
        );
    }
}
