pub(crate) mod accounting;
pub mod anthropic;
pub(crate) mod capabilities;
pub(crate) mod execution_policy;
pub(crate) mod final_response;
pub mod image;
pub(crate) mod metrics;
pub mod openai;
pub mod openai_responses;
pub mod provider;
pub(crate) mod provider_http;
pub mod scope;
pub(crate) mod tool_arguments;
pub(crate) mod tool_grants;

/// Default OpenAI model used when a crew does not select one explicitly.
pub(crate) const DEFAULT_OPENAI_MODEL: &str = "gpt-6-luna";
