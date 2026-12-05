//! Phase 3: Automatic error containment.
//! TDD: When a child expression/element throws, sibling and parent still render.

use relay_runtime::containment::{contained_errors, ContainedError};
use relay_runtime::host::{HostHandle, ModuleMapHost};
use relay_runtime::{analyze, parse, runtime::Runtime, value_to_vnode, VNode};

fn module_host(mods: &[(&str, &str)]) -> HostHandle {
    let host = ModuleMapHost::new(
        mods.iter()
            .map(|(p, s)| (p.to_string(), s.to_string()))
            .collect(),
    );
    host.borrow().set_parent_host(host.clone() as HostHandle);
    host
}

fn render_contained(source: &str, host: Option<HostHandle>) -> (VNode, Runtime) {
    let program = parse(source).unwrap();
    let analysis = analyze(&program).unwrap();
    let mut runtime = Runtime::new(program, analysis);
    if let Some(h) = host {
        runtime = runtime.with_host(h);
    }
    let v = runtime
        .run()
        .unwrap_or_else(|e| panic!("contained error escaped the tree: {e}"));
    (value_to_vnode(&v).normalize(), runtime)
}

fn only_error(tree: &VNode) -> ContainedError {
    let errs = contained_errors(tree);
    assert_eq!(errs.len(), 1, "expected exactly one contained error: {errs:?}");
    errs.into_iter().next().unwrap()
}

#[test]
fn sibling_error_contained() {
    // One child throws at runtime (type error: "x" + 1), sibling renders. No crash.
    let source = r#"
export default function App() {
  const bad = "x"
  return (
    <div>
      <span>ok</span>
      <span>{bad + 1}</span>
      <span>also-ok</span>
    </div>
  )
}
"#;
    let program = parse(source).unwrap();
    let analysis = analyze(&program).unwrap();
    let mut runtime = Runtime::new(program, analysis);

    let result = runtime.run();
    assert!(result.is_ok(), "run should not crash despite child error");

    let v = result.unwrap();
    let tree = value_to_vnode(&v).normalize();
    let text = tree.text_content();
    // Should contain "ok" and "also-ok"; bad+1 (type error) is skipped
    assert!(text.contains("ok"), "first sibling should render");
    assert!(text.contains("also-ok"), "third sibling should render");
}

#[test]
fn nested_error_contained() {
    // Inner expression has runtime error (call non-function); outer and siblings still render.
    let source = r#"
export default function App() {
  const bad = 1
  return (
    <div>
      <span>before</span>
      <span>{bad()}</span>
      <span>after</span>
    </div>
  )
}
"#;
    let program = parse(source).unwrap();
    let analysis = analyze(&program).unwrap();
    let mut runtime = Runtime::new(program, analysis);

    let result = runtime.run();
    assert!(result.is_ok(), "run should not crash");

    let v = result.unwrap();
    let tree = value_to_vnode(&v).normalize();
    let text = tree.text_content();
    assert!(text.contains("before"));
    assert!(text.contains("after"));
}

#[test]
fn component_throw_renders_boundary_and_keeps_parent_and_siblings() {
    let source = r#"
function Bad() {
  const n = 1
  return n()
}
export default function App() {
  return (
    <main>
      <h1>Title</h1>
      <Bad />
      <p>footer</p>
    </main>
  )
}
"#;
    let (tree, runtime) = render_contained(source, None);
    let text = tree.text_content();
    assert!(text.contains("Title") && text.contains("footer"), "{text}");
    let err = only_error(&tree);
    assert_eq!(err.component, "Bad");
    assert!(err.message.contains("Not a function"), "{}", err.message);
    assert!(runtime.call_stack.is_empty(), "call stack leaked: {:?}", runtime.call_stack);
}

#[test]
fn repeated_contained_errors_do_not_accumulate_call_stack() {
    // Stale frames from earlier contained errors used to pile into every later message
    // ("at A → function → function → …"), the React-style cascade this runtime avoids.
    let source = r#"
function Bad(props) {
  const n = props.n
  return n()
}
export default function App() {
  const items = [1, 2, 3, 4, 5]
  return <ul>{items.map((i) => <li key={i}><Bad n={i} /></li>)}</ul>
}
"#;
    let (tree, runtime) = render_contained(source, None);
    let errs = contained_errors(&tree);
    assert_eq!(errs.len(), 5, "{errs:?}");
    for e in &errs {
        assert_eq!(e.message, errs[0].message, "messages must not grow per contained error");
    }
    assert!(runtime.call_stack.is_empty(), "call stack leaked: {:?}", runtime.call_stack);
}

#[test]
fn sibling_module_error_does_not_name_previous_failing_module() {
    let host = module_host(&[
        (
            "hooks/client/chrome/Dock.jsx",
            "export default function Dock() {\n  const x = 1\n  return x()\n}\n",
        ),
        (
            "hooks/client/chrome/Clock.jsx",
            "export default function Clock() {\n  const y = 2\n  return y()\n}\n",
        ),
    ]);
    let source = r#"
import Dock from 'hooks/client/chrome/Dock.jsx'
import Clock from 'hooks/client/chrome/Clock.jsx'
export default function App() {
  return <div><Dock /><Clock /></div>
}
"#;
    let (tree, _) = render_contained(source, Some(host));
    let errs = contained_errors(&tree);
    assert_eq!(errs.len(), 2, "{errs:?}");
    assert!(errs[0].message.contains("Dock.jsx"), "{}", errs[0].message);
    assert!(errs[1].message.contains("Clock.jsx"), "{}", errs[1].message);
    assert!(
        !errs[1].message.contains("Dock.jsx"),
        "Clock's error must not carry Dock's stale frame: {}",
        errs[1].message
    );
}

#[test]
fn broken_import_parse_error_is_contained_to_its_slot() {
    let host = module_host(&[(
        "hooks/client/chrome/Dock.jsx",
        "export default function Dock() {\n  return <nav>{</nav>\n}\n",
    )]);
    let source = r#"
import Dock from 'hooks/client/chrome/Dock.jsx'
export default function App() {
  return (
    <div>
      <header>Shell title</header>
      <Dock />
      <section>desktop body</section>
    </div>
  )
}
"#;
    let (tree, _) = render_contained(source, Some(host));
    let text = tree.text_content();
    assert!(text.contains("Shell title") && text.contains("desktop body"), "{text}");
    let err = only_error(&tree);
    assert_eq!(err.component, "Dock");
    assert!(err.message.contains("Parse error: hooks/client/chrome/Dock.jsx:"), "file:line: {}", err.message);
    assert_eq!(
        err.message.matches("Parse error").count(),
        1,
        "parse error prefix must not cascade: {}",
        err.message
    );
}

#[test]
fn nested_broken_import_is_contained_inside_parent_module() {
    let host = module_host(&[
        (
            "hooks/client/chrome/Dock.jsx",
            "import Icon from 'hooks/client/chrome/Icon.jsx'\nexport default function Dock() {\n  return <nav>dock-ok<Icon /></nav>\n}\n",
        ),
        ("hooks/client/chrome/Icon.jsx", "export default function Icon( {\n"),
    ]);
    let source = r#"
import Dock from 'hooks/client/chrome/Dock.jsx'
export default function App() {
  return <div><Dock /></div>
}
"#;
    let (tree, _) = render_contained(source, Some(host));
    assert!(tree.text_content().contains("dock-ok"), "Dock itself still renders");
    let err = only_error(&tree);
    assert_eq!(err.component, "Icon");
    assert!(err.message.contains("Icon.jsx"), "{}", err.message);
    assert!(!err.message.contains("Dock.jsx"), "no parent-module noise: {}", err.message);
    assert!(err.message.matches("error:").count() <= 2, "no nested error prefixes: {}", err.message);
}

#[test]
fn missing_module_import_is_contained() {
    let host = module_host(&[]);
    let source = r#"
import Widget from 'hooks/client/Widget.jsx'
export default function App() {
  return <div><p>still here</p><Widget /></div>
}
"#;
    let (tree, _) = render_contained(source, Some(host));
    assert!(tree.text_content().contains("still here"));
    let err = only_error(&tree);
    assert_eq!(err.component, "Widget");
    assert!(err.message.contains("hooks/client/Widget.jsx"), "{}", err.message);
}


#[test]
fn dropped_child_expression_is_reported_to_host_not_silent() {
    use relay_runtime::host::MockHost;
    let mock = MockHost::new();
    let source = r#"
export default function App() {
  const t = null
  return <div><span>ok</span><span>{t.now()}</span></div>
}
"#;
    let (tree, _) = render_contained(source, Some(mock.clone()));
    assert!(tree.text_content().contains("ok"));
    let logs = mock.borrow().log_calls.borrow().clone();
    assert!(
        logs.iter().any(|(level, msg)| level == "warn" && msg.contains("contained JSX child error")),
        "{logs:?}"
    );
}

#[test]
fn component_boundary_is_reported_to_host() {
    use relay_runtime::host::MockHost;
    let mock = MockHost::new();
    let source = "function Bad() {\n  const n = 1\n  return n()\n}\nexport default function App() {\n  return <div><Bad /></div>\n}\n";
    let (tree, _) = render_contained(source, Some(mock.clone()));
    assert_eq!(only_error(&tree).component, "Bad");
    let logs = mock.borrow().log_calls.borrow().clone();
    assert!(logs.iter().any(|(level, msg)| level == "error" && msg.contains("<Bad>")), "{logs:?}");
}

#[test]
fn nested_fragment_inside_fragment_child_renders() {
    // Element children used to drop a fragment nested inside a fragment child.
    let source = r#"
export default function App() {
  return <div><><span>outer</span><><span>inner</span></></></div>
}
"#;
    let (tree, _) = render_contained(source, None);
    let text = tree.text_content();
    assert!(text.contains("outer") && text.contains("inner"), "{text}");
}

#[test]
fn multiline_boundary_message_is_split_into_lines() {
    fn texts(v: &VNode, out: &mut Vec<String>) {
        match v {
            VNode::Text(t) => out.push(t.clone()),
            VNode::Element { children, .. } => children.iter().for_each(|c| texts(c, out)),
            VNode::Empty => {}
        }
    }
    let host = module_host(&[("Dock.jsx", "export default function Dock() {\n  return <nav>{</nav>\n}\n")]);
    let source = "import Dock from 'Dock.jsx'\nexport default function App() {\n  return <div><Dock /></div>\n}\n";
    let (tree, _) = render_contained(source, Some(host));
    let mut lines = Vec::new();
    texts(&tree, &mut lines);
    assert!(lines.len() >= 2, "source line / caret on their own lines: {lines:?}");
    assert!(lines[0].starts_with("[Dock] "), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains('\n')), "no raw newlines in text nodes: {lines:?}");
    assert!(lines.iter().any(|l| l.trim() == "^"), "caret line kept: {lines:?}");
}
