---
kind: rule
required: true
---
# Security

## Information levels
| Level | Examples | May it go to an agent |
|---|---|---|
| Public | Website content | Yes |
| Internal | Code, internal documents | Yes |
| Sensitive | Customer personal data, contracts, payroll | Default: no |
| Secret | Passwords, keys, tokens | No |

## Folders agents may read
<list of paths. Folders not listed here are not read.>

The company rule places (`company/`, the rule files in `board/`, `services/README.md`, `services/<service>/done.md`) may always be read, even if they are not listed here.

## Not read even inside readable folders
- `.env` and `.env.*`, key and certificate files (`*.pem`, `*.key`, `*.p12`)
- Exports and backups of production data
- <optional: more to add>

To narrow this further for a service, write it in that service's `done.md`.

## Where secrets are kept
<example: the OS secure store, a password manager. Not in the knowledge repo.>

## Who to tell when an incident happens
<security incidents. For service outages, see each service's `operations.md`>
