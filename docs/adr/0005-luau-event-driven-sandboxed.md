# Malleability via sandboxed, event-driven Luau

Customization (Tools, Macros, Panel behaviour) is scripted in Luau, sandboxed so Scripts can only use the Command API, and run only on events, never in the render loop. Lua is small, fast, and written well by LLMs; Rhai has little LLM training data and JS is heavier to embed. Letting an agent edit and recompile the Rust source was rejected as too slow and fragile. Agent write access to Scripts and Profiles requires an explicit Customize Mode, and the config directory is git-versioned for rollback.
