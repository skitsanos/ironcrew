-- Groq via OpenAI-compat endpoint
-- Model: qwen/qwen3.8-27b (fast inference)
-- Requires: GROQ_API_KEY

local crew = Crew.new({
    goal = "Verify Groq via OpenAI compat",
    provider = "openai",
    model = "qwen/qwen3.8-27b",
    base_url = "https://api.groq.com/openai/v1",
})

crew:add_agent(Agent.new({
    name = "assistant",
    goal = "Answer concisely",
    system_prompt = "You are a helpful assistant. Be concise.",
}))

crew:add_task({
    name = "test",
    description = "In one sentence, what is the primary benefit of Rust's ownership model?",
    agent = "assistant",
})

if IRONCREW_MODE == "validate" then return end
crew:run()
