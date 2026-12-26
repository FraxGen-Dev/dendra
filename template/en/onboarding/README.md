# Onboarding material

Material Dendra uses for first-run onboarding. This folder is not copied into the knowledge repo. It does not count toward the skeleton's required fields either (it is not a `required` file).

| File | Use |
|---|---|
| `questions.json` | The question list. Dendra asks it without a model |
| `CLAUDE.md` | Template for the `CLAUDE.md` at the top of the knowledge repo. Fills in `{company_name}` |
| `skills/setup-review/SKILL.md` | Source of the setup review skill. Put into `.claude/skills/setup-review/` in the knowledge repo |

## Shape of questions.json
- `skeleton`: the skeleton version this question list fits. Written to the new knowledge repo's `.dendra/onboarding.json` along with a hash of the whole skeleton.
- `undecided`: names of the choices taken as TBD (`TBD`, `later`). All are written to files as `TBD` (`template/README.md`).
- Fields of one question (`questions[]`):
  - `id`, `field` (the file and field to fill), `ask` (the question text).
  - `form`: `text` (short text), `choice` (one choice), `multi` (several choices), `person` (pick a person from `people.md`), `group` (a set repeated per person, service, or area), `derived` (not asked; derived).
  - `options`: the choices. The recommended choice is first. `value` is the text written to the file (`label` if missing), `custom` means the person types it in when picked (in multi-choice, text not among the choices is taken as is), `exclusive` cannot be picked with other choices, `tags` are marks that conditions use, `when` is the condition to show it, `group` is the heading to group it under on screen (the development, making, business groups of lines of work).
  - `undecided`: `allowed` (whether TBD/later is offered as a choice) and `reason` when it is not.
  - `when`: the condition to ask. `derive`: cases to derive from. The first match is used and nothing is asked. With `estimate`, `(estimated)` is added. Derivation for a one-person company is written with the condition `{"is": ["people_mode", "solo"]}`.
  - `skip`: the draft used when a short-text question is skipped. Drafts get `(estimated)`.
  - `title`: short name shown in the question box and follow-up questions.
  - `later`: the value written in the field when the question is outside the first set and not asked yet. Its shape is one `derive` line or a list of them; for a list, the first whose condition matches is used. If none match, it is `TBD`. This value is an "unanswered question" in the question box.
  - `sensitive`: `approver`, `permission`, `money`, `outbound`, `delete`. Not filled by estimate (no `estimate` in `later`); an agent in a turn cannot answer it and posts it as waiting for confirmation.
  - `no_estimate`: not filled by estimate (tool admin).
  - `targets`: where to write. `item` (a `- Name: value` line), `cell` (the nth cell of a table row), `section` (the blank line under a `## Title`), `rows`+`row` (all body rows of a table), `title` (the first `# ` line). `value` is the template of the text to write (`{self}` if missing), `when` is the condition to write.
- `first`: the first set. Asked on one screen before the repo is made. Group fields are written like `people.0.name`.
- `steps`: follow-up question sets. `id`, `title`, `why` (one line), `ask` (question ids; a group id means the whole group), `on` (trigger). Triggers are `{"count": [fact, n]}` (n or more), `{"any": [...]}`, `{"all": [...]}`, and facts are `cards`, `cards_done`, `cards_review`, `agent_turns`, `visit_days`, `services`.
- `howto`: how-tos. `id`, `title`, `body`, `on`, `done_on` (skipped if already done), `action` (`new_card`, `work_on_card`, `move_card`, `open_questions`), `terms`.
- `terms`: word explanations. `id`, `word`, `say`.
- `first_cards`: sample first cards. `kind` is an option id of `business_kinds` (lines of work). Only samples for the picked lines of work are shown. `title` (the job in the words of a busy person), `ask` (blanks asked in one line in the new card form; optional, and the answer goes into the request only), `done` (done-when; optional).
- Conditions: `{"is": [answer id, option id...]}` (`undecided` means TBD), `{"tag": [answer id, mark]}`, `{"some": [group id, field id]}`, `{"not": condition}`, `{"all": [...]}`, `{"any": [...]}`.
- Templates: `{answer id}`, `{group.index.field}`, `{self}`, `{item}`, `{repo_path}`, `{each group[ field]: inner}`, `{list answer id: inner}`. In Korean question lists, particle helpers follow the final consonant of the letter before them; English question lists do not use them.
- A `|` in an answer put into a table cell (`cell`) or table row (`rows`) is written as `\|`. A `|` in the template itself separates cells.
- Table row rule (`template/README.md`): if the first cell of a row is `none`, the rest of the row is left empty. The question list does not ask those cells and writes empty text.
