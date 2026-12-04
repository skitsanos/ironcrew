local mock_url = env("FIRST_SSE_MOCK_URL")
print("Preparing offline task")
http.get(mock_url .. "/setup")

local crew = Crew.new({
    goal = "Produce one offline reply",
    provider = "openai",
    model = "offline-test",
    base_url = mock_url .. "/v1",
    api_key = "offline-test-key",
})

crew:add_agent(Agent.new({
    name = "writer",
    goal = "Produce a reply",
    capabilities = { "testing" },
}))
crew:add_task({
    name = "reply",
    agent = "writer",
    description = "Reply with the test message",
    expected_output = "A short reply",
})
crew:run()
