//! Host bindings: fetch, navigate, createElement, load_module.
//!
//! The host provides platform-specific implementations. The runtime
//! dispatches calls to these when the script invokes fetch(), navigate(), etc.

use crate::value::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Handle to host implementation.
pub type HostHandle = std::rc::Rc<std::cell::RefCell<dyn Host>>;

/// Build the standard **`fetch()`** response object for CleverScript.
pub fn host_fetch_object(
    ok: bool,
    status: f64,
    text: impl Into<String>,
    error: Option<String>,
) -> Value {
    let mut m: HashMap<String, Value> = [
        ("ok".to_string(), Value::Bool(ok)),
        ("status".to_string(), Value::Number(status)),
        ("text".to_string(), Value::String(text.into())),
    ]
    .into_iter()
    .collect();
    if let Some(e) = error {
        m.insert("error".to_string(), Value::String(e));
    }
    Value::Object(m)
}

/// Serialize optional `fetch` options for host bridges (JS / JNI).
/// Includes `method`, optional string `body`, optional `headers`, and `responseType`.
///
/// Set **`responseType`: `"base64"`** for binary bodies (e.g. Piper `/tts` WAV). The host
/// returns **`base64`** + **`contentType`** on the response object; **`text`** may be empty.
pub fn fetch_options_json(options: Option<&Value>) -> String {
    let method = options
        .and_then(|o| match o {
            Value::Object(map) => map.get("method"),
            _ => None,
        })
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "GET".to_string());
    let body = options
        .and_then(|o| match o {
            Value::Object(map) => map.get("body"),
            _ => None,
        })
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        });
    let response_type = options
        .and_then(|o| match o {
            Value::Object(map) => map.get("responseType"),
            _ => None,
        })
        .and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        });
    let headers = options.and_then(|o| match o {
        Value::Object(map) => map.get("headers").and_then(|h| match h {
            Value::Object(hm) => {
                let mut m = serde_json::Map::new();
                for (k, v) in hm {
                    if let Value::String(s) = v {
                        m.insert(k.clone(), serde_json::Value::String(s.clone()));
                    }
                }
                Some(serde_json::Value::Object(m))
            }
            _ => None,
        }),
        _ => None,
    });
    let mut obj = serde_json::Map::new();
    obj.insert("method".to_string(), serde_json::Value::String(method));
    if let Some(b) = body {
        obj.insert("body".to_string(), serde_json::Value::String(b));
    }
    if let Some(rt) = response_type {
        obj.insert("responseType".to_string(), serde_json::Value::String(rt));
    }
    if let Some(h) = headers {
        obj.insert("headers".to_string(), h);
    }
    serde_json::Value::Object(obj).to_string()
}

/// Host interface for platform bindings.
pub trait Host {
    /// CleverScript `fetch(url, options?)` → **response object** (see [`host_fetch_object`]).
    ///
    /// Fields (stable contract for web WASM + Android):
    /// - **`ok`** (`bool`): `true` for HTTP **2xx**
    /// - **`status`** (`number`): HTTP status, or **0** on transport / host errors
    /// - **`text`** (`string`): response body as UTF-8 text (may be empty)
    /// - **`error`** (`string`, optional): host or network message when the call fails
    fn fetch(&self, url: &str, options: Option<&Value>) -> Result<Value, String>;

    /// navigate(path) -> ()
    fn navigate(&self, path: &str) -> Result<(), String>;

    /// createElement(tag, props, children) -> element descriptor
    fn create_element(
        &self,
        tag: &str,
        props: &Value,
        children: &[Value],
    ) -> Result<Value, String>;

    /// import(path) -> module object with default, named exports
    fn load_module(&self, path: &str) -> Result<Value, String>;

    /// Forward `console.log` / `warn` / `error` from hooks (Tier 5). Default: no-op.
    fn log(&self, level: &str, message: &str) {
        let _ = (level, message);
    }
}

/// Mock host for testing. Records all calls.
#[derive(Debug, Default)]
pub struct MockHost {
    pub fetch_calls: RefCell<Vec<(String, Option<Value>)>>,
    pub navigate_calls: RefCell<Vec<String>>,
    pub create_element_calls: RefCell<Vec<(String, Value, Vec<Value>)>>,
    pub load_module_calls: RefCell<Vec<String>>,
    pub log_calls: RefCell<Vec<(String, String)>>,
    /// Modules to return from load_module: path -> module (Object with default, etc.)
    pub modules: RefCell<std::collections::HashMap<String, Value>>,
}

impl MockHost {
    pub fn new() -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self::default()))
    }

    /// Register a module to return from load_module.
    pub fn register_module(&self, path: &str, module: Value) {
        self.modules.borrow_mut().insert(path.to_string(), module);
    }
}

impl Host for MockHost {
    fn fetch(&self, url: &str, options: Option<&Value>) -> Result<Value, String> {
        self.fetch_calls
            .borrow_mut()
            .push((url.to_string(), options.cloned()));
        Ok(host_fetch_object(true, 200.0, format!("mock-body:{url}"), None))
    }

    fn navigate(&self, path: &str) -> Result<(), String> {
        self.navigate_calls.borrow_mut().push(path.to_string());
        Ok(())
    }

    fn create_element(
        &self,
        tag: &str,
        props: &Value,
        children: &[Value],
    ) -> Result<Value, String> {
        self.create_element_calls
            .borrow_mut()
            .push((tag.to_string(), props.clone(), children.to_vec()));
        Ok(Value::Object(
            [
                ("type".to_string(), Value::String("element".to_string())),
                ("tag".to_string(), Value::String(tag.to_string())),
                ("props".to_string(), props.clone()),
                (
                    "children".to_string(),
                    Value::Array(children.to_vec()),
                ),
            ]
            .into_iter()
            .collect(),
        ))
    }

    fn load_module(&self, path: &str) -> Result<Value, String> {
        self.load_module_calls.borrow_mut().push(path.to_string());
        self.modules
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| format!("Module not found: {}", path))
    }

    fn log(&self, level: &str, message: &str) {
        self.log_calls
            .borrow_mut()
            .push((level.to_string(), message.to_string()));
    }
}

/// Host that loads modules from a path->source map. Used for dynamic import() in WASM.
/// Resolves path to source, parses, and returns module exports (default export function).
/// When loading child modules, uses parent_host (if set) so child can resolve imports like 'react'.
pub struct ModuleMapHost {
    modules: HashMap<String, String>,
    cache: RefCell<HashMap<String, Value>>,
    /// Load errors, so a broken module is parsed once per host rather than once per render.
    failed: RefCell<HashMap<String, String>>,
    parent_host: RefCell<Option<HostHandle>>,
}

impl ModuleMapHost {
    pub fn new(modules: HashMap<String, String>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            modules,
            cache: RefCell::new(HashMap::new()),
            failed: RefCell::new(HashMap::new()),
            parent_host: RefCell::new(None),
        }))
    }

    pub fn add_module(&mut self, path: impl Into<String>, source: impl Into<String>) {
        let path = path.into();
        self.cache.get_mut().remove(&path);
        self.failed.get_mut().remove(&path);
        self.modules.insert(path, source.into());
    }

    /// Set the parent host for resolving child module imports (e.g. 'react').
    pub fn set_parent_host(&self, host: HostHandle) {
        *self.parent_host.borrow_mut() = Some(host);
    }

    fn load_uncached(&self, path: &str) -> Result<Value, String> {
        let source = self
            .modules
            .get(path)
            .ok_or_else(|| format!("Module not found: {}", path))?;
        let program = crate::parse_with_path(source, Some(path)).map_err(|e| e.to_string())?;
        let analysis = crate::analyze(&program).map_err(|e| format!("Analysis error: {}", e))?;
        let mut runtime = crate::Runtime::new(program, analysis);
        // Imported modules need the same builtins as the entry hook (JSON.parse, Array, …).
        crate::run_state::inject_standard_builtins(&runtime);
        if let Some(ref host) = *self.parent_host.borrow() {
            runtime = runtime.with_host(host.clone());
        }
        runtime.get_module_exports_for_path(path).map_err(|e| e.to_string())
    }
}

impl Host for ModuleMapHost {
    fn fetch(&self, _url: &str, _options: Option<&Value>) -> Result<Value, String> {
        Err("fetch not implemented in ModuleMapHost".to_string())
    }

    fn navigate(&self, _path: &str) -> Result<(), String> {
        Err("navigate not implemented in ModuleMapHost".to_string())
    }

    fn create_element(
        &self,
        _tag: &str,
        _props: &Value,
        _children: &[Value],
    ) -> Result<Value, String> {
        Err("createElement not implemented in ModuleMapHost".to_string())
    }

    fn load_module(&self, path: &str) -> Result<Value, String> {
        if let Some(cached) = self.cache.borrow().get(path).cloned() {
            return Ok(cached);
        }
        if let Some(failed) = self.failed.borrow().get(path).cloned() {
            return Err(failed);
        }
        let loaded = self.load_uncached(path);
        match &loaded {
            Ok(exports) => {
                self.cache.borrow_mut().insert(path.to_string(), exports.clone());
            }
            Err(e) => {
                self.failed.borrow_mut().insert(path.to_string(), e.clone());
            }
        }
        loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_map_json_parse_available_in_imported_module() {
        let host = ModuleMapHost::new(HashMap::from([(
            "parse.jsx".to_string(),
            r#"
export function parseCount(text) {
  const d = JSON.parse(text)
  return d.results.length
}
"#
            .to_string(),
        )]));

        let module = host.borrow().load_module("parse.jsx").unwrap();
        let Value::Object(exports) = module else {
            panic!("module exports must be an object");
        };
        let Some(f) = exports.get("parseCount") else {
            panic!("parseCount export missing");
        };
        // Call via a tiny runtime entry that imports the helper would be heavier;
        // Native/Function call through Runtime::call_value needs a Runtime.
        // Smoke: ensure the export's captured env has JSON.
        let Value::Function { env, .. } = f else {
            panic!("parseCount must be a function");
        };
        assert!(
            env.borrow().get("JSON").is_some(),
            "imported module env must include JSON builtin"
        );
    }

    #[test]
    fn module_map_loads_named_only_exports_with_module_identity() {
        let host = ModuleMapHost::new(HashMap::from([(
            "icons.jsx".to_string(),
            "export function Icon() { return <span>icon</span> }".to_string(),
        )]));

        let module = host.borrow().load_module("icons.jsx").unwrap();
        let Value::Object(exports) = module else {
            panic!("module exports must be an object");
        };
        let Some(Value::Function {
            component_module_path,
            ..
        }) = exports.get("Icon")
        else {
            panic!("named Icon export missing");
        };
        assert_eq!(component_module_path.as_deref(), Some("icons.jsx"));
        assert!(!exports.contains_key("default"));
    }

    #[test]
    fn module_map_parse_error_names_file_once_and_is_memoized() {
        let host = ModuleMapHost::new(HashMap::from([(
            "chrome/Dock.jsx".to_string(),
            "export default function Dock() {\n  return <nav>{</nav>\n}\n".to_string(),
        )]));
        let err = host.borrow().load_module("chrome/Dock.jsx").unwrap_err();
        assert!(err.starts_with("Parse error: chrome/Dock.jsx:"), "{err}");
        assert_eq!(err.matches("Parse error").count(), 1, "{err}");
        assert!(host.borrow().failed.borrow().contains_key("chrome/Dock.jsx"));
        assert_eq!(host.borrow().load_module("chrome/Dock.jsx").unwrap_err(), err);

        host.borrow_mut()
            .add_module("chrome/Dock.jsx", "export default function Dock() { return <nav /> }");
        assert!(host.borrow().load_module("chrome/Dock.jsx").is_ok(), "fixed source reloads");
    }
}

