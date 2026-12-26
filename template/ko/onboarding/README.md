# 온보딩 자료

Dendra가 첫 실행 온보딩에 쓰는 자료다. 이 폴더는 지식 저장소에 복사하지 않는다. 뼈대의 필수 칸 수에도 들지 않는다(`required` 파일이 아니다).

| 파일 | 쓰임 |
|---|---|
| `questions.json` | 질문 목록. Dendra가 모델 없이 묻는다 |
| `CLAUDE.md` | 지식 저장소 맨 위 `CLAUDE.md`의 틀. `{company_name}`을 채운다 |
| `skills/setup-review/SKILL.md` | 세팅 검수 skill의 원본. 지식 저장소의 `.claude/skills/setup-review/`에 넣는다 |

## questions.json의 꼴
- `skeleton`: 이 질문 목록이 맞춘 뼈대 판. 만든 지식 저장소의 `.dendra/onboarding.json`에 뼈대 전체의 해시와 함께 적힌다.
- `undecided`: 미정으로 받는 보기의 이름(`미정`, `나중에`). 파일에는 모두 `미정`으로 적는다(`template/README.md`).
- 질문 하나(`questions[]`)의 칸:
  - `id`, `field`(채울 파일과 칸), `ask`(묻는 글).
  - `form`: `text`(짧은 글), `choice`(보기 하나), `multi`(보기 여러 개), `person`(`people.md`의 사람 고르기), `group`(사람·서비스·영역마다 되풀이하는 묶음), `derived`(묻지 않고 끌어낸다).
  - `options`: 보기. 추천하는 보기가 첫째다. `value`는 파일에 적는 글(없으면 `label`), `custom`은 고르면 직접 적는다(여러 개 고르기에서는 보기에 없는 글을 그 글 그대로 받는다), `exclusive`는 다른 보기와 함께 고르지 못한다, `tags`는 조건이 쓰는 표시, `when`은 보일 조건, `group`은 화면에서 묶어 보일 제목(직군의 개발, 만들기, 사업).
  - `undecided`: `allowed`(미정·나중에를 보기로 두는지)와 두지 않는 `reason`.
  - `when`: 물을 조건. `derive`: 끌어내는 경우들. 첫째로 맞는 것을 쓰고 묻지 않는다. `estimate`이면 `(추정)`을 붙인다. 1인 회사의 끌어내기는 `{"is": ["people_mode", "solo"]}` 조건으로 적는다.
  - `skip`: 짧은 글을 건너뛰면 쓸 초안. 초안에는 `(추정)`을 붙인다.
  - `title`: 질문함과 이어지는 질문에 보일 짧은 이름.
  - `later`: 첫 묶음 밖이라 아직 묻지 않았을 때 칸에 적을 값. 꼴은 `derive` 한 줄이나 그 목록이고, 목록이면 조건이 맞는 첫째를 쓴다. 맞는 것이 없으면 `미정`이다. 이 값은 질문함의 "답하지 않은 질문"이다.
  - `sensitive`: `approver`, `permission`, `money`, `outbound`, `delete`. 추정으로 채우지 않고(`later`에 `estimate`를 두지 않는다), 턴 안의 에이전트는 답하지 못하고 확인 기다림으로 올린다.
  - `no_estimate`: 추정으로 채우지 않는다(도구 관리자).
  - `targets`: 적을 곳. `item`(`- 이름: 값` 줄), `cell`(표 행의 몇째 칸), `section`(`## 제목` 아래의 빈칸 줄), `rows`+`row`(표 본문 행 전체), `title`(첫 `# ` 줄). `value`는 적을 글의 틀(없으면 `{self}`), `when`은 적을 조건.
- `first`: 첫 묶음. 저장소를 만들기 전에 한 화면에서 묻는 것. 묶음 칸은 `people.0.name`처럼 적는다.
- `steps`: 이어지는 질문 묶음. `id`, `title`, `why`(한 줄), `ask`(질문 id. 묶음 id면 그 묶음 전체), `on`(계기). 계기는 `{"count": [사실, n]}`(n 이상), `{"any": [...]}`, `{"all": [...]}`이고 사실은 `cards`, `cards_done`, `cards_review`, `agent_turns`, `visit_days`, `services`다.
- `howto`: 쓰는 법. `id`, `title`, `body`, `on`, `done_on`(이미 했으면 건너뜀), `action`(`new_card`, `work_on_card`, `move_card`, `open_questions`), `terms`.
- `terms`: 낱말 풀이. `id`, `word`, `say`.
- `first_cards`: 첫 카드 예시. `kind`는 `business_kinds`(직군)의 보기 id다. 고른 직군의 예시만 보인다. `title`(바쁜 사람의 말투로 적은 할 일), `ask`(새 카드 칸에서 한 줄로 묻는 빈칸들. 없어도 된다. 적은 답은 요청에만 담는다), `done`(완료 조건. 없어도 된다).
- 조건: `{"is": [답 id, 보기 id...]}`(`undecided`는 미정), `{"tag": [답 id, 표시]}`, `{"some": [묶음 id, 칸 id]}`, `{"not": 조건}`, `{"all": [...]}`, `{"any": [...]}`.
- 틀: `{답 id}`, `{묶음.번호.칸}`, `{self}`, `{item}`, `{repo_path}`, `{each 묶음[ 칸]: 안쪽}`, `{list 답 id: 안쪽}`. `(이)다`, `을(를)`, `이(가)`, `은(는)`, `와(과)`는 앞 글자의 받침에 맞춘다. 앞이 괄호로 끝나면(`예약 웹(개발)`) 괄호 앞 글자를 본다. 앞 글자가 한글이 아니면 그대로 둔다.
- 표 칸(`cell`)과 표 행(`rows`)에 넣는 답의 `|`는 `\|`로 적는다. 틀 자체의 `|`는 칸 나눔이다.
- 표의 행 규칙(`template/README.md`): 행의 첫 칸에 `없음`을 적으면 나머지 칸은 비운다. 질문 목록은 그 칸들을 묻지 않고 빈 글을 적는다.
