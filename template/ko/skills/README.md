# 회사 공용 스킬

스킬 하나에 폴더 하나, 안에 `SKILL.md`.

```
---
name: <이름>
description: <언제 쓰는지 한 줄>
---
<절차>
```

- 만드는 때: 한 흐름이 끝났을 때 비서가 제안하고 사람이 수락하면 만든다.
- 고치는 때: 같은 일을 다르게 처리했을 때 기존 스킬에 반영할지 묻는다.
- 보관: 오래 쓰이지 않으면 보관소로 옮긴다. 삭제하지 않는다.
- 세션에서 쓰기: 지식 저장소 맨 위의 `.claude-plugin/plugin.json`이 이 폴더를 Claude Code 플러그인 `company`로 만든다. Dendra가 세션마다 `--plugin-dir`로 주어 `/company:<이름>`으로 쓴다. 이 파일(README)은 skill이 아니다.
- 지식 저장소 맨 위에는 플러그인이 읽는 폴더와 파일(`commands/`, `agents/`, `hooks/`, `bin/`, `.mcp.json`)을 만들지 않는다. 세션에 그대로 실린다.
