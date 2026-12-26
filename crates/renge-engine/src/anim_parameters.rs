//! Classic Animator graph overrides. A snapshot is shared between frames,
//! cloned on a write, and encoded only when a slot changes. Keeping the
//! latest values lets a new observer start from the current graph state.
use mlua::Value;
use renge_core::mech::{
    ATTRIBUTE_NAME_MAX, GRAPH_PARAM_ASSERT, GRAPH_PARAM_LIMIT, GRAPH_PARAM_MAX, GRAPH_PARAM_SEND_HZ,
    GRAPH_STATES_LIMIT,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Parameter {
    Number(f64),
    Bool(bool),
}

impl Parameter {
    pub(crate) fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Boolean(b) => Some(Self::Bool(*b)),
            Value::Integer(n) => Some(Self::Number(*n as f64)),
            Value::Number(n) if (*n as f32).is_finite() => Some(Self::Number(*n)),
            _ => None,
        }
    }

    pub(crate) fn with_default(self, default: &Value) -> Option<Value> {
        match (self, default) {
            (Self::Bool(b), Value::Boolean(_)) => Some(Value::Boolean(b)),
            (Self::Number(n), Value::Number(_) | Value::Integer(_)) => Some(Value::Number(n)),
            _ => None,
        }
    }
}

type Entries = Vec<(String, Parameter)>;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GraphParams(Option<Arc<Overrides>>);

/// The state a state machine is in, and a count of the states it entered.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct MachineState(pub u8, pub u8);

/// What was set, then the state of each machine.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
struct Overrides(Entries, Vec<MachineState>);

impl<'de> Deserialize<'de> for Overrides {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        use serde::de::{Error, SeqAccess, Visitor};

        /// At most this many of something: no more is read than is allowed.
        struct Few<T, const MAX: usize>(Vec<T>);
        impl<'de, T: Deserialize<'de>, const MAX: usize> Deserialize<'de> for Few<T, MAX> {
            fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
                struct Read<T, const MAX: usize>(std::marker::PhantomData<T>);
                impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for Read<T, MAX> {
                    type Value = Few<T, MAX>;

                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        write!(f, "at most {MAX}")
                    }

                    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                        let mut out = Vec::new();
                        while let Some(v) = seq.next_element()? {
                            if out.len() == MAX {
                                return Err(A::Error::custom("too many in an animation graph snapshot"));
                            }
                            out.push(v);
                        }
                        Ok(Few(out))
                    }
                }
                de.deserialize_seq(Read(std::marker::PhantomData))
            }
        }

        let (Few(entries), Few(states)) =
            <(Few<(String, Parameter), GRAPH_PARAM_LIMIT>, Few<MachineState, GRAPH_STATES_LIMIT>)>::deserialize(de)?;
        let bad = entries.iter().enumerate().any(|(i, (key, value))| {
            key.is_empty()
                || key.len() > ATTRIBUTE_NAME_MAX
                || (i > 0 && entries[i - 1].0 >= *key)
                || matches!(value, Parameter::Number(n) if !(*n as f32).is_finite())
        });
        if bad {
            return Err(D::Error::custom("invalid animation graph parameters"));
        }
        if entries.is_empty() && states.is_empty() {
            return Err(D::Error::custom("empty animation graph snapshot"));
        }
        Ok(Overrides(entries, states))
    }
}

impl PartialEq for GraphParams {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

impl GraphParams {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) fn entries(&self) -> &[(String, Parameter)] {
        self.0.as_deref().map_or(&[], |p| p.0.as_slice())
    }

    pub(crate) fn states(&self) -> &[MachineState] {
        self.0.as_deref().map_or(&[], |p| p.1.as_slice())
    }

    pub(crate) fn set_states(&mut self, states: Vec<MachineState>) {
        if self.states() != states {
            Arc::make_mut(self.0.get_or_insert_with(Default::default)).1 = states;
        }
    }

    pub(crate) fn get(&self, name: &str) -> Option<Parameter> {
        let entries = self.entries();
        let idx = entries
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok()?;
        Some(entries[idx].1)
    }

    pub(crate) fn set(&mut self, name: &str, value: Parameter) {
        if name.is_empty() || name.len() > ATTRIBUTE_NAME_MAX {
            return;
        }
        let entries = self.entries();
        let pos = entries.binary_search_by(|(k, _)| k.as_str().cmp(name));
        match pos {
            Ok(i) if entries[i].1 == value => return,
            Err(_) if entries.len() >= GRAPH_PARAM_LIMIT => return,
            _ => {}
        }
        let entries = &mut Arc::make_mut(self.0.get_or_insert_with(Default::default)).0;
        match pos {
            Ok(i) => entries[i].1 = value,
            Err(i) => entries.insert(i, (name.to_owned(), value)),
        }
    }
}

#[derive(Default)]
pub(crate) struct GraphUpdates {
    current: GraphParams,
    published: GraphParams,
    dirty: bool,
    next: f64,
}

impl GraphUpdates {
    pub fn record(&mut self, name: &str, value: Parameter) {
        self.current.set(name, value);
        self.dirty = self.current != self.published;
    }

    pub fn record_states(&mut self, states: Vec<MachineState>) {
        self.current.set_states(states);
        self.dirty = self.current != self.published;
    }

    pub fn snapshot(&mut self, now: f64) -> GraphParams {
        // Studio uses the graph clock for dirty updates. Play uses
        // simulation time and allows the first snapshot on the Play edge.
        if self.dirty && now >= self.next {
            self.published = self.current.clone();
            self.dirty = false;
            self.next = now + 1.0 / GRAPH_PARAM_SEND_HZ;
        }
        self.published.clone()
    }
}

/// The receiver charges one changed dictionary per Animator event. The
/// accumulator decays between updates, with no timer work on idle frames.
#[derive(Default)]
pub(super) struct GraphRate {
    last: f64,
    debt: f64,
}

impl GraphRate {
    pub(super) fn allow(&mut self, now: f64) -> bool {
        let elapsed = (now - self.last).max(0.0);
        self.last = now;
        self.debt = ((self.debt - elapsed * GRAPH_PARAM_MAX).max(0.0) + 1.0).min(GRAPH_PARAM_MAX);
        self.debt <= GRAPH_PARAM_ASSERT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_values_coalesce_and_stop_sending_when_unchanged() {
        let mut updates = GraphUpdates::default();
        updates.record("Rate", Parameter::Number(2.0));
        let initial = updates.snapshot(0.0);
        updates.record("Rate", Parameter::Number(3.0));
        updates.record("Rate", Parameter::Number(4.0));
        updates.record("Reverse", Parameter::Bool(true));
        assert_eq!(updates.snapshot(0.05), initial);
        let latest = updates.snapshot(1.0 / GRAPH_PARAM_SEND_HZ);
        assert_eq!(initial.get("Rate"), Some(Parameter::Number(2.0)));
        assert_eq!(latest.get("Rate"), Some(Parameter::Number(4.0)));
        assert_eq!(latest.get("Reverse"), Some(Parameter::Bool(true)));
        assert!(!updates.dirty);
        updates.record("Rate", Parameter::Number(4.0));
        assert!(!updates.dirty);
        assert_eq!(updates.snapshot(2.0), latest);
    }

    #[test]
    fn incoming_graph_rate_recovers_and_newer_values_cannot_grow_the_packet() {
        let mut limiter = GraphRate::default();
        for n in 1..=400 {
            assert_eq!(limiter.allow(0.0), n <= 300);
        }
        assert!(!limiter.allow(0.1));
        assert!(limiter.allow(0.2));
        let mut params = GraphParams::default();
        for n in 0..=GRAPH_PARAM_LIMIT {
            params.set(&format!("A{n:02}"), Parameter::Bool(true));
        }
        assert_eq!(params.entries().len(), GRAPH_PARAM_LIMIT);
        params.set("A00", Parameter::Bool(false));
        assert_eq!(params.get("A00"), Some(Parameter::Bool(false)));
        let bytes = serde_json::to_vec(&params).unwrap();
        assert_eq!(
            serde_json::from_slice::<GraphParams>(&bytes).unwrap(),
            params
        );
        let mut states = GraphParams::default();
        states.set_states(vec![MachineState(2, 7)]);
        let sent = serde_json::to_vec(&states).unwrap();
        assert_eq!(serde_json::from_slice::<GraphParams>(&sent).unwrap().states(), [MachineState(2, 7)]);
        let mut oversized = params.entries().to_vec();
        oversized.push(("Z".to_string(), Parameter::Number(4.0)));
        let oversized = (oversized, Vec::<MachineState>::new());
        assert!(
            serde_json::from_slice::<GraphParams>(&serde_json::to_vec(&oversized).unwrap())
                .is_err()
        );
        let many = vec![MachineState(1, 2); GRAPH_STATES_LIMIT + 1];
        let many = serde_json::to_string(&(Entries::new(), many)).unwrap();
        for bad in [
            r#"[[["Rate",{"Number":1e250}]],[]]"#,
            r#"[[["Rate",{"Bool":true}],["Rate",{"Bool":false}]],[]]"#,
            r#"[[["",{"Bool":false}]],[]]"#,
            r#"[[["Rate",{"String":"wrong"}]],[]]"#,
            "[[],[]]",
            &many,
        ] {
            assert!(serde_json::from_str::<GraphParams>(bad).is_err(), "{bad}");
        }
    }
}
