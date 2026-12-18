# SI Markdown harness fixture

Native SI panel Markdown tab and relay-runtime `MarkdownRenderer` (md2ast) share this recognition sample.

## Findings

- Profile D home is **Compose**, not park WebView.
- SI default = **native**; WebView SI = Settings alternate.
- Perf: `RELAY_PERF_MD_CANCEL_BEFORE_PARSE`, `RELAY_PERF_MD_SSR_FAST_PATH`.

## Tabs

| Tab | Expect |
|-----|--------|
| Overview | Native SI chrome |
| Findings | Bullet list recognition |
| Markdown | Headings + emphasis |

Compare WebView SI (`clevos.si.renderer=webview`) against this native path without rebuild.
