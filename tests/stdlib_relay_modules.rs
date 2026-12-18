//! ES6 builtins + @relay/* smoke tests for CleverScript host helpers.
//! Includes `@relay/schedule` day-desk / hostname gating regressions.

use relay_runtime::host::{host_fetch_object, Host, HostHandle, MockHost};
use relay_runtime::run_state::{
    clear_tip_get_cache, inject_standard_builtins, set_host_for_lazy, tip_cached_get,
};
use relay_runtime::value::Value;
use relay_runtime::{analyze, parse, Runtime};
use std::cell::RefCell;
use std::rc::Rc;

fn eval_expr(src: &str) -> Value {
    let wrapped = format!("export default function App() {{ return ({src}); }}");
    let program = parse(&wrapped).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    let mut rt = Runtime::new(program, analysis).with_host(MockHost::new());
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(map) => map.get("default").cloned().expect("default"),
        _ => panic!("expected object exports"),
    };
    rt.call_value(&f, &[]).expect("call")
}

#[test]
fn parse_int_math_number_sort_replace_all() {
    assert_eq!(eval_expr(r#"parseInt("42", 10)"#), Value::Number(42.0));
    assert_eq!(eval_expr(r#"Math.max(1, 9, 3)"#), Value::Number(9.0));
    assert_eq!(eval_expr(r#"Number.from("3.5")"#), Value::Number(3.5));
    assert_eq!(
        eval_expr(r#"[3,1,2].sort((a,b) => a - b)"#),
        Value::Array(vec![
            Value::Number(1.0),
            Value::Number(2.0),
            Value::Number(3.0)
        ])
    );
    assert_eq!(
        eval_expr(r#""aa-bb-aa".replaceAll("aa", "x")"#),
        Value::String("x-bb-x".into())
    );
    assert!(matches!(eval_expr("undefined"), Value::Null));
}

#[test]
fn date_from_and_iso() {
    let v = eval_expr(r#"Date.from("2020-01-02T03:04:05Z").toISOString()"#);
    match v {
        Value::String(s) => assert!(s.starts_with("2020-01-02T03:04:05"), "{s}"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn relay_path_util_modules() {
    let src = r#"
import { basename, join, normalizeRel, resolveRel, parentDir, siteHref, resolveAssetUrl, rewriteMarkdownAssetUrls, portraitSiblingSrc, repoRelFromMediaSrc, safeImgDomId, readHashImgSrc, galleryImgHash, galleryDisplaySrc, portraitSiblingIfPresent } from '@relay/path';
import { take, sortBy, slugify, uniqueId, includes, splitSentences, takeSentenceChunk, underscoresToSpaces, searchTopicSegment } from '@relay/util';
import { formatTiny } from '@relay/date';
import { neighborPaths, isFeelingLuckyCandidate, pickFeelingLuckyPath, buildDirTree, dirExpandPaths, nestTocItems } from '@relay/catalog';
export default function App() {
  const rows = [{ path: 'b.md', _updated: '2020-01-01' }, { path: 'a.md', _updated: '2021-01-01' }];
  const sorted = sortBy(rows, '_updated', true);
  const used = ['intro'];
  const uid = uniqueId('intro', used);
  const nb = neighborPaths('b.md', [{ path: 'a.md' }, { path: 'b.md' }, { path: 'c.md' }]);
  const lucky = pickFeelingLuckyPath([{ path: 'page.md' }, { path: 'blog/x.md' }], 1);
  const md = rewriteMarkdownAssetUrls('![](./pic.png)', 'dir/a.md', 'https://mirror.example');
  const map = { yes: true };
  const sents = splitSentences('Hi. Bye!');
  const chunk = takeSentenceChunk(sents, 0, 20);
  const dtree = buildDirTree([{ path: 'history/a.md' }, { path: 'history/chronology/b.md' }]);
  const dpaths = dirExpandPaths('history/chronology/b.md');
  const tocNest = nestTocItems([{ id: 'w', title: 'W', level: 1 }, { id: 's', title: 'S', level: 2 }]);
  return basename(join(['docs', 'x.md']))
    + '|' + take(sorted, 1)[0].path
    + '|' + formatTiny('2026-07-18T00:00:00Z')
    + '|' + slugify('Hello World')
    + '|' + underscoresToSpaces('bibi_death')
    + '|' + searchTopicSegment('Bibi death!')
    + '|' + uid
    + '|' + (includes(used, 'intro') ? 'y' : 'n')
    + '|' + normalizeRel('/foo/bar.md')
    + '|' + resolveRel('../z.md', 'dir/a.md', '')
    + '|' + parentDir('dir/a.md')
    + '|' + siteHref('https://park.example', '/x.md')
    + '|' + resolveAssetUrl('./pic.png', 'dir/a.md', 'https://mirror.example')
    + '|' + nb.prev + '>' + nb.next
    + '|' + (isFeelingLuckyCandidate('blog/x.md') ? 'L' : 'n')
    + '|' + lucky
    + '|' + md
    + '|' + portraitSiblingSrc('/a/b.png?w=800')
    + '|' + portraitSiblingSrc('/a/b-portrait.png')
    + '|' + repoRelFromMediaSrc('https://ex/a/b.png?x=1')
    + '|' + safeImgDomId('/a.png')
    + '|' + readHashImgSrc('#img=/z.png')
    + '|' + galleryImgHash('/z.png')
    + '|' + galleryDisplaySrc('/lo.png', '/hi.png')
    + '|' + portraitSiblingIfPresent('/a/b.png', map)
    + '|' + sents.length
    + '|' + chunk.text
    + '|' + chunk.next
    + '|' + dtree.count
    + '|' + dtree.folders[0].path
    + '|' + dpaths[1]
    + '|' + tocNest[0].children[0].id;
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert!(s.starts_with("x.md|a.md|"), "{s}");
            assert!(s.contains("Jul"), "{s}");
            assert!(s.contains("|hello_world|"), "{s}");
            assert!(s.contains("|bibi death|"), "{s}");
            assert!(s.contains("|Bibi_death|"), "{s}");
            assert!(s.contains("|intro_1|"), "{s}");
            assert!(s.contains("|y|"), "{s}");
            assert!(s.contains("|foo/bar.md|"), "{s}");
            assert!(s.contains("|z.md|") || s.contains("|dir/z.md|"), "{s}");
            assert!(s.contains("|dir|"), "{s}");
            assert!(s.contains("https://park.example/x.md"), "{s}");
            assert!(s.contains("https://mirror.example/dir/pic.png"), "{s}");
            assert!(s.contains("|a.md>c.md|"), "{s}");
            assert!(s.contains("|L|"), "{s}");
            assert!(s.contains("|blog/x.md|"), "{s}");
            assert!(s.contains("![](https://mirror.example/dir/pic.png)"), "{s}");
            assert!(s.contains("|/a/b-portrait.png?w=800|"), "{s}");
            assert!(s.contains("|a/b.png|"), "{s}");
            assert!(s.contains("|img--a-png|"), "{s}");
            assert!(s.contains("|/z.png|img=/z.png|/hi.png|"), "{s}");
            // map has no matching repo-rel key → empty invent (positive case is unit-tested)
            assert!(s.contains("|/hi.png||2|Hi. Bye!|2|2|history|history/chronology|s"), "{s}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn relay_catalog_dir_index_listing_cs() {
    let src = r#"
import { buildDirTree, autoIndexDirFromPath, shouldTryDirectoryIndex, dirTreeNode, dirTreeHasKids, dirIndexListing } from '@relay/catalog';
export default function App() {
  const dtree = buildDirTree([{ path: 'history/a.md', _title: 'A' }, { path: 'history/chronology/b.md', _title: 'B' }]);
  const hubDir = autoIndexDirFromPath('history/page.md');
  const tryHub = shouldTryDirectoryIndex('history/page.md') ? 'Y' : 'n';
  const histKids = dirTreeHasKids(dirTreeNode(dtree, 'history')) ? 'K' : 'n';
  const listing = dirIndexListing(dtree, 'history', { maxDocs: 10 });
  return hubDir + '|' + tryHub + '|' + histKids + '|' + listing.documents.length + '|' + listing.categories.length + '|' + listing.title;
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert_eq!(s, "history|Y|K|1|1|history", "{s}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn relay_path_normalize_lookup_http_href() {
    let src = r#"
import { normalizeHttpHref, lookupHttpHref } from '@relay/path';
export default function App() {
  const raw = '{"https://example.com/gone":{"reason":"http_404","status":404}}'
  const map = JSON.parse(raw)
  const hit = lookupHttpHref(map, "https://Example.COM/gone#x");
  const miss = lookupHttpHref(null, "https://example.com/x");
  const empty = lookupHttpHref({}, "https://example.com/gone");
  let reason = "miss";
  if (hit) {
    reason = hit.reason;
  }
  let missFlag = "n";
  if (miss) {
    missFlag = "y";
  }
  let emptyFlag = "n";
  if (empty) {
    emptyFlag = "y";
  }
  return normalizeHttpHref("https://Example.COM/Path#frag")
    + "|" + normalizeHttpHref("https://example.com/foo/")
    + "|" + normalizeHttpHref("https://example.com")
    + "|" + normalizeHttpHref("https://example.com/")
    + "|" + normalizeHttpHref("https://example.com:443/a?x=1")
    + "|" + normalizeHttpHref("http://example.com:80/a")
    + "|" + normalizeHttpHref("http://www.example.com/a")
    + "|" + normalizeHttpHref("/foo")
    + "|" + normalizeHttpHref("mailto:a@b.c")
    + "|" + normalizeHttpHref("https://")
    + "|" + reason
    + "|" + missFlag
    + "|" + emptyFlag;
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert_eq!(
                s,
                "https://example.com/Path|https://example.com/foo|https://example.com/|https://example.com/|https://example.com/a?x=1|http://example.com/a|http://www.example.com/a|/foo|mailto:a@b.c|https://|http_404|n|n"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn tip_cached_get_dedupes_fetch() {
    clear_tip_get_cache();
    let host = MockHost::new();
    set_host_for_lazy(Some(host.clone()));
    let a = tip_cached_get("/nav-index.txt").unwrap();
    let b = tip_cached_get("/nav-index.txt").unwrap();
    assert_eq!(a, b);
    let calls = host.borrow().fetch_calls.borrow().len();
    assert_eq!(calls, 1, "expected single fetch, got {calls}");
    set_host_for_lazy(None);
    clear_tip_get_cache();
}

#[test]
fn tip_cached_nav_index_rows_warms_parse() {
    use relay_runtime::tip_cached_nav_index_rows;
    clear_tip_get_cache();
    let text = "blog/a.md\tHello\t2026-01-01T00:00:00Z\nblog/b.md\tWorld\t2026-01-02T00:00:00Z\n";
    let a = tip_cached_nav_index_rows(text);
    let b = tip_cached_nav_index_rows(text);
    assert!(std::rc::Rc::ptr_eq(&a, &b), "expected same warmed Rc");
    assert_eq!(a.len(), 2);
    clear_tip_get_cache();
    let c = tip_cached_nav_index_rows(text);
    assert!(!std::rc::Rc::ptr_eq(&a, &c), "cache clear should re-parse");
    assert_eq!(c.len(), 2);
}

/// DirNav fixture shape: nested folders + expand ancestors for a deep file path.
#[test]
fn catalog_dir_tree_and_expand_paths_match_dirnav_fixture() {
    let src = r#"
import { buildDirTree, dirExpandPaths } from '@relay/catalog';
export default function App() {
  const rows = [
    { path: 'blog/a.md', title: 'Blog A' },
    { path: 'blog/nested/b.md', title: 'Nested B' },
    { path: 'science/x.md', title: 'Science X' },
  ];
  const tree = buildDirTree(rows);
  const paths = dirExpandPaths('blog/nested/b.md');
  const blog = tree.folders[0];
  let nestedName = '';
  if (blog && blog.folders && blog.folders[0]) {
    nestedName = blog.folders[0].name;
  }
  let nestedFile = '';
  if (blog && blog.folders && blog.folders[0] && blog.folders[0].files && blog.folders[0].files[0]) {
    nestedFile = blog.folders[0].files[0].path;
  }
  return paths[0] + '|' + paths[1] + '|' + blog.path + '|' + nestedName + '|' + nestedFile + '|' + tree.count;
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert!(
                s.starts_with("blog|blog/nested|blog|nested|blog/nested/b.md|"),
                "expected expand + nest shape, got {s}"
            );
            assert!(s.ends_with("|3") || s.contains("|3"), "three catalog rows: {s}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn relay_gallery_pop_image_and_root_tags() {
    let src = r#"
import { PopImage, ImageGalleryRoot, gallery, safeImgDomId, galleryDisplaySrc } from '@relay/gallery';
export default function App() {
  const pic = PopImage({ src: '/poster.jpg', alt: 'Poster', className: 'fb-movie-poster', highResSrc: '/poster-hi.jpg' });
  const root = ImageGalleryRoot({});
  gallery.registerGalleryImage({ src: '/a.png', alt: 'A' });
  gallery.openGalleryAt('/a.png');
  const open = gallery.galleryIsOpen() ? '1' : '0';
  const imgs = gallery.galleryImages();
  const n = imgs.length;
  gallery.closeGallery();
  const closed = gallery.galleryIsOpen() ? '1' : '0';
  return pic.tag + '|' + root.tag + '|' + pic.props.src + '|' + open + '|' + closed + '|' + n + '|' + safeImgDomId('/a.png') + '|' + galleryDisplaySrc('/lo.png', '/hi.png');
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert_eq!(
                s,
                "relay-pop-image|relay-image-gallery|/poster.jpg|1|0|1|img--a-png|/hi.png",
                "{s}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn relay_schedule_parse_filter_assignment() {
    std::env::set_var("CLEVOS_SERVER_ID", "ari-laptop");
    let src = r#"
import {
  computerName, validAt, parseDayMarkdown, filterForHost, hostsMatch,
  assignmentFor, shouldRegisterOs, capabilities
} from '@relay/schedule';
export default function App() {
  const md = '<ct-schedule at="07:00" action="play" hosts="ari-laptop,living-room-tv"><ct-playlist title="A" src="x"></ct-playlist></ct-schedule>\n'
    + '<ct-schedule at="10:00" action="play"><ct-playlist title="B" src="y"></ct-playlist></ct-schedule>\n'
    + '<ct-schedule at="25:99" action="play"><ct-playlist title="bad" src="z"></ct-playlist></ct-schedule>';
  const all = parseDayMarkdown(md);
  const mine = filterForHost(all, computerName());
  const nobi = filterForHost(all, 'nobiserv');
  const auto = {
    schedules: {
      day: {
        path: 'hooks/client/schedules/day.md',
        assignments: [
          { server: 'nobiserv', mode: 'broadcast' },
          { server: 'ari-laptop', mode: 'local' }
        ]
      }
    }
  };
  const asg = assignmentFor(auto, computerName());
  const caps = capabilities();
  return computerName()
    + '|' + (validAt('10:00') ? '1' : '0')
    + '|' + (validAt('25:00') ? '1' : '0')
    + '|' + ('' + all.length)
    + '|' + ('' + mine.length)
    + '|' + ('' + nobi.length)
    + '|' + (hostsMatch(['ari-laptop'], 'ari-laptop') ? '1' : '0')
    + '|' + (asg && asg.mode === 'local' ? '1' : '0')
    + '|' + (shouldRegisterOs(asg.mode) ? '1' : '0')
    + '|' + (shouldRegisterOs('broadcast') ? '1' : '0')
    + '|' + (caps && caps.jobsScheduleIsCooperativeOnly ? '1' : '0');
}
"#;
    let program = parse(src).expect("parse");
    let analysis = analyze(&program).expect("analyze");
    struct RelayHost;
    impl Host for RelayHost {
        fn fetch(&self, url: &str, _: Option<&Value>) -> Result<Value, String> {
            Ok(host_fetch_object(true, 200.0, format!("body:{url}"), None))
        }
        fn navigate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn create_element(
            &self,
            tag: &str,
            props: &Value,
            children: &[Value],
        ) -> Result<Value, String> {
            Ok(Value::Object(
                [
                    ("type".into(), Value::String("element".into())),
                    ("tag".into(), Value::String(tag.into())),
                    ("props".into(), props.clone()),
                    ("children".into(), Value::Array(children.to_vec())),
                ]
                .into_iter()
                .collect(),
            ))
        }
        fn load_module(&self, path: &str) -> Result<Value, String> {
            relay_runtime::relay_modules::try_load_relay_module(path)
                .ok_or_else(|| format!("missing {path}"))
        }
        fn log(&self, _: &str, _: &str) {}
    }
    let host: HostHandle = Rc::new(RefCell::new(RelayHost));
    let mut rt = Runtime::new(program, analysis).with_host(host);
    inject_standard_builtins(&rt);
    let exports = rt.get_module_exports().expect("exports");
    let f = match exports {
        Value::Object(o) => o.get("default").cloned().unwrap(),
        _ => panic!(),
    };
    let out = rt.call_value(&f, &[]).expect("call");
    match out {
        Value::String(s) => {
            assert_eq!(s, "ari-laptop|1|0|2|2|1|1|1|1|0|1", "{s}");
        }
        other => panic!("{other:?}"),
    }
}
