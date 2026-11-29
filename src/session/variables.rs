//! Dynamically scoped dBASE memory variables and argument bindings.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use super::command::VariableList;
use super::expression::Value;

#[derive(Clone)]
pub(super) struct Binding(Arc<Mutex<Option<Arc<Value>>>>);

impl Binding {
    fn new(value: Option<Arc<Value>>) -> Self {
        Self(Arc::new(Mutex::new(value)))
    }

    pub fn from_value(value: Value) -> Self {
        Self::new(Some(Arc::new(value)))
    }

    fn get(&self) -> Option<Value> {
        self.0.lock().expect("variable binding").as_deref().cloned()
    }

    pub fn set(&self, value: impl Into<Arc<Value>>) {
        *self.0.lock().expect("variable binding") = Some(value.into());
    }
}

type Scope = HashMap<String, Binding>;

pub(super) struct Variables {
    public: Scope,
    scopes: Vec<Scope>,
}

impl Default for Variables {
    fn default() -> Self {
        Self {
            public: Scope::new(),
            scopes: vec![Scope::new()],
        }
    }
}

impl Variables {
    pub fn push(&mut self) {
        self.scopes.push(Scope::new());
    }

    pub fn pop(&mut self) {
        self.scopes.pop();
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        self.binding(name).and_then(Binding::get)
    }

    pub fn reference(&self, name: &str) -> Option<Binding> {
        self.binding(name)
            .filter(|binding| binding.0.lock().expect("variable binding").is_some())
            .cloned()
    }

    fn binding(&self, name: &str) -> Option<&Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .or_else(|| self.public.get(name))
    }

    pub fn store(&mut self, name: &str, value: impl Into<Arc<Value>>) {
        self.assign(name, value.into(), self.scopes.len() - 1);
    }

    pub fn store_input(&mut self, name: &str, value: Value) {
        // WAIT, ACCEPT and INPUT have historically created session variables.
        self.assign(name, Arc::new(value), 0);
    }

    fn assign(&mut self, name: &str, value: Arc<Value>, default_scope: usize) {
        let name = name.to_ascii_uppercase();
        if let Some(binding) = self.binding(&name) {
            binding.set(value);
        } else {
            self.scopes[default_scope].insert(name, Binding::new(Some(value)));
        }
    }

    fn current(&mut self) -> &mut Scope {
        self.scopes.last_mut().expect("dot prompt scope")
    }

    pub fn bind(&mut self, name: &str, binding: Binding) {
        self.current().insert(name.to_ascii_uppercase(), binding);
    }

    pub fn public(&mut self, names: Vec<&str>) {
        for name in names {
            self.public
                .entry(name.to_ascii_uppercase())
                .or_insert_with(|| Binding::from_value(Value::Logical(false)));
        }
    }

    pub fn private(&mut self, list: VariableList<'_>) {
        let current = self.scopes.len() - 1;
        let names = match list {
            VariableList::Names(names) => names.into_iter().map(str::to_ascii_uppercase).collect(),
            selection => self.scopes[..current]
                .iter()
                .chain([&self.public])
                .flat_map(Scope::keys)
                .filter(|name| selected(&selection, name))
                .cloned()
                .collect::<HashSet<_>>(),
        };
        for name in names {
            self.current()
                .entry(name)
                .or_insert_with(|| Binding::new(None));
        }
    }

    pub fn release(&mut self, list: VariableList<'_>) {
        match list {
            VariableList::Names(names) => {
                for name in names {
                    let name = name.to_ascii_uppercase();
                    if let Some(index) = self
                        .scopes
                        .iter()
                        .rposition(|scope| scope.contains_key(&name))
                    {
                        self.release_at(index, &name);
                    } else {
                        self.public.remove(&name);
                    }
                }
            }
            selection => {
                let index = self.scopes.len() - 1;
                let names: Vec<_> = self.scopes[index]
                    .keys()
                    .filter(|name| selected(&selection, name))
                    .cloned()
                    .collect();
                for name in names {
                    self.release_at(index, &name);
                }
            }
        }
    }

    fn release_at(&mut self, index: usize, name: &str) {
        if self.public.contains_key(name)
            || self.scopes[..index]
                .iter()
                .any(|scope| scope.contains_key(name))
        {
            self.scopes[index].insert(name.to_owned(), Binding::new(None));
        } else {
            self.scopes[index].remove(name);
        }
    }
}

fn selected(selection: &VariableList<'_>, name: &str) -> bool {
    match selection {
        VariableList::All => true,
        VariableList::Like(pattern) => wildcard(pattern, name),
        VariableList::Except(pattern) => !wildcard(pattern, name),
        VariableList::Names(_) => unreachable!("explicit names"),
    }
}

fn wildcard(pattern: &str, name: &str) -> bool {
    let mut pattern = pattern.as_bytes();
    let mut name = name.as_bytes();
    let mut retry = None;
    while let Some((letter, tail)) = name.split_first() {
        match pattern.split_first() {
            Some((b'*', rest)) => {
                retry = Some((rest, name));
                pattern = rest;
            }
            Some((prefix, rest)) if *prefix == b'?' || prefix.eq_ignore_ascii_case(letter) => {
                pattern = rest;
                name = tail;
            }
            _ => match retry.take() {
                Some((rest, [_, remaining @ ..])) => {
                    retry = Some((rest, remaining));
                    pattern = rest;
                    name = remaining;
                }
                _ => return false,
            },
        }
    }
    pattern.iter().all(|&byte| byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::{Value, VariableList, Variables, wildcard};

    #[test]
    fn wildcard_patterns_backtrack_and_ignore_ascii_case() {
        assert!(wildcard("a*X?z", "AXAXQZ"));
        assert!(wildcard("a**", "A"));
        assert!(!wildcard("a*X?z", "AXZ"));
        assert!(!wildcard("a?", "ABC"));
    }

    #[test]
    fn releasing_a_parameter_detaches_the_reference_and_keeps_the_caller_hidden() {
        let mut variables = Variables::default();
        variables.store("VALUE", Value::Number(1.0));
        let argument = variables.reference("VALUE").unwrap();
        variables.push();
        variables.bind("VALUE", argument);
        variables.store("VALUE", Value::Number(2.0));
        variables.release(VariableList::Names(vec!["value"]));
        assert!(variables.get("VALUE").is_none());
        variables.store("VALUE", Value::Number(3.0));
        assert_eq!(variables.get("VALUE").unwrap().number(), Ok(3.0));
        variables.pop();
        assert_eq!(variables.get("VALUE").unwrap().number(), Ok(2.0));
    }
}
