-- Anthropic Claude with adaptive thinking
--
-- Claude selects its thinking budget. The agent sets the effort level.
-- Available reasoning summaries stream separately from the answer.
-- Requires ANTHROPIC_API_KEY in .env or environment.

local crew = Crew.new({
    goal = "Solve a complex reasoning problem using extended thinking",
    provider = "anthropic",
    model = "claude-sonnet-5-5",
    stream = true,  -- watch the reasoning unfold in real-time on stderr
})

crew:add_agent(Agent.new({
    name = "thinker",
    goal = "Solve complex problems with careful step-by-step reasoning",
    reasoning_effort = "medium",
    capabilities = { "reasoning", "math", "logic" },
    system_prompt = "You are a careful problem solver. Think through each step methodically.",
}))

crew:add_task({
    name = "puzzle",
    description = [[
Three friends — Alice, Bob, and Carol — each have a different pet (cat, dog, fish)
and a different favorite color (red, blue, green).

Clues:
1. Alice does not have the cat.
2. The person with the dog likes blue.
3. Carol likes green.
4. Bob does not have the fish.

Who has which pet and what is their favorite color? Present the answer as a table.
]],
    agent = "thinker",
})

if IRONCREW_MODE == "validate" then return end
crew:run()
