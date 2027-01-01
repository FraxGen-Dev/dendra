---
kind: rule
required: false
---
# Do without asking

Kinds of work a person has allowed with "from now on, do this without asking". One per line: what, who allowed it, when. Agents and Dusty do listed kinds without asking, and tell afterward.

Work that looks like approvers, permissions, money, sending outside, or deleting is asked even if it is on this list. Dendra knows it only by a few words and can miss it, so do not list anything that includes such work.

## How to add

When a person says "from now on, do X without asking", the agent does not edit this file; it calls `dndr curator allow "<X>"`. Only after a person clicks once under "Dusty" on the screen is it written to the list below with who allowed it and the date. Removing a line is also done in the web screen ("cancel" on each line) or with `dndr curator revoke`.

Kinds Dusty understands: `merge how-tos`, `refresh session`, `replace session`, `edit rule file: <file path>`, `edit fact file: <file path>`.

## List
