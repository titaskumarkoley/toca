//! Runs one command on a worker thread and reports to the app over a channel.
//!
//! The worker owns everything that touches the desktop (capture, input, the handover hooks); the
//! app only shows what it is told and answers the questions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use toca_agent::{
    FlightEvent, FlightOptions, FlightReport, Logbook, Operator, Outcome, PhysicalApproval,
    ReviewRequest, fly,
};
use toca_config::Settings;
use toca_core::{Error, Provider, RiskClass, app_name};
use toca_models::{AnyProvider, Setup};
use toca_overlay::{Grip, Light};

use crate::model::Ending;
use crate::tools::Reading;

/// The person's answer to a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
}

/// Something that needs the person's OK.
pub struct Question {
    pub class: RiskClass,
    pub question: String,
    /// What a yes lets happen, in the safety gate's words.
    pub deed: String,
    /// The app in front when the question came up, by its name.
    pub app: Option<String>,
    pub shown: Instant,
    reply: Sender<Answer>,
}

/// A question nobody answers is a no after this long.
pub const PATIENCE: Duration = Duration::from_secs(5 * 60);

impl Question {
    pub fn answer(self, a: Answer) {
        let _ = self.reply.send(a);
    }
}

/// What the worker tells the app.
pub enum News {
    /// What it does now.
    Step(String),
    /// Why a question came to a no by itself.
    Why(String),
    Ask(Question),
    Finished {
        result: Result<FlightReport, Error>,
        /// The person took the controls (Esc twice, or Stop).
        taken_over: bool,
    },
}

pub struct Flight {
    pub news: Receiver<News>,
    stop: Arc<AtomicBool>,
}

impl Flight {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub struct Order {
    pub task: String,
    pub settings: Settings,
    pub setup: Setup,
    /// Earlier commands of this session, summed up.
    pub earlier: Vec<String>,
    pub tools: Arc<Reading>,
    /// The way to Claude, when it was opened ahead.
    pub claude: Option<AnyProvider>,
    /// Clicks go through the bar while a command runs. A hand can still move it.
    pub bar: Grip,
}

/// The bar, for the hooks that watch the person's own mouse.
struct Hand(Grip);

impl toca_input::Movable for Hand {
    fn take(&self, x: i32, y: i32) -> bool {
        self.0.take(x, y)
    }

    fn pull(&self, dx: i32, dy: i32) {
        self.0.pull(dx, dy);
    }

    fn let_go(&self) {
        self.0.let_go();
    }
}

/// How often a question looks whether the person stopped the command instead of answering.
const POLL: Duration = Duration::from_millis(40);

struct AppOperator<'a> {
    tx: Sender<News>,
    stop: Arc<AtomicBool>,
    light: Option<&'a Light>,
    handover: Option<&'a toca_input::Handover>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    log: Logbook,
}

impl AppOperator<'_> {
    fn send(&self, m: News) {
        let _ = self.tx.send(m);
        (self.repaint)();
    }

    /// The light along the edge of the screen: on while Toca has the controls.
    fn light(&self, on: bool) {
        if let Some(l) = self.light {
            l.show(on);
        }
    }

    fn taken(&self) -> bool {
        match self.handover {
            Some(h) => h.taken().is_some(),
            // Without the hooks, fall back to polling Esc.
            None => toca_input::escape_down(),
        }
    }
}

impl Operator for AppOperator<'_> {
    fn confirm(&mut self, req: &ReviewRequest) -> Option<PhysicalApproval> {
        self.light(false);
        let (reply, answer) = mpsc::channel();
        self.send(News::Ask(Question {
            class: req.class,
            question: req.question.clone(),
            deed: req.deed.clone(),
            app: toca_input::foreground().map(|f| app_name(&f.app)),
            shown: Instant::now(),
            reply,
        }));
        let a = loop {
            match answer.recv_timeout(POLL) {
                Ok(a) => break a,
                Err(RecvTimeoutError::Disconnected) => break Answer::No,
                // Stop, or Esc twice, while the card waits: no answer, and it stays taken.
                Err(RecvTimeoutError::Timeout) if self.stop_requested() => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        // Answering with the mouse or keyboard is not taking the controls.
        if let Some(h) = self.handover {
            h.reset();
        }
        if a == Answer::No {
            return None;
        }
        // Only the person's own click or key press on the card counts as a yes.
        let yes = toca_input::physical_press_since(req.shown)
            .and_then(|p| PhysicalApproval::from_press(p, req));
        if yes.is_some() {
            self.light(true);
        } else {
            self.send(News::Why(
                "Toca saw no real click or key press, so it did not go on.".into(),
            ));
        }
        yes
    }

    fn stop_requested(&mut self) -> bool {
        self.stop.load(Ordering::SeqCst) || self.taken()
    }

    fn event(&mut self, ev: FlightEvent<'_>) {
        self.log.event(&ev);
        match ev {
            FlightEvent::Step { .. } => {
                // The command may have moved on to a window on another monitor.
                if let (Some(l), Some((area, scale))) = (self.light, toca_capture::front_area()) {
                    l.set_monitor(area, scale);
                }
            }
            FlightEvent::Waypoint { text, .. } | FlightEvent::Say(text) => {
                self.send(News::Step(text.to_string()));
            }
            FlightEvent::Act { deed, .. } => self.send(News::Step(deed.to_string())),
            FlightEvent::Retry { why, .. } => self.send(News::Step(why.to_string())),
            _ => {}
        }
    }
}

/// Starts a command. `repaint` wakes the app after every message.
pub fn start(
    order: Order,
    light: Option<Arc<Light>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
) -> Flight {
    let (tx, news) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    std::thread::Builder::new()
        .name("toca-command".into())
        .spawn(move || {
            let begun = Instant::now();
            let (result, taken_over) = run(order, light.as_deref(), &tx, worker_stop, &repaint);
            if let Some(l) = &light {
                // Control always comes back to the person at the end.
                l.show(false);
            }
            match &result {
                Ok(r) => tracing::info!(
                    outcome = ?r.outcome,
                    steps = r.steps,
                    secs = begun.elapsed().as_secs_f32(),
                    "command ended"
                ),
                Err(e) => tracing::warn!("command failed: {e}"),
            }
            let _ = tx.send(News::Finished { result, taken_over });
            repaint();
        })
        .expect("a thread for the command");
    Flight { news, stop }
}

fn run(
    order: Order,
    light: Option<&Light>,
    tx: &Sender<News>,
    stop: Arc<AtomicBool>,
    repaint: &Arc<dyn Fn() + Send + Sync>,
) -> (Result<FlightReport, Error>, bool) {
    macro_rules! ready {
        ($e:expr) => {
            match $e {
                Ok(v) => v,
                Err(e) => return (Err(e), false),
            }
        };
    }
    // One worker thread, so opening the connection runs beside the first look at the screen.
    let rt = ready!(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| Error::Other(e.to_string()))
    );
    let claude = order
        .claude
        .unwrap_or_else(|| order.setup.connect().unwrap_or_else(AnyProvider::Nobody));
    rt.spawn(claude.warm());
    // A command needs the mouse to itself.
    let _controls = ready!(toca_input::Controls::take());
    // The monitor of the window in front, following it if the command moves to another one.
    let mut screen = ready!(toca_capture::Following::open());
    if let Some(l) = light {
        let info = toca_core::ScreenSource::monitor(&screen);
        l.set_monitor(info.bounds, info.scale);
        l.show(true);
    }
    let mut input = toca_input::SendInputInjector::new();
    let mut tree: Box<dyn toca_core::UiTree> = match toca_a11y::UiaTree::new() {
        Ok(t) => Box::new(t),
        Err(e) => {
            tracing::warn!("no accessibility tree, using pixels only: {e}");
            Box::new(toca_core::NoTree)
        }
    };
    let handover = toca_input::Handover::start(Some(Box::new(Hand(order.bar))))
        .inspect_err(|e| tracing::warn!("no handover hooks, falling back to Esc: {e}"))
        .ok();
    // The key or click that started the command is not a takeover.
    if let Some(h) = &handover {
        std::thread::sleep(Duration::from_millis(250));
        h.reset();
    }
    let mut opts = FlightOptions::from_settings(&order.task, &order.settings, order.setup.price());
    opts.earlier = order.earlier;
    opts.tools = Some(order.tools);
    let mut op = AppOperator {
        tx: tx.clone(),
        stop: stop.clone(),
        light,
        handover: handover.as_ref(),
        repaint: repaint.clone(),
        log: if order.settings.history {
            Logbook::begin(&order.task, claude.model(), true)
        } else {
            Logbook::off()
        },
    };
    let result = rt.block_on(fly(
        &mut screen,
        &mut tree,
        &mut input,
        &claude,
        &mut op,
        &opts,
    ));
    let taken_over = stop.load(Ordering::SeqCst)
        || handover.as_ref().is_some_and(|h| h.taken().is_some())
        || matches!(&result, Ok(r) if r.outcome == Outcome::Stopped);
    op.log
        .finish(&result.clone().map_err(|_| Ending::of(&result, false).text));
    (result, taken_over)
}
