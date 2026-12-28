use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use toca_core::{Action, Error, Result, Usage};

const SCHEMA: &str = include_str!("schema.sql");

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn db(e: rusqlite::Error) -> Error {
    Error::Other(format!("flight log: {e}"))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FlightRow {
    pub id: i64,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    pub task: String,
    pub model: String,
    pub live: bool,
    pub outcome: Option<String>,
    pub steps: u32,
    pub actions: u32,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub error: Option<String>,
    /// What Toca told the person at the end. Empty in old flights.
    pub answer: String,
}

/// How a flight ended, to write down.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ended<'a> {
    pub outcome: &'a str,
    pub steps: u32,
    pub actions: u32,
    pub usage: Usage,
    pub answer: &'a str,
    pub error: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WaypointRow {
    pub n: u32,
    pub text: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ActionRow {
    pub step: u32,
    pub waypoint: Option<u32>,
    pub line: String,
    /// The same for a person to read. Empty in old flights.
    pub deed: String,
    pub tier: String,
    pub class: String,
    pub verdict: String,
    pub why: String,
    pub status: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FlightDetail {
    pub flight: FlightRow,
    pub waypoints: Vec<WaypointRow>,
    pub actions: Vec<ActionRow>,
}

/// One dictated text.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TextRow {
    pub id: i64,
    pub at_ms: i64,
    pub text: String,
    /// The app it went to, by name. Empty when nobody could tell.
    pub app: String,
}

/// Texts and commands kept, each. The oldest go first.
pub const KEPT: u32 = 50;

/// The flight log database.
pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::Other(format!("flight log: {e}")))?;
        }
        let conn = Connection::open(path).map_err(db)?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(db)?;
        Self::init(conn)
    }

    /// The per-user flight log (see `toca_config::paths::flight_log`).
    pub fn open_default() -> Result<Self> {
        let path = toca_config::paths::flight_log()
            .ok_or_else(|| Error::Other("no data folder for the flight log".into()))?;
        Self::open(&path)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(SCHEMA).map_err(db)?;
        // What flight logs of earlier versions do not have.
        for (table, column) in [("actions", "deed"), ("flights", "answer")] {
            let there = conn
                .prepare("SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2")
                .and_then(|mut st| st.exists([table, column]))
                .map_err(db)?;
            if !there {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {column} TEXT NOT NULL DEFAULT ''"
                ))
                .map_err(db)?;
            }
        }
        Ok(Self { conn })
    }

    pub fn begin_flight(&self, task: &str, model: &str, live: bool) -> Result<i64> {
        self.conn
            .execute(
                "INSERT INTO flights (started_ms, task, model, live) VALUES (?1, ?2, ?3, ?4)",
                params![now_ms(), task, model, live],
            )
            .map_err(db)?;
        let id = self.conn.last_insert_rowid();
        self.keep_last("flights")?;
        Ok(id)
    }

    fn keep_last(&self, table: &str) -> Result<()> {
        self.conn
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE id NOT IN \
                     (SELECT id FROM {table} ORDER BY id DESC LIMIT ?1)"
                ),
                [KEPT],
            )
            .map_err(db)?;
        Ok(())
    }

    /// Keeps a dictated text.
    pub fn add_text(&self, text: &str, app: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO texts (at_ms, text, app) VALUES (?1, ?2, ?3)",
                params![now_ms(), text, app],
            )
            .map_err(db)?;
        self.keep_last("texts")
    }

    /// The newest texts first.
    pub fn texts(&self, limit: u32) -> Result<Vec<TextRow>> {
        let mut st = self
            .conn
            .prepare("SELECT id, at_ms, text, app FROM texts ORDER BY id DESC LIMIT ?1")
            .map_err(db)?;
        st.query_map([limit], |r| {
            Ok(TextRow {
                id: r.get(0)?,
                at_ms: r.get(1)?,
                text: r.get(2)?,
                app: r.get(3)?,
            })
        })
        .map_err(db)?
        .collect::<rusqlite::Result<_>>()
        .map_err(db)
    }

    pub fn delete_text(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM texts WHERE id = ?1", [id])
            .map_err(db)?;
        Ok(())
    }

    pub fn delete_flight(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM flights WHERE id = ?1", [id])
            .map_err(db)?;
        Ok(())
    }

    pub fn waypoint(&self, flight: i64, n: u32, text: &str) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO waypoints (flight_id, n, text, at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![flight, n, text, now_ms()],
            )
            .map_err(db)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_action(
        &self,
        flight: i64,
        step: u32,
        waypoint: Option<u32>,
        (line, deed): (&str, &str),
        tier: &str,
        class: &str,
        verdict: &str,
        why: &str,
        status: &str,
    ) -> Result<i64> {
        self.conn
            .execute(
                "INSERT INTO actions (flight_id, step, waypoint, line, tier, class, verdict, why, \
                 status, at_ms, deed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    flight,
                    step,
                    waypoint,
                    line,
                    tier,
                    class,
                    verdict,
                    why,
                    status,
                    now_ms(),
                    deed
                ],
            )
            .map_err(db)?;
        Ok(self.conn.last_insert_rowid())
    }

    fn set_status(&self, action: i64, status: &str, why: Option<&str>) -> Result<()> {
        match why {
            Some(w) => self.conn.execute(
                "UPDATE actions SET status = ?2, why = ?3 WHERE id = ?1",
                params![action, status, w],
            ),
            None => self.conn.execute(
                "UPDATE actions SET status = ?2 WHERE id = ?1",
                params![action, status],
            ),
        }
        .map_err(db)?;
        Ok(())
    }

    pub fn finish_flight(&self, flight: i64, end: &Ended<'_>) -> Result<()> {
        self.conn
            .execute(
                "UPDATE flights SET ended_ms = ?2, outcome = ?3, steps = ?4, actions = ?5, \
                 input_tokens = ?6, cached_tokens = ?7, output_tokens = ?8, error = ?9, \
                 answer = ?10 WHERE id = ?1",
                params![
                    flight,
                    now_ms(),
                    end.outcome,
                    end.steps,
                    end.actions,
                    end.usage.input_tokens as i64,
                    end.usage.cached_input_tokens as i64,
                    end.usage.output_tokens as i64,
                    end.error,
                    end.answer
                ],
            )
            .map_err(db)?;
        Ok(())
    }

    fn flight_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FlightRow> {
        Ok(FlightRow {
            id: r.get(0)?,
            started_ms: r.get(1)?,
            ended_ms: r.get(2)?,
            task: r.get(3)?,
            model: r.get(4)?,
            live: r.get(5)?,
            outcome: r.get(6)?,
            steps: r.get(7)?,
            actions: r.get(8)?,
            input_tokens: r.get::<_, i64>(9)? as u64,
            cached_tokens: r.get::<_, i64>(10)? as u64,
            output_tokens: r.get::<_, i64>(11)? as u64,
            error: r.get(12)?,
            answer: r.get(13)?,
        })
    }

    const FLIGHT_COLS: &str = "id, started_ms, ended_ms, task, model, live, outcome, steps, \
                               actions, input_tokens, cached_tokens, output_tokens, error, answer";

    /// The newest flights first.
    pub fn flights(&self, limit: u32) -> Result<Vec<FlightRow>> {
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT {} FROM flights ORDER BY id DESC LIMIT ?1",
                Self::FLIGHT_COLS
            ))
            .map_err(db)?;
        st.query_map([limit], Self::flight_row)
            .map_err(db)?
            .collect::<rusqlite::Result<_>>()
            .map_err(db)
    }

    pub fn detail(&self, id: i64) -> Result<Option<FlightDetail>> {
        let Some(flight) = self
            .conn
            .query_row(
                &format!("SELECT {} FROM flights WHERE id = ?1", Self::FLIGHT_COLS),
                [id],
                Self::flight_row,
            )
            .optional()
            .map_err(db)?
        else {
            return Ok(None);
        };
        let mut st = self
            .conn
            .prepare("SELECT n, text, at_ms FROM waypoints WHERE flight_id = ?1 ORDER BY n")
            .map_err(db)?;
        let waypoints = st
            .query_map([id], |r| {
                Ok(WaypointRow {
                    n: r.get(0)?,
                    text: r.get(1)?,
                    at_ms: r.get(2)?,
                })
            })
            .map_err(db)?
            .collect::<rusqlite::Result<_>>()
            .map_err(db)?;
        let mut st = self
            .conn
            .prepare(
                "SELECT step, waypoint, line, tier, class, verdict, why, status, at_ms, deed \
                 FROM actions WHERE flight_id = ?1 ORDER BY id",
            )
            .map_err(db)?;
        let actions = st
            .query_map([id], |r| {
                Ok(ActionRow {
                    step: r.get(0)?,
                    waypoint: r.get(1)?,
                    line: r.get(2)?,
                    tier: r.get(3)?,
                    class: r.get(4)?,
                    verdict: r.get(5)?,
                    why: r.get(6)?,
                    status: r.get(7)?,
                    at_ms: r.get(8)?,
                    deed: r.get(9)?,
                })
            })
            .map_err(db)?
            .collect::<rusqlite::Result<_>>()
            .map_err(db)?;
        Ok(Some(FlightDetail {
            flight,
            waypoints,
            actions,
        }))
    }

    /// Deletes every text and every flight, from the disk too.
    pub fn clear(&self) -> Result<()> {
        self.conn
            .execute_batch(
                "DELETE FROM flights; DELETE FROM texts; VACUUM; \
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .map_err(db)
    }
}

/// Typed text longer than this is not kept, only how long it was.
const LONG: usize = 80;

/// How an action is written down. Text typed into a password field is never stored.
pub fn logged_line(a: &Action, secret: bool) -> String {
    match a {
        Action::Type { target, text } if secret => {
            let n = text.chars().count();
            match target {
                Some(t) => format!("type {t} (typed {n} characters)"),
                None => format!("type (typed {n} characters)"),
            }
        }
        _ => a.to_string(),
    }
}

/// Writes one flight as it happens. Failures are logged and never stop the flight.
pub struct Recorder {
    store: Store,
    flight: i64,
    step: u32,
    waypoint: Option<u32>,
    /// The action written by the last decision, waiting to run.
    pending: Option<(i64, String)>,
}

impl Recorder {
    pub fn begin(store: Store, task: &str, model: &str, live: bool) -> Result<Self> {
        let flight = store.begin_flight(task, model, live)?;
        Ok(Self {
            store,
            flight,
            step: 0,
            waypoint: None,
            pending: None,
        })
    }

    pub fn flight_id(&self) -> i64 {
        self.flight
    }

    fn warn<T>(r: Result<T>) -> Option<T> {
        r.map_err(|e| tracing::warn!("{e}")).ok()
    }

    pub fn step(&mut self, n: u32) {
        self.step = n;
    }

    pub fn waypoint(&mut self, n: u32, text: &str) {
        self.waypoint = Some(n);
        Self::warn(self.store.waypoint(self.flight, n, text));
    }

    /// An action still pending when the next one is decided (or the flight ends) ran.
    fn settle(&mut self) {
        if let Some((id, _)) = self.pending.take() {
            Self::warn(self.store.set_status(id, "ran", None));
        }
    }

    /// The gate's decision on `a`, written before the action runs. `deed` says `a` for a person.
    /// `secret`: `a` types a password or a code, and only its length is written down.
    #[allow(clippy::too_many_arguments)]
    pub fn decision(
        &mut self,
        a: &Action,
        deed: &str,
        tier: &str,
        class: &str,
        verdict: &str,
        why: &str,
        secret: bool,
    ) {
        self.settle();
        // A letter or a post is the person's own business: only its length is kept.
        let long = matches!(a, Action::Type { text, .. } if text.chars().count() > LONG);
        let line = logged_line(a, secret || long);
        let short = a.deed(None, true);
        let deed = if long { &short } else { deed };
        let status = match verdict {
            "go" | "approved" => "pending",
            other => other,
        };
        let id = Self::warn(self.store.insert_action(
            self.flight,
            self.step,
            self.waypoint,
            (&line, deed),
            tier,
            class,
            verdict,
            why,
            status,
        ));
        self.pending = id
            .filter(|_| status == "pending")
            .map(|id| (id, a.to_string()));
    }

    fn take_pending(&mut self, a: &Action) -> Option<i64> {
        match self.pending.take() {
            Some((id, line)) if line == a.to_string() => Some(id),
            other => {
                self.pending = other;
                None
            }
        }
    }

    pub fn ran(&mut self, a: &Action) {
        if let Some(id) = self.take_pending(a) {
            Self::warn(self.store.set_status(id, "ran", None));
        }
    }

    pub fn skipped(&mut self, a: &Action, why: &str) {
        self.skipped_with(a, "pixels", "safe", "go", why);
    }

    /// Marks the pending row for `a` skipped, or inserts a skipped row with what the gate said.
    pub fn skipped_with(&mut self, a: &Action, tier: &str, class: &str, verdict: &str, why: &str) {
        match self.take_pending(a) {
            Some(id) => {
                Self::warn(self.store.set_status(id, "skipped", Some(why)));
            }
            None => {
                // Never classified by the gate, so it may hold a password: a typed line that
                // did not run keeps only its length.
                let line = logged_line(a, true);
                Self::warn(self.store.insert_action(
                    self.flight,
                    self.step,
                    self.waypoint,
                    (&line, &a.deed(None, true)),
                    tier,
                    class,
                    verdict,
                    why,
                    "skipped",
                ));
            }
        }
    }

    pub fn finish(mut self, end: &Ended<'_>) {
        self.settle();
        Self::warn(self.store.finish_flight(self.flight, end));
    }
}
