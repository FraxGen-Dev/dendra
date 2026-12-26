---
kind: rule
required: true
---
# Approvals

Defaults are filled in. Changing them needs a person's approval.

## Allowed without approval
- read files, search, analyze
- write code and run tests in the work folder (worktree)
- write cards, write the ledger
- propose changes to facts files

## Needs a person's approval
- Merging into the default branch
- Any change or deploy that affects production
- Anything that leaves the company (`company/rules/external.md`)
- Anything that costs money
- Changing rule knowledge files
- Deleting files and data
- Moving a service or feature to ended (`services/README.md`)
- Moving a card to canceled (`board/flow.md`)

## Never do
- Write passwords, keys, or tokens in files or chat
- Change settings to skip the approval process

## How this relates to other rules
- Work that another rule file exempts from approval (such as the exceptions in `company/rules/external.md`) is done without approval only within the kinds and conditions written in that file. Outside those conditions, this file applies.
- A service's `done.md` can only narrow these rules.

## Approvers
- Default approver: <name or title from people.md>
- Area approvers: write them in the table below. If areas are not split, write `none` in the area of the first row and leave the other fields empty. Then the default approver handles all approvals.

| Area | Approver | When absent |
|---|---|---|
| <> | <> | <optional: who approves instead> |

## Delegation level for roles (Tuft)
Sets how much Tuft may do on its own when creating, removing, or changing roles. The default is "partial". Under partial and full, Tuft writes and changes the duty and introduction of a role as part of that change (undo it in Our team).

- Delegation level: partial
  - propose only: the approver accepts or rejects each role change.
  - partial: new roles, duty and introduction changes, rearranging the team (including who stands above whom and leads), and watch adjustments take effect right away and are reported. Widening permissions and removing roles need approval.
  - full: everything except removal takes effect right away and is reported.
- At any level, changes that widen permissions (writing rule files, sending outside, spending money) need approval.
- Removing a role needs approval at any level.
- The three default roles (Secretary, Dusty, Tuft) cannot change each other's role files. Proposals by Tuft to change the Secretary's or Dusty's role file are not accepted at any level. Tuft does not propose changes to its own role file (`roles/hr/`), and they are not accepted. A person edits the default role files directly.
