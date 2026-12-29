//! Symbols, and the parts of a program that each one belongs to. From ACME's `symbol.c`,
//! `section.c` and `alu.c`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use super::{Location, Zone};
use crate::Value;
use crate::value::Number;

/// How deeply the lists in a symbol can nest. ACME has no limit.
const MAX_LIST_DEPTH: usize = 100;

/// A number for a zone or a macro call, or for the code between two labels.
pub(super) type ScopeId = u32;

/// The scope of a name without a `.` or `@`.
const GLOBAL: ScopeId = 0;

/// The scopes of the names that start with `.` and `@`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Section {
    local: ScopeId,
    cheap: ScopeId,
}

/// An offset that `!pseudopc` adds, inside the ones around it.
#[derive(Debug)]
pub(super) struct PseudoPc {
    pub(super) outer: Option<Rc<Self>>,
    pub(super) offset: i32,
}

/// Which symbol it is, in [`Symbols::all`]. Two names can be the same symbol, because a macro
/// can have a parameter that starts with `~`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SymbolId(usize);

#[derive(Debug, Default)]
struct Symbol {
    /// Nothing if the program has named the symbol, but neither read it nor set it.
    value: Option<Value>,
    was_read: bool,
    pseudopc: Option<Rc<PseudoPc>>,
    definition: Option<Location>,
    pass: usize,
}

/// What a new value for a symbol can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    /// Nothing. The symbol keeps the value that it has.
    Nothing,
    /// The value, but a number must stay a number.
    Value,
    /// Anything.
    Anything,
}

/// Why a symbol cannot have a value.
#[derive(Debug)]
pub(super) enum NotSet {
    /// It has another value, from this place.
    Defined(Option<Location>),
    /// The program has used it already, with another size.
    TooLate,
    /// Only numbers have a size.
    SizeOfOther,
    /// Its lists nest too deeply.
    TooDeep,
}

#[derive(Debug)]
pub(super) struct Symbols {
    names: HashMap<(ScopeId, String), SymbolId>,
    all: Vec<Symbol>,
    /// How many labels with one, two or more pluses each scope has had.
    forward: HashMap<(ScopeId, usize), u32>,
    pub(super) section: Section,
    last_local: ScopeId,
    last_cheap: ScopeId,
    /// The titles of zones, and the labels in front of names with an `@`.
    titles: HashMap<(bool, ScopeId), Arc<str>>,
    pub(super) pass: usize,
}

impl Symbols {
    pub(super) fn new() -> Self {
        Self {
            names: HashMap::new(),
            all: Vec::new(),
            forward: HashMap::new(),
            section: Section { local: 1, cheap: 1 },
            last_local: 1,
            last_cheap: 1,
            titles: HashMap::new(),
            pass: 0,
        }
    }

    /// Goes back to the first scopes. Each pass makes them in the same order.
    pub(super) fn start_pass(&mut self) {
        self.pass += 1;
        self.forward.clear();
        self.section = Section { local: 1, cheap: 1 };
        (self.last_local, self.last_cheap) = (1, 1);
    }

    /// Starts a zone. Names that start with `@` keep their scope.
    pub(super) fn start_zone(&mut self, title: Option<&str>) {
        self.last_local += 1;
        if let Some(title) = title {
            self.titles.insert((false, self.last_local), title.into());
        }
        self.section.local = self.last_local;
    }

    /// Starts the code after a label.
    pub(super) fn start_cheap(&mut self, label: &str) {
        self.last_cheap += 1;
        self.titles.insert((true, self.last_cheap), label.into());
        self.section.cheap = self.last_cheap;
    }

    /// Returns the scope that a name is in, from how it starts.
    pub(super) fn scope(&self, name: &str) -> ScopeId {
        match name.as_bytes().first() {
            Some(b'.' | b'-' | b'+') => self.section.local,
            Some(b'@') => self.section.cheap,
            _ => GLOBAL,
        }
    }

    /// Returns where a name with a `.` or `@` counts.
    pub(super) fn zone(&self, name: &str) -> Option<Zone> {
        let is_cheap = name.starts_with('@');
        let scope = self.scope(name);
        (scope != GLOBAL).then(|| Zone {
            number: scope - 1,
            title: self.titles.get(&(is_cheap, scope)).cloned(),
        })
    }

    /// Whether this pass has given the symbol a value.
    pub(super) fn is_set_in_pass(&self, id: SymbolId) -> bool {
        let symbol = &self.all[id.0];
        symbol.definition.is_some() && symbol.pass == self.pass
    }

    /// Whether a label of this name starts a new scope for names with an `@`.
    pub(super) fn is_global(&self, name: &str) -> bool {
        self.scope(name) == GLOBAL
    }

    /// Finds a symbol, or makes one without a value.
    pub(super) fn find(&mut self, name: &str) -> SymbolId {
        let key = (self.scope(name), name.to_owned());
        *self.names.entry(key).or_insert_with(|| {
            self.all.push(Symbol {
                pass: self.pass,
                ..Symbol::default()
            });
            SymbolId(self.all.len() - 1)
        })
    }

    /// Makes a name mean a symbol. Returns whether the name had one already.
    pub(super) fn link(&mut self, name: &str, symbol: SymbolId) -> bool {
        let key = (self.scope(name), name.to_owned());
        self.names.insert(key, symbol).is_some()
    }

    /// Returns the name of the next label with this many pluses, for a jump to it.
    fn next_forward(&self, pluses: &str) -> String {
        let count = self.forward.get(&(self.section.local, pluses.len()));
        format!("{pluses}{}", count.copied().unwrap_or(0))
    }

    /// Returns the name of a label with this many pluses, where it is made.
    pub(super) fn make_forward(&mut self, pluses: &str) -> String {
        let name = self.next_forward(pluses);
        *self
            .forward
            .entry((self.section.local, pluses.len()))
            .or_default() += 1;
        name
    }

    /// Reads a symbol for an expression. One that has no value becomes a number that is not
    /// known, and that ACME never quite trusts again.
    pub(super) fn read(&mut self, name: &str) -> Value {
        let id = self.find(name);
        let symbol = &mut self.all[id.0];
        symbol.was_read = true;
        symbol.value.get_or_insert(Value::UNDEFINED).clone()
    }

    /// Reads an anonymous label.
    pub(super) fn read_anonymous(&mut self, name: &str) -> Value {
        if name.starts_with('+') {
            return self.read(&self.next_forward(name));
        }
        let id = self.find(name);
        let pass = self.pass;
        let symbol = &mut self.all[id.0];
        // The value from the last pass is that of the last label, not of the one before here.
        if symbol.pass != pass
            && let Some(Value::Number(number)) = &mut symbol.value
        {
            *number = number.forget();
        }
        self.read(name)
    }

    /// Returns the value for a `?`, without making a number of a symbol that has none.
    pub(super) fn peek(&mut self, name: &str) -> Option<&Value> {
        let id = self.find(name);
        let symbol = &mut self.all[id.0];
        symbol.was_read = true;
        symbol.value.as_ref()
    }

    /// Returns whether a symbol has a value, for `!ifdef`.
    pub(super) fn is_defined(&mut self, name: &str) -> bool {
        let key = (self.scope(name), name.to_owned());
        let Some(id) = self.names.get(&key) else {
            return false;
        };
        let symbol = &mut self.all[id.0];
        symbol.was_read = true;
        symbol.value.as_ref().is_some_and(Value::is_defined)
    }

    pub(super) fn pseudopc(&mut self, name: &str) -> Option<Rc<PseudoPc>> {
        let id = self.find(name);
        self.all[id.0].pseudopc.clone()
    }

    pub(super) fn value(&self, id: SymbolId) -> Option<&Value> {
        self.all[id.0].value.as_ref()
    }

    /// Sets a value without any checks, as a loop or a macro does.
    pub(super) fn overwrite(&mut self, id: SymbolId, value: Option<Value>) {
        self.all[id.0].value = value;
    }

    pub(super) fn mark_read(&mut self, id: SymbolId) {
        self.all[id.0].was_read = true;
    }

    /// Gives a symbol a value.
    pub(super) fn set(
        &mut self,
        id: SymbolId,
        value: Value,
        change: Change,
        pseudopc: &Rc<PseudoPc>,
        location: Option<Location>,
    ) -> Result<(), NotSet> {
        if value.weight().1 > MAX_LIST_DEPTH {
            return Err(NotSet::TooDeep);
        }
        let symbol = &mut self.all[id.0];
        let mut result = Ok(());
        let is_refused = match (&mut symbol.value, value) {
            (None, value) => {
                symbol.value = Some(value);
                false
            }
            (Some(Value::Number(old)), Value::Number(new)) => {
                old.assign(new, change != Change::Nothing)
            }
            (Some(old), value) => {
                let is_same_kind = old.kind() == value.kind();
                let is_refused = if is_same_kind {
                    change == Change::Nothing && old.differs(&value)
                } else {
                    symbol.was_read = false;
                    change != Change::Anything
                };
                *old = value;
                is_refused
            }
        };
        if is_refused {
            result = Err(NotSet::Defined(symbol.definition.clone()));
        }
        if matches!(&symbol.value, Some(Value::Number(number)) if number.address_count() == 1) {
            symbol.pseudopc = Some(Rc::clone(pseudopc));
        }
        symbol.definition = location;
        symbol.pass = self.pass;
        result
    }

    /// Gives a symbol the size of a `+2` after its name.
    pub(super) fn set_size(&mut self, id: SymbolId, size: u8) -> Result<(), NotSet> {
        let symbol = &mut self.all[id.0];
        let Some(Value::Number(number)) = &mut symbol.value else {
            return Err(NotSet::SizeOfOther);
        };
        if !symbol.was_read {
            *number = number.with_size(Some(size));
        } else if number.size() != Some(size) {
            return Err(NotSet::TooLate);
        }
        Ok(())
    }

    /// Returns the symbols without a `.` or `@`, by name, and whether the program reads them.
    pub(super) fn globals(self) -> Vec<(String, Value, bool)> {
        let mut found: Vec<_> = self
            .names
            .iter()
            .filter(|((scope, _), _)| *scope == GLOBAL)
            .filter_map(|((_, name), id)| {
                let symbol = &self.all[id.0];
                let value = symbol.value.clone()?;
                Some((name.clone(), value, symbol.was_read))
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }
}

/// Returns the address outside the innermost `levels` of `!pseudopc`.
pub(super) fn offset(
    context: Option<Rc<PseudoPc>>,
    levels: usize,
) -> Result<i32, crate::NoPseudopc> {
    let mut context = context.ok_or(crate::NoPseudopc::NotAnAddress)?;
    let mut sum = 0_i32;
    for _ in 0..levels {
        let outer = context.outer.clone().ok_or(crate::NoPseudopc::NoBlock)?;
        sum = sum.wrapping_add(context.offset);
        context = outer;
    }
    Ok(sum)
}

/// Makes a value for a label.
pub(super) fn address(program_counter: Option<i32>) -> Number {
    match program_counter {
        Some(address) => Number::from(address).as_address(),
        None => Number::new(crate::value::Amount::Undefined).as_address(),
    }
}
