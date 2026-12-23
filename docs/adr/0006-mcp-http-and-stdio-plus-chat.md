# Agent access: MCP over local HTTP and stdio, plus built-in chat

The running app hosts an MCP server over Streamable HTTP on 127.0.0.1 (token-protected) so the user sees the agent work live; a headless `cadget mcp --file …` mode serves stdio for agents that spawn servers themselves and for batch use. A built-in chat panel with Anthropic, OpenAI and OpenAI-compatible providers uses the same tool definitions. API keys live in the OS keychain, never in config files, so Profiles can be shared safely.
