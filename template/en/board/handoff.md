---
kind: rule
required: false
---
# Handoffs

When a card is done (after a side that did not do the work checks it, `board/flow.md`), the rules below create a card for the next role. With `→` a person starts it; with `⇒` it starts without a person. The Secretary does not hand off. With no rules, nothing is handed off.

- A handed-off card is also done only after a side that did not do the work checks it. The handed-off session moves it only as far as review.
- The handed-off session runs on the person's own PC and login. No one can answer prompts, so it runs with the permission mode below and does not do things that need asking.
- In these cases, only the card is created, set to blocked (Waiting for: human approval), and a person is asked.
  - The arrow is `→`, or the rule line has `(approval)`.
  - A line under Limits could not be read (keep the names and headings of this file).
  - The number of handoffs from the first card goes over the limit.
  - The total cost of the first card and the handed-off cards reaches the limit.
  - The permission mode is wider than the company setting (`acceptEdits`, `auto`, `bypassPermissions`).
  - The next work looks like sending something outside or spending money (deploy, mail, external sending, payment, etc. `company/rules/external.md`, `approvals.md`). Dendra knows this only by a few words and can miss it, so write such work with `→`.

## Rules
One per line. `- <role of the finished card> → <next role>: <done-when of the next card>`. Use `⇒` (`=>`) only for work that may start without a person. `→` (`->`) waits for a person to start it. Without a done-when it becomes "took over the previous card's result and finished the next role's work". Write roles exactly as in the card's `Role` field.

- <role of the finished card> → <next role>: <done-when of the next card>

Example:
```
- planning ⇒ development: the code built as the planning card decided passes the tests
- development ⇒ verification
- verification → deployment: the approver has confirmed the deploy plan
```

## Limits
Handoffs and Cost apply only to handoffs; Delegations and Delegation cost to work an agent hands to other sessions within a turn (one chain from one request). Left empty, delegations have no count or cost limit (depth 3 and the loop guard always apply).

- Handoffs: 3
- Cost (USD): 1
- Permission mode: dontAsk
- Delegations: <leave empty for no limit>
- Delegation cost (USD): <leave empty for no limit>
