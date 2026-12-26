---
kind: rule
required: true
load: on-demand
when: when you need the details of moving a card between states (waiting, doing, review, done, blocked, canceled, ended) and who may move it
---
# Card flow

waiting → doing → review → done. The other statuses are blocked, canceled, ended. waiting, doing, review, blocked are open statuses; done, canceled, ended are closed statuses. A card can go to blocked from any open status.

- To move to doing: the done-when conditions must be written. When a person sends work to the work session of a waiting card ("Work on this card" in the web screen, `dndr session send`), Dendra moves it to doing and records that session as the side that did the work. Without done-when conditions it stays waiting, and moves to doing when a person writes them or accepts the ones the agent proposed.
- To move to review: the side that did the work has checked the done-when conditions itself.
- To move to done: a side that did not do the work (another session or a person) has checked.
- blocked: write whose what you are waiting for.
- canceled: when only that card is no longer needed. Any card, in a service or not, can be moved from any open status. Write the reason in the card log; the approver (`company/rules/approvals.md`) checks it.
- ended: a person does not pick it. A card under a service or feature follows its parent. When the parent becomes ended, every open card under it becomes ended (not cleaned up one by one), and the old status is kept in the card log (`services/README.md`).
- Progress reports count done, canceled, ended separately.

The agent in a work session can check the done-when conditions of its own card (`card check`) and move it to review (`card move <no> review`). It cannot move it to done. The card log records that the agent did it. A role that runs commands does this with `dndr` in the shell; a role that does not (including no role) uses the shell-less Dendra tool (`mcp__dendra__dndr`). Dendra checks both the same way.

A review session does not fork the work session; it starts fresh (`dndr card review <no>`). It only reads (it does not change the code under review). It writes the review result to the card log with the Dendra tool (`card note <no> <result>`). Moving to done happens only in a turn a person sends to that review session directly.

The side that did the work checks the done-when conditions. But when opening a review session, a person can pick a role for it (`dndr card review <no> --role <role>`, or "open review session" in the web screen). If that role is lead rank (`- Rank: lead` in the role file) or one of the three default roles (Secretary, Dusty, Tuft), the review session can also check the conditions it confirmed itself (`card check <no> <condition no>`). It still only reads. Rank comes only from the rank field in the role file (missing or unknown means member), and the role cannot change inside a session. Any other review session writes the conditions it confirmed in the review result (Dendra refuses the check).

The rules for passing a done card to the next role are in `board/handoff.md`. A passed card is also done only after a side that did not do the work checks it.
