use std::collections::HashMap;

use serde_json::{Value, json};

use super::super::capabilities::canonical_endpoint;
use super::ChatMessage;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Replay {
    None,
    Gemini,
    DeepSeek,
    Kimi,
}

impl Replay {
    pub(super) fn for_url(base_url: &str) -> Self {
        if canonical_endpoint(
            base_url,
            "generativelanguage.googleapis.com",
            &["/v1beta/openai"],
        ) {
            Self::Gemini
        } else if canonical_endpoint(base_url, "api.deepseek.com", &["", "/v1"]) {
            Self::DeepSeek
        } else if ["api.moonshot.ai", "api.moonshot.cn"]
            .iter()
            .any(|host| canonical_endpoint(base_url, host, &["", "/v1"]))
        {
            Self::Kimi
        } else {
            Self::None
        }
    }

    fn reasoning_kind(self) -> Option<&'static str> {
        match self {
            Self::DeepSeek => Some("deepseek_reasoning"),
            Self::Kimi => Some("kimi_reasoning"),
            _ => None,
        }
    }

    pub(super) fn reasoning_block(self, reasoning: Option<&str>) -> Option<Value> {
        Some(json!({"type": self.reasoning_kind()?, "text": reasoning?}))
    }

    pub(super) fn response_blocks(
        self,
        message: &Value,
        reasoning: Option<&str>,
    ) -> Option<Vec<Value>> {
        if self != Self::Gemini {
            return self.reasoning_block(reasoning).map(|block| vec![block]);
        }
        let mut blocks = Vec::new();
        if let Some(signature) = gemini_signature(message) {
            blocks.push(gemini_block(signature, None));
        }
        if let Some(calls) = message["tool_calls"].as_array() {
            for call in calls {
                if let Some(signature) = gemini_signature(call)
                    && let Some(id) = call["id"].as_str().filter(|id| !id.is_empty())
                {
                    blocks.push(gemini_block(signature, Some(id)));
                }
            }
        }
        (!blocks.is_empty()).then_some(blocks)
    }

    pub(super) fn apply(self, message: &ChatMessage, body: &mut Value, has_tools: bool) {
        if message.role != "assistant" {
            return;
        }
        let Some(blocks) = &message.raw_blocks else {
            return;
        };
        if self == Self::Gemini {
            apply_gemini(blocks, body);
        } else if has_tools
            && let Some(kind) = self.reasoning_kind()
            && let Some(text) = blocks
                .iter()
                .find(|block| block["type"] == kind)
                .and_then(|block| block["text"].as_str())
        {
            body["reasoning_content"] = json!(text);
        }
    }
}

fn apply_gemini(blocks: &[Value], body: &mut Value) {
    let mut by_call = HashMap::new();
    for block in blocks
        .iter()
        .filter(|block| block["type"] == "gemini_thought_signature")
    {
        let Some(signature) = block["signature"].as_str() else {
            continue;
        };
        if let Some(id) = block["tool_call_id"].as_str() {
            by_call.insert(id, signature);
        } else {
            insert_signature(body, signature);
        }
    }
    if let Some(calls) = body["tool_calls"].as_array_mut() {
        for call in calls {
            if let Some(signature) = call["id"].as_str().and_then(|id| by_call.remove(id)) {
                insert_signature(call, signature);
            }
        }
    }
}

pub(super) fn gemini_signature(value: &Value) -> Option<&str> {
    value
        .pointer("/extra_content/google/thought_signature")?
        .as_str()
        .filter(|value| !value.is_empty())
}

pub(super) fn gemini_block(signature: &str, call_id: Option<&str>) -> Value {
    json!({"type": "gemini_thought_signature", "signature": signature, "tool_call_id": call_id})
}

fn insert_signature(body: &mut Value, signature: &str) {
    body["extra_content"]["google"]["thought_signature"] = json!(signature);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::openai::{OpenAiProvider, parse_tool_calls_lenient};
    use crate::llm::provider::ToolSchema;

    #[test]
    fn gemini_replays_each_signature_on_its_own_message_or_call() {
        let url = "https://generativelanguage.googleapis.com/v1beta/openai";
        let reply = json!({
            "extra_content":{"google":{"thought_signature":"message-token"}},
            "tool_calls":[
                {"id":"first","function":{"name":"lookup","arguments":{}},"extra_content":{"google":{"thought_signature":"call-token"}}},
                {"id":"second","function":{"name":"lookup","arguments":{}}}
            ],
        });
        let history = ChatMessage::assistant_with_blocks(
            None,
            Some(parse_tool_calls_lenient(reply.get("tool_calls"))),
            Replay::for_url(url).response_blocks(&reply, None),
        );
        let request = crate::engine::agent::Agent::default()
            .chat_request("gemini-4-hydrogen".into(), vec![history]);
        for endpoint in [
            url,
            "https://generativelanguage.googleapis.com.example/v1beta/openai",
        ] {
            let provider = OpenAiProvider::new("offline".into(), Some(endpoint.into()));
            let body = provider.build_body(&request, None).unwrap();
            let message = &body["messages"][0];
            let applies = endpoint == url;
            assert_eq!(
                gemini_signature(message),
                applies.then_some("message-token")
            );
            assert_eq!(
                gemini_signature(&message["tool_calls"][0]),
                applies.then_some("call-token")
            );
            assert_eq!(gemini_signature(&message["tool_calls"][1]), None);
        }
    }

    #[test]
    fn thinking_replay_is_scoped_to_the_originating_provider_and_tool_requests() {
        let history = ChatMessage::assistant_with_blocks(
            Some("answer".into()),
            None,
            Replay::DeepSeek.response_blocks(&Value::Null, Some("provider reasoning")),
        );
        let request = crate::engine::agent::Agent::default()
            .chat_request("deepseek-flash".into(), vec![history]);
        let tools = [ToolSchema {
            name: "lookup".into(),
            description: "Look up a record".into(),
            parameters: json!({"type":"object"}),
        }];
        for (endpoint, sent_tools, expected) in [
            (
                "https://api.deepseek.com/v1",
                Some(tools.as_slice()),
                Some("provider reasoning"),
            ),
            ("https://api.deepseek.com/v1", None, None),
            ("https://api.moonshot.ai/v1", Some(tools.as_slice()), None),
        ] {
            let provider = OpenAiProvider::new("offline".into(), Some(endpoint.into()));
            let body = provider.build_body(&request, sent_tools).unwrap();
            assert_eq!(body["messages"][0]["reasoning_content"].as_str(), expected);
        }
    }
}
