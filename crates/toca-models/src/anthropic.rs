//! Claude through the official Anthropic SDK.
//!
//! One request per step: the system prompt (cached), then one user turn with the screenshot
//! first and the task text after it. The image is sent at the size Toca encoded it, and the
//! server is told to fail rather than resize it, so the model's pixel coordinates always match
//! the image the loop maps back to the screen.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anthropic::error::{ApiErrorKind, ErrorCode};
use anthropic::types::messages::{
    Base64ImageSourceMediaType, CacheControl, ContentBlockParam, EffortLevel, ImageBlockParam,
    ImageBlockParamSource, ImageTransformationsParam, ImageTransformationsParamOversizedImage,
    Message, MessageCreateParams, MessageParam, OutputConfig, StopReason, TextBlockParam,
    ThinkingConfigAdaptive,
};
use anthropic::{CallError, StreamError};
use base64::Engine as _;
use toca_core::{Error, PlanReply, PlanRequest, Provider, Result, ServiceError, Trouble, Usage};

use crate::lines::{Lines, answer};

/// The service's name in messages to the person.
const NAME: &str = "Claude";

/// How long a reply may take when nobody set it.
pub const PATIENCE: Duration = Duration::from_secs(90);

/// Thinking and its depth count against `max_tokens`, so never ask for less than this.
const MIN_MAX_TOKENS: u32 = 4096;

#[derive(Clone)]
pub struct ClaudeConfig {
    pub model: String,
    /// `low`, `medium`, `high`, `xhigh` or `max`. `low` keeps each step quick.
    pub effort: String,
    pub timeout: Duration,
    /// The key from the credential store. Keys in the environment belong to other programs and
    /// are not used.
    pub api_key: String,
}

impl ClaudeConfig {
    pub fn new(
        model: impl Into<String>,
        effort: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        Self {
            model: model.into(),
            effort: effort.into(),
            // Covers the whole streamed reply, not just the wait for its first byte.
            timeout: PATIENCE,
            api_key: api_key.into(),
        }
    }
}

pub struct Claude {
    cfg: ClaudeConfig,
    effort: EffortLevel,
    client: anthropic::Client,
    /// Let another Claude model answer a step this one's safety check declines by mistake.
    fallbacks: AtomicBool,
}

/// The models whose requests may name a fallback. Haiku has none.
fn has_fallback(model: &str) -> bool {
    ["claude-opus-5", "claude-sonnet-5-", "claude-fable-5"]
        .iter()
        .any(|m| model.starts_with(m))
}

const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// What a failed call means for the person.
fn call_error(model: &str, e: &CallError) -> Error {
    if matches!(e, CallError::Timeout(_)) {
        return ServiceError::slow(NAME, e.to_string()).into();
    }
    let trouble = match e {
        CallError::Api(a) if a.error_code() == Some(&ErrorCode::EnforcedSpendLimitReached) => {
            Trouble::Credit
        }
        CallError::Api(a) => kind_of_trouble(a.kind()),
        CallError::Connection(_) => Trouble::Unreachable,
        // The credential could not be read or refreshed.
        CallError::Request(_) => Trouble::Key,
        _ => Trouble::Rejected,
    };
    trouble_with(model, trouble, e.to_string())
}

/// What a broken stream means.
fn stream_error(model: &str, e: &StreamError) -> Error {
    if matches!(e, StreamError::Timeout(_)) {
        return ServiceError::slow(NAME, e.to_string()).into();
    }
    let trouble = match e {
        StreamError::Event(e) => kind_of_trouble(e.kind()),
        StreamError::Connection(_) => Trouble::Unreachable,
        _ => Trouble::Rejected,
    };
    trouble_with(model, trouble, e.to_string())
}

fn kind_of_trouble(kind: ApiErrorKind) -> Trouble {
    use ApiErrorKind as K;
    match kind {
        K::Authentication | K::PermissionDenied => Trouble::Key,
        K::PaymentRequired => Trouble::Credit,
        K::NotFound => Trouble::Model,
        K::RateLimit => Trouble::RateLimit,
        K::RequestTimeout
        | K::Conflict
        | K::InternalServerError
        | K::ServiceUnavailable
        | K::GatewayTimeout
        | K::Overloaded => Trouble::Busy,
        _ => Trouble::Rejected,
    }
}

fn trouble_with(model: &str, trouble: Trouble, detail: String) -> Error {
    tracing::debug!(?trouble, %detail, "Claude did not answer");
    // An account without credit is told so in a 400.
    let trouble = if trouble == Trouble::Rejected && detail.contains("credit balance") {
        Trouble::Credit
    } else {
        trouble
    };
    let e = ServiceError::new(NAME, trouble, detail);
    match trouble {
        Trouble::Key => e.say(
            "Claude did not accept the API key. Copy it again from platform.claude.com and add it in Settings, under Accounts.",
        ),
        Trouble::Credit => e.say(
            "The Claude account is out of credit. Top it up at platform.claude.com, then try again.",
        ),
        Trouble::Model => e.say(format!(
            "{model} is not available to this key. Pick another model in Settings, under Voice to action."
        )),
        _ => e,
    }
    .into()
}

fn effort_level(word: &str) -> Result<EffortLevel> {
    Ok(match word.to_ascii_lowercase().as_str() {
        "low" => EffortLevel::Low,
        "medium" => EffortLevel::Medium,
        "high" => EffortLevel::High,
        "xhigh" => EffortLevel::XHigh,
        "max" => EffortLevel::Max,
        other => {
            return Err(Error::Other(format!(
                "the effort must be low, medium, high, xhigh or max, not `{other}`"
            )));
        }
    })
}

impl Claude {
    pub fn new(cfg: ClaudeConfig) -> Result<Self> {
        let effort = effort_level(&cfg.effort)?;
        let client = anthropic::ClientBuilder::new()
            .timeout(cfg.timeout)
            .max_retries(1)
            .api_key(cfg.api_key.clone())
            .build()
            .map_err(|e| Error::Model(format!("Claude client: {e}")))?;
        Ok(Self {
            fallbacks: AtomicBool::new(has_fallback(&cfg.model)),
            cfg,
            effort,
            client,
        })
    }

    pub fn model(&self) -> &str {
        &self.cfg.model
    }

    /// Checks the key and the model with a free request (`GET /v1/models/{id}`), and says what is
    /// wrong in words a person can act on.
    pub async fn test_key(&self) -> Result<()> {
        self.client
            .models()
            .retrieve(self.cfg.model.as_str())
            .await
            .map(|_| ())
            .map_err(|e| call_error(&self.cfg.model, &e))
    }

    fn params(&self, req: &PlanRequest) -> MessageCreateParams {
        let mut content: Vec<ContentBlockParam> = Vec::with_capacity(2);
        if let Some(jpeg) = &req.image_jpeg {
            let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
            let image = ImageBlockParam::new(ImageBlockParamSource::base64(
                b64,
                Base64ImageSourceMediaType::Jpeg,
            ))
            .transformations(
                ImageTransformationsParam::new()
                    .oversized_image(ImageTransformationsParamOversizedImage::Error),
            );
            content.push(image.into());
        }
        content.push(TextBlockParam::new(req.user.clone()).into());

        // The system prompt is byte-stable across steps and flights, so it is cached.
        let system =
            TextBlockParam::new(req.system.clone()).cache_control(CacheControl::ephemeral());
        MessageCreateParams::new(
            self.cfg.model.clone(),
            [MessageParam::user(content)],
            i64::from(req.max_tokens.max(MIN_MAX_TOKENS)),
        )
        .system([system])
        .thinking(ThinkingConfigAdaptive::new())
        .output_config(OutputConfig::new().effort(self.effort.clone()))
    }

    /// A request that did not get through. `None` when it is worth sending again, now without
    /// the fallback model: an account or a proxy may not know that beta.
    fn failed(&self, e: &CallError, had_fallback: bool) -> Option<Error> {
        if had_fallback
            && matches!(e, CallError::Api(a) if a.kind() == ApiErrorKind::BadRequest)
            && !e.to_string().contains("credit balance")
        {
            tracing::debug!("asking again without a fallback model: {e}");
            self.fallbacks.store(false, Ordering::Relaxed);
            return None;
        }
        Some(call_error(&self.cfg.model, e))
    }
}

/// `params` with the service's own choice of fallback model.
fn with_fallback(params: MessageCreateParams) -> MessageCreateParams {
    params.extra_field("fallbacks", "default")
}

impl Claude {
    fn reply(&self, message: &Message) -> Result<PlanReply> {
        let text = message.text();
        match &message.stop_reason {
            Some(StopReason::Refusal) => {
                return Err(ServiceError::new(
                    NAME,
                    Trouble::Refused,
                    format!("{:?}", message.stop_details),
                )
                .into());
            }
            Some(StopReason::MaxTokens) if text.trim().is_empty() => {
                return Err(Error::Model(
                    "Claude thought for too long to write a plan. Try again, or pick another model in Settings, under Voice to action."
                        .into(),
                ));
            }
            _ => {}
        }

        let u = &message.usage;
        let cached = u.cache_read_input_tokens.unwrap_or(0).max(0) as u64;
        let written = u.cache_creation_input_tokens.unwrap_or(0).max(0) as u64;
        let usage = Usage {
            input_tokens: u.input_tokens.max(0) as u64 + cached + written,
            output_tokens: u.output_tokens.max(0) as u64,
            cached_input_tokens: cached,
        };
        tracing::debug!(
            model = %self.cfg.model,
            input = usage.input_tokens,
            cached,
            output = usage.output_tokens,
            "Claude replied"
        );
        Ok(PlanReply {
            text: answer(&text),
            cut: matches!(message.stop_reason, Some(StopReason::MaxTokens)),
            usage,
        })
    }
}

impl Provider for Claude {
    /// Reads the model's description, a free request.
    fn warm(&self) -> impl Future<Output = ()> + Send + 'static {
        let client = self.client.clone();
        let model = self.cfg.model.clone();
        async move {
            let t = std::time::Instant::now();
            let ok = client.models().retrieve(model.as_str()).await.is_ok();
            tracing::debug!(ms = t.elapsed().as_millis() as u64, ok, "connection warmed");
        }
    }

    async fn plan(&self, req: &PlanRequest) -> Result<PlanReply> {
        loop {
            let fallback = self.fallbacks.load(Ordering::Relaxed);
            let mut params = self.params(req);
            if fallback {
                params = with_fallback(params);
            }
            let mut call = self.client.messages().create(params);
            if fallback {
                call = call.header("anthropic-beta", FALLBACK_BETA);
            }
            match call.await {
                Ok(message) => return self.reply(&message),
                Err(e) => {
                    if let Some(e) = self.failed(&e, fallback) {
                        return Err(e);
                    }
                }
            }
        }
    }

    async fn plan_streaming(
        &self,
        req: &PlanRequest,
        on_line: &(dyn Fn(&str) + Sync),
    ) -> Result<PlanReply> {
        let broken = |e: StreamError| stream_error(&self.cfg.model, &e);
        let mut stream = loop {
            let fallback = self.fallbacks.load(Ordering::Relaxed);
            let mut params = self.params(req);
            if fallback {
                params = with_fallback(params);
            }
            let mut call = self.client.messages().create_stream(params);
            if fallback {
                call = call.header("anthropic-beta", FALLBACK_BETA);
            }
            match call.accumulate().await {
                Ok(s) => break s,
                Err(e) => {
                    if let Some(e) = self.failed(&e, fallback) {
                        return Err(e);
                    }
                }
            }
        };
        let mut lines = Lines::default();
        while let Some(event) = stream.try_next().await.map_err(broken)? {
            if let Some(delta) = event.text_delta() {
                lines.push(delta, on_line);
            }
        }
        lines.finish(on_line);
        let message = stream.final_message().await.map_err(broken)?;
        self.reply(&message)
    }
}
