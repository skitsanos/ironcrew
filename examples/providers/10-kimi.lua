-- Kimi K3.1 Pro via Moonshot AI (OpenAI-compat)
-- Model: kimi-k3.1-pro
-- Requires: MOONSHOT_API_KEY

local crew = Crew.new({
    goal = "Verify Kimi K3.1 Pro via Moonshot OpenAI compat",
    provider = "openai",
    model = "kimi-k3.1-pro",
    base_url = "https://api.moonshot.ai/v1",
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
