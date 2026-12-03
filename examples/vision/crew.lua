--[[
    Vision Example

    Demonstrates image input support with crew:conversation().
    Uses GPT-6 Luna via OpenAI by default.

    Setup for OpenAI:
        export OPENAI_API_KEY=your-openai-key
        export OPENAI_MODEL=gpt-6-luna
        export OPENAI_BASE_URL=https://api.openai.com/v1

    Or for Gemini:
        export GEMINI_API_KEY=your-gemini-api-key
        export OPENAI_MODEL=gemini-4-hydrogen
        export OPENAI_BASE_URL=https://generativelanguage.googleapis.com/v1beta/openai

    For either provider:
        export IRONCREW_ENV_ALLOWLIST=OPENAI_MODEL,OPENAI_BASE_URL

    Image: defaults to the public IronCrew cover image. Pass input.image to
    use another public URL or a project-relative image file.
]]

local image = (input and input.image)
    or "https://raw.githubusercontent.com/skitsanos/ironcrew/develop/ironcrew-cover.jpg"

local runtime = IRONCREW_MODE ~= "validate"
local crew = Crew.new({
    goal = "Analyze an image",
    provider = "openai",
    model = runtime and env("OPENAI_MODEL") or "gpt-6-luna",
    base_url = runtime and env("OPENAI_BASE_URL") or nil,
})

if IRONCREW_MODE == "validate" then return end
local conv = crew:conversation({ agent = "analyst" })

print("Sending image to vision model...")
print()

local reply = conv:send(
    "Describe what you see in this image. Be specific about colors, objects, text, and composition.",
    { images = { image } }
)

print("=== Vision Analysis ===")
print()
print(reply)
