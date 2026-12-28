//! Claude through the person's account: Anthropic's `claude` program, which they installed and
//! signed in to, started unchanged and hidden. Toca never sees the sign-in; it only asks
//! questions.
//!
//! One process answers one question and ends. The next one is started ahead, so a question does
//! not wait for a program to load, and no old screenshots are carried from step to step.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde_json::{Value, json};
use toca_core::{Error, PlanReply, PlanRequest, Provider, Result, ServiceError, Trouble, Usage};
use tokio::sync::mpsc;

use crate::lines::{Lines, answer};

/// The service's name in messages to the person.
const NAME: &str = "Claude";

/// Where npm keeps Anthropic's packages, beside the `claude.cmd` that starts the program.
const NPM: &str = "node_modules/@anthropic-ai";

/// The program in every package of Anthropic's that npm put into `dir`.
fn from_npm(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let packages = std::fs::read_dir(dir.join(NPM)).into_iter().flatten();
    packages.flatten().map(|p| p.path().join("bin/claude.exe"))
}

/// The person's `claude` program, if it is installed.
pub fn find() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut places = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            // The Claude desktop app is another program with the same name.
            let text = dir.to_string_lossy().to_ascii_lowercase();
            if dir.is_absolute()
                && !text.contains("anthropicclaude")
                && !text.contains("windowsapps")
            {
                places.push(dir.join("claude.exe"));
                places.extend(from_npm(&dir));
            }
        }
    }
    places.extend(var("USERPROFILE").map(|d| d.join(".local/bin/claude.exe")));
    places.extend(var("APPDATA").iter().flat_map(|d| from_npm(&d.join("npm"))));
    places.extend(var("LOCALAPPDATA").map(|d| d.join("Microsoft/WinGet/Links/claude.exe")));
    places.into_iter().find(|p| p.is_file())
}

/// The program as the person would start it themselves: whatever other Claude programs left in
/// the environment, a key above all, must not decide who pays.
fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if (upper.starts_with("CLAUDE") || upper.starts_with("ANTHROPIC"))
            && upper != "CLAUDE_CONFIG_DIR"
        {
            c.env_remove(name);
        }
    }
    // An empty folder of our own: the program looks around where it is started.
    if let Some(dir) = toca_config::paths::data_dir().map(|d| d.join("claude"))
        && std::fs::create_dir_all(&dir).is_ok()
    {
        c.current_dir(dir);
    }
    c
}

/// Without a console window.
fn hidden(exe: &Path) -> Command {
    let mut c = command(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.env("DISABLE_AUTOUPDATER", "1");
    c
}

/// The person's sign-in, as the program reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    pub signed_in: bool,
    pub email: String,
    /// `Team plan`, or how else the person signed in.
    pub plan: String,
}

/// Runs the program with `args` and returns what it printed, whatever its exit code.
fn run(exe: &Path, args: &[&str], patience: Duration) -> Result<String> {
    let failed = |e: std::io::Error| Error::Other(format!("Claude did not start: {e}"));
    let mut child = hidden(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let mut out = child.stdout.take();
    let read = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(out) = &mut out {
            let _ = out.read_to_end(&mut text);
        }
        String::from_utf8_lossy(&text).into_owned()
    });
    let end = std::time::Instant::now() + patience;
    while child.try_wait().map_err(failed)?.is_none() {
        if std::time::Instant::now() > end {
            let _ = child.kill();
            return Err(Error::Other("Claude did not answer in time.".into()));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    read.join()
        .map_err(|_| Error::Other("Claude's answer could not be read.".into()))
}

/// Who is signed in.
pub fn account(exe: &Path) -> Result<Account> {
    let text = run(exe, &["auth", "status", "--json"], Duration::from_secs(20))?;
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| {
        Error::Other("Claude on this computer is too old. Update it and try again.".into())
    })?;
    let word = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    let plan = match word("subscriptionType") {
        s if s.is_empty() => "API account".into(),
        s => {
            let mut letters = s.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            format!("{}{} plan", first.unwrap_or_default(), letters.as_str())
        }
    };
    Ok(Account {
        signed_in: v["loggedIn"].as_bool().unwrap_or(false),
        email: word("email"),
        plan,
    })
}

/// Opens the program's own sign-in in a window of its own, where the person deals with
/// Anthropic directly.
pub fn open_sign_in(exe: &Path) -> Result<Child> {
    let mut c = command(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        c.creation_flags(CREATE_NEW_CONSOLE);
    }
    c.args(["auth", "login"])
        .spawn()
        .map_err(|e| Error::Other(format!("Claude did not start: {e}")))
}

/// What `claude mcp list` says about the mail connection of the person's Claude account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailServer {
    Missing,
    /// It is there, but its own sign-in has to be done again.
    NeedsSignIn,
    /// Its address, which may hold a secret.
    Ready(String),
}

/// Looks for Zoho Mail among the connections of the person's Claude account.
pub fn mail_server(exe: &Path) -> Result<MailServer> {
    let text = run(exe, &["mcp", "list"], Duration::from_secs(60))?;
    Ok(mail_server_in(&text))
}

/// One connection per line: `claude.ai Zoho Mail: https://… - ✔ Connected`.
fn mail_server_in(list: &str) -> MailServer {
    let mut found = MailServer::Missing;
    for line in list.lines() {
        let lower = line.to_lowercase();
        let Some(at) = lower.find("https://") else {
            continue;
        };
        if !lower.contains("zoho") || !lower.contains("mail") {
            continue;
        }
        if lower.contains("needs auth") {
            found = MailServer::NeedsSignIn;
            continue;
        }
        let url: String = line
            .get(at..)
            .unwrap_or_default()
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        if !lower.contains("failed") && !url.is_empty() {
            return MailServer::Ready(url);
        }
    }
    found
}

#[derive(Debug, Clone)]
pub struct ProgramConfig {
    pub exe: PathBuf,
    pub model: String,
    /// `low`, `medium`, `high`, `xhigh` or `max`.
    pub effort: String,
    /// How long one answer may take.
    pub timeout: Duration,
}

/// A running program that waits for its question. Ends with this value.
pub(crate) struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    /// What it prints, one JSON object per line.
    pub said: mpsc::UnboundedReceiver<Value>,
    /// The start of what it complained about.
    complaints: Arc<Mutex<String>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Session {
    /// Starts one with `system` as its only instructions: no tools of its own, no settings, no
    /// commands, and nothing kept on the disk.
    pub fn start<I, S>(cfg: &ProgramConfig, system: &str, more: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut child = hidden(&cfg.exe)
            .args(["-p", "--model", &cfg.model, "--effort", &cfg.effort])
            .args(["--tools", "", "--setting-sources", ""])
            .args(["--no-session-persistence", "--disable-slash-commands"])
            .args(["--input-format", "stream-json"])
            .args(["--output-format", "stream-json", "--verbose"])
            .args(["--include-partial-messages", "--system-prompt", system])
            .args(more)
            // Without this, `@C:/file` in the text of a web page puts that file in the question.
            .env("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1")
            .env("CLAUDE_CODE_MAX_RETRIES", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Other(format!("Claude did not start: {e}")))?;
        let (tx, said) = mpsc::unbounded_channel();
        if let Some(out) = child.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(out).split(b'\n') {
                    let Ok(line) = line else { return };
                    if let Ok(v) = serde_json::from_slice(&line)
                        && tx.send(v).is_err()
                    {
                        return;
                    }
                }
            });
        }
        let complaints = Arc::new(Mutex::new(String::new()));
        if let Some(err) = child.stderr.take() {
            let kept = complaints.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(err).lines() {
                    let Ok(line) = line else { return };
                    let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
                    if kept.len() < 2_000 {
                        kept.push_str(&line);
                        kept.push(' ');
                    }
                }
            });
        }
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            said,
            complaints,
        })
    }

    /// Asks the one question.
    pub fn ask(&mut self, text: &str, image_jpeg: Option<&[u8]>) -> std::io::Result<()> {
        let mut content = Vec::with_capacity(2);
        if let Some(jpeg) = image_jpeg {
            let data = base64::engine::general_purpose::STANDARD.encode(jpeg);
            content.push(json!({
                "type": "image",
                "source": { "type": "base64", "media_type": "image/jpeg", "data": data },
            }));
        }
        content.push(json!({ "type": "text", "text": text }));
        let line = json!({ "type": "user", "message": { "role": "user", "content": content } });
        let Some(stdin) = &mut self.stdin else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        writeln!(stdin, "{line}")?;
        stdin.flush()
    }

    pub fn complaints(&self) -> String {
        self.complaints
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim()
            .to_string()
    }
}

/// What a `result` line that is an error means for the person. `limit` is what the program said
/// about the plan's limits before it.
pub(crate) fn failure(model: &str, result: &Value, limit: &Value) -> Error {
    let text = result["result"].as_str().unwrap_or_default();
    let status = result["api_error_status"].as_u64();
    let detail = format!("{status:?} {text}");
    tracing::debug!(%detail, "Claude did not answer");
    if limit["status"].as_str() == Some("rejected") {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let left = limit["resetsAt"]
            .as_u64()
            .map(|at| at.saturating_sub(now) / 60 + 1);
        let when = match left {
            Some(m) if m >= 60 => format!(" It opens again in {} h {} min.", m / 60, m % 60),
            Some(m) => format!(" It opens again in {m} min."),
            None => String::new(),
        };
        return ServiceError::new(NAME, Trouble::Credit, detail)
            .say(format!("Your Claude plan has reached its limit.{when}"))
            .into();
    }
    let trouble = match status {
        _ if text.contains("/login") => Trouble::Key,
        Some(401 | 403) => Trouble::Key,
        Some(404) => Trouble::Model,
        Some(429) => Trouble::RateLimit,
        Some(500..) => Trouble::Busy,
        Some(_) => Trouble::Rejected,
        None => Trouble::Unreachable,
    };
    let e = ServiceError::new(NAME, trouble, detail);
    match trouble {
        Trouble::Key => {
            e.say("You are not signed in to Claude. Sign in from Settings, under Accounts.")
        }
        Trouble::Model => e.say(format!(
            "{} is not part of your Claude plan. Pick another model in Settings, under Voice to action.",
            crate::catalog::name_of(model)
        )),
        _ => e,
    }
    .into()
}

pub struct ClaudeProgram {
    cfg: ProgramConfig,
    /// A process that is up and waits for its question, with the instructions it was given.
    ready: Mutex<Option<(String, Session)>>,
}

impl ClaudeProgram {
    pub fn new(cfg: ProgramConfig) -> Self {
        Self {
            cfg,
            ready: Mutex::new(None),
        }
    }

    pub fn config(&self) -> &ProgramConfig {
        &self.cfg
    }

    pub fn model(&self) -> &str {
        &self.cfg.model
    }

    /// Starts a process ahead, so the next question with these instructions does not wait.
    pub fn prepare(&self, system: &str) {
        let mut ready = self.ready.lock().unwrap_or_else(|e| e.into_inner());
        if ready.as_ref().is_some_and(|(s, _)| s == system) {
            return;
        }
        match self.start(system) {
            Ok(s) => *ready = Some((system.into(), s)),
            Err(e) => tracing::warn!("{e}"),
        }
    }

    fn start(&self, system: &str) -> Result<Session> {
        Session::start(&self.cfg, system, ["--strict-mcp-config"])
    }

    /// The process started ahead, if it has these instructions.
    fn take_ready(&self, system: &str) -> Option<Session> {
        self.ready
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|(s, _)| s == system)
            .map(|(_, session)| session)
    }

    async fn ask(
        &self,
        req: &PlanRequest,
        on_line: Option<&(dyn Fn(&str) + Sync)>,
    ) -> Result<PlanReply> {
        let end = tokio::time::Instant::now() + self.cfg.timeout;
        let mut ahead = self.take_ready(&req.system);
        loop {
            let was_ahead = ahead.is_some();
            let mut s = match ahead.take() {
                Some(s) => s,
                None => self.start(&req.system)?,
            };
            let asked = s.ask(&req.user, req.image_jpeg.as_deref());
            let mut limit = Value::Null;
            let mut lines = Lines::default();
            let mut any = false;
            if let Err(e) = asked {
                tracing::warn!("Claude did not take the question: {e}");
            }
            loop {
                let next = tokio::time::timeout_at(end, s.said.recv());
                let Ok(next) = next.await else {
                    return Err(ServiceError::slow(NAME, "no answer in time").into());
                };
                let Some(v) = next else { break };
                match v["type"].as_str() {
                    Some("stream_event") => {
                        if let Some(piece) = v["event"]["delta"]["text"].as_str() {
                            any = true;
                            if let Some(on_line) = on_line {
                                lines.push(piece, on_line);
                            }
                        }
                    }
                    Some("rate_limit_event") => limit = v["rate_limit_info"].clone(),
                    Some("result") => {
                        if v["is_error"].as_bool().unwrap_or(false) {
                            return Err(failure(&self.cfg.model, &v, &limit));
                        }
                        if v["stop_reason"].as_str() == Some("refusal") {
                            return Err(ServiceError::new(NAME, Trouble::Refused, "refusal").into());
                        }
                        if let Some(on_line) = on_line {
                            lines.finish(on_line);
                        }
                        return Ok(PlanReply {
                            text: answer(v["result"].as_str().unwrap_or_default()),
                            cut: v["stop_reason"].as_str() == Some("max_tokens"),
                            usage: usage(&v["usage"]),
                        });
                    }
                    _ => {}
                }
            }
            // It ended without an answer. One that was started ahead may simply have died.
            let why = s.complaints();
            tracing::warn!(%why, "Claude ended without an answer");
            if !was_ahead || any {
                return Err(ServiceError::new(NAME, Trouble::Rejected, why)
                    .say("Claude stopped without an answer. Update it and try again.")
                    .into());
            }
        }
    }
}

fn usage(v: &Value) -> Usage {
    let n = |key: &str| v[key].as_u64().unwrap_or(0);
    let cached = n("cache_read_input_tokens");
    Usage {
        input_tokens: n("input_tokens") + n("cache_creation_input_tokens") + cached,
        output_tokens: n("output_tokens"),
        cached_input_tokens: cached,
    }
}

impl Provider for ClaudeProgram {
    async fn plan(&self, req: &PlanRequest) -> Result<PlanReply> {
        self.ask(req, None).await
    }

    async fn plan_streaming(
        &self,
        req: &PlanRequest,
        on_line: &(dyn Fn(&str) + Sync),
    ) -> Result<PlanReply> {
        self.ask(req, Some(on_line)).await
    }
}
