//! Work that would freeze the window, done on another thread; the window picks the result up
//! when it is there.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use toca_core::{Error, PlanRequest, Provider, Result};
use toca_models::AnyProvider;

/// One question to Claude and the whole answer, for a thread that can wait. `how` is what it is
/// told before. `None` when nothing came in `time`, or only a part.
pub fn ask(claude: &AnyProvider, how: &str, words: String, time: Duration) -> Option<String> {
    let ask = async {
        let req = PlanRequest {
            system: how.into(),
            user: words,
            max_tokens: 16_384,
            ..PlanRequest::default()
        };
        tokio::time::timeout(time, claude.plan(&req)).await
    };
    let reply = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?
        .block_on(ask)
        .inspect_err(|_| tracing::warn!("Claude took too long"))
        .ok()?
        .inspect_err(|e| tracing::warn!("Claude: {e}"))
        .ok()?;
    if reply.cut {
        tracing::warn!("the answer got too long");
    }
    (!reply.cut).then_some(reply.text)
}

pub struct Pending<T>(Arc<Mutex<Option<T>>>);

impl<T: Send + 'static> Pending<T> {
    /// Runs `work` on its own thread and wakes the window when it is done.
    pub fn run(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let slot = Arc::new(Mutex::new(None));
        let (put, ctx) = (slot.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = work();
            *put.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            ctx.request_repaint();
        });
        Self(slot)
    }

    /// The result, once.
    pub fn take(&self) -> Option<T> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// The same for another worker: gives it up to `most` to be there.
    pub fn wait(&self, most: Duration) -> Option<T> {
        let until = Instant::now() + most;
        loop {
            let result = self.take();
            if result.is_some() || Instant::now() >= until {
                return result;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl<T: Send + 'static> Pending<Result<T>> {
    /// The same for something that waits for the network.
    pub fn ask<F: Future<Output = Result<T>>>(
        ctx: &egui::Context,
        work: impl FnOnce() -> F + Send + 'static,
    ) -> Self {
        Self::run(ctx, move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| Error::Other(e.to_string()))
                .and_then(|rt| rt.block_on(work()))
        })
    }
}
