# Android ↔ web tester (relay-runtime)

**Canonical tester doc for this crate.** Keep it current: if you change Android/web test behavior, update **Current state**, **Next steps**, and the **Progress log** in the same change (see [Agent instructions](#agent-instructions)).

Last reviewed: **2026-12-06**.

This is the build-and-compare loop. Do **not** start in the product Android client. Runtime first, same **client hooks** on web and **native** Android (views — not WebView). **Web is the authoring / recognition reference**, not a pixel SoT — see [`STYLE_RESOLUTION.md`](STYLE_RESOLUTION.md) § Experience parity.

Glossary (app vs APK, client vs server hooks, `.relay.yaml`, why CleverScript): **[TERMINOLOGY.md](TERMINOLOGY.md)**.

---

## What this harness runs

The demo is **not** a full Relay app: there is **no** `.relay.yaml` in `android-demo/` or `examples/wasm-test/`. Both sides load a **client hook** at **`hooks/app.jsx`**. Server hooks are not in the APK walkthrough; they still matter when the **product** client talks to a gateway.

**Client hook (this tester)** — default export is a VNode tree. Same file on wasm-test and the APK:

```jsx
export default function App() {
    return (
        <StyleContext src="theme.yaml">
            <AppMain />
        </StyleContext>
    )
}
```

Walk those **client** sections on both hosts: counter / `useState`, style keywords, flex, headings, nested structure. Hooks must not use `document` / `window`.

**Product repo** (not this harness) maps roles in `.relay.yaml`:

```yaml
client:
  hooks:
    get:
      path: hooks/client/get.jsx   # UI — same engine as the demo App()
server:
  hooks:
    get:
      path: hooks/server/get.cs    # gateway GET / SSR — not in the APK
```

A **server** GET hook returns HTTP (or SSR of the client hook), not a native view tree:

```
export default function run(ctx, next) {
  if (wantsSiteShell(ctx)) {
    var ssr = ssrClientHookFromGetContext(ctx, {
      clientHookPath: "hooks/client/get.jsx"
    });
    if (ssr !== null) { return ssr; }
  }
  // markdown / image / next…
}
```

---

## Current state (2026-08-15)

| Piece | Status | Notes |
|-------|--------|-------|
| **Engine** | Shipped | Rust CleverScript in this crate. Android loads **`librelay_runtime.so`** (JNI), not npm. **themed-styler** is compiled in. |
| **Style contract** | Shipped | Runtime resolves `className` + theme → `props.style`. Kotlin **applies** only; it must not parse Tailwind. |
| **In-tree test APK** | Exists | `android-demo/` — `./scripts/build-install-demo.sh` installs `com.clevertree.relayruntime.demo`. Entry `hooks/app.jsx`. JNI, `HookRenderer`, `VNodeRenderer` (text, color, padding, radius, flex via LinearLayout). |
| **Web test app** | Exists | `examples/wasm-test/` — `./scripts/test-wasm.sh` → `http://localhost:8765/examples/wasm-test/`. |
| **Hook sync** | Incomplete | Demo JSX lives in both `android-demo/src/main/assets/hooks/` and `examples/wasm-test/hooks/`. **SoT is wasm-test.** Run `./scripts/sync-hooks.sh` to copy into the APK assets. Do not use product `relay-client-web` as the demo SoT. |
| **Experience parity** | **Not signed off** | Recognition gate: APK (native views, not WebView) vs wasm-test for shared `hooks/app.jsx` — same hierarchy, tokens, spacing intent, controls, flow. **Not** pixel-identical. See [`STYLE_RESOLUTION.md`](STYLE_RESOLUTION.md) § Experience parity. |
| **Product client** | Separate | `relay-client-android` flavors `relay` and `flashback`. Copies `.so` after `scripts/build-android.sh`. Not the visual harness. Flashback’s Android hosts are checked in that park (`android-hosts.test.mjs`); shell resolution is `RemoteHookSessionTest`. |
| **Desktop native** | Skipped | No Windows/macOS from-scratch UI. Desktop = web browser (or packaged web app). |
| **iOS** | Later | Same native-prop translation as Android. |

SDK: typical operator machines have `ANDROID_HOME` / `adb`. Confirm `adb devices` before install.

---

## Repos (do not confuse)

| Tree | What it is | What it is not |
|------|------------|----------------|
| **`relay-runtime`** | Engine + **test APK** + **web test app**. Prove every runtime change here first. GitLab `clevertree/relay-runtime`. | Not a product Relay client. |
| **`relay-gateway`** | HTTP + git:// server. GitLab `clevertree/relay-gateway`. | Not the old `clevertree/relay` monorepo (archived). |
| **`relay-client-android`** | Full **RelayClient** (library UI, remote gateway). Rust JNI `.so`. | Not the runtime test harness. |
| **`clevertree/relay`** | **Archived** pre-split monorepo. | Not live Relay. Do not clone for work. |

If the demo APK is wrong, the product app will be wrong.

---

## Testing plan (in order)

### 0. Setup

```bash
cd ~/dev/relay/relay-runtime   # or this clone
adb devices                    # phone or emulator
```

### 1. Finish runtime Android gaps

Gaps belong in this crate: `src/android_jni.rs`, `src/style_resolve.rs`, `android-demo/.../VNodeRenderer.kt`, `HookRenderer.kt`. Add a fixture or demo hook. Do not paper over them in `relay-client-android`.

### 2. Build and run the test APK

```bash
./scripts/build-install-demo.sh
# logs: adb logcat -s RelayDemo:D
```

**Pass:** text, layout, and theme styles render (not unstyled system defaults). Walk demo sections: counter / useState, style keywords, flex, headings, nested structure.

### 3. Same hooks on the web test app

```bash
./scripts/test-wasm.sh
# http://localhost:8765/examples/wasm-test/
```

Web and Android must run the **same client hooks** (same CleverScript source). Prefer one source (`examples/wasm-test/hooks/`) and keep `android-demo/src/main/assets/hooks/` in sync. Host glue (`vnodeToDom` vs `VNodeRenderer`) may differ; **hooks must not**. Do not put `document` / Hermes / JS-engine workarounds in the demo.

### 4. Compare Android to web

**Web is the default standard** (CSS / Tailwind subset / `theme.yaml`). We do not support all of CSS. Android maps resolved styles to native props (`setPadding`, `setTextColor`, `setBackgroundColor`, flex, …). If Android disagrees with web, **fix the runtime or the Kotlin apply map**, not the hook — unless the hook used a web-only API (`document`, `html.dark`).

Compare: same section tree and copy; typography; spacing; surfaces; flex/gap; theme tokens.

### 5. Only then: product client

Rebuild JNI, re-sync `jniLibs` + `RelayRuntime.kt` into **`relay-client-android`**. That app talks to a live gateway; it is not a substitute for the in-tree APK.

---

## Next steps

Update this list when an item lands (date + one-line result). Do not leave stale “Now” items.

| # | Item | Status |
|---|------|--------|
| 1 | Confirm device/emulator; `build-install-demo.sh` launches without crash | **Now** |
| 2 | Walk wasm-test vs native APK for `hooks/app.jsx` — recognition checklist (structure, tokens, spacing intent, controls); screenshots as notes only, not pixel diffs | **Now** |
| 3 | Unify hook SoT: wasm-test → android-demo via `./scripts/sync-hooks.sh` | **Now** — script rewritten; still run it after hook edits |
| 4 | Fix mismatches in runtime or `VNodeRenderer` apply map; add a regression hook if needed | Open |
| 5 | Document remaining CSS-subset gaps (unsupported on native by design) | Open |
| 6 | Re-sync `.so` into `relay-client-android` only after demo passes recognition vs web | Blocked on 2–4 |
| 7 | iOS native-prop host (same contract) | Later |
| 8 | Windows/macOS native UI | **Won’t do** — desktop web |
| 9 | **MarkdownRenderer fixture** — `harness/si_markdown_fixture.md` + md2ast / `RELAY_PERF_MD_*` on ANDROID_WEB_TEST | **Now** — fixture landed; wire demo hook walk |
| 10 | Product D SI one-to-one — native SI default vs WebView SI alternate in `net.clevertree.clevos` | Tracked in [`relay-os/docs/ANDROID_ONE_TO_ONE.md`](../../relay-os/docs/ANDROID_ONE_TO_ONE.md) |

---

## Progress log

Append dated bullets when testing moves. Newest first.

- **2026-12-06** — Lane B Markdown harness fixture: `android-demo/.../harness/si_markdown_fixture.md` + wasm-test copy. Profile D product SI/video renderer prefs documented in `relay-os/docs/ANDROID_ONE_TO_ONE.md` (native default; WebView alternate).
- **2026-12-05** — Parity bar reframed to **experience recognition** (not pixels); aligns with [`STYLE_RESOLUTION.md`](STYLE_RESOLUTION.md) and [`relay-os/VISION.md`](../../relay-os/VISION.md). `hooks/app.jsx` recognition still unsigned.
- **2026-10-05** — Native style resolve applies theme `@media (min-width)` / `@media (max-width)` from the host viewport width. A phone picks the mobile padding block. Welcome overlay still comes from the web host, not the live Android stub. `hooks/app.jsx` experience parity is still unsigned.
- **2026-10-05** — Android apply: multi-value padding/margin split into edges, row children wrap on the main axis, numeric min size and presentational width/height are honored, page background paints the scroll. Welcome overlay still comes from the web host, not the live Android stub. `hooks/app.jsx` experience parity is still unsigned.
- **2026-10-05** — Product APKs are two flavors. Flashback example contract is the park’s `android-hosts.test.mjs` plus `RemoteHookSessionTest`. `hooks/app.jsx` experience parity is still unsigned.
- **2026-08-15** — GitLab gateway project is `clevertree/relay-gateway`. `sync-hooks.sh` copies wasm-test → android-demo (not client-web / hook-transpiler).
- **2026-08-15** — Terminology: client vs server hooks, `.relay.yaml` apps, why CleverScript (no Hermes/JS on Android; Rust helpers; CS is routing/orchestration). Repos table: `clevertree/relay` monorepo is archived.
- **2026-08-15** — Tester doc created. APK + wasm-test exist; experience parity not signed off; hook sync still points at relay-client-web.

---

## Out of scope

- Windows / macOS **native** UI. Use desktop **web**.
- A separate Android **repo** for the test APK — it stays in **`relay-runtime`**.
- Full browser CSS. Native gets the themed-styler subset.

## Related

- [TERMINOLOGY.md](TERMINOLOGY.md) — glossary
- [CLEVERSCRIPT.md](CLEVERSCRIPT.md) — language subset
- [POLICY.md](POLICY.md) — no JS engine on the hook path
- [CROSS_PLATFORM_OS_SUPPORT_PLAN.md](CROSS_PLATFORM_OS_SUPPORT_PLAN.md)
- [STYLE_RESOLUTION.md](STYLE_RESOLUTION.md)
- [CROSS_PLATFORM_STACK.md](../../relay-os/docs/CROSS_PLATFORM_STACK.md) — profiles, painters, sizes
- [WEB_WASM_HOST.md](WEB_WASM_HOST.md)
- [NEXT_STEPS.md](NEXT_STEPS.md)
- Gateway: [SERVER_HOOKS.md](../../relay-gateway/docs/SERVER_HOOKS.md), [CS_HOST_HELPERS.md](../../relay-gateway/docs/CS_HOST_HELPERS.md)
- Product shell: `../relay-client-android/README.md`

---

## Agent instructions

**Any agent or LLM working on Android, JNI, `android-demo`, wasm-test hooks, or experience parity MUST update this file in the same change** (do not wait for a later “docs pass”).

When you:

- land or close a **Next steps** row — set Status (`Done YYYY-MM-DD` / `Now` / `Blocked: …`) and add a **Progress log** bullet
- discover a **gap** (missing tag, style key, crash, hook drift) — add it to Next steps or Current state; do not only mention it in chat
- **sign off** a demo section vs web — say which sections pass the **recognition** checklist (not pixel match); bump Last reviewed
- change **commands**, package id, entry hook, or log tag — fix the Testing plan snippets here
- finish hook SoT unification — rewrite the Hook sync row so it is no longer “Incomplete”
- change hook **roles**, `.relay.yaml` paths, or client vs server meaning — update **[TERMINOLOGY.md](TERMINOLOGY.md)** and the **examples in this file**

Do **not** mark experience parity signed off unless native Android was compared to wasm-test on a device/emulator for the shared `app.jsx` (or successor) sections under the recognition bar in [`STYLE_RESOLUTION.md`](STYLE_RESOLUTION.md). Do **not** treat `relay-client-android` as proof of runtime correctness. Do **not** require pixel-identical screenshots.

Keep the doc **generic** (no named testers). Keep Current state a table, Next steps a table, Progress log dated.
