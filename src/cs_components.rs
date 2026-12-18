//! `@relay/components` — in-memory, lazy component/app catalog.
//!
//! Live SoT is memory. Optional tip `components.json` seeds once on first
//! `list`/`filter`/`tags` when the registry is empty. `register` updates memory
//! at call time (park CE / native bootstrap). No per-render I/O.

use crate::run_state::tip_cached_get;
use crate::value::{NativeFnClosure, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static REGISTRY: RefCell<Vec<HashMap<String, Value>>> = const { RefCell::new(Vec::new()) };
    static SEEDED: RefCell<bool> = const { RefCell::new(false) };
}

/// Clear registry (tests / session reset).
pub fn clear_components_for_tests() {
    REGISTRY.with(|r| r.borrow_mut().clear());
    SEEDED.with(|s| *s.borrow_mut() = false);
}

fn entry_id(entry: &HashMap<String, Value>) -> Option<String> {
    entry.get("id").and_then(|v| match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    })
}

fn kinds_of(entry: &HashMap<String, Value>) -> Vec<String> {
    match entry.get("kinds") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn entry_has_kind(entry: &HashMap<String, Value>, kind: &str) -> bool {
    let k = kind.trim();
    if k.is_empty() {
        return true;
    }
    kinds_of(entry).iter().any(|x| x == k)
}

fn upsert(entry: HashMap<String, Value>) {
    let Some(id) = entry_id(&entry) else {
        return;
    };
    REGISTRY.with(|r| {
        let mut list = r.borrow_mut();
        if let Some(i) = list.iter().position(|e| entry_id(e).as_deref() == Some(id.as_str())) {
            list[i] = entry;
        } else {
            list.push(entry);
        }
    });
}

fn parse_seed_json(text: &str) -> Vec<HashMap<String, Value>> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|item| {
            let obj = item.as_object()?;
            let mut m = HashMap::new();
            for (k, val) in obj {
                m.insert(k.clone(), json_to_value(val));
            }
            if entry_id(&m).is_some() {
                Some(m)
            } else {
                None
            }
        })
        .collect()
}

fn json_to_value(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(a) => Value::Array(a.iter().map(json_to_value).collect()),
        serde_json::Value::Object(o) => {
            let mut m = HashMap::new();
            for (k, val) in o {
                m.insert(k.clone(), json_to_value(val));
            }
            Value::Object(m)
        }
    }
}

/// Lazy one-shot seed from tip `/components.json` when memory is empty.
fn ensure_seeded() {
    let already = SEEDED.with(|s| *s.borrow());
    if already {
        return;
    }
    SEEDED.with(|s| *s.borrow_mut() = true);
    let empty = REGISTRY.with(|r| r.borrow().is_empty());
    if !empty {
        return;
    }
    // Prefer tip root; fall back to absolute park path used by web static.
    let text = tip_cached_get("components.json")
        .or_else(|| tip_cached_get("/components.json"))
        .or_else(|| tip_cached_get("./components.json"));
    let Some(text) = text else {
        return;
    };
    for entry in parse_seed_json(&text) {
        upsert(entry);
    }
}

fn list_impl(_args: &[Value]) -> Result<Value, String> {
    ensure_seeded();
    let items = REGISTRY.with(|r| {
        r.borrow()
            .iter()
            .cloned()
            .map(Value::Object)
            .collect::<Vec<_>>()
    });
    Ok(Value::Array(items))
}

fn get_impl(args: &[Value]) -> Result<Value, String> {
    ensure_seeded();
    let id = args
        .first()
        .and_then(|v| match v {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("")
        .trim();
    if id.is_empty() {
        return Ok(Value::Null);
    }
    let found = REGISTRY.with(|r| {
        r.borrow()
            .iter()
            .find(|e| entry_id(e).as_deref() == Some(id))
            .cloned()
            .map(Value::Object)
    });
    Ok(found.unwrap_or(Value::Null))
}

fn filter_impl(args: &[Value]) -> Result<Value, String> {
    ensure_seeded();
    let kind = args
        .first()
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(m) => m
                .get("kind")
                .or_else(|| m.get("kinds"))
                .and_then(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Array(a) => a.first().and_then(|x| match x {
                        Value::String(s) => Some(s.clone()),
                        _ => None,
                    }),
                    _ => None,
                }),
            _ => None,
        })
        .unwrap_or_default();
    let items = REGISTRY.with(|r| {
        r.borrow()
            .iter()
            .filter(|e| entry_has_kind(e, &kind))
            .cloned()
            .map(Value::Object)
            .collect::<Vec<_>>()
    });
    Ok(Value::Array(items))
}

fn tags_impl(_args: &[Value]) -> Result<Value, String> {
    ensure_seeded();
    let mut tags = Vec::new();
    REGISTRY.with(|r| {
        for e in r.borrow().iter() {
            if let Some(Value::String(t)) = e.get("tag") {
                let t = t.trim();
                if !t.is_empty() && !tags.iter().any(|x| x == t) {
                    tags.push(t.to_string());
                }
            }
        }
    });
    Ok(Value::Array(
        tags.into_iter().map(Value::String).collect(),
    ))
}

fn register_impl(args: &[Value]) -> Result<Value, String> {
    // register marks seeded so we do not wipe via delayed empty seed.
    SEEDED.with(|s| *s.borrow_mut() = true);
    let entry = match args.first() {
        Some(Value::Object(m)) => m.clone(),
        _ => return Err("register(entry) requires an object with id".into()),
    };
    if entry_id(&entry).is_none() {
        return Err("register(entry) requires entry.id".into());
    }
    upsert(entry.clone());
    Ok(Value::Object(entry))
}

fn capabilities_impl(_args: &[Value]) -> Result<Value, String> {
    let mut m = HashMap::new();
    m.insert("inMemory".into(), Value::Bool(true));
    m.insert("lazySeed".into(), Value::Bool(true));
    m.insert(
        "seeded".into(),
        Value::Bool(SEEDED.with(|s| *s.borrow())),
    );
    m.insert(
        "count".into(),
        Value::Number(REGISTRY.with(|r| r.borrow().len() as f64)),
    );
    Ok(Value::Object(m))
}

fn wrap(f: fn(&[Value]) -> Result<Value, String>) -> Value {
    Value::NativeFn(NativeFnClosure(Rc::new(move |args| f(args))))
}

/// Virtual module: `import { list, get, filter, tags, register } from '@relay/components'`.
pub fn components_module() -> Value {
    let mut o = HashMap::new();
    o.insert("list".into(), wrap(list_impl));
    o.insert("get".into(), wrap(get_impl));
    o.insert("filter".into(), wrap(filter_impl));
    o.insert("tags".into(), wrap(tags_impl));
    o.insert("register".into(), wrap(register_impl));
    o.insert("capabilities".into(), wrap(capabilities_impl));
    o.insert("default".into(), Value::Object(o.clone()));
    Value::Object(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_list_filter_tags() {
        clear_components_for_tests();
        let mut e = HashMap::new();
        e.insert("id".into(), Value::String("ct-weather".into()));
        e.insert("title".into(), Value::String("Weather".into()));
        e.insert(
            "kinds".into(),
            Value::Array(vec![
                Value::String("widget".into()),
                Value::String("ce".into()),
            ]),
        );
        e.insert("tag".into(), Value::String("ct-weather".into()));
        register_impl(&[Value::Object(e)]).unwrap();

        let list = list_impl(&[]).unwrap();
        match list {
            Value::Array(a) => assert_eq!(a.len(), 1),
            _ => panic!("expected array"),
        }

        let widgets = filter_impl(&[Value::String("widget".into())]).unwrap();
        match widgets {
            Value::Array(a) => assert_eq!(a.len(), 1),
            _ => panic!("expected array"),
        }

        let apps = filter_impl(&[Value::String("app".into())]).unwrap();
        match apps {
            Value::Array(a) => assert!(a.is_empty()),
            _ => panic!("expected array"),
        }

        let tags = tags_impl(&[]).unwrap();
        match tags {
            Value::Array(a) => {
                assert_eq!(a.len(), 1);
                assert_eq!(a[0], Value::String("ct-weather".into()));
            }
            _ => panic!("expected array"),
        }

        clear_components_for_tests();
    }
}
