# Common skeleton, version 2

When a company installs Dendra, this structure is created in its knowledge repo.

## Files and fields
- The `kind` at the top of each file is one of fact, rule, procedure, or record.
- `<...>` is a field to fill. `<optional: ...>` is an optional field. In a file with `required: true`, every field that is not optional is required.
- Rule files come with safe defaults. The company can loosen them.
- All paths are from the top of the knowledge repo. A `*` in a path means "any name".
- Only one file is always read: `company/index.md`. The knowledge repo's `CLAUDE.md` loads it. Other files are found and read when needed.

## What a blank stops
- A required field that is empty or `TBD` is a blank.
- A blank stops only the work that depends on that field. Other work goes on. Example: if the deploy field is blank, only deploy prep stops; code changes and tests go on.
- When the agent needs the field, it asks an approver with choices. If the field's area (example: the deploy row in `company/systems.md` belongs to deploy) has an area approver, it asks that person; if not, it asks the default approver (`company/rules/approvals.md`). It writes the answer in the field and goes on. If the field is in a rule file, that approver's answer counts as approval.
- So the default approver field must never be blank. There would be no one to ask.

## Values you write in fields
- Content: write what was decided.
- `none`: does not apply to this company. Counts as filled. "Not applicable" also counts as `none`. Not allowed for approvers and report-to people.
- `TBD`: not decided yet. Counts as blank. "Later" also counts as `TBD`.
- When part of a field is TBD: if everything the field asks is TBD, it is blank. If only part is TBD (example: the tool is chosen and only the address is TBD), it counts as filled, and the TBD part is asked as above when it is needed.
- `(estimated)` at the end: a value no person has given or confirmed. Counts as filled; remove the mark when a person confirms it. Add it to:
  - Values filled without asking, derived from other answers. Example: the approver and admin at a company where one person decides.
  - Values the agent filled by reading a repo or folder. Example: a service's feature list, tech stack, how to run.
  - Values that write "none" because there was no answer.
  - Do not add it to: values a person picked or wrote. A person picking a shown default as is also counts as an answer.
- A value marked `(estimated)` still counts as that value. `none (estimated)` is `none`.

## Table rows
- In a table row, if the first field to fill is `none`, the rest of the row is not checked. Leave it empty.
- Examples: a row in `company/systems.md` whose "Tool and location" is `none`, a row in `company/rules/approvals.md` whose area is `none`.

## What does not count as a field
- `_template` folders and `board/card-template.md`: templates to copy. The template itself is not checked; `required` applies to the copies.
- `<...>` inside code blocks: format examples.

## Services
- A service is a body of work the company keeps owning. It can be a product, a client account, or a long project.
- The stages are planning, development, verification, operation, ended. Each feature has its own stage.
- A service's stage is operation if at least one feature is in operation. If not, it is the stage of the furthest-along feature that is not ended. A service does not end by itself when all its features end. Ending a service needs its own approval (`services/README.md`).
- The rules for moving between stages (moving to operation, ending) are in `services/README.md`.
- If the stage names differ from the company's own words, write the mapping in `company/glossary.md`.

## When to add a new field
Would the agent guess wrong without this information, and does it apply to most companies? If not both, it goes into an industry pack. Industry packs have not been made yet.
