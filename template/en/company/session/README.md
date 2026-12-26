---
kind: rule
required: true
---
# Session settings

When Dendra starts an agent session (Claude Code, Codex), it passes only the settings in this folder and the company rules. Employees' personal global settings (`~/.claude`, `~/.codex`) are not loaded. Personal items picked with `dndr personal` go after the company rules; on conflict the company rules win.

- `claude-settings.json`: Claude Code `settings.json` format (`hooks`, `permissions`, `env`).
- `mcp.json`: MCP servers to start in sessions (`{"mcpServers": {...}}`, `--mcp-config` format).
- Company skills go in `skills/` (`skills/README.md`).
- Company rules are committed files with `kind: rule` at the top, in the rule folders (under `company/`, under `board/`, `services/README.md`, `services/<service>/done.md`). Employees cannot remove rules with `required: true`. A rule header outside these folders (a results folder, for example) is not loaded, and Dendra says so. Put new rules in `company/rules/`.
- Changing files in this folder changes what sessions are allowed to do. It needs approval from the default approver (`company/rules/approvals.md`). The same approver decides employees' personal hooks and MCP servers with `dndr personal approve`.
- Do not write secret values (keys, tokens). MCP servers that need a key get it from that PC's environment variables.
