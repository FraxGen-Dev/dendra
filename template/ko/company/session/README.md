---
kind: rule
required: true
---
# 세션 설정

Dendra가 에이전트 세션(Claude Code, Codex)을 띄울 때 이 폴더의 설정과 회사 규칙만 준다. 직원 개인의 전역 설정(`~/.claude`, `~/.codex`)은 싣지 않는다. `dndr personal`로 고른 개인 항목은 회사 규칙 뒤에 붙고, 부딪히면 회사 규칙이 앞선다.

- `claude-settings.json`: Claude Code `settings.json` 형식(`hooks`, `permissions`, `env`).
- `mcp.json`: 세션에 띄울 MCP 서버(`{"mcpServers": {...}}`, `--mcp-config` 형식).
- 회사 skill은 `skills/`에 둔다(`skills/README.md`).
- 회사 규칙은 규칙 자리(`company/` 아래, `board/` 아래, `services/README.md`, `services/<서비스>/done.md`)에서 머리에 `kind: rule`이 있는 커밋된 파일이다. `required: true`인 규칙은 직원이 뺄 수 없다. 자리 밖(결과물 폴더 등)의 규칙 머리는 싣지 않고 알린다. 새 규칙은 `company/rules/`에 둔다.
- 이 폴더의 파일을 바꾸는 것은 세션의 권한을 바꾸는 일이다. 기본 승인자(`company/rules/approvals.md`)의 승인을 받는다. 직원 개인의 훅과 MCP도 같은 승인자가 `dndr personal approve`로 정한다.
- 비밀 값(키, 토큰)은 적지 않는다. 키가 필요한 MCP 서버는 그 PC의 환경 변수로 받는다.
