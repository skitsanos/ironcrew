-- Kimi K3.1 Pro via Moonshot AI (OpenAI-compat reasoning_content test)
-- Model: kimi-k3.1-pro
-- Tests the reasoning_content field parsing in the OpenAI provider.
-- Reasoning should stream dim to stderr and be persisted to the run record.
-- Requires: MOONSHOT_API_KEY

local crew = Crew.new({
    goal = "Verify Kimi reasoning_content parsing",
    provider = "openai",
    model = "kimi-k3.1-pro",
    base_url = "https://api.moonshot.ai/v1",
    stream = true,
})

crew:add_agent(Agent.new({
    name = "solver",
    goal = "Solve problems step by step",
}))

crew:add_task({
    name = "puzzle",
    description = "A bat and ball cost $1.10 total. The bat costs $1.00 more than the ball. How much does the ball cost? Think carefully.",
    agent = "solver",
})

if IRONCREW_MODE == "validate" then return end
crew:run()
