//! CleverScript async job queue (`@relay/jobs`).
//!
//! **Today:** cooperative scheduling — yield past the current render/eval tick so the
//! SI console / UI stay responsive. This is **not** true multi-thread parallelism.
//!
//! | Target | Behavior |
//! |--------|----------|
//! | `wasm32` | `setTimeout(0)` (or delay) on the browser event loop |
//! | native / SSR | FIFO queue drained by [`drain_pending`] (hosts may pump after hooks) |
//!
//! **Not supported yet:** SharedArrayBuffer / Atomics shared heaps, Web Workers hosting
//! a second CleverScript isolate, OS threads mutating the live VDOM. See
//! `relay-os/docs/PERFORMANCE.md` and `docs/CLEVERSCRIPT.md` (concurrency roadmap).

use crate::run_state::invoke_handler_value;
use crate::value::{NativeFnClosure, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static JOBS: RefCell<HashMap<u64, JobRecord>> = RefCell::new(HashMap::new());
    static PENDING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
struct JobRecord {
    id: u64,
    status: &'static str,
    label: String,
    callback: Value,
    delay_ms: i32,
}

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn job_object(rec: &JobRecord) -> Value {
    let mut m = HashMap::new();
    m.insert("id".into(), Value::Number(rec.id as f64));
    m.insert("status".into(), Value::String(rec.status.into()));
    m.insert("label".into(), Value::String(rec.label.clone()));
    m.insert("delayMs".into(), Value::Number(rec.delay_ms as f64));
    Value::Object(m)
}

fn mark_status(id: u64, status: &'static str) {
    JOBS.with(|j| {
        if let Some(rec) = j.borrow_mut().get_mut(&id) {
            rec.status = status;
        }
    });
}

fn take_callback(id: u64) -> Option<Value> {
    JOBS.with(|j| j.borrow().get(&id).map(|r| r.callback.clone()))
}

/// Run one queued job (callback) and mark completed / failed / cancelled.
fn run_job(id: u64) {
    let status = JOBS.with(|j| j.borrow().get(&id).map(|r| r.status));
    if status != Some("queued") && status != Some("scheduled") {
        return;
    }
    mark_status(id, "running");
    let Some(cb) = take_callback(id) else {
        mark_status(id, "failed");
        return;
    };
    let result = match &cb {
        // Native callbacks (tests / host stubs) do not need RunState.
        Value::Native(f) => f(&[]).map_err(|e| e),
        Value::NativeFn(NativeFnClosure(f)) => f(&[]),
        _ => invoke_handler_value(&cb, &[]).map_err(|e| e.to_string()),
    };
    match result {
        Ok(_) => mark_status(id, "completed"),
        Err(_) => mark_status(id, "failed"),
    }
}

/// Drain native/SSR pending jobs (FIFO). Safe no-op on wasm after timers fire.
pub fn drain_pending() -> usize {
    let ids: Vec<u64> = PENDING.with(|p| p.borrow_mut().drain(..).collect());
    let n = ids.len();
    for id in ids {
        run_job(id);
    }
    n
}

/// Clear job tables (tests / session reset).
pub fn clear_jobs_for_tests() {
    JOBS.with(|j| j.borrow_mut().clear());
    PENDING.with(|p| p.borrow_mut().clear());
}

fn schedule_job(id: u64, delay_ms: i32) {
    #[cfg(target_arch = "wasm32")]
    {
        schedule_job_wasm(id, delay_ms);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = delay_ms;
        mark_status(id, "queued");
        PENDING.with(|p| p.borrow_mut().push(id));
    }
}

#[cfg(target_arch = "wasm32")]
fn schedule_job_wasm(id: u64, delay_ms: i32) {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    mark_status(id, "scheduled");
    let Some(window) = web_sys::window() else {
        mark_status(id, "queued");
        PENDING.with(|p| p.borrow_mut().push(id));
        return;
    };
    let delay = delay_ms.max(0);
    let closure = Closure::once(Box::new(move || {
        run_job(id);
    }) as Box<dyn FnOnce()>);
    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            closure.as_ref().unchecked_ref(),
            delay,
        )
        .is_err()
    {
        mark_status(id, "queued");
        PENDING.with(|p| p.borrow_mut().push(id));
        return;
    }
    // Keep closure alive until the timer fires.
    closure.forget();
}

fn enqueue_impl(args: &[Value]) -> Result<Value, String> {
    let cb = args
        .first()
        .cloned()
        .ok_or_else(|| "enqueue(fn, opts?) requires a callback".to_string())?;
    let opts = args.get(1);
    let delay_ms = match opts {
        Some(Value::Number(n)) => *n as i32,
        Some(Value::Object(m)) => m
            .get("delayMs")
            .or_else(|| m.get("delay"))
            .and_then(|v| match v {
                Value::Number(n) => Some(*n as i32),
                _ => None,
            })
            .unwrap_or(0),
        _ => 0,
    };
    let label = opts
        .and_then(|o| match o {
            Value::Object(m) => m.get("label").or_else(|| m.get("id")),
            _ => None,
        })
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let sync = opts
        .and_then(|o| match o {
            Value::Object(m) => m.get("sync"),
            _ => None,
        })
        .map(|v| v.is_truthy())
        .unwrap_or(false);

    let id = next_id();
    let rec = JobRecord {
        id,
        status: "queued",
        label,
        callback: cb,
        delay_ms,
    };
    let out = job_object(&rec);
    JOBS.with(|j| j.borrow_mut().insert(id, rec));

    if sync {
        run_job(id);
    } else {
        schedule_job(id, delay_ms);
    }
    Ok(out)
}

fn cancel_impl(args: &[Value]) -> Result<Value, String> {
    let id = args
        .first()
        .and_then(|v| match v {
            Value::Number(n) => Some(*n as u64),
            Value::Object(m) => m.get("id").and_then(|v| match v {
                Value::Number(n) => Some(*n as u64),
                _ => None,
            }),
            _ => None,
        })
        .ok_or_else(|| "cancel(id) requires a job id".to_string())?;
    let mut cancelled = false;
    JOBS.with(|j| {
        if let Some(rec) = j.borrow_mut().get_mut(&id) {
            if rec.status == "queued" || rec.status == "scheduled" {
                rec.status = "cancelled";
                cancelled = true;
            }
        }
    });
    PENDING.with(|p| p.borrow_mut().retain(|x| *x != id));
    Ok(Value::Bool(cancelled))
}

fn list_impl(_args: &[Value]) -> Result<Value, String> {
    let mut rows = Vec::new();
    JOBS.with(|j| {
        let mut ids: Vec<u64> = j.borrow().keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            if let Some(rec) = j.borrow().get(&id) {
                rows.push(job_object(rec));
            }
        }
    });
    Ok(Value::Array(rows))
}

fn status_impl(args: &[Value]) -> Result<Value, String> {
    let id = args
        .first()
        .and_then(|v| match v {
            Value::Number(n) => Some(*n as u64),
            _ => None,
        })
        .ok_or_else(|| "status(id) requires a job id".to_string())?;
    JOBS.with(|j| {
        Ok(j.borrow()
            .get(&id)
            .map(job_object)
            .unwrap_or(Value::Null))
    })
}

fn drain_impl(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::Number(drain_pending() as f64))
}

fn capabilities_impl(_args: &[Value]) -> Result<Value, String> {
    let mut m = HashMap::new();
    m.insert("cooperative".into(), Value::Bool(true));
    m.insert("sharedMemory".into(), Value::Bool(false));
    m.insert("webWorkers".into(), Value::Bool(false));
    m.insert("osThreads".into(), Value::Bool(false));
    #[cfg(target_arch = "wasm32")]
    {
        m.insert("yieldVia".into(), Value::String("setTimeout".into()));
        m.insert("target".into(), Value::String("wasm32".into()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        m.insert("yieldVia".into(), Value::String("drain_pending".into()));
        m.insert("target".into(), Value::String("native".into()));
    }
    m.insert(
        "note".into(),
        Value::String(
            "OS-level CleverScript multi-thread / workers is a roadmap item — see PERFORMANCE.md"
                .into(),
        ),
    );
    Ok(Value::Object(m))
}

/// Virtual module object for `import { enqueue, … } from '@relay/jobs'`.
pub fn jobs_module() -> Value {
    let mut m = HashMap::new();
    m.insert(
        "enqueue".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(enqueue_impl))),
    );
    m.insert(
        "schedule".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(|args| {
            // schedule(fn, delayMs) → enqueue(fn, { delayMs })
            let mut opts = HashMap::new();
            if let Some(Value::Number(n)) = args.get(1) {
                opts.insert("delayMs".into(), Value::Number(*n));
            }
            let packed = vec![
                args.first().cloned().unwrap_or(Value::Null),
                Value::Object(opts),
            ];
            enqueue_impl(&packed)
        }))),
    );
    m.insert(
        "cancel".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(cancel_impl))),
    );
    m.insert(
        "list".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(list_impl))),
    );
    m.insert(
        "status".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(status_impl))),
    );
    m.insert(
        "drain".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(drain_impl))),
    );
    m.insert(
        "capabilities".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(capabilities_impl))),
    );
    // Named-import friendly default
    if !m.contains_key("default") {
        m.insert("default".into(), Value::Object(m.clone()));
    }
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::Value;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn enqueue_drain_completes() {
        clear_jobs_for_tests();
        let hit = Rc::new(RefCell::new(false));
        let hit2 = hit.clone();
        let cb = Value::NativeFn(NativeFnClosure(Rc::new(move |_a| {
            *hit2.borrow_mut() = true;
            Ok(Value::Null)
        })));
        let job = enqueue_impl(&[cb]).unwrap();
        match &job {
            Value::Object(o) => {
                assert_eq!(o.get("status"), Some(&Value::String("queued".into())));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(drain_pending(), 1);
        assert!(*hit.borrow());
        let id = match job {
            Value::Object(o) => match o.get("id") {
                Some(Value::Number(n)) => *n as u64,
                _ => panic!("id"),
            },
            _ => panic!("job"),
        };
        let st = status_impl(&[Value::Number(id as f64)]).unwrap();
        match st {
            Value::Object(o) => {
                assert_eq!(o.get("status"), Some(&Value::String("completed".into())));
            }
            other => panic!("{other:?}"),
        }
        clear_jobs_for_tests();
    }

    #[test]
    fn cancel_before_drain() {
        clear_jobs_for_tests();
        let cb = Value::NativeFn(NativeFnClosure(Rc::new(|_a| Ok(Value::Null))));
        let job = enqueue_impl(&[cb]).unwrap();
        let id = match job {
            Value::Object(o) => match o.get("id") {
                Some(Value::Number(n)) => *n as f64,
                _ => panic!("id"),
            },
            _ => panic!("job"),
        };
        assert_eq!(cancel_impl(&[Value::Number(id)]).unwrap(), Value::Bool(true));
        assert_eq!(drain_pending(), 0);
        clear_jobs_for_tests();
    }

    #[test]
    fn capabilities_report_no_shared_memory() {
        let caps = capabilities_impl(&[]).unwrap();
        match caps {
            Value::Object(o) => {
                assert_eq!(o.get("sharedMemory"), Some(&Value::Bool(false)));
                assert_eq!(o.get("cooperative"), Some(&Value::Bool(true)));
            }
            other => panic!("{other:?}"),
        }
    }
}
