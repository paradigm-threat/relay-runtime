//! CleverScript automatic error containment: shared helpers for hosts.
//!
//! The runtime contains failures at the smallest enclosing slot:
//! - a JSX child expression that throws is dropped; siblings render,
//! - a component that throws renders a `relay-error-boundary` div in its place,
//! - an `import` whose module fails to load (missing, parse error, top-level throw) binds
//!   stubs that throw that load error, so each `<Imported />` slot gets its own boundary.
//!
//! Only failures of the entry hook itself (its own parse error, or the default export
//! throwing) escape `Runtime::run`. Hosts turn those into one readable panel with
//! [`hook_error_vnode`], and on live reload keep the last-good tree under the panel with
//! [`with_error_banner`] (the web host's `renderHookErrorUI(..., { keepContent: true })`).

use crate::error::RuntimeError;
use crate::vdom::{PropValue, VNode};
use std::collections::HashMap;

/// Class on the per-component fallback rendered by the runtime.
pub const ERROR_BOUNDARY_CLASS: &str = "relay-error-boundary";
/// Class on the host-level hook error panel (same as the web host).
pub const HOOK_ERROR_CLASS: &str = "relay-hook-error";
/// Marks the wrapper that pairs a hook error panel with the last-good tree.
pub const ERROR_BANNER_ATTR: &str = "data-relay-error-banner";

/// One component slot that rendered the runtime's error boundary instead of its content.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainedError {
    pub component: String,
    pub message: String,
}

/// Every error boundary in `tree`, in document order.
pub fn contained_errors(tree: &VNode) -> Vec<ContainedError> {
    let mut out = Vec::new();
    collect_contained(tree, &mut out);
    out
}

fn collect_contained(node: &VNode, out: &mut Vec<ContainedError>) {
    let VNode::Element { props, children, .. } = node else {
        return;
    };
    if let Some(PropValue::String(component)) = props.get("data-error-boundary") {
        let message = match props.get("data-error-message") {
            Some(PropValue::String(m)) => m.clone(),
            _ => String::new(),
        };
        out.push(ContainedError { component: component.clone(), message });
        return;
    }
    for c in children {
        collect_contained(c, out);
    }
}

/// `file:line:column: message`, the offending source line with a caret, then the call stack.
pub fn readable_error(e: &RuntimeError) -> String {
    match e {
        RuntimeError::ParseDetail(d) => format!("Parse error: {}", d.display().trim_end()),
        RuntimeError::RuntimeDetail(d) => {
            let mut out = format!("Runtime error: {}", d.message);
            let mut frames: Vec<&str> = Vec::new();
            for f in &d.call_stack {
                if frames.last() != Some(&f.as_str()) {
                    frames.push(f);
                }
            }
            if !frames.is_empty() {
                out.push_str("\n  at ");
                out.push_str(&frames.join(" → "));
            }
            out
        }
        other => other.to_string(),
    }
}

fn style(pairs: &[(&str, &str)]) -> PropValue {
    PropValue::Style(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

fn div(props: HashMap<String, PropValue>, children: Vec<VNode>) -> VNode {
    VNode::Element { tag: "div".to_string(), props, children, key: None }
}

/// Host-level hook error panel: a title and one line per message line (hosts without
/// `white-space: pre-wrap` still show the caret under the right column).
pub fn hook_error_vnode(title: &str, message: &str) -> VNode {
    let line_style = style(&[("fontFamily", "monospace"), ("fontSize", "13px"), ("color", "#ffb4b4")]);
    let mut children = vec![div(
        HashMap::from([(
            "style".to_string(),
            style(&[("fontWeight", "bold"), ("fontSize", "14px"), ("color", "#fecaca"), ("marginBottom", "4px")]),
        )]),
        vec![VNode::Text(title.to_string())],
    )];
    for line in message.lines().filter(|l| !l.trim().is_empty()) {
        children.push(div(
            HashMap::from([("style".to_string(), line_style.clone())]),
            vec![VNode::Text(line.to_string())],
        ));
    }
    div(
        HashMap::from([
            ("className".to_string(), PropValue::String(HOOK_ERROR_CLASS.to_string())),
            ("data-error-message".to_string(), PropValue::String(message.to_string())),
            (
                "style".to_string(),
                style(&[
                    ("backgroundColor", "#2a0f0f"),
                    ("border", "1px solid #7f1d1d"),
                    ("borderRadius", "6px"),
                    ("padding", "10px 12px"),
                    ("margin", "8px"),
                    ("flexDirection", "column"),
                ]),
            ),
        ]),
        children,
    )
}

/// Pair `panel` with the last-good `content` so readers keep the previous render.
/// Re-applying to an already-bannered tree swaps the panel instead of stacking another.
pub fn with_error_banner(content: VNode, panel: VNode) -> VNode {
    let content = strip_error_banner(content);
    div(
        HashMap::from([
            (ERROR_BANNER_ATTR.to_string(), PropValue::String("1".to_string())),
            ("style".to_string(), style(&[("flexDirection", "column")])),
        ]),
        vec![panel, content],
    )
}

/// The last-good tree beneath a banner, or `tree` itself when it has none.
pub fn strip_error_banner(tree: VNode) -> VNode {
    match tree {
        VNode::Element { props, mut children, .. } if props.contains_key(ERROR_BANNER_ATTR) && children.len() == 2 => {
            children.pop().unwrap_or(VNode::Empty)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{ParseErrorDetail, RuntimeErrorDetail, SourceLoc};

    #[test]
    fn readable_parse_error_has_location_and_caret() {
        let e = RuntimeError::ParseDetail(ParseErrorDetail {
            message: "Expected '}'".into(),
            loc: SourceLoc::new(Some("hooks/client/chrome/Dock.jsx".into()), 2, 15, 40),
            source_line: Some("return <nav>{</nav>".into()),
        });
        let s = readable_error(&e);
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines[0], "Parse error: hooks/client/chrome/Dock.jsx:2:15: Expected '}'");
        assert_eq!(lines[1], "  return <nav>{</nav>");
        assert_eq!(lines[2].find('^'), Some(16), "caret under column 15: {s}");
    }

    #[test]
    fn readable_runtime_error_collapses_repeated_frames() {
        let e = RuntimeError::RuntimeDetail(RuntimeErrorDetail {
            message: "Not a function".into(),
            call_stack: vec!["App".into(), "function".into(), "function".into(), "Dock.jsx".into()],
            locals: Default::default(),
        });
        assert_eq!(readable_error(&e), "Runtime error: Not a function\n  at App → function → Dock.jsx");
    }

    #[test]
    fn hook_error_panel_has_one_line_per_message_line() {
        let panel = hook_error_vnode("Hook error", "line one\n  src\n  ^\n");
        let VNode::Element { props, children, .. } = &panel else { panic!() };
        assert_eq!(props.get("className"), Some(&PropValue::String(HOOK_ERROR_CLASS.into())));
        assert_eq!(children.len(), 4);
        assert_eq!(panel.text_content(), "Hook errorline one  src  ^");
    }

    #[test]
    fn banner_wraps_last_good_and_replaces_instead_of_stacking() {
        let good = VNode::Text("last good".into());
        let once = with_error_banner(good.clone(), hook_error_vnode("Reload failed", "first"));
        let twice = with_error_banner(once, hook_error_vnode("Reload failed", "second"));
        let VNode::Element { children, .. } = &twice else { panic!() };
        assert_eq!(children.len(), 2);
        assert!(twice.text_content().contains("second"));
        assert!(!twice.text_content().contains("first"));
        assert_eq!(strip_error_banner(twice), good);
    }

    #[test]
    fn contained_errors_lists_boundaries_in_order() {
        let boundary = |name: &str| VNode::Element {
            tag: "div".into(),
            props: HashMap::from([
                ("data-error-boundary".to_string(), PropValue::String(name.into())),
                ("data-error-message".to_string(), PropValue::String(format!("{name} broke"))),
            ]),
            children: vec![],
            key: None,
        };
        let tree = div(HashMap::new(), vec![boundary("A"), div(HashMap::new(), vec![boundary("B")])]);
        let names: Vec<String> = contained_errors(&tree).into_iter().map(|e| e.component).collect();
        assert_eq!(names, ["A", "B"]);
    }
}
