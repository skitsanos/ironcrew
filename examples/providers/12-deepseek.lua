-- DeepSeek Flash via OpenAI compatibility (reasoning_content example)
-- Model: deepseek-flash
-- Tests the reasoning_content field parsing path.
-- Reasoning should stream dim to stderr and be persisted to the run record.
-- Requires: DEEPSEEK_API_KEY

local crew = Crew.new({
    goal = "Verify DeepSeek reasoning_content parsing",
    provider = "openai",
    model = "deepseek-flash",
    base_url = "https://api.deepseek.com/v1",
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
