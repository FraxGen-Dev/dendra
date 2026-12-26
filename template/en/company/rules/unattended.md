---
kind: rule
required: false
---
# Running without a person

Company settings for schedules, handoffs, and triggers from others that run without a person.

## Limits for triggers from others
- Cost per trigger (USD): 0.5
- Triggers per day: 20
- Trigger cost per day (USD): 5

Triggers from others (webhooks, requests from coworkers) are accepted only when there is an API key, and are billed to the company's API key. A single run stops at the cost above (it may go a little over), and no more are accepted once the count or cost in the last 24 hours reaches the limit.

## Limits for schedules that run without a person
- Cost per scheduled run (USD): 0.5
- Scheduled runs per day: 20
- Scheduled cost per day (USD): 5

Schedules that run without a person on an API key or a cloud provider are billed to the company. If a schedule has no cost limit (`--budget`), it gets the per-run cost above. Once the count or cost in the last 24 hours reaches the limit, that schedule does not run, and the reason is written in its last result. Schedules on a subscription login are started by a person (waiting to start), so they are not counted.

## On a subscription login
Schedules and handoffs that run on an employee's own subscription login (Pro, Max, Team, Enterprise, etc.) do not start by themselves (this cannot be changed). They show as "waiting to start"; a person starts them in the web screen or with `dndr schedule start <prep no>`. Whether automated access is allowed on a subscription login depends on Anthropic's terms (https://www.anthropic.com/legal/consumer-terms) and the company's agreement, so the company checks this itself.

Those on an API key (`ANTHROPIC_API_KEY`) or the company's cloud provider setup (Bedrock, Vertex, Foundry) start without a person.
