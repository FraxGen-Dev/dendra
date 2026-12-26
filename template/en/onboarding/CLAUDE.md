# {company_name} company knowledge repo

This folder holds the company knowledge of {company_name}. Before starting work, read the map below, and follow it to find and read the files you need.

@company/index.md

- All paths are from the top of this repo.
- The meaning of `none`, `TBD`, and `(estimated)` in fields follows "Values you write in fields" in `README.md`. A `TBD` field stops only the work that depends on it.
- Do not change rule (`kind: rule`) files without approval from the approver (`company/rules/approvals.md`).
- Never write passwords, keys, or tokens in any file.
- When you ask a person, ask with choices. Put the recommended choice first.

## Not decided yet (question box)
This repo was made by Dendra onboarding. At first only five things were asked; the other fields are `TBD` or `(estimated)`. The remaining questions are in Dendra's question box.

- Do the work you were given first. Do not bring up the setup review or the question box first.
- If, while working, a related field is `TBD` or `(estimated)`, ask that question then, with choices. See the questions and choices with `dndr ask list`.
- When a person answers, write it right away with `dndr ask answer <question id> <answer>`. Who wrote it and when is kept, and git can undo it. Do not guess and write what a person has not answered.
- Answers about approvers, permissions, money, sending outside, or deleting are posted with `dndr ask propose <question id> <answer>`. They are written only after a person confirms them in the Dendra screen.
- Company matters not in the question list (clients, etc.) are asked of a person and written in the right company knowledge file.
- When asking approval for something that cannot be undone (sending outside, deleting, spending money, deploying), state clearly "This cannot be undone".
- If a person wants to see the whole setup at once, use the `setup-review` skill (`.claude/skills/setup-review/SKILL.md`). Tuft's first staffing plan ("Staffing plan procedure" in `roles/hr/role.md`) is also done when a person wants it. If the delegation level (`company/rules/approvals.md`) is "propose only", do not change anything under `roles/` before getting approval.
