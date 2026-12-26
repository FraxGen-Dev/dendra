---
kind: rule
required: false
---
# Done criteria and service rules

Applies to every card in this service. It can only narrow the company rules (`company/rules/`), never loosen them.

## Done criteria
Added to each card's done-when conditions.

- <example: tests pass>
- <example: reviewed by another model>
- <example: docs are updated>

## Conditions for moving to operation
The common rules for moving stages (including ended) are in `services/README.md`.

Default: the feature has passed the done criteria of the verification stage and has gone out to where users use it (production, store, client). When the service owner confirms, the Secretary announces the move to operation.

- Extra conditions: <optional: example: no serious errors for 1 week after the production deploy>

## Narrower rules for this service
- <optional: example: do not read other clients' folders, only read the payment module>
