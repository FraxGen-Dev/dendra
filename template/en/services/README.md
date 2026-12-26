---
kind: rule
required: true
load: on-demand
when: when you move a service or feature to another stage or end it
---
# Moving stages

Applies to every service. Changing it needs a person's approval. A service's `done.md` can only narrow these rules.

The stages are planning, development, verification, operation, ended. Each feature has its own stage, and the service's stage comes from its features' stages ("Services" in `README.md`).

## Moving to operation
Follow the "Conditions for moving to operation" in `services/*/done.md`.

## Moving to ended
ended means a feature or service no one works on anymore (delivered one-off jobs, features taken down, dropped plans). It can move to ended from any stage.

- When a service moves to ended, all its remaining features move to ended too. When asking for approval, show the list of features that will end with it, especially those in operation.
- When the last remaining feature ends, the service does not end by itself. The Secretary asks with choices, "End the service too?", and ending the service needs its own approval.

1. Approval: moving to ended needs approval (`company/rules/approvals.md`).
2. Open cards: open cards under it become ended with it ("ended" in `board/flow.md`).
3. Tell Dusty: when a feature in operation ends, the Secretary tells Dusty. Dusty archives that feature's dedicated session. Skills are not deleted.
4. Staffing plan: when a service ends, Tuft's staffing plan counts as out of date. Tuft considers removing roles that only handled that service.

Records are not deleted. The service folder, cards, and work ledger stay as they are, and the service list in `company/index.md` shows its stage as ended.
