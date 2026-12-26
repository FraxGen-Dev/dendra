# Company-wide skills

One folder per skill, with `SKILL.md` inside.

```
---
name: <name>
description: <one line on when to use it>
---
<procedure>
```

- When to make one: when a flow ends, the Secretary proposes it, and it is made if a person accepts.
- When to change one: when the same work was handled differently, ask whether to update the existing skill.
- Archiving: skills not used for a long time move to the archive. They are not deleted.
- Using in sessions: the `.claude-plugin/plugin.json` at the top of the knowledge repo makes this folder the Claude Code plugin `company`. Dendra passes it to each session with `--plugin-dir`, so skills are used as `/company:<name>`. This file (README) is not a skill.
- Do not create the folders and files plugins read (`commands/`, `agents/`, `hooks/`, `bin/`, `.mcp.json`) at the top of the knowledge repo. They would be loaded into sessions as is.
