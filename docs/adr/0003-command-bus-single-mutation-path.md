# Every change goes through one Command Bus

All model changes and queries are serializable Commands with a JSON schema, executed by a single Command Bus in `cadget-core`. The UI Tools, undo/redo, Luau Scripts, the MCP server and the built-in chat all use exactly this path; nothing mutates the scene directly. This is what makes agent control, scripting, replay tests and headless operation possible without parallel APIs, and the MCP/chat tool lists are generated from the same schemas.

## Consequences
- `cadget-core` must have no UI, GPU or network dependencies.
- Agent actions and Macros are wrapped in one Transaction each, so a single undo reverts them.
