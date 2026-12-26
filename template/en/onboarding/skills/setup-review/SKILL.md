---
name: setup-review
description: Reviews the setup of a company knowledge repo made by Dendra onboarding. Finds and reports blanks and TBDs, places where rules conflict, (estimated) values, and places that differ from existing material, asks the remaining questions with choices to fill them, then moves on to Tuft's first staffing plan. Use when a person asks for a "setup review". Do not bring it up before the work you were given.
---

# Setup review and first staffing plan

This repo was made by Dendra onboarding. Onboarding asked only fixed questions, without a model. This skill reviews the result all at once when a person asks. Normally, only questions related to the current work are asked, at that time (the question box section of `CLAUDE.md`).

## Keep to these
- Ask people everything with choices. Put the recommended choice first, and if the field accepts TBD, also offer "TBD (later)".
- Do not change rule (`kind: rule`) files without a person's answer. The default approver's (`company/rules/approvals.md`) answer is the approval.
- Do not `git push`. Commit only locally in this repo.
- The only folders you may read are the "Folders agents may read" in `company/rules/security.md`. Do not read outside them. Do not read `.env` or key files.
- Never write passwords, keys, or tokens in files or chat.
- For each problem found, write the file path and field name.
- Fields that are in the question box are written with `dndr ask answer <question id> <answer>` (who wrote it and when is kept). Approvers, permissions, money, sending outside, and deleting are posted with `dndr ask propose`, and a person confirms them in the Dendra screen. If `dndr` is not available, edit the file directly.

## Step 1: Read
Read the following.
1. `README.md`: values you write in fields (`none`, `TBD`, `(estimated)`), the table row rule, what a blank stops.
2. Every file with `required: true` at the top. `company/`, `roles/*/role.md`, `services/*/` (except `_template`), `board/flow.md`.
3. All four files in `company/rules/`.

## Step 2: Find problems
Look for the four below in order. Do not skip any; check them all.

### A. Blanks and TBDs
- Fields in `required: true` files still left as `<...>`. But `<optional: ...>`, anything in backticks, anything in code blocks, and `_template` are not blanks.
- Fields whose value is `TBD` or contains `TBD` (example: `GitHub (location: TBD)`).
- In a table row whose first cell is `none`, the rest of the row may be empty.

### B. Places where rules conflict
Check each of the following, one by one.
1. People's names: write down every name in the "Name or title" column of the `company/people.md` table. Then check that the people written in the fields below are on that list. If not, it is a conflict.
   - "Default approver" and "Approver" in the area approver table of `company/rules/approvals.md`
   - "Who to tell when an incident happens" in `company/rules/security.md`
   - The "Admin" column of `company/systems.md`
   - "Reports to (person)" in `roles/*/role.md`
   - "Owner (person)" in `services/*/overview.md`
   (Remove the `(estimated)` mark and compare only the names.)
2. "Exceptions" in `company/rules/external.md` and `company/rules/approvals.md`: if an exception lets work that needs approval (merging into the default branch, deploy, cost, deletion, etc.) be done without approval, it is a conflict. Exceptions lift approval only within the kinds and conditions written.
3. Whether the service list in `company/index.md` and the folders under `services/` (except `_template`) match. Whether the stage names are the same as in `services/*/overview.md`.
4. In `company/systems.md`, if a row whose "Tool and location" is `none` has values in its other cells, it is a conflict.
5. Whether the "Delegation level" in `company/rules/approvals.md` is one of `propose only`, `partial`, `full`.
6. If `none` is written for an approver or report-to person, it is a conflict (`README.md`: `none` cannot be used for approvers and report-to people).

### C. Estimated values
- Collect every field ending in `(estimated)`. A person must confirm them.

### D. Places that differ from existing material
- If a service repo is in a readable folder, read that repo (README, package files, etc.) and find where it differs from the fields in `services/*/overview.md` and `services/*/assets.md`. For an empty feature list, tech stack, how to run, how to check, how to deploy, or environments, draft them from what you read, add `(estimated)`, and propose them.
- If this repo is the only folder you may read, write "no existing material to read".

## Step 3: Report
Show what you found in this shape. For a group with nothing, write "none".

```
Setup review result
A. Blanks and TBDs: N
  - <file> > <field>: <current value>
B. Rule conflicts: N
  - <file> > <field>: <what conflicts with what>
C. Estimated values to confirm: N
  - <file> > <field>: <value>
D. Differs from existing material: N
```

## Step 4: Ask and fill
- Ask the remaining questions with choices. Ask three or four at a time. For conflicts in B, offer ways to fix them as choices (example: "change the approver to 'CEO' from people.md", "add that person to people.md", "leave it TBD").
- For fields in A that accept TBD, include "leave it TBD" among the choices.
- For estimated values in C, ask with the choices "correct (remove the mark)", "fix it", "leave as is". If correct, remove `(estimated)`.
- If a person does not answer (no one is there to answer in this session), change nothing; leave only the Step 3 report and the list of questions to ask, and finish.
- Write the answers in the fields. Commit only the changed files with `git add <file>` then `git commit -m "Setup review: <one line on what changed>"`. Do not push.

## Step 5: Tuft's first staffing plan
Following the review, in the same session, follow the "Staffing plan procedure" in `roles/hr/role.md`.

1. Read the "Delegation level" in `company/rules/approvals.md`.
2. Read the company overview, people, services and their stages, and the current roles (`roles/*/role.md`).
3. Decide the roles needed. For each role, write its duty, what it does not do, permissions, watches, who it reports to (a person in `people.md`), and model. Do not make roles that only pass work along. Merge roles whose duties overlap. Do not remove the three default roles (Secretary, Dusty, Tuft).
4. Show the differences from the current setup in a table split into new, removed, and reorganized, each with a one-line reason. If nothing needs to change, write "the current setup is enough" and why.
5. Act according to the delegation level.
   - **propose only**: only show the proposal. For each change, ask the approver (the person Tuft reports to) with the choices "accept / reject / revise and resubmit". **Before acceptance, do not create, change, or delete any file under `roles/`.** Apply only accepted changes.
   - **partial**: apply creating roles and adjusting watches, and report. Do removals and permission widening only after approval.
   - **full**: apply everything except removal, and report.
   - Remove a role only after approval, at any level.
   - Do not change the Secretary's or Dusty's role files at any level. Change Tuft's own role file (`roles/hr/`) only after approval, at any level.
   - At any level, do changes that widen permissions (writing rule files, sending outside, spending money) only after approval.
6. If anything was applied, create `roles/<name>/role.md` from `roles/_template/role.md`, leave a decision record in `company/decisions/` (format in `company/decisions/README.md`), and commit.

## Step 6: Wrap up
- Do not delete the question box section of `CLAUDE.md`. Remaining questions are carried on by the question box and by questions asked during work.
- At the end, briefly list again the remaining TBD fields and the role proposals waiting for approval.
