// Runs Claude Code / Codex as hidden background processes (uses the CLI's own
// Pro/Plus login, no API key) and talks to Ollama over its local HTTP API.
use crate::store::{home, now, Limit, Provider, Usage};
use eframe::egui;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NO_WINDOW: u32 = 0x0800_0000;
pub const OLLAMA_DEFAULT: &str = "http://127.0.0.1:11434";

pub enum Ev {
    Text(String, bool), // text, starts a new block
    Tool(String, String), // title, detail
    Plan(Vec<PlanItem>),  // Aufgabenliste des Modells (ersetzt die vorige Liste dieser Antwort)
    ToolOut(String),      // output appended to the last tool step
    Session(String),
    Usage(Usage),
    Limits(Vec<Limit>),
    Error(String),
    Done,
}

/// Ein Schritt der Aufgabenliste: (0 offen / 1 laeuft / 2 fertig, Text)
pub type PlanItem = (u8, String);

fn plan_state(s: &str) -> u8 {
    match s {
        "completed" | "done" => 2,
        "in_progress" => 1,
        _ => 0,
    }
}

/// Aufgabenliste aus einem Tool-Aufruf von Claude Code: "TodoWrite" liefert die ganze Liste,
/// "TaskCreate"/"TaskUpdate" aendern sie schrittweise (`tasks` merkt sich den Stand).
fn claude_plan(name: &str, i: &Value, tasks: &mut Vec<(String, String, u8)>) -> Option<Vec<PlanItem>> {
    match name {
        "TodoWrite" => Some(
            i["todos"]
                .as_array()?
                .iter()
                .filter_map(|t| Some((plan_state(t["status"].as_str().unwrap_or("")), t["content"].as_str().or(t["subject"].as_str())?.to_string())))
                .collect(),
        ),
        "TaskCreate" => {
            let id = (tasks.len() + 1).to_string();
            tasks.push((id, i["subject"].as_str()?.to_string(), 0));
            Some(tasks.iter().map(|t| (t.2, t.1.clone())).collect())
        }
        "TaskUpdate" => {
            let id = i["taskId"].as_str().map(String::from).or_else(|| i["taskId"].as_u64().map(|n| n.to_string()))?;
            if i["status"].as_str() == Some("deleted") {
                tasks.retain(|t| t.0 != id);
            } else {
                let t = tasks.iter_mut().find(|t| t.0 == id)?;
                if let Some(st) = i["status"].as_str() {
                    t.2 = plan_state(st);
                }
                if let Some(sj) = i["subject"].as_str() {
                    t.1 = sj.to_string();
                }
            }
            Some(tasks.iter().map(|t| (t.2, t.1.clone())).collect())
        }
        _ => None,
    }
}

/// Aufgabenliste von Codex ("todo_list": items mit text und completed). Codex markiert keinen
/// laufenden Schritt, deshalb gilt der erste offene als laufend.
fn codex_plan(item: &Value) -> Option<Vec<PlanItem>> {
    let mut active_seen = false;
    Some(
        item["items"]
            .as_array()?
            .iter()
            .map(|t| {
                let st = if t["completed"].as_bool().unwrap_or(false) {
                    2
                } else if !active_seen {
                    active_seen = true;
                    1
                } else {
                    0
                };
                (st, t["text"].as_str().unwrap_or("").to_string())
            })
            .collect(),
    )
}

#[derive(Default)]
struct Ctl {
    pid: Mutex<Option<u32>>,
    stop: AtomicBool,
}

pub struct Job {
    pub rx: Receiver<Ev>,
    ctl: Arc<Ctl>,
}

impl Job {
    pub fn stop(&self) {
        self.ctl.stop.store(true, SeqCst);
        if let Some(p) = *self.ctl.pid.lock().unwrap() {
            let _ = hidden("taskkill").args(["/PID", &p.to_string(), "/T", "/F"]).status();
        }
    }
}

pub struct Req {
    pub provider: Provider,
    pub model: String,
    pub prompt: String,
    pub dir: String,
    pub session: Option<String>,
    pub auto: bool,
    pub history: Vec<(bool, String)>, // (is_user, text), used by Ollama
    pub ollama: String, // Ollama server URL
    pub files: Vec<String>, // attached files
    pub num_gpu: Option<i64>, // Ollama: layers on the GPU (None = Ollama decides, 0 = CPU only)
}

pub fn is_image(path: &str) -> bool {
    let l = path.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| l.ends_with(e))
}

/// Prompt for the CLIs: attached files are listed by path, the CLI reads them itself.
fn cli_prompt(r: &Req) -> String {
    if r.files.is_empty() {
        return r.prompt.clone();
    }
    let list: Vec<String> = r.files.iter().map(|f| format!("- {f}")).collect();
    format!("{}\n\nAngehängte Dateien (bitte lesen):\n{}", r.prompt, list.join("\n"))
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Shows a Windows toast notification (text passed via env var, no quoting issues).
pub fn notify(title: &str, body: &str) {
    const PS: &str = "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]>$null;\
$t=[Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02);\
$x=$t.GetElementsByTagName('text');$x.Item(0).AppendChild($t.CreateTextNode($env:PULSAR_T))>$null;$x.Item(1).AppendChild($t.CreateTextNode($env:PULSAR_B))>$null;\
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show([Windows.UI.Notifications.ToastNotification]::new($t))";
    let _ = hidden("powershell")
        .args(["-NoProfile", "-Command", PS])
        .env("PULSAR_T", title)
        .env("PULSAR_B", body)
        .stdin(Stdio::null())
        .spawn();
}

struct Tx(Sender<Ev>, egui::Context);
impl Tx {
    fn send(&self, e: Ev) {
        let _ = self.0.send(e);
        self.1.request_repaint();
    }
}

fn hidden(p: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(p);
    c.creation_flags(NO_WINDOW);
    c
}

pub fn start(r: Req, ctx: egui::Context) -> Job {
    let (s, rx) = channel();
    let ctl = Arc::new(Ctl::default());
    let c = ctl.clone();
    std::thread::spawn(move || {
        let tx = Tx(s, ctx);
        let res = match r.provider {
            Provider::Claude => claude(&r, &tx, &c),
            Provider::Codex => codex(&r, &tx, &c),
            Provider::Ollama => ollama(&r, &tx, &c),
            Provider::Agy => agy(&r, &tx, &c),
            Provider::OpenCode => opencode(&r, &tx, &c),
        };
        if let Err(e) = res {
            if !c.stop.load(SeqCst) {
                tx.send(Ev::Error(hint(e)));
            }
        }
        tx.send(Ev::Done);
    });
    Job { rx, ctl }
}

/// Opens a visible terminal so the user can sign in with their subscription.
pub fn login(p: Provider) {
    let (name, extra): (&str, &[&str]) = match p {
        Provider::Claude => ("claude", &[]),
        Provider::Codex => ("codex", &["login"]),
        Provider::Agy => ("agy", &["login"]),
        Provider::OpenCode => ("opencode", &["auth", "login"]),
        Provider::Ollama => return,
    };
    let exe = find_exe(name).map_or(name.to_string(), |e| e.to_string_lossy().into());
    let _ = hidden("cmd").args(["/c", "start", "Pulsar - Anmeldung", "cmd", "/k", &exe]).args(extra).spawn();
}

fn hint(e: String) -> String {
    let l = e.to_lowercase();
    if ["login", "api key", "auth", "credential", "not logged"].iter().any(|k| l.contains(k)) {
        format!("{e}\n\nNicht angemeldet? Öffne „Konten & Usage“ → Anmelden.")
    } else {
        e
    }
}

pub fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n).collect::<String>() + "…" } else { s.to_string() }
}

fn n(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}

fn find_exe(name: &str) -> Option<PathBuf> {
    // Programme, die ueber ein .cmd/.ps1 gestartet wuerden, direkt als .exe nehmen (kein Quoting-Ärger,
    // Prompt per Standardeingabe)
    let appdata = PathBuf::from(std::env::var("APPDATA").unwrap_or_default());
    let local = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default());
    let direct = match name {
        "opencode" => Some(appdata.join("npm").join("node_modules").join("opencode-ai").join("bin").join("opencode.exe")),
        "agy" => Some(local.join("agy").join("bin").join("agy.exe")),
        _ => None,
    };
    if let Some(d) = direct.filter(|d| d.exists()) {
        return Some(d);
    }
    let out = hidden("where.exe").arg(name).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    let list: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let pick = |ext: &str| list.iter().find(|l| l.to_lowercase().ends_with(ext)).map(|l| PathBuf::from(*l));
    let env = |k: &str| PathBuf::from(std::env::var(k).unwrap_or_default());
    pick(".exe").or_else(|| pick(".cmd")).or_else(|| {
        [
            home().join(".local").join("bin").join(format!("{name}.exe")),
            env("APPDATA").join("npm").join(format!("{name}.cmd")),
            env("LOCALAPPDATA").join("Programs").join("Ollama").join(format!("{name}.exe")),
        ]
        .into_iter()
        .find(|p| p.exists())
        .or_else(|| winget_exe(name))
    })
}

/// winget portable packages (e.g. OpenAI.Codex) keep the exe in their package folder,
/// named like `codex-x86_64-pc-windows-msvc.exe`, often without a PATH entry.
fn winget_exe(name: &str) -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var("LOCALAPPDATA").ok()?).join("Microsoft").join("WinGet").join("Packages");
    std::fs::read_dir(root).ok()?.flatten().find_map(|pkg| {
        std::fs::read_dir(pkg.path()).ok()?.flatten().map(|e| e.path()).find(|p| {
            let f = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            f == format!("{name}.exe") || (f.starts_with(&format!("{name}-x86_64")) && f.ends_with(".exe"))
        })
    })
}

// ---------- Setup / auto installer ----------

#[derive(Default)]
pub struct Setup {
    pub have: [Option<bool>; 5], // Index = Provider as usize
    pub busy: Option<Provider>,
    pub msg: String,
}

fn exe_name(p: Provider) -> &'static str {
    match p {
        Provider::Claude => "claude",
        Provider::Codex => "codex",
        Provider::Ollama => "ollama",
        Provider::Agy => "agy",
        Provider::OpenCode => "opencode",
    }
}

const PATH_PS: &str = "$env:Path=[Environment]::GetEnvironmentVariable('Path','Machine')+';'+[Environment]::GetEnvironmentVariable('Path','User');";
const WG: &str = "-e --silent --accept-source-agreements --accept-package-agreements --disable-interactivity";

/// Reloads PATH from the registry so freshly installed tools are found.
fn refresh_path() {
    if let Ok(o) = hidden("powershell").args(["-NoProfile", "-Command", &format!("{PATH_PS} $env:Path")]).output() {
        let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !p.is_empty() {
            std::env::set_var("PATH", p);
        }
    }
}

pub fn check(s: Arc<Mutex<Setup>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        refresh_path();
        let mut have = [None; 5];
        for p in Provider::ALL {
            have[p as usize] = Some(find_exe(exe_name(p)).is_some());
        }
        s.lock().unwrap().have = have;
        ctx.request_repaint();
    });
}

pub fn install(list: Vec<Provider>, s: Arc<Mutex<Setup>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let mut errs = vec![];
        for p in list {
            {
                let mut g = s.lock().unwrap();
                g.busy = Some(p);
                g.msg = format!("Installiere {} …", p.name());
            }
            ctx.request_repaint();
            let script = match p {
                Provider::Claude => "irm https://claude.ai/install.ps1 | iex".to_string(),
                Provider::Codex => format!("winget install --id OpenAI.Codex {WG}"),
                Provider::Ollama => format!("winget install --id Ollama.Ollama {WG}"),
                Provider::OpenCode => "npm i -g opencode-ai".to_string(),
                // Antigravity bringt die Kommandozeile `agy` mit der Antigravity-Installation mit
                Provider::Agy => "Write-Error 'Antigravity bitte von antigravity.google installieren (enthaelt agy).'".to_string(),
            };
            let out = hidden("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .stdin(Stdio::null())
                .output();
            refresh_path();
            let ok = find_exe(exe_name(p)).is_some();
            if !ok {
                let detail = out.map(|o| String::from_utf8_lossy(&o.stderr).trim().to_string()).unwrap_or_else(|e| e.to_string());
                errs.push(format!("{}: {}", p.name(), trunc(if detail.is_empty() { "fehlgeschlagen" } else { &detail }, 200)));
            }
            if ok && p == Provider::Ollama && ollama_models(OLLAMA_DEFAULT).is_none() {
                if let Some(e) = find_exe("ollama") {
                    let _ = hidden(e).arg("serve").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
            s.lock().unwrap().have[p as usize] = Some(ok);
        }
        let mut g = s.lock().unwrap();
        g.busy = None;
        g.msg = if errs.is_empty() { "Fertig. Jetzt unter „Anmelden“ einloggen.".into() } else { errs.join("\n") };
        ctx.request_repaint();
    });
}

/// Spawns the CLI hidden, writes the prompt to stdin, feeds each JSON line to `on`.
fn run_cli(exe: &Path, args: &[String], r: &Req, ctl: &Ctl, on: impl FnMut(&Value)) -> Result<(), String> {
    run_cli_stdin(exe, args, r, ctl, Some(cli_prompt(r)), on)
}

/// Wie `run_cli`; `stdin_text` None = nichts an die Standardeingabe schicken (Prompt steht in den Argumenten).
fn run_cli_stdin(exe: &Path, args: &[String], r: &Req, ctl: &Ctl, stdin_text: Option<String>, mut on: impl FnMut(&Value)) -> Result<(), String> {
    let mut child = hidden(exe)
        .args(args)
        .current_dir(&r.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Start fehlgeschlagen: {e}"))?;
    *ctl.pid.lock().unwrap() = Some(child.id());
    let mut si = child.stdin.take().unwrap();
    std::thread::spawn(move || {
        if let Some(t) = stdin_text {
            let _ = si.write_all(t.as_bytes());
        }
        // si wird hier geschlossen
    });
    let mut se = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    let mut rd = BufReader::new(child.stdout.take().unwrap());
    let mut buf = Vec::new();
    while rd.read_until(b'\n', &mut buf).unwrap_or(0) > 0 {
        if let Ok(v) = serde_json::from_slice::<Value>(&buf) {
            on(&v);
        }
        buf.clear();
    }
    let st = child.wait();
    *ctl.pid.lock().unwrap() = None;
    let e = err.join().unwrap_or_default();
    if ctl.stop.load(SeqCst) || st.map(|s| s.success()).unwrap_or(false) {
        Ok(())
    } else if e.trim().is_empty() {
        Err("Der Prozess wurde mit einem Fehler beendet.".into())
    } else {
        Err(trunc(e.trim(), 800))
    }
}

// ---------- Antigravity (agy) ----------

/// Die letzten `n` Zeichen (Prompts stehen bei agy in den Argumenten, Windows begrenzt deren Laenge).
fn tail_chars(s: &str, n: usize) -> String {
    let c: Vec<char> = s.chars().collect();
    if c.len() <= n { s.to_string() } else { c[c.len() - n..].iter().collect() }
}

/// Erster kurzer Textwert eines Werkzeug-Aufrufs (Befehl, Pfad, Suchmuster ...) als Titelzusatz.
fn first_param(i: &Value) -> String {
    if let Some(o) = i.as_object() {
        for k in ["command", "CommandLine", "filePath", "file_path", "AbsolutePath", "TargetFile", "path", "pattern", "Query", "query", "url", "Url", "description"] {
            if let Some(t) = o.get(k).and_then(|x| x.as_str()) {
                return t.to_string();
            }
        }
        if let Some(t) = o.values().find_map(|x| x.as_str()) {
            return t.to_string();
        }
    }
    String::new()
}

/// Ein Ereignis des Antigravity-Streams (`--output-format stream-json`) in Pulsar-Ereignisse umsetzen.
/// Beobachtet: `init`, `step_update` (step_type user_input / agent_response / tool, state ACTIVE / DONE,
/// text_delta, tool_info) und `result` (status, usage).
fn agy_event(v: &Value, last_step: &mut Option<i64>, out: &mut Vec<Ev>) {
    match v["event"].as_str().unwrap_or("") {
        "init" => {
            if let Some(id) = v["conversation_id"].as_str().or(v["init"]["conversation_id"].as_str()) {
                out.push(Ev::Session(id.into()));
            }
        }
        "step_update" => {
            let su = &v["step_update"];
            match su["step_type"].as_str().unwrap_or("") {
                "agent_response" => {
                    if let Some(d) = su["text_delta"].as_str().filter(|d| !d.is_empty()) {
                        let idx = su["step_index"].as_i64();
                        // ein neuer Antwort-Schritt beginnt einen neuen Absatz
                        let new_block = *last_step != idx;
                        *last_step = idx;
                        out.push(Ev::Text(d.into(), new_block));
                    }
                }
                "tool" if su["state"] == "DONE" => {
                    let ti = &su["tool_info"];
                    let name = su["tool_name"].as_str().or(ti["name"].as_str()).unwrap_or("Tool");
                    let params = &ti["parameters"];
                    let mut detail = match params["CommandLine"].as_str() {
                        Some(c) => format!("$ {c}"),
                        None => serde_json::to_string_pretty(params).unwrap_or_default(),
                    };
                    if let Some(o) = ti["output"].as_str().filter(|o| !o.trim().is_empty()) {
                        detail += &format!("\n\n{}", o.trim());
                    }
                    if let Some(e) = ti["error"]["message"].as_str() {
                        detail += &format!("\n\nFehler: {e}");
                    }
                    out.push(Ev::Tool(format!("{name} {}", trunc(&first_param(params), 140)), trunc(&detail, 6000)));
                }
                _ => {}
            }
        }
        "result" => {
            let r = &v["result"];
            let u = &r["usage"];
            // ein fehlgeschlagener Lauf ohne Token zaehlt nicht als Anfrage
            if r["status"] == "SUCCESS" || n(u, "total_tokens") > 0 {
                out.push(Ev::Usage(Usage {
                    requests: 1,
                    input: n(u, "input_tokens"),
                    output: n(u, "output_tokens") + n(u, "thinking_tokens"),
                    cached: n(u, "cache_read_tokens"),
                    cost: 0.0,
                }));
            }
            if r["status"].as_str().is_some_and(|s| s != "SUCCESS") {
                let msg = r["error"].as_str().map(String::from).unwrap_or_else(|| format!("Antigravity meldet {}", r["status"].as_str().unwrap_or("einen Fehler")));
                out.push(Ev::Error(msg));
            }
        }
        _ => {}
    }
}

/// "2026-12-23T07:37:14Z" -> Unix-Sekunden (UTC); mehr braucht `agy usage` nicht.
fn iso_to_unix(s: &str) -> Option<u64> {
    let (d, t) = s.trim().trim_end_matches('Z').split_once('T')?;
    let mut dp = d.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, day) = (dp.next()??, dp.next()??, dp.next()??);
    let mut tp = t.split(':').map(|x| x.split('.').next().and_then(|x| x.parse::<i64>().ok()));
    let (hh, mm, ss) = (tp.next()??, tp.next()??, tp.next()??);
    // Tage seit 1970 (Algorithmus "days_from_civil")
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + hh * 3600 + mm * 60 + ss).ok()
}

/// Ausgabe von `agy usage` (Zeilen: Name <Tab> Art <Tab> "32%" verbleibend <Tab> Reset) in Limits umsetzen.
fn agy_limits(text: &str) -> Vec<Limit> {
    let mut out: Vec<Limit> = vec![];
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 3 {
            continue;
        }
        let kind = f[1].to_lowercase();
        let label = if kind.contains("week") {
            LIMIT_WEEK
        } else if kind.contains("5") && kind.contains("hour") {
            LIMIT_5H
        } else {
            continue;
        };
        let Some(remaining) = f[2].trim().trim_end_matches('%').parse::<f32>().ok() else { continue };
        if out.iter().any(|l| l.label == label) {
            continue;
        }
        out.push(Limit { label: label.into(), pct: Some((100.0 - remaining).clamp(0.0, 100.0)), reset: f.get(3).and_then(|r| iso_to_unix(r)), status: "allowed".into() });
    }
    out
}

fn agy(r: &Req, tx: &Tx, ctl: &Ctl) -> Result<(), String> {
    let exe = find_exe("agy").ok_or("Antigravity (agy) ist nicht installiert. Eine Anleitung steht unter Einstellungen → Konten → Antigravity → Anleitung.")?;
    // Der Prompt steht direkt hinter -p (sonst wird das naechste Flag als Prompt gelesen)
    let prompt = tail_chars(&cli_prompt(r), 24000);
    let mut a: Vec<String> = vec!["-p".into(), prompt, "--output-format".into(), "stream-json".into()];
    if !r.model.is_empty() {
        a.extend(["--model".into(), r.model.clone()]);
    }
    // Auto: Dateien im Arbeitsordner aendern erlaubt; sonst nur planen/lesen
    a.extend(["--mode".into(), (if r.auto { "auto" } else { "plan" }).into()]);
    if let Some(s) = &r.session {
        a.extend(["--conversation".into(), s.clone()]);
    }
    let mut last_step = None;
    let mut fail = None;
    let res = run_cli_stdin(&exe, &a, r, ctl, None, |v| {
        let mut evs = vec![];
        agy_event(v, &mut last_step, &mut evs);
        for e in evs {
            if let Ev::Error(m) = &e {
                fail = Some(m.clone());
            } else {
                tx.send(e);
            }
        }
    });
    // Wochenlimit nach dem Lauf abfragen (kurz, ohne Modellaufruf)
    if let Ok(o) = hidden(&exe).arg("usage").stdin(Stdio::null()).output() {
        let l = agy_limits(&String::from_utf8_lossy(&o.stdout));
        if !l.is_empty() {
            tx.send(Ev::Limits(l));
        }
    }
    res?;
    fail.map_or(Ok(()), Err)
}

// ---------- OpenCode ----------

#[derive(Default)]
struct OcState {
    session_sent: bool,
    input: u64,
    output: u64,
    cached: u64,
    cost: f64,
}

/// Ein Ereignis aus `opencode run --format json`. Beobachtet: `step_start`, `text` (part.text),
/// `step_finish` (part.tokens, part.cost). Werkzeug-Schritte (`tool_use`) und `error` nach der Doku.
fn opencode_event(v: &Value, st: &mut OcState, out: &mut Vec<Ev>) {
    if !st.session_sent {
        if let Some(id) = v["sessionID"].as_str() {
            st.session_sent = true;
            out.push(Ev::Session(id.into()));
        }
    }
    let part = &v["part"];
    match v["type"].as_str().unwrap_or("") {
        "text" => {
            if let Some(t) = part["text"].as_str().filter(|t| !t.is_empty()) {
                out.push(Ev::Text(t.into(), true));
            }
        }
        "tool_use" | "tool" => {
            let state = &part["state"];
            let status = state["status"].as_str().unwrap_or("");
            if status != "completed" && status != "error" {
                return;
            }
            let tool = part["tool"].as_str().unwrap_or("Tool");
            let input = &state["input"];
            if tool.eq_ignore_ascii_case("todowrite") {
                if let Some(items) = input["todos"].as_array() {
                    let plan: Vec<PlanItem> = items
                        .iter()
                        .filter_map(|t| Some((plan_state(t["status"].as_str().unwrap_or("")), t["content"].as_str()?.to_string())))
                        .collect();
                    out.push(Ev::Plan(plan));
                    return;
                }
            }
            let mut detail = match input["command"].as_str() {
                Some(c) => format!("$ {c}"),
                None => serde_json::to_string_pretty(input).unwrap_or_default(),
            };
            let result = state["output"].as_str().or(state["error"].as_str()).unwrap_or("");
            if !result.trim().is_empty() {
                detail += &format!("\n\n{}", result.trim());
            }
            let title = state["title"].as_str().map(String::from).filter(|t| !t.is_empty()).unwrap_or_else(|| first_param(input));
            out.push(Ev::Tool(format!("{tool} {}", trunc(&title, 140)), trunc(&detail, 6000)));
        }
        "step_finish" => {
            let t = &part["tokens"];
            st.input += n(t, "input") + n(&t["cache"], "write");
            st.output += n(t, "output") + n(t, "reasoning");
            st.cached += n(&t["cache"], "read");
            st.cost += part["cost"].as_f64().unwrap_or(0.0);
        }
        "error" => {
            let e = &v["error"];
            let msg = e["data"]["message"].as_str().or(e["message"].as_str()).or(e["name"].as_str()).or(v["message"].as_str()).unwrap_or("OpenCode meldet einen Fehler");
            out.push(Ev::Error(msg.to_string()));
        }
        _ => {}
    }
}

fn opencode(r: &Req, tx: &Tx, ctl: &Ctl) -> Result<(), String> {
    let exe = find_exe("opencode").ok_or("OpenCode ist nicht installiert (npm i -g opencode-ai). Eine Anleitung steht unter Einstellungen → Konten → OpenCode → Anleitung.")?;
    // Der Prompt geht ueber die Standardeingabe (keine Laengenbegrenzung der Kommandozeile)
    let mut a: Vec<String> = vec!["run".into(), "--format".into(), "json".into()];
    if !r.model.is_empty() {
        a.extend(["-m".into(), r.model.clone()]);
    }
    if let Some(s) = &r.session {
        a.extend(["--session".into(), s.clone()]);
    }
    if r.auto {
        a.push("--auto".into());
    }
    let mut st = OcState::default();
    let mut fail = None;
    let res = run_cli(&exe, &a, r, ctl, |v| {
        let mut evs = vec![];
        opencode_event(v, &mut st, &mut evs);
        for e in evs {
            if let Ev::Error(m) = &e {
                fail = Some(m.clone());
            } else {
                tx.send(e);
            }
        }
    });
    tx.send(Ev::Usage(Usage { requests: 1, input: st.input, output: st.output, cached: st.cached, cost: st.cost }));
    res?;
    fail.map_or(Ok(()), Err)
}

// ---------- Claude Code ----------

fn claude(r: &Req, tx: &Tx, ctl: &Ctl) -> Result<(), String> {
    let exe = find_exe("claude").ok_or("Claude Code ist nicht installiert. Eine Anleitung steht unter Einstellungen → Konten → Claude Code → Anleitung.")?;
    let mode = if r.auto { "auto" } else { "default" };
    match claude_run(&exe, r, tx, ctl, mode) {
        // older CLI / plan without auto mode -> fall back to auto-accepting edits
        Err(e) if r.auto && e.to_lowercase().contains("auto") => claude_run(&exe, r, tx, ctl, "acceptEdits"),
        x => x,
    }
}

fn claude_run(exe: &Path, r: &Req, tx: &Tx, ctl: &Ctl, mode: &str) -> Result<(), String> {
    let mut a: Vec<String> =
        ["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", mode].map(String::from).into();
    if !r.model.is_empty() {
        a.extend(["--model".into(), r.model.clone()]);
    }
    if let Some(s) = &r.session {
        a.extend(["--resume".into(), s.clone()]);
    }
    let mut fail = None;
    let mut tasks: Vec<(String, String, u8)> = vec![];
    run_cli(exe, &a, r, ctl, |v| match v["type"].as_str().unwrap_or("") {
        "system" => {
            if let Some(s) = v["session_id"].as_str() {
                tx.send(Ev::Session(s.into()));
            }
        }
        "assistant" => {
            for c in v["message"]["content"].as_array().into_iter().flatten() {
                match c["type"].as_str() {
                    Some("text") => tx.send(Ev::Text(c["text"].as_str().unwrap_or("").into(), true)),
                    Some("tool_use") => {
                        // Aufgabenliste: als Karte statt als Werkzeug-Zeile zeigen
                        if let Some(p) = claude_plan(c["name"].as_str().unwrap_or(""), &c["input"], &mut tasks) {
                            tx.send(Ev::Plan(p));
                            continue;
                        }
                        let i = &c["input"];
                        let d = ["command", "file_path", "pattern", "url", "description"]
                            .iter()
                            .find_map(|k| i[*k].as_str())
                            .unwrap_or("");
                        tx.send(Ev::Tool(format!("{} {}", c["name"].as_str().unwrap_or("Tool"), trunc(d, 140)), tool_detail(i)));
                    }
                    _ => {}
                }
            }
        }
        "user" => {
            for c in v["message"]["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "tool_result") {
                let out = match &c["content"] {
                    Value::String(s) => s.clone(),
                    Value::Array(a) => a.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                if !out.trim().is_empty() {
                    tx.send(Ev::ToolOut(trunc(out.trim(), 6000)));
                }
            }
        }
        "result" => {
            let u = &v["usage"];
            tx.send(Ev::Usage(Usage {
                requests: 1,
                input: n(u, "input_tokens") + n(u, "cache_creation_input_tokens"),
                output: n(u, "output_tokens"),
                cached: n(u, "cache_read_input_tokens"),
                cost: v["total_cost_usd"].as_f64().unwrap_or(0.0),
            }));
            if v["is_error"].as_bool() == Some(true) {
                fail = Some(v["result"].as_str().unwrap_or("Fehler").to_string());
            }
        }
        t if t.contains("rate_limit") => {
            let mut out = vec![];
            claude_windows(&v["rate_limit_info"], "", &mut out);
            if !out.is_empty() {
                tx.send(Ev::Limits(out));
            }
        }
        _ => {}
    })?;
    fail.map_or(Ok(()), Err)
}

/// Readable detail for a Claude tool call: edits as a diff, otherwise the input JSON.
fn tool_detail(i: &Value) -> String {
    let lines = |s: &str, pre: &str| s.lines().map(|l| format!("{pre}{l}")).collect::<Vec<_>>().join("\n");
    if let (Some(o), Some(n)) = (i["old_string"].as_str(), i["new_string"].as_str()) {
        return trunc(&format!("{}\n{}", lines(o, "- "), lines(n, "+ ")), 6000);
    }
    if let Some(c) = i["content"].as_str() {
        return trunc(&lines(c, "+ "), 6000);
    }
    if let Some(c) = i["command"].as_str() {
        return format!("$ {c}");
    }
    trunc(&serde_json::to_string_pretty(i).unwrap_or_default(), 4000)
}

pub const LIMIT_5H: &str = "5-Stunden-Limit";
pub const LIMIT_WEEK: &str = "Wochenlimit";

/// Walks Claude's rate_limit_info and picks out the 5-hour and weekly windows.
/// Field names vary between CLI versions, so objects are matched by their key path.
fn claude_windows(v: &Value, path: &str, out: &mut Vec<Limit>) {
    let Some(obj) = v.as_object() else { return };
    let kind = format!("{path} {}", v["rateLimitType"].as_str().unwrap_or("")).to_lowercase();
    let label = if kind.contains("five_hour") || kind.contains("session") || kind.contains("5h") {
        Some(LIMIT_5H)
    } else if (kind.contains("seven_day") || kind.contains("week"))
        && !["opus", "sonnet", "overage"].iter().any(|k| kind.contains(k))
    {
        Some(LIMIT_WEEK)
    } else {
        None
    };
    let util = v["utilization"].as_f64();
    if let Some(label) = label.filter(|_| util.is_some() || v["resetsAt"].is_u64()) {
        let new = Limit {
            label: label.into(),
            pct: util.map(|u| (u * 100.0) as f32),
            reset: v["resetsAt"].as_u64(),
            status: v["status"].as_str().unwrap_or("").into(),
        };
        // the top-level entry often has no utilization; the one in unifiedWindows does
        match out.iter_mut().find(|l| l.label == label) {
            None => out.push(new),
            Some(old) if old.pct.is_none() && new.pct.is_some() => *old = new,
            _ => {}
        }
    }
    for (k, c) in obj {
        if c.is_object() {
            claude_windows(c, &format!("{path} {k}"), out);
        }
    }
}

// ---------- Codex ----------

fn codex(r: &Req, tx: &Tx, ctl: &Ctl) -> Result<(), String> {
    let exe = find_exe("codex").ok_or("Codex ist nicht installiert. Eine Anleitung steht unter Einstellungen → Konten → Codex → Anleitung.")?;
    let mut a: Vec<String> = vec!["exec".into(), "--json".into(), "--skip-git-repo-check".into()];
    // "--full-auto" gibt es in neueren Codex-Versionen nicht mehr: gleichwertig ist die Sandbox
    // "workspace-write" (Arbeitsordner beschreibbar). Ohne Auto-Modus nur lesen.
    a.extend(["--sandbox".into(), (if r.auto { "workspace-write" } else { "read-only" }).into()]);
    if !r.model.is_empty() {
        a.extend(["-m".into(), r.model.clone()]);
    }
    for f in r.files.iter().filter(|f| is_image(f)) {
        a.extend(["-i".into(), f.clone()]);
    }
    if let Some(s) = &r.session {
        a.extend(["resume".into(), s.clone()]);
    }
    a.push("-".into());
    let mut fail = None;
    let res = run_cli(&exe, &a, r, ctl, |v| match v["type"].as_str().unwrap_or("") {
        "thread.started" => {
            if let Some(s) = v["thread_id"].as_str() {
                tx.send(Ev::Session(s.into()));
            }
        }
        "item.started" | "item.updated" => {
            if v["item"]["type"] == "todo_list" {
                if let Some(p) = codex_plan(&v["item"]) {
                    tx.send(Ev::Plan(p));
                }
            }
        }
        "item.completed" => {
            let i = &v["item"];
            match i["type"].as_str().unwrap_or("") {
                "todo_list" => {
                    if let Some(p) = codex_plan(i) {
                        tx.send(Ev::Plan(p));
                    }
                }
                "agent_message" => tx.send(Ev::Text(i["text"].as_str().unwrap_or("").into(), true)),
                "command_execution" => {
                    let cmd = i["command"].as_str().unwrap_or("");
                    let mut out = i["aggregated_output"].as_str().unwrap_or("").trim().to_string();
                    if let Some(code) = i["exit_code"].as_i64().filter(|c| *c != 0) {
                        out += &format!("\n(Exit-Code {code})");
                    }
                    tx.send(Ev::Tool(format!("$ {}", trunc(cmd, 140)), trunc(&out, 6000)));
                }
                "file_change" => {
                    let ch: Vec<&Value> = i["changes"].as_array().into_iter().flatten().collect();
                    let f: Vec<&str> = ch.iter().filter_map(|c| c["path"].as_str()).collect();
                    let d: Vec<String> =
                        ch.iter().map(|c| format!("{}  {}", c["kind"].as_str().unwrap_or("update"), c["path"].as_str().unwrap_or(""))).collect();
                    tx.send(Ev::Tool(format!("Geändert: {}", f.join(", ")), d.join("\n")));
                }
                _ => {}
            }
        }
        "turn.completed" => {
            let u = &v["usage"];
            tx.send(Ev::Usage(Usage {
                requests: 1,
                input: n(u, "input_tokens"),
                output: n(u, "output_tokens"),
                cached: n(u, "cached_input_tokens"),
                cost: 0.0,
            }));
        }
        "turn.failed" => fail = v["error"]["message"].as_str().map(String::from),
        "error" => fail = v["message"].as_str().map(String::from),
        _ => {}
    });
    let l = codex_limits();
    if !l.is_empty() {
        tx.send(Ev::Limits(l));
    }
    res?;
    fail.map_or(Ok(()), Err)
}

/// Reads the plan limits Codex writes into its newest session log.
fn codex_limits() -> Vec<Limit> {
    let mut dir = home().join(".codex").join("sessions");
    for _ in 0..3 {
        let Some(d) = std::fs::read_dir(&dir).ok().and_then(|rd| {
            rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.path()).max()
        }) else {
            return vec![];
        };
        dir = d;
    }
    let newest = std::fs::read_dir(&dir).ok().and_then(|rd| {
        rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).max().map(|x| x.1)
    });
    let Some(text) = newest.and_then(|p| std::fs::read_to_string(p).ok()) else { return vec![] };
    let Some(v) = text
        .lines()
        .rev()
        .filter(|l| l.contains("\"rate_limits\""))
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
    else {
        return vec![];
    };
    let rl = &v["payload"]["rate_limits"];
    ["primary", "secondary"]
        .iter()
        .filter(|k| rl[**k].is_object())
        .map(|k| {
            let x = &rl[*k];
            let w = x["window_minutes"].as_u64().unwrap_or(0);
            Limit {
                label: match w {
                    0..=300 => "5-Stunden-Limit".into(),
                    10080.. => "Wochenlimit".into(),
                    _ => format!("{}h-Limit", w / 60),
                },
                pct: x["used_percent"].as_f64().map(|p| p as f32),
                reset: x["resets_at"].as_u64().or(x["resets_in_seconds"].as_u64().map(|s| now() + s)),
                status: String::new(),
            }
        })
        .collect()
}

// ---------- Ollama ----------

/// Modelle von Antigravity (`agy models`: Zeilen "id<Tab>Name"). Leer, wenn agy fehlt oder nicht antwortet.
pub fn agy_models() -> Vec<(String, String)> {
    let Some(exe) = find_exe("agy") else { return vec![] };
    let Ok(o) = hidden(exe).arg("models").stdin(Stdio::null()).output() else { return vec![] };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let (id, name) = l.split_once('\t').unwrap_or((l.trim(), l.trim()));
            let id = id.trim();
            (!id.is_empty() && !id.contains(' ')).then(|| (id.to_string(), name.trim().to_string()))
        })
        .collect()
}

/// Modelle von OpenCode (`opencode models`: Zeilen "anbieter/modell"). Leer, wenn OpenCode fehlt.
pub fn opencode_models() -> Vec<String> {
    let Some(exe) = find_exe("opencode") else { return vec![] };
    let Ok(o) = hidden(exe).arg("models").stdin(Stdio::null()).output() else { return vec![] };
    String::from_utf8_lossy(&o.stdout).lines().map(str::trim).filter(|l| l.contains('/') && !l.contains(' ')).map(String::from).collect()
}

pub fn ollama_models(url: &str) -> Option<Vec<String>> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
    let v: Value = agent.get(&format!("{}/api/tags", url.trim_end_matches('/'))).call().ok()?.into_json().ok()?;
    Some(v["models"].as_array()?.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

fn ollama(r: &Req, tx: &Tx, ctl: &Ctl) -> Result<(), String> {
    if r.model.is_empty() {
        return Err("Bitte zuerst ein lokales Modell auswählen.".into());
    }
    ensure_ollama(&r.ollama);
    // small local models drift between languages without a clear instruction, so always send one
    let mut sys = "You are a helpful assistant in the Pulsar desktop app. \
                   Always answer in the language of the user's latest message; if it is unclear (e.g. a greeting like \"yo\"), answer in German. \
                   Keep answers clear and to the point."
        .to_string();
    if r.auto {
        sys += &format!(
            "\n\nYou can run PowerShell commands on the user's Windows PC (working folder: {}). \
             To run one, reply with exactly one block:\n```run\n<command>\n```\n\
             You will then get its output. Only do this when it helps; otherwise answer normally.",
            r.dir
        );
    }
    let mut msgs = vec![json!({"role": "system", "content": sys})];
    for (u, t) in &r.history {
        msgs.push(json!({"role": if *u {"user"} else {"assistant"}, "content": t}));
    }
    let mut prompt = r.prompt.clone();
    let mut images = vec![];
    for f in &r.files {
        if is_image(f) {
            match std::fs::read(f) {
                Ok(b) => images.push(b64(&b)),
                Err(e) => return Err(format!("{f}: {e}")),
            }
        } else {
            let t = std::fs::read(f).map_err(|e| format!("{f}: {e}"))?;
            prompt += &format!("\n\n--- Datei {f} ---\n{}", trunc(&String::from_utf8_lossy(&t), 30000));
        }
    }
    let mut last = json!({"role": "user", "content": prompt});
    if !images.is_empty() {
        last["images"] = json!(images);
    }
    msgs.push(last);

    for _ in 0..8 {
        let full = ollama_step(r, &msgs, tx, ctl)?;
        if ctl.stop.load(SeqCst) {
            break;
        }
        let cmd = if r.auto { extract_run(&full) } else { None };
        msgs.push(json!({"role": "assistant", "content": full}));
        let Some(cmd) = cmd else { break };
        tx.send(Ev::Tool(format!("$ {}", trunc(&cmd, 140)), String::new()));
        let out = shell(&cmd, &r.dir, ctl);
        tx.send(Ev::ToolOut(trunc(out.trim(), 6000)));
        msgs.push(json!({"role": "user", "content": format!("Output:\n{}", trunc(&out, 4000))}));
    }
    Ok(())
}

fn ollama_step(r: &Req, msgs: &[Value], tx: &Tx, ctl: &Ctl) -> Result<String, String> {
    let resp = ureq::post(&format!("{}/api/chat", r.ollama.trim_end_matches('/')))
        .send_json({
            let mut b = json!({"model": r.model, "messages": msgs, "stream": true});
            if let Some(n) = r.num_gpu {
                b["options"] = json!({"num_gpu": n});
            }
            b
        })
        .map_err(|e| match e {
            ureq::Error::Status(_, r) => r.into_string().unwrap_or_default(),
            _ => "Ollama läuft nicht. Starte Ollama und versuche es erneut.".into(),
        })?;
    let mut full = String::new();
    for line in BufReader::new(resp.into_reader()).lines() {
        if ctl.stop.load(SeqCst) {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(&line.map_err(|e| e.to_string())?) else { continue };
        if let Some(t) = v["message"]["content"].as_str().filter(|t| !t.is_empty()) {
            full.push_str(t);
            tx.send(Ev::Text(t.into(), false));
        }
        if v["done"].as_bool() == Some(true) {
            tx.send(Ev::Usage(Usage {
                requests: 1,
                input: n(&v, "prompt_eval_count"),
                output: n(&v, "eval_count"),
                ..Default::default()
            }));
        }
    }
    Ok(full)
}

// ---------- local models: hardware, catalogue, download, placement ----------

#[derive(Clone, Default, Debug)]
pub struct Hw {
    pub gpu: String,     // empty = no NVIDIA GPU found
    pub vram_total: u64, // MB
    pub vram_used: u64,  // MB
    pub ram_total: u64,  // MB
    pub ram_free: u64,   // MB
}

#[repr(C)]
struct MemStatus {
    len: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page: u64,
    avail_page: u64,
    total_virt: u64,
    avail_virt: u64,
    avail_ext: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(m: *mut MemStatus) -> i32;
}

pub fn hardware() -> Hw {
    let mut hw = Hw::default();
    let mut m = MemStatus { len: std::mem::size_of::<MemStatus>() as u32, load: 0, total_phys: 0, avail_phys: 0, total_page: 0, avail_page: 0, total_virt: 0, avail_virt: 0, avail_ext: 0 };
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        hw.ram_total = m.total_phys >> 20;
        hw.ram_free = m.avail_phys >> 20;
    }
    if let Ok(o) = hidden("nvidia-smi").args(["--query-gpu=name,memory.total,memory.used", "--format=csv,noheader,nounits"]).output() {
        if let Some(l) = String::from_utf8_lossy(&o.stdout).lines().next() {
            let f: Vec<&str> = l.split(',').map(str::trim).collect();
            if f.len() == 3 {
                hw.gpu = f[0].into();
                hw.vram_total = f[1].parse().unwrap_or(0);
                hw.vram_used = f[2].parse().unwrap_or(0);
            }
        }
    }
    hw
}

/// One entry of the built-in model catalogue (size = download size of the default Q4 quant, in MB).
pub struct CatModel {
    pub tag: &'static str,
    pub family: &'static str,
    pub desc: &'static str,
    pub size: u64,
}

pub const CATALOG: &[CatModel] = &[
    CatModel { tag: "qwen4", family: "Qwen 4", desc: "Neuestes Qwen: 35B MoE (3B aktiv), Bilder, Werkzeuge, 1M Kontext. Läuft auch mit großem RAM-Anteil flott", size: 37000 },
    CatModel { tag: "qwen3.8:27b", family: "Qwen 3.8", desc: "27B, Bilder + Werkzeuge, 256K Kontext, sehr stark", size: 18000 },
    CatModel { tag: "qwen3:4b", family: "Qwen 3", desc: "Klein und schnell, gut für einfache Fragen", size: 2600 },
    CatModel { tag: "qwen3:8b", family: "Qwen 3", desc: "Allrounder, denkt bei Bedarf nach", size: 5200 },
    CatModel { tag: "qwen3:14b", family: "Qwen 3", desc: "Deutlich klüger, braucht ~10 GB", size: 9300 },
    CatModel { tag: "qwen3:30b", family: "Qwen 3", desc: "MoE: groß, aber schnell auch mit RAM-Anteil", size: 19000 },
    CatModel { tag: "qwen3:32b", family: "Qwen 3", desc: "Stärkstes Qwen 3, langsam ohne große GPU", size: 20000 },
    CatModel { tag: "qwen2.5-coder:7b", family: "Qwen Coder", desc: "Programmieren, schnell", size: 4700 },
    CatModel { tag: "qwen2.5-coder:14b", family: "Qwen Coder", desc: "Programmieren, besser", size: 9000 },
    CatModel { tag: "qwen2.5-coder:32b", family: "Qwen Coder", desc: "Programmieren, beste Qualität", size: 20000 },
    CatModel { tag: "qwen2.5vl:7b", family: "Qwen Vision", desc: "Versteht Bilder (Anhänge)", size: 6000 },
    CatModel { tag: "gemma3:4b", family: "Gemma 3", desc: "Google, klein, versteht Bilder", size: 3300 },
    CatModel { tag: "gemma3:12b", family: "Gemma 3", desc: "Google, gutes Deutsch, versteht Bilder", size: 8100 },
    CatModel { tag: "gemma3:27b", family: "Gemma 3", desc: "Google, groß, versteht Bilder", size: 17000 },
    CatModel { tag: "llama3.2:3b", family: "Llama", desc: "Meta, sehr klein", size: 2000 },
    CatModel { tag: "llama3.1:8b", family: "Llama", desc: "Meta, solider Allrounder", size: 4900 },
    CatModel { tag: "deepseek-r1:8b", family: "DeepSeek R1", desc: "Denkt lange nach (Reasoning)", size: 5200 },
    CatModel { tag: "deepseek-r1:14b", family: "DeepSeek R1", desc: "Reasoning, stärker", size: 9000 },
    CatModel { tag: "gpt-oss:20b", family: "GPT-OSS", desc: "OpenAI open weights, MoE", size: 14000 },
    CatModel { tag: "mistral-small3.2:24b", family: "Mistral", desc: "Mistral Small, Bilder + Werkzeuge", size: 15000 },
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    Now,       // fits with the memory that is free right now
    FreeRam,   // fits if other programs release RAM
    TooBig,    // more than GPU + total RAM
}

/// How a model of `size` MB would be placed: (MB on GPU, MB in RAM, fit).
/// Like Ollama: weights + ~5 % + 800 MB for context/KV cache, GPU first, rest in RAM.
pub fn plan(size: u64, hw: &Hw) -> (u64, u64, Fit) {
    let need = size + size * 5 / 100 + 800;
    let vram = hw.vram_total.saturating_sub(hw.vram_used).saturating_sub(400);
    let gpu = need.min(vram);
    let ram = need - gpu;
    let fit = if ram <= hw.ram_free.saturating_sub(1500) {
        Fit::Now
    } else if ram + 2500 <= hw.ram_total {
        Fit::FreeRam
    } else {
        Fit::TooBig
    };
    (gpu, ram, fit)
}

#[derive(Clone, Default)]
pub struct Pull {
    pub status: String,
    pub done: u64,
    pub total: u64,
    pub finished: bool,
    pub error: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

/// Downloads a model through Ollama's /api/pull, reporting progress into `state`.
pub fn ollama_pull(url: String, name: String, state: Arc<Mutex<std::collections::HashMap<String, Pull>>>, ctx: egui::Context) {
    let cancel = Arc::new(AtomicBool::new(false));
    state.lock().unwrap().insert(name.clone(), Pull { status: "Starte …".into(), cancel: cancel.clone(), ..Default::default() });
    std::thread::spawn(move || {
        let set = |f: &dyn Fn(&mut Pull)| {
            if let Some(p) = state.lock().unwrap().get_mut(&name) {
                f(p);
            }
            ctx.request_repaint();
        };
        ensure_ollama(&url);
        let res = ureq::post(&format!("{}/api/pull", url.trim_end_matches('/'))).send_json(json!({"model": name, "stream": true}));
        let resp = match res {
            Ok(r) => r,
            Err(ureq::Error::Status(_, r)) => {
                let e = r.into_string().unwrap_or_default();
                return set(&|p| p.error = Some(trunc(&e, 200)));
            }
            Err(_) => return set(&|p| p.error = Some("Ollama läuft nicht.".into())),
        };
        for line in BufReader::new(resp.into_reader()).lines() {
            if cancel.load(SeqCst) {
                return set(&|p| p.error = Some("Abgebrochen".into()));
            }
            let Ok(v) = serde_json::from_str::<Value>(&line.unwrap_or_default()) else { continue };
            if let Some(e) = v["error"].as_str() {
                let e = e.to_string();
                return set(&|p| p.error = Some(e.clone()));
            }
            let st = v["status"].as_str().unwrap_or("").to_string();
            let (done, total) = (n(&v, "completed"), n(&v, "total"));
            set(&|p| {
                p.status = st.clone();
                if total > 0 {
                    p.done = done;
                    p.total = total;
                }
            });
            if st == "success" {
                return set(&|p| p.finished = true);
            }
        }
        set(&|p| p.finished = true);
    });
}

pub fn ollama_delete(url: &str, name: &str) -> Result<(), String> {
    ureq::request("DELETE", &format!("{}/api/delete", url.trim_end_matches('/')))
        .send_json(json!({"model": name}))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Starts `ollama serve` hidden when the local server does not answer. Returns true if it is up.
pub fn ensure_ollama(url: &str) -> bool {
    if ollama_models(url).is_some() {
        return true;
    }
    let local = url.contains("127.0.0.1") || url.contains("localhost");
    let Some(exe) = find_exe("ollama").filter(|_| local) else { return false };
    let _ = hidden(exe).arg("serve").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(500));
        if ollama_models(url).is_some() {
            return true;
        }
    }
    false
}

/// Installed models with their size in MB.
pub fn ollama_tags(url: &str) -> Option<Vec<(String, u64)>> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
    let v: Value = agent.get(&format!("{}/api/tags", url.trim_end_matches('/'))).call().ok()?.into_json().ok()?;
    Some(v["models"].as_array()?.iter().filter_map(|m| Some((m["name"].as_str()?.to_string(), n(m, "size") >> 20))).collect())
}

/// Loaded models: (name, total MB, MB in VRAM).
pub fn ollama_ps(url: &str) -> Vec<(String, u64, u64)> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
    let Some(v) = agent.get(&format!("{}/api/ps", url.trim_end_matches('/'))).call().ok().and_then(|r| r.into_json::<Value>().ok()) else {
        return vec![];
    };
    v["models"].as_array().into_iter().flatten().filter_map(|m| Some((m["name"].as_str()?.to_string(), n(m, "size") >> 20, n(m, "size_vram") >> 20))).collect()
}

/// Number of transformer layers (for the GPU layer slider).
pub fn ollama_layers(url: &str, name: &str) -> Option<u32> {
    let v: Value = ureq::post(&format!("{}/api/show", url.trim_end_matches('/'))).send_json(json!({"model": name})).ok()?.into_json().ok()?;
    v["model_info"].as_object()?.iter().find(|(k, _)| k.ends_with(".block_count")).and_then(|(_, v)| v.as_u64()).map(|b| b as u32 + 1)
}

/// Unloads a model so the next request loads it with new placement settings.
pub fn ollama_unload(url: &str, name: &str) {
    let _ = ureq::post(&format!("{}/api/generate", url.trim_end_matches('/'))).send_json(json!({"model": name, "keep_alive": 0}));
}

/// Loads a model right away (empty prompt) so its real GPU/RAM split shows up in /api/ps.
pub fn ollama_load(url: &str, name: &str, num_gpu: Option<i64>) {
    let mut b = json!({"model": name, "keep_alive": "10m"});
    if let Some(n) = num_gpu {
        b["options"] = json!({"num_gpu": n});
    }
    let _ = ureq::post(&format!("{}/api/generate", url.trim_end_matches('/'))).send_json(b);
}

fn extract_run(s: &str) -> Option<String> {
    let start = s.find("```run")?;
    let body = &s[start + 6..];
    let body = &body[body.find('\n')? + 1..];
    let cmd = body[..body.find("```")?].trim();
    (!cmd.is_empty()).then(|| cmd.to_string())
}

fn shell(cmd: &str, dir: &str, ctl: &Ctl) -> String {
    let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8; {cmd}");
    let child = hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &full])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(child) = child else { return "Befehl konnte nicht gestartet werden.".into() };
    *ctl.pid.lock().unwrap() = Some(child.id());
    let out = child.wait_with_output();
    *ctl.pid.lock().unwrap() = None;
    match out {
        Ok(o) => {
            let s = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
            if s.trim().is_empty() { "(keine Ausgabe)".into() } else { s }
        }
        Err(e) => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn agy_stream_events() {
        use super::Ev;
        use serde_json::json;
        let mut last = None;
        let mut out = vec![];
        // so sieht der echte Stream aus (init, Antwort in Stuecken, result)
        for v in [
            json!({"event":"init","conversation_id":"c-1","init":{"model":"m","cwd":"x","tools":[],"permission_mode":"request-review"}}),
            json!({"event":"step_update","step_update":{"conversation_id":"c-1","step_index":0,"state":"DONE","step_type":"user_input"}}),
            json!({"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"agent_response","text_delta":"ok"}}),
            json!({"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"agent_response","text_delta":"\n","usage":{"input_tokens":9946}}}),
            json!({"event":"step_update","step_update":{"step_index":2,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"echo hi"},"output":"hi\r\n"}}}),
            json!({"event":"step_update","step_update":{"step_index":3,"state":"ACTIVE","step_type":"agent_response","text_delta":"Fertig"}}),
            json!({"event":"result","result":{"conversation_id":"c-1","status":"SUCCESS","response":"ok\n","usage":{"input_tokens":9946,"output_tokens":2,"thinking_tokens":0,"cache_read_tokens":5,"total_tokens":9948}}}),
        ] {
            super::agy_event(&v, &mut last, &mut out);
        }
        let kinds: Vec<&str> = out.iter().map(|e| match e { Ev::Session(_) => "session", Ev::Text(_, true) => "text-new", Ev::Text(_, false) => "text", Ev::Tool(..) => "tool", Ev::Usage(_) => "usage", Ev::Error(_) => "error", _ => "?" }).collect();
        // "ok" beginnt einen Block, das angehaengte "\n" gehoert zum selben Schritt, "Fertig" ist ein neuer Schritt
        assert_eq!(kinds, vec!["session", "text-new", "text", "tool", "text-new", "usage"]);
        if let Ev::Tool(t, d) = &out[3] {
            assert!(t.starts_with("run_command echo hi"), "{t}");
            assert!(d.contains("$ echo hi") && d.contains("hi"));
        }
        if let Ev::Usage(u) = &out[5] {
            assert_eq!((u.requests, u.input, u.output, u.cached), (1, 9946, 2, 5));
        }
        // Fehler-Status
        let mut o2 = vec![];
        super::agy_event(&json!({"event":"result","result":{"status":"ERROR","error":"unknown model"}}), &mut last, &mut o2);
        assert!(o2.iter().any(|e| matches!(e, Ev::Error(m) if m == "unknown model")));
    }

    #[test]
    fn agy_usage_and_time() {
        assert_eq!(super::iso_to_unix("1970-01-02T00:00:01Z"), Some(86401));
        assert_eq!(super::iso_to_unix("2026-12-23T07:37:14Z"), Some(1798011434));
        let l = super::agy_limits("Gemini Models\tWeekly Limit Remaining\t32%\t2026-12-23T07:37:14Z\n");
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].label, super::LIMIT_WEEK);
        assert_eq!(l[0].pct, Some(68.0));
        assert_eq!(l[0].reset, Some(1798011434));
    }

    #[test]
    fn opencode_stream_events() {
        use super::Ev;
        use serde_json::json;
        let mut st = super::OcState::default();
        let mut out = vec![];
        for v in [
            json!({"type":"step_start","sessionID":"ses_1","part":{"type":"step-start"}}),
            json!({"type":"text","sessionID":"ses_1","part":{"type":"text","text":"ok"}}),
            json!({"type":"tool_use","sessionID":"ses_1","part":{"type":"tool","tool":"bash","state":{"status":"completed","input":{"command":"ls"},"output":"a.txt","title":"ls"}}}),
            json!({"type":"tool_use","sessionID":"ses_1","part":{"type":"tool","tool":"todowrite","state":{"status":"completed","input":{"todos":[{"content":"A","status":"completed"},{"content":"B","status":"in_progress"}]}}}}),
            json!({"type":"step_finish","sessionID":"ses_1","part":{"type":"step-finish","reason":"stop","tokens":{"total":11985,"input":10190,"output":3,"reasoning":0,"cache":{"write":0,"read":1792}},"cost":0}}),
            json!({"type":"error","error":{"name":"APIError","data":{"message":"kein Zugriff"}}}),
        ] {
            super::opencode_event(&v, &mut st, &mut out);
        }
        assert!(matches!(&out[0], Ev::Session(s) if s == "ses_1"));
        assert!(matches!(&out[1], Ev::Text(t, true) if t == "ok"));
        assert!(matches!(&out[2], Ev::Tool(t, d) if t == "bash ls" && d.contains("$ ls") && d.contains("a.txt")));
        assert!(matches!(&out[3], Ev::Plan(p) if p == &vec![(2u8, "A".to_string()), (1u8, "B".to_string())]));
        assert!(matches!(&out[4], Ev::Error(m) if m == "kein Zugriff"));
        assert_eq!((st.input, st.output, st.cached), (10190, 3, 1792));
    }

    #[test]
    fn claude_todo_and_task_tools() {
        use serde_json::json;
        let mut tasks = vec![];
        let p = super::claude_plan(
            "TodoWrite",
            &json!({"todos":[{"content":"A","status":"completed","activeForm":"Mache A"},{"content":"B","status":"in_progress","activeForm":"Mache B"},{"content":"C","status":"pending"}]}),
            &mut tasks,
        )
        .unwrap();
        assert_eq!(p, vec![(2, "A".to_string()), (1, "B".to_string()), (0, "C".to_string())]);
        // schrittweise Werkzeuge
        let mut t = vec![];
        super::claude_plan("TaskCreate", &json!({"subject":"Eins"}), &mut t).unwrap();
        let p = super::claude_plan("TaskCreate", &json!({"subject":"Zwei"}), &mut t).unwrap();
        assert_eq!(p, vec![(0, "Eins".to_string()), (0, "Zwei".to_string())]);
        let p = super::claude_plan("TaskUpdate", &json!({"taskId":"1","status":"in_progress"}), &mut t).unwrap();
        assert_eq!(p[0].0, 1);
        let p = super::claude_plan("TaskUpdate", &json!({"taskId":2,"status":"completed"}), &mut t).unwrap();
        assert_eq!((p[0].0, p[1].0), (1, 2));
        let p = super::claude_plan("TaskUpdate", &json!({"taskId":"1","status":"deleted"}), &mut t).unwrap();
        assert_eq!(p.len(), 1);
        assert!(super::claude_plan("Bash", &json!({"command":"ls"}), &mut t).is_none());
    }

    #[test]
    fn codex_todo_list() {
        use serde_json::json;
        let p = super::codex_plan(&json!({"type":"todo_list","items":[{"text":"x","completed":true},{"text":"y","completed":false},{"text":"z","completed":false}]})).unwrap();
        assert_eq!(p.iter().map(|t| t.0).collect::<Vec<_>>(), vec![2, 1, 0]);
    }

    #[test]
    fn placement_plan() {
        let hw = super::Hw { gpu: "x".into(), vram_total: 12288, vram_used: 1000, ram_total: 32000, ram_free: 20000 };
        use super::Fit;
        let (g, r, f) = super::plan(5200, &hw);
        assert!(f == Fit::Now && r == 0 && g > 5200);
        let (g, r, f) = super::plan(20000, &hw);
        assert!(f == Fit::Now && r > 0 && g == 12288 - 1000 - 400);
        // qwen4 (37 GB) with 20 GB free RAM: needs more free RAM, but fits into 32 GB + 12 GB VRAM
        assert_eq!(super::plan(37000, &hw).2, Fit::FreeRam);
        assert_eq!(super::plan(60000, &hw).2, Fit::TooBig);
    }

    #[test]
    fn base64() {
        assert_eq!(super::b64(b"Ma"), "TWE=");
        assert_eq!(super::b64(b"Man"), "TWFu");
        assert_eq!(super::b64(b"M"), "TQ==");
    }

    #[test]
    fn claude_limits_from_real_event() {
        let v: serde_json::Value = serde_json::from_str(r#"{"status":"allowed","resetsAt":1796949600,"rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":0.2,"resetsAt":1796949600,"status":"allowed"},"seven_day":{"utilization":0.15,"resetsAt":1797472800,"status":"allowed"}}}"#).unwrap();
        let mut out = vec![];
        super::claude_windows(&v, "", &mut out);
        let get = |n: &str| out.iter().find(|l| l.label == n).and_then(|l| l.pct).map(|p| p.round());
        assert_eq!(get(super::LIMIT_5H), Some(20.0));
        assert_eq!(get(super::LIMIT_WEEK), Some(15.0));
    }
}
