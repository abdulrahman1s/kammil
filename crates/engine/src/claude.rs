use std::time::Duration;

use anthropic::{
    Client,
    types::messages::{EffortLevel, MessageCreateParams, MessageParam, OutputConfig, StopReason, ThinkingConfigParam},
};
use anyhow::{Context, Result};
use kammil_core::{Prompt, hint};

use crate::{
    MAX_TOKENS,
    chat::{INSTRUCTIONS, question},
};

/// Anthropic's own API.
pub struct Claude {
    client: Client,
    model: String,
}

/// Models that answer without thinking first when asked to. Others always
/// think, which takes longer and counts towards the length of the answer.
const CAN_SKIP_THINKING: &[&str] =
    &["claude-haiku-5-5", "claude-sonnet-5", "claude-opus-5", "claude-opus-4-8", "claude-opus-4-7"];
const ROOM_TO_THINK: u32 = 1000;

impl Claude {
    /// Without a key, the SDK looks for one of `ant auth login` or the
    /// environment. `base` is only for tests.
    pub fn new(key: Option<String>, model: String, base: Option<&str>) -> Result<Self> {
        let client = match key {
            Some(key) => Client::new(key),
            None => Client::from_env(),
        };
        let mut builder = client
            .context("no Anthropic API key")?
            .to_builder()
            .connect_timeout(Duration::from_secs(3))
            .total_timeout(Duration::from_secs(8))
            // The next key press asks again anyway.
            .max_retries(0);
        if let Some(base) = base {
            builder = builder.base_url(base);
        }
        Ok(Self { client: builder.build()?, model })
    }

    pub async fn complete(&self, prompt: &Prompt) -> Result<Option<String>> {
        let answer = self.answer(INSTRUCTIONS, question(prompt), MAX_TOKENS).await?;
        Ok(answer.and_then(|(text, cut_off)| hint(prompt, text.trim_end(), "", cut_off)))
    }

    /// The first line of the answer, and whether the length limit ended it.
    /// `None` if the model refused.
    pub(crate) async fn answer(
        &self,
        instructions: &str,
        question: String,
        limit: u32,
    ) -> Result<Option<(String, bool)>> {
        let quick = CAN_SKIP_THINKING.contains(&self.model.as_str());
        let limit = if quick { limit } else { limit + ROOM_TO_THINK };
        let question = MessageParam::user(question);
        let mut params =
            MessageCreateParams::new(self.model.as_str(), [question], i64::from(limit)).system(instructions);
        if quick {
            params = params.thinking(ThinkingConfigParam::disabled());
        }
        if !self.model.contains("haiku-4") {
            params = params.output_config(OutputConfig::new().effort(EffortLevel::Low));
        }
        let mut stream = self.client.messages().create_stream(params).accumulate().await?;
        let mut text = String::new();
        while let Some(event) = stream.try_next().await? {
            text.push_str(event.text_delta().unwrap_or_default());
            if text.trim_start().contains('\n') {
                return Ok(Some((text, false)));
            }
        }
        let cut_off = match stream.final_message().await?.stop_reason {
            Some(StopReason::Refusal) => return Ok(None),
            reason => reason == Some(StopReason::MaxTokens),
        };
        Ok(Some((text, cut_off)))
    }
}
