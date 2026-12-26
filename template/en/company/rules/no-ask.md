---
kind: rule
required: false
---
# Do without asking

Kinds of work a person has allowed with "from now on, do this without asking". One per line: what, who allowed it, when. Agents and Dusty do listed kinds without asking, and tell afterward.

Approvers, permissions, money, sending outside, and deleting are asked every time, even if they are on this list. Dendra code enforces this.

## How to add

When a person says "from now on, do X without asking", the agent does not edit this file; it calls `dndr curator allow "<X>"`. Only after a person clicks once under "Dusty" on the screen is it written to the list below with who allowed it and the date. Removing a line is also done in the web screen ("cancel" on each line) or with `dndr curator revoke`.

Kinds Dusty understands: `merge how-tos`, `refresh session`, `replace session`, `edit rule file: <file path>`.

## List
