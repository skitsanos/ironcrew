-- Anthropic native — adaptive thinking with streaming
-- Model: claude-sonnet-5-5
-- Thinking is streamed dim to stderr and persisted to the run record.
-- Requires: ANTHROPIC_API_KEY

local crew = Crew.new({
    goal = "Verify Anthropic extended thinking + streaming",
    provider = "anthropic",
    model = "claude-sonnet-5-5",
    stream = true,
})

crew:add_agent(Agent.new({
    name = "solver",
    goal = "Solve problems step by step",
    reasoning_effort = "medium",
}))

crew:add_task({
    name = "puzzle",
    description = "A bat and ball cost $1.10 total. The bat costs $1.00 more than the ball. How much does the ball cost? Think carefully.",
    agent = "solver",
})

if IRONCREW_MODE == "validate" then return end
crew:run()
