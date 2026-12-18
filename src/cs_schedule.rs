//! `@relay/schedule` — wall-clock day desk helpers for CleverScript.
//!
//! CleverScript is the final desider (whether this host registers, what fire means).
//! This module owns shared parse/filter/hostname logic and OS registrar I/O
//! (Linux host-bridge POST). Cooperative `@relay/jobs.schedule` is unrelated.
//!
//! Spec: clevos `docs/SCHEDULER.md` · `relay-gateway/docs/CS_HOST_HELPERS.md`.

use crate::value::{NativeFnClosure, Value};
use std::collections::HashMap;
use std::rc::Rc;

/// Stable registrar entry the OS clock understands (`id` + `HH:MM`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleEntry {
    pub id: String,
    pub at: String,
    pub stop: String,
    pub action: String,
    pub pick: String,
    /// Empty = all hosts. Otherwise short computer names that may register this edge.
    pub hosts: Vec<String>,
}

/// Fleet assignment row from `automation.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub path: String,
    pub mode: String,
    pub server: String,
}

fn short_host(raw: &str) -> String {
    raw.trim()
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// Prefer `CLEVOS_SERVER_ID`, else OS short hostname (native only).
pub fn computer_name() -> String {
    if let Ok(s) = std::env::var("CLEVOS_SERVER_ID") {
        let t = short_host(&s);
        if !t.is_empty() {
            return t;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if let Ok(out) = std::process::Command::new("hostname").arg("-s").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                let t = short_host(&s);
                if !t.is_empty() {
                    return t;
                }
            }
        }
        if let Ok(out) = std::process::Command::new("hostname").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                let t = short_host(&s);
                if !t.is_empty() {
                    return t;
                }
            }
        }
    }
    String::new()
}

/// Local `HH:MM` (24h).
pub fn valid_at(at: &str) -> bool {
    let at = at.trim();
    if at.len() != 5 || as_bytes_at(at, 2) != b':' {
        return false;
    }
    let (h, m) = (&at[..2], &at[3..]);
    matches!(
        (h.parse::<u32>(), m.parse::<u32>()),
        (Ok(0..=23), Ok(0..=59))
    )
}

fn as_bytes_at(s: &str, i: usize) -> u8 {
    s.as_bytes().get(i).copied().unwrap_or(0)
}

fn attr_value<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=\"");
    let start = attrs.find(&pat)? + pat.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_hosts_list(raw: &str) -> Vec<String> {
    raw.split(|c| c == ',' || c == ' ' || c == ';')
        .map(|s| short_host(s))
        .filter(|s| !s.is_empty())
        .collect()
}

fn stable_id(at: &str, index: usize) -> String {
    let safe: String = at
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("day-{safe}-{index}")
}

/// Parse `<ct-schedule …>` blocks from day-desk Markdown.
pub fn parse_day_markdown(text: &str) -> Vec<ScheduleEntry> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    let mut index = 0usize;
    while let Some(rel) = lower[search_from..].find("<ct-schedule") {
        let open_at = search_from + rel;
        let after_tag = open_at + "<ct-schedule".len();
        let Some(gt) = text[after_tag..].find('>') else {
            break;
        };
        let attrs_end = after_tag + gt;
        let attrs = &text[after_tag..attrs_end];
        let self_closing = attrs.trim_end().ends_with('/');
        let body_start = attrs_end + 1;
        let (body, next_from) = if self_closing {
            ("", body_start)
        } else {
            let close_pat = "</ct-schedule>";
            match lower[body_start..].find(close_pat) {
                Some(rel_c) => {
                    let close_at = body_start + rel_c;
                    (&text[body_start..close_at], close_at + close_pat.len())
                }
                None => break,
            }
        };
        search_from = next_from;
        let at = attr_value(attrs, "at").unwrap_or("").trim().to_string();
        if !valid_at(&at) {
            continue;
        }
        let action = attr_value(attrs, "action")
            .unwrap_or("play")
            .trim()
            .to_string();
        let action = if action.is_empty() {
            "play".into()
        } else {
            action
        };
        let stop = attr_value(attrs, "stop").unwrap_or("").trim().to_string();
        if !stop.is_empty() && !valid_at(&stop) {
            continue;
        }
        let pick = attr_value(attrs, "pick")
            .unwrap_or("first")
            .trim()
            .to_string();
        let hosts = attr_value(attrs, "hosts")
            .map(parse_hosts_list)
            .unwrap_or_default();
        let id = attr_value(attrs, "id")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| stable_id(&at, index));
        // Body retained for future playlist picks; registrar only needs clock edges.
        let _ = body;
        out.push(ScheduleEntry {
            id,
            at,
            stop,
            action,
            pick,
            hosts,
        });
        index += 1;
    }
    out
}

/// True when this entry should register on `hostname`.
/// Empty `hosts` → all machines. `hostname` empty → only entries with empty hosts.
pub fn hosts_match(entry_hosts: &[String], hostname: &str) -> bool {
    if entry_hosts.is_empty() {
        return true;
    }
    let host = short_host(hostname);
    if host.is_empty() {
        return false;
    }
    entry_hosts.iter().any(|h| h == &host)
}

/// Filter entries by computer name (and optional global allow-list).
pub fn filter_for_host(entries: &[ScheduleEntry], hostname: &str) -> Vec<ScheduleEntry> {
    let host = short_host(hostname);
    entries
        .iter()
        .filter(|e| hosts_match(&e.hosts, &host))
        .cloned()
        .collect()
}

/// Resolve day assignment from fleet `automation.json` object/string.
pub fn assignment_for(automation: &serde_json::Value, hostname: &str) -> Option<Assignment> {
    let host = short_host(hostname);
    if host.is_empty() {
        return None;
    }
    let day = automation
        .pointer("/schedules/day")
        .or_else(|| automation.get("day"))?;
    let path = day
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("hooks/client/schedules/day.md")
        .to_string();
    let assignments = day.get("assignments")?.as_array()?;
    for row in assignments {
        let server = short_host(row.get("server")?.as_str()?);
        if server == host {
            let mode = row
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("local")
                .to_ascii_lowercase();
            return Some(Assignment {
                path,
                mode,
                server,
            });
        }
    }
    None
}

/// Client OS clocks only for `local` mode. `broadcast` is hub RTP (not this registrar).
pub fn should_register_os(mode: &str) -> bool {
    mode.eq_ignore_ascii_case("local")
}

fn entry_to_value(e: &ScheduleEntry) -> Value {
    let mut m = HashMap::new();
    m.insert("id".into(), Value::String(e.id.clone()));
    m.insert("at".into(), Value::String(e.at.clone()));
    m.insert("stop".into(), Value::String(e.stop.clone()));
    m.insert("action".into(), Value::String(e.action.clone()));
    m.insert("pick".into(), Value::String(e.pick.clone()));
    m.insert(
        "hosts".into(),
        Value::Array(
            e.hosts
                .iter()
                .map(|h| Value::String(h.clone()))
                .collect(),
        ),
    );
    Value::Object(m)
}

fn entries_to_value(entries: &[ScheduleEntry]) -> Value {
    Value::Array(entries.iter().map(entry_to_value).collect())
}

fn value_to_entries(v: &Value) -> Vec<ScheduleEntry> {
    let arr = match v {
        Value::Array(a) => a,
        Value::Object(o) => {
            if let Some(Value::Array(a)) = o.get("entries") {
                a
            } else {
                return Vec::new();
            }
        }
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for (i, item) in arr.iter().enumerate() {
        let Value::Object(o) = item else {
            continue;
        };
        let at = o
            .get("at")
            .and_then(|x| match x {
                Value::String(s) => Some(s.as_str()),
                _ => None,
            })
            .unwrap_or("")
            .to_string();
        if !valid_at(&at) {
            continue;
        }
        let id = o
            .get("id")
            .and_then(|x| match x {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_else(|| stable_id(&at, i));
        let stop = o
            .get("stop")
            .and_then(|x| match x {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let action = o
            .get("action")
            .and_then(|x| match x {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "play".into());
        let pick = o
            .get("pick")
            .and_then(|x| match x {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "first".into());
        let hosts = match o.get("hosts") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(short_host(s)),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect(),
            Some(Value::String(s)) => parse_hosts_list(s),
            _ => Vec::new(),
        };
        out.push(ScheduleEntry {
            id,
            at,
            stop,
            action,
            pick,
            hosts,
        });
    }
    out
}

fn bridge_base() -> String {
    std::env::var("CLEVOS_BRIDGE_URL")
        .or_else(|_| std::env::var("CLEVOS_HOST_BRIDGE"))
        .unwrap_or_else(|_| "http://127.0.0.1:8765".into())
        .trim_end_matches('/')
        .to_string()
}

/// POST entries to the Linux host bridge `/schedule` (systemd user timers).
pub fn os_replace(entries: &[ScheduleEntry]) -> Result<(bool, String, usize), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = entries;
        return Ok((
            false,
            "wasm has no OS clock registrar — mount ct-schedule / native bridge".into(),
            0,
        ));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let payload = serde_json::json!({
            "entries": entries.iter().map(|e| {
                serde_json::json!({
                    "id": e.id,
                    "at": e.at,
                    "stop": e.stop,
                    "action": e.action,
                })
            }).collect::<Vec<_>>()
        });
        let body = payload.to_string();
        let base = bridge_base();
        // Prefer curl (always on Ubuntu appliances); fall back to raw TCP.
        if let Ok(out) = std::process::Command::new("curl")
            .args([
                "-sS",
                "-m",
                "5",
                "-X",
                "POST",
                "-H",
                "Content-Type: application/json",
                "-d",
                &body,
                &format!("{base}/schedule"),
            ])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let ok = text.contains("\"ok\":true") || text.contains("\"ok\": true");
                return Ok((ok, text.trim().to_string(), entries.len()));
            }
            return Err(format!(
                "bridge curl failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        http_post_json(&format!("{base}/schedule"), &body).map(|text| {
            let ok = text.contains("\"ok\":true") || text.contains("\"ok\": true");
            (ok, text, entries.len())
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn http_post_json(url: &str, body: &str) -> Result<String, String> {
    let url = url.strip_prefix("http://").ok_or("bridge URL must be http://")?;
    let (host_port, path) = match url.find('/') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, "/"),
    };
    let (host, port) = match host_port.rfind(':') {
        Some(i) => (&host_port[..i], host_port[i + 1..].parse().unwrap_or(80u16)),
        None => (host_port, 80u16),
    };
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect((host, port)).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
    let req = format!(
        "POST {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = String::new();
    stream.read_to_string(&mut buf).map_err(|e| e.to_string())?;
    if let Some(i) = buf.find("\r\n\r\n") {
        Ok(buf[i + 4..].to_string())
    } else {
        Ok(buf)
    }
}

fn capabilities_value() -> Value {
    let mut m = HashMap::new();
    m.insert(
        "wallClock".into(),
        Value::String("os-registrar".into()),
    );
    m.insert(
        "jobsScheduleIsCooperativeOnly".into(),
        Value::Bool(true),
    );
    m.insert("hostname".into(), Value::String(computer_name()));
    m.insert("bridge".into(), Value::String(bridge_base()));
    #[cfg(target_arch = "wasm32")]
    {
        m.insert("osClock".into(), Value::Bool(false));
        m.insert("platform".into(), Value::String("wasm32".into()));
        m.insert(
            "note".into(),
            Value::String(
                "OS alarms via host bridge / Android AlarmManager / Windows Task Scheduler — not @relay/jobs"
                    .into(),
            ),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        m.insert("osClock".into(), Value::Bool(true));
        m.insert(
            "platform".into(),
            Value::String(std::env::consts::OS.into()),
        );
        m.insert(
            "note".into(),
            Value::String(
                "replace() POSTs to CLEVOS_BRIDGE_URL/schedule (systemd --user timers on Linux)"
                    .into(),
            ),
        );
    }
    Value::Object(m)
}

fn arg_str(args: &[Value], i: usize) -> Option<String> {
    args.get(i).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        _ => None,
    })
}

fn parse_automation_value(v: &Value) -> Option<serde_json::Value> {
    match v {
        Value::String(s) => serde_json::from_str(s).ok(),
        Value::Object(_) => serde_json::from_str(&v.to_json().to_string()).ok(),
        _ => None,
    }
}

fn computer_name_impl(_args: &[Value]) -> Result<Value, String> {
    Ok(Value::String(computer_name()))
}

fn valid_at_impl(args: &[Value]) -> Result<Value, String> {
    Ok(Value::Bool(valid_at(&arg_str(args, 0).unwrap_or_default())))
}

fn parse_day_markdown_impl(args: &[Value]) -> Result<Value, String> {
    let md = arg_str(args, 0).unwrap_or_default();
    Ok(entries_to_value(&parse_day_markdown(&md)))
}

fn filter_for_host_impl(args: &[Value]) -> Result<Value, String> {
    let entries = args
        .first()
        .map(value_to_entries)
        .unwrap_or_default();
    let host = arg_str(args, 1).unwrap_or_else(computer_name);
    // Optional 3rd arg: { hosts: "a,b" } global allow — AND with per-entry hosts
    let mut filtered = filter_for_host(&entries, &host);
    if let Some(Value::Object(opts)) = args.get(2) {
        if let Some(Value::String(h)) = opts.get("hosts") {
            let allow = parse_hosts_list(h);
            if !allow.is_empty() {
                let me = short_host(&host);
                if !allow.iter().any(|a| a == &me) {
                    filtered.clear();
                }
            }
        }
        if let Some(Value::Array(a)) = opts.get("hosts") {
            let allow: Vec<String> = a
                .iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(short_host(s)),
                    _ => None,
                })
                .filter(|s| !s.is_empty())
                .collect();
            if !allow.is_empty() {
                let me = short_host(&host);
                if !allow.iter().any(|a| a == &me) {
                    filtered.clear();
                }
            }
        }
    }
    Ok(entries_to_value(&filtered))
}

fn hosts_match_impl(args: &[Value]) -> Result<Value, String> {
    let hosts = match args.first() {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| match x {
                Value::String(s) => Some(short_host(s)),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) => parse_hosts_list(s),
        _ => Vec::new(),
    };
    let host = arg_str(args, 1).unwrap_or_else(computer_name);
    Ok(Value::Bool(hosts_match(&hosts, &host)))
}

fn assignment_for_impl(args: &[Value]) -> Result<Value, String> {
    let auto = args
        .first()
        .and_then(parse_automation_value)
        .ok_or_else(|| {
            "assignmentFor(automation, hostname?) expects object or JSON string".to_string()
        })?;
    let host = arg_str(args, 1).unwrap_or_else(computer_name);
    match assignment_for(&auto, &host) {
        Some(a) => {
            let mut m = HashMap::new();
            m.insert("path".into(), Value::String(a.path));
            m.insert("mode".into(), Value::String(a.mode));
            m.insert("server".into(), Value::String(a.server));
            Ok(Value::Object(m))
        }
        None => Ok(Value::Null),
    }
}

fn should_register_os_impl(args: &[Value]) -> Result<Value, String> {
    let mode = arg_str(args, 0).unwrap_or_default();
    Ok(Value::Bool(should_register_os(&mode)))
}

fn replace_impl(args: &[Value]) -> Result<Value, String> {
    let mut entries = args
        .first()
        .map(value_to_entries)
        .unwrap_or_default();
    // Optional opts: { hostname, hosts, requireAssignmentMode: 'local' }
    if let Some(Value::Object(opts)) = args.get(1) {
        let host = opts
            .get("hostname")
            .and_then(|v| match v {
                Value::String(s) => Some(s.clone()),
                _ => None,
            })
            .unwrap_or_else(computer_name);
        entries = filter_for_host(&entries, &host);
        if let Some(Value::String(h)) = opts.get("hosts") {
            let allow = parse_hosts_list(h);
            if !allow.is_empty() {
                let me = short_host(&host);
                if !allow.iter().any(|a| a == &me) {
                    entries.clear();
                }
            }
        }
    }
    let (ok, message, count) = os_replace(&entries)?;
    let mut m = HashMap::new();
    m.insert("ok".into(), Value::Bool(ok));
    m.insert("count".into(), Value::Number(count as f64));
    m.insert("message".into(), Value::String(message));
    m.insert("entries".into(), entries_to_value(&entries));
    Ok(Value::Object(m))
}

fn capabilities_impl(_args: &[Value]) -> Result<Value, String> {
    Ok(capabilities_value())
}

/// Virtual module: `import { … } from '@relay/schedule'`.
pub fn schedule_module() -> Value {
    let mut m = HashMap::new();
    m.insert(
        "computerName".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(computer_name_impl))),
    );
    m.insert(
        "hostname".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(computer_name_impl))),
    );
    m.insert(
        "validAt".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(valid_at_impl))),
    );
    m.insert(
        "parseDayMarkdown".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(parse_day_markdown_impl))),
    );
    m.insert(
        "filterForHost".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(filter_for_host_impl))),
    );
    m.insert(
        "hostsMatch".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(hosts_match_impl))),
    );
    m.insert(
        "assignmentFor".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(assignment_for_impl))),
    );
    m.insert(
        "shouldRegisterOs".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(should_register_os_impl))),
    );
    m.insert(
        "replace".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(replace_impl))),
    );
    m.insert(
        "capabilities".into(),
        Value::NativeFn(NativeFnClosure(Rc::new(capabilities_impl))),
    );
    if !m.contains_key("default") {
        m.insert("default".into(), Value::Object(m.clone()));
    }
    Value::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = r#"
<ct-schedule at="07:00" action="play" pick="random" hosts="ari-laptop,living-room-tv">
  <ct-playlist title="Ambient" src="https://example/a"></ct-playlist>
</ct-schedule>
<ct-schedule at="10:00" action="play">
  <ct-playlist title="Casual" src="https://example/c"></ct-playlist>
</ct-schedule>
<ct-schedule at="25:00" action="play">
  <ct-playlist title="bad" src="x"></ct-playlist>
</ct-schedule>
"#;

    #[test]
    fn parse_skips_invalid_at_and_reads_hosts() {
        let e = parse_day_markdown(DAY);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].at, "07:00");
        assert_eq!(
            e[0].hosts,
            vec!["ari-laptop".to_string(), "living-room-tv".to_string()]
        );
        assert_eq!(e[1].at, "10:00");
        assert!(e[1].hosts.is_empty());
    }

    #[test]
    fn filter_respects_hosts_and_hostname() {
        let e = parse_day_markdown(DAY);
        let laptop = filter_for_host(&e, "ari-laptop.local");
        assert_eq!(laptop.len(), 2);
        let nobi = filter_for_host(&e, "nobiserv");
        assert_eq!(nobi.len(), 1);
        assert_eq!(nobi[0].at, "10:00");
    }

    #[test]
    fn assignment_for_local_vs_broadcast() {
        let auto: serde_json::Value = serde_json::json!({
            "schedules": {
                "day": {
                    "path": "hooks/client/schedules/day.md",
                    "assignments": [
                        {"server": "nobiserv", "mode": "broadcast"},
                        {"server": "ari-laptop", "mode": "local"}
                    ]
                }
            }
        });
        let a = assignment_for(&auto, "nobiserv").unwrap();
        assert_eq!(a.mode, "broadcast");
        assert!(!should_register_os(&a.mode));
        let b = assignment_for(&auto, "ARI-LAPTOP").unwrap();
        assert_eq!(b.mode, "local");
        assert!(should_register_os(&b.mode));
        assert!(assignment_for(&auto, "unknown").is_none());
    }

    #[test]
    fn valid_at_bounds() {
        assert!(valid_at("00:00"));
        assert!(valid_at("23:59"));
        assert!(!valid_at("24:00"));
        assert!(!valid_at("9:00"));
        assert!(!valid_at(""));
    }
}
