//! How Claude is reached, as the person set it up: through their own account, or with an API key.
//! One is never used in place of the other without being asked.

use std::path::PathBuf;
use std::time::Duration;

use toca_config::{Secret, Settings};
use toca_core::{Error, PlanReply, PlanRequest, Price, Provider, Result, ServiceError, Trouble};

use crate::anthropic::{Claude, ClaudeConfig};
use crate::catalog::{self, ModelInfo};
use crate::program::{self, ClaudeProgram, ProgramConfig};

/// How long one answer may take.
const PATIENCE: Duration = Duration::from_secs(90);

#[derive(Clone)]
enum Route {
    /// The `claude` program, if it is installed.
    Account(Option<PathBuf>),
    /// The stored key, if there is one.
    Key(Option<String>),
}

/// Everything needed to reach Claude.
#[derive(Clone)]
pub struct Setup {
    route: Route,
    pub model: &'static ModelInfo,
}

impl Setup {
    /// What the settings and the credential store say.
    pub fn new(settings: &Settings) -> Self {
        let route = if settings.uses_account() {
            Route::Account(program::find())
        } else {
            Route::Key(Secret::Claude.get().unwrap_or_else(|e| {
                tracing::warn!("reading the stored key: {e}");
                None
            }))
        };
        Self {
            route,
            model: catalog::model(&settings.model),
        }
    }

    /// Everything is there to ask Claude, as far as one can tell without asking.
    pub fn is_ready(&self) -> bool {
        matches!(self.route, Route::Account(Some(_)) | Route::Key(Some(_)))
    }

    /// The person's `claude` program, when commands go through it.
    pub fn program(&self) -> Option<&PathBuf> {
        match &self.route {
            Route::Account(exe) => exe.as_ref(),
            Route::Key(_) => None,
        }
    }

    /// The stored key, when commands are paid with one.
    pub fn key(&self) -> Option<&str> {
        match &self.route {
            Route::Key(key) => key.as_deref(),
            Route::Account(_) => None,
        }
    }

    /// What the model charges. Nothing extra with an account: the plan covers it.
    pub fn price(&self) -> Option<Price> {
        matches!(self.route, Route::Key(_)).then_some(self.model.price)
    }

    /// The person's `claude` program with the quickest model, for side jobs like reading mail.
    pub fn quick_config(&self) -> Option<ProgramConfig> {
        let model = &catalog::MODELS[0];
        Some(ProgramConfig {
            exe: self.program()?.clone(),
            model: model.id.into(),
            effort: model.effort.into(),
            timeout: PATIENCE,
        })
    }

    /// The same, with another model and less patience: for a quick side job.
    pub fn quick(&self, patience: Duration) -> Result<AnyProvider> {
        self.reach(&catalog::MODELS[0], patience)
    }

    pub fn connect(&self) -> Result<AnyProvider> {
        self.reach(self.model, PATIENCE)
    }

    fn reach(&self, model: &'static ModelInfo, timeout: Duration) -> Result<AnyProvider> {
        let missing =
            |what: &str| ServiceError::new("Claude", Trouble::Key, "not set up").say(what);
        Ok(match &self.route {
            Route::Account(Some(exe)) => {
                AnyProvider::Account(Box::new(ClaudeProgram::new(ProgramConfig {
                    exe: exe.clone(),
                    model: model.id.into(),
                    effort: model.effort.into(),
                    timeout,
                })))
            }
            Route::Account(None) => {
                return Err(missing(
                    "Claude is not on this computer yet. Set up your account in Settings, under Accounts.",
                )
                .into());
            }
            Route::Key(Some(key)) => AnyProvider::Key(Box::new(Claude::new(ClaudeConfig {
                timeout,
                ..ClaudeConfig::new(model.id, model.effort, key.clone())
            })?)),
            Route::Key(None) => {
                return Err(missing(
                    "There is no Claude API key yet. Add one in Settings, under Accounts.",
                )
                .into());
            }
        })
    }
}

/// Claude by either way. An enum rather than a trait object, because `Provider::plan` returns
/// `impl Future`.
pub enum AnyProvider {
    Account(Box<ClaudeProgram>),
    Key(Box<Claude>),
    /// Claude is not set up. Simple commands work without it; every question ends like this.
    Nobody(Error),
}

impl AnyProvider {
    pub fn model(&self) -> &str {
        match self {
            Self::Account(p) => p.model(),
            Self::Key(p) => p.model(),
            Self::Nobody(_) => "",
        }
    }

    /// Gets what the first question with these instructions needs under way.
    pub fn prepare(&self, system: &str) {
        if let Self::Account(p) = self {
            p.prepare(system);
        }
    }
}

impl Provider for AnyProvider {
    fn warm(&self) -> impl Future<Output = ()> + Send + 'static {
        let key = match self {
            Self::Account(_) | Self::Nobody(_) => None,
            Self::Key(p) => Some(p.warm()),
        };
        async move {
            if let Some(w) = key {
                w.await;
            }
        }
    }

    async fn plan(&self, req: &PlanRequest) -> Result<PlanReply> {
        match self {
            Self::Account(p) => p.plan(req).await,
            Self::Key(p) => p.plan(req).await,
            Self::Nobody(e) => Err(e.clone()),
        }
    }

    async fn plan_streaming(
        &self,
        req: &PlanRequest,
        on_line: &(dyn Fn(&str) + Sync),
    ) -> Result<PlanReply> {
        match self {
            Self::Account(p) => p.plan_streaming(req, on_line).await,
            Self::Key(p) => p.plan_streaming(req, on_line).await,
            Self::Nobody(e) => Err(e.clone()),
        }
    }
}
