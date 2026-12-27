# Jackson extensions: skills, MCP servers and plugins

## Skills
Location: `~/.local/share/jackson/skills/<id>/SKILL.md` (Claude-compatible).

```markdown
---
name: Recipe helper
description: Suggest recipes from ingredients. Use when the user asks what to cook.
triggers: recipe, cook, dinner          # optional: words that switch the skill on
tools: create_note                      # optional: tools always offered with this skill
---
1. Ask which ingredients they have if they didn't say.
2. Suggest 2 recipes with steps.
```
Jackson uses at most one skill per message: the one you name with `/id`, otherwise the best trigger match.

## MCP servers
Add them in **Extensions → MCP servers**, or paste standard JSON:
```json
{ "mcpServers": {
    "filesystem": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "/home/me/Documents"] },
    "remote":     { "url": "http://127.0.0.1:3000/mcp", "headers": { "Authorization": "Bearer …" } }
} }
```
- Transports: stdio (the command runs directly, never through a shell) and Streamable HTTP.
- Each message gets only the ~3 most relevant MCP tools.
- *Ask every time* (the default) shows an approval card in the chat. *Always allow* skips it.
- Dots can use a server only if it is set to *Always allow* **and** *Allow in background dots*.
- The first `npx -y …` start downloads the package; Jackson waits up to 3 minutes.

## Plugins
A plugin is a folder you install with **Extensions → Plugins → Install from folder**:
```
my-plugin/
  plugin.json
  skills/<id>/SKILL.md      (optional)
```
```json
{
  "name": "my-plugin", "version": "1.0.0", "description": "…", "author": "you",
  "skills": "skills",
  "mcpServers": { "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] } },
  "dots": [ { "title": "Morning word", "instruction": "Teach me one new English word.", "schedule": "daily@08:30" } ]
}
```
- Plugins contain no executable code of their own.
- Their MCP servers are installed **off**; you have to turn them on.
- Dot templates appear in **Dots → New dot**.
- Try `examples/plugins/daily-learning`.
