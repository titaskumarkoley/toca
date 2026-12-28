//! The models Toca offers, with what they charge a key. Ids and prices were checked against
//! Anthropic's own pages on 2026-12-21.

use toca_core::Price;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelInfo {
    /// The word in the settings.
    pub word: &'static str,
    /// What the person picks it for.
    pub label: &'static str,
    pub id: &'static str,
    /// The name people know, as in "Claude Haiku 5.5".
    pub name: &'static str,
    /// How long it thinks.
    pub effort: &'static str,
    pub price: Price,
}

const fn price(input: f64, cached_input: f64, output: f64) -> Price {
    Price {
        input,
        cached_input,
        output,
    }
}

pub const MODELS: [ModelInfo; 3] = [
    ModelInfo {
        word: "fast",
        label: "Fast",
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        effort: "low",
        price: price(0.10, 0.01, 0.50),
    },
    ModelInfo {
        word: "balanced",
        label: "Balanced",
        id: "claude-sonnet-5-6",
        name: "Claude Sonnet 5.6",
        effort: "low",
        price: price(2.0, 0.10, 10.0),
    },
    ModelInfo {
        word: "careful",
        label: "Careful",
        id: "claude-opus-5-6",
        name: "Claude Opus 5.6",
        effort: "medium",
        price: price(4.0, 0.20, 20.0),
    },
];

/// The model for a word in the settings; the first when there is none.
pub fn model(word: &str) -> &'static ModelInfo {
    MODELS.iter().find(|m| m.word == word).unwrap_or(&MODELS[0])
}

/// The name people know a model by, or its id.
pub fn name_of(id: &str) -> &str {
    MODELS.iter().find(|m| m.id == id).map_or(id, |m| m.name)
}
