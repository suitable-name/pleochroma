//! Shared, immutable Naga IR for shader tests. The diagnostic label does not affect validation.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use naga::{
    Expression, Module, Statement, TypeInner,
    front::wgsl,
    valid::{Capabilities, ModuleInfo, ValidationFlags, Validator},
};

pub type ValidatedModule = Arc<(Module, ModuleInfo)>;
type Validation = Result<ValidatedModule, Arc<str>>;
type Slot = Arc<OnceLock<Validation>>;

#[derive(Default)]
struct ModuleCache {
    sources: Mutex<HashMap<u64, HashMap<Arc<str>, Slot>>>,
    parses: AtomicUsize,
    validations: AtomicUsize,
}

impl ModuleCache {
    fn get(&self, source: &str, capabilities: Capabilities) -> Validation {
        let slot = {
            let mut guard = self.sources.lock().expect("shader cache lock");
            let sources = guard.entry(capabilities.bits()).or_default();
            let found = sources.get(source).map(Arc::clone);
            let slot = found.unwrap_or_else(|| {
                let slot = Arc::new(OnceLock::new());
                sources.insert(Arc::from(source), Arc::clone(&slot));
                slot
            });
            drop(guard);
            slot
        };
        slot.get_or_init(|| {
            self.parses.fetch_add(1, Ordering::Relaxed);
            let module = wgsl::parse_str(source)
                .map_err(|error| Arc::<str>::from(error.emit_to_string(source)))?;
            self.validations.fetch_add(1, Ordering::Relaxed);
            let info = Validator::new(ValidationFlags::all(), capabilities)
                .validate(&module)
                .map_err(|error| Arc::<str>::from(error.emit_to_string(source)))?;
            Ok(Arc::new((module, info)))
        })
        .clone()
    }
}

/// Visits statements in lexical order, including nested control flow.
pub fn visit_statements(block: &naga::Block, visit: &mut impl FnMut(&naga::Statement)) {
    use naga::Statement;
    for statement in block {
        visit(statement);
        match statement {
            Statement::Block(body) => visit_statements(body, visit),
            Statement::If { accept, reject, .. } => {
                visit_statements(accept, visit);
                visit_statements(reject, visit);
            }
            Statement::Switch { cases, .. } => {
                for case in cases {
                    visit_statements(&case.body, visit);
                }
            }
            Statement::Loop {
                body, continuing, ..
            } => {
                visit_statements(body, visit);
                visit_statements(continuing, visit);
            }
            _ => {}
        }
    }
}

static MODULES: LazyLock<ModuleCache> = LazyLock::new(ModuleCache::default);

pub fn checked(
    name: &str,
    source: &str,
    capabilities: Capabilities,
) -> Result<ValidatedModule, String> {
    MODULES
        .get(source, capabilities)
        .map_err(|error| format!("{name}: {error}"))
}

pub fn validated(name: &str, source: &str) -> ValidatedModule {
    checked(name, source, super::device_capabilities()).unwrap_or_else(|error| panic!("{error}"))
}

/// What a declaration is, in the IR of a validated unit.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SymbolKind {
    Function,
    Entry,
    Struct,
    Constant,
    Override,
    Variable,
    /// A type alias; naga resolves aliases while lowering, so only a source scan names one.
    Alias,
}

/// The declarations of one unit, read from its validated Naga IR (never
/// from the text), and the symbols each entry point reaches. Two units that declare the same name
/// have separate indexes, so a rule is checked per (unit, entry, symbol).
pub struct DeclarationIndex {
    unit: String,
    declared: BTreeSet<(SymbolKind, String)>,
    reached: BTreeSet<(String, SymbolKind, String)>,
}

impl DeclarationIndex {
    fn new(unit: &str, module: &Module) -> Self {
        let mut declared = BTreeSet::new();
        let mut add = |kind: SymbolKind, name: &Option<String>| {
            if let Some(name) = name {
                declared.insert((kind, name.clone()));
            }
        };
        for (_, function) in module.functions.iter() {
            add(SymbolKind::Function, &function.name);
        }
        for entry in &module.entry_points {
            add(SymbolKind::Entry, &Some(entry.name.clone()));
        }
        for (_, constant) in module.constants.iter() {
            add(SymbolKind::Constant, &constant.name);
        }
        for (_, item) in module.overrides.iter() {
            add(SymbolKind::Override, &item.name);
        }
        for (_, global) in module.global_variables.iter() {
            add(SymbolKind::Variable, &global.name);
        }
        for (_, ty) in module.types.iter() {
            if matches!(ty.inner, TypeInner::Struct { .. }) {
                add(SymbolKind::Struct, &ty.name);
            }
        }
        let mut reached = BTreeSet::new();
        for entry in &module.entry_points {
            let mut seen = BTreeSet::new();
            reach(
                module,
                &entry.function,
                &entry.name,
                &mut seen,
                &mut reached,
            );
        }
        Self {
            unit: unit.to_owned(),
            declared,
            reached,
        }
    }

    /// The unit this index describes.
    pub(crate) fn unit(&self) -> &str {
        &self.unit
    }

    /// Every declaration of the unit, as `(kind, name)`.
    pub(crate) fn declarations(&self) -> impl Iterator<Item = (SymbolKind, &str)> {
        self.declared
            .iter()
            .map(|(kind, name)| (*kind, name.as_str()))
    }

    /// Whether the unit declares `symbol` as a `kind`.
    pub(crate) fn declares(&self, kind: SymbolKind, symbol: &str) -> bool {
        self.declared.contains(&(kind, symbol.to_owned()))
    }

    /// Whether the unit declares a function or an entry point called `symbol`.
    pub(crate) fn declares_callable(&self, symbol: &str) -> bool {
        self.declares(SymbolKind::Function, symbol) || self.declares(SymbolKind::Entry, symbol)
    }

    /// Whether the unit declares `symbol` as anything.
    pub(crate) fn declares_any(&self, symbol: &str) -> bool {
        self.declared.iter().any(|(_, name)| name == symbol)
    }

    /// Whether the entry point `entry` reaches `symbol` as a `kind` (through its own body or any
    /// function it calls).
    pub(crate) fn entry_reaches(&self, entry: &str, kind: SymbolKind, symbol: &str) -> bool {
        self.reached
            .contains(&(entry.to_owned(), kind, symbol.to_owned()))
    }

    /// Whether any entry point of the unit reaches `symbol` as a `kind`.
    pub(crate) fn is_reached(&self, kind: SymbolKind, symbol: &str) -> bool {
        self.reached
            .iter()
            .any(|(_, k, name)| *k == kind && name == symbol)
    }
}

/// Records every named symbol `function` uses, and follows its calls once each.
fn reach(
    module: &Module,
    function: &naga::Function,
    entry: &str,
    seen: &mut BTreeSet<usize>,
    reached: &mut BTreeSet<(String, SymbolKind, String)>,
) {
    fn note(
        reached: &mut BTreeSet<(String, SymbolKind, String)>,
        entry: &str,
        kind: SymbolKind,
        name: Option<&str>,
    ) {
        if let Some(name) = name {
            reached.insert((entry.to_owned(), kind, name.to_owned()));
        }
    }
    for (_, expression) in function.expressions.iter() {
        match expression {
            Expression::GlobalVariable(handle) => {
                note(
                    reached,
                    entry,
                    SymbolKind::Variable,
                    module.global_variables[*handle].name.as_deref(),
                );
            }
            Expression::Constant(handle) => {
                note(
                    reached,
                    entry,
                    SymbolKind::Constant,
                    module.constants[*handle].name.as_deref(),
                );
            }
            Expression::Override(handle) => {
                note(
                    reached,
                    entry,
                    SymbolKind::Override,
                    module.overrides[*handle].name.as_deref(),
                );
            }
            _ => {}
        }
    }
    let mut callees = Vec::new();
    visit_statements(&function.body, &mut |statement| {
        if let Statement::Call {
            function: callee, ..
        } = statement
        {
            callees.push(*callee);
        }
    });
    for callee in callees {
        let target = &module.functions[callee];
        note(reached, entry, SymbolKind::Function, target.name.as_deref());
        if seen.insert(callee.index()) {
            reach(module, target, entry, seen, reached);
        }
    }
}

/// The declaration index of a unit, built from its cached validated module (parsed and validated
/// once per exact source, like every other shader test).
pub fn declaration_index(unit: &str, source: &str) -> DeclarationIndex {
    let module = validated(unit, source);
    DeclarationIndex::new(unit, &module.0)
}

/// Two units both declaring `const PI`, one using it. Deleting the
/// declaration from one unit changes that unit's index only, a comment-only edit changes neither,
/// and the entry that uses the constant reaches it while the other unit's entry does not.
#[test]
fn the_declaration_index_is_per_unit_and_entry_and_ignores_comments() {
    let using = "const PI = 3u; var<private> sink: u32; @compute @workgroup_size(1) fn main() { sink = PI; }";
    let idle = "const PI = 3u; @compute @workgroup_size(1) fn main() {}";
    let deleted = "var<private> sink: u32; @compute @workgroup_size(1) fn main() { sink = 3u; }";
    let commented = format!("/* PI is documented here */ // const PI\n{using}");

    let using_index = declaration_index("using.wgsl", using);
    let idle_index = declaration_index("idle.wgsl", idle);
    assert!(using_index.declares(SymbolKind::Constant, "PI"));
    assert!(idle_index.declares(SymbolKind::Constant, "PI"));
    assert!(using_index.entry_reaches("main", SymbolKind::Constant, "PI"));
    assert!(!idle_index.entry_reaches("main", SymbolKind::Constant, "PI"));
    assert!(using_index.is_reached(SymbolKind::Variable, "sink"));
    assert_eq!(using_index.unit(), "using.wgsl");

    let deleted_index = declaration_index("deleted.wgsl", deleted);
    assert!(
        !deleted_index.declares_any("PI"),
        "the deleted declaration is gone from its unit"
    );
    assert!(
        idle_index.declares_any("PI"),
        "the other unit still declares it"
    );

    let commented_index = declaration_index("commented.wgsl", &commented);
    assert!(commented_index.declares(SymbolKind::Constant, "PI"));
    assert!(commented_index.entry_reaches("main", SymbolKind::Constant, "PI"));
    assert!(commented_index.declares_callable("main"));
}

/// The cache's counters: `(parses, validations, slots)`. A slot is inserted before its parse, so
/// `validations <= parses <= slots` holds at every moment.
pub fn cache_stats() -> (usize, usize, usize) {
    let slots = MODULES
        .sources
        .lock()
        .expect("shader cache lock")
        .values()
        .map(HashMap::len)
        .sum();
    (
        MODULES.parses.load(Ordering::Relaxed),
        MODULES.validations.load(Ordering::Relaxed),
        slots,
    )
}

/// How many capability sets hold a slot for exactly `source`.
pub fn slots_of(source: &str) -> usize {
    MODULES
        .sources
        .lock()
        .expect("shader cache lock")
        .values()
        .filter(|sources| sources.contains_key(source))
        .count()
}

/// Every route a rule suite takes to a unit (`validated`, `checked`, the
/// declaration index) lands on the one slot of its exact source, so a unit is parsed and
/// validated once across all suites, and the counters never run ahead of the slots.
#[test]
fn every_route_to_a_unit_shares_one_parse_and_one_validation() {
    let source = "@compute @workgroup_size(1) fn route_probe() {} // route-probe-unit";
    let first = validated("route a", source);
    let second = checked("route b", source, super::device_capabilities()).expect("validates");
    let _ = declaration_index("route c", source);
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(
        slots_of(source),
        1,
        "one slot for the source under one capability set"
    );
    let (parses, validations, slots) = cache_stats();
    assert!(
        validations <= parses && parses <= slots,
        "{validations} {parses} {slots}"
    );
}

#[test]
fn parses_and_validates_once_per_exact_source_and_capabilities() {
    let cache = ModuleCache::default();
    let source = "const PI = 3u; @compute @workgroup_size(1) fn main() { _ = PI; }";
    let commented = format!("/* formatting only */{source}");
    let other = source.replace("3u", "4u");
    let caps = Capabilities::empty();
    let original = cache.get(source, caps).expect("first input validates");

    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let duplicate = cache.get(source, caps).expect("same input validates");
                assert!(Arc::ptr_eq(&original, &duplicate));
            });
        }
    });
    let count = || {
        (
            cache.parses.load(Ordering::Relaxed),
            cache.validations.load(Ordering::Relaxed),
        )
    };
    assert_eq!(count(), (1, 1));
    for (input, config) in [
        (other.as_str(), caps),
        (commented.as_str(), caps),
        (source, Capabilities::all()),
    ] {
        let distinct = cache.get(input, config).expect("distinct input validates");
        assert!(!Arc::ptr_eq(&original, &distinct));
        assert!(Arc::ptr_eq(
            &distinct,
            &cache.get(input, config).expect("cache hit")
        ));
    }
    assert_eq!(count(), (4, 4));
}
