<div align="center">

<img src="media/friends.svg" width="600" alt="The dust friends Pip, Dusty and Tuft">

# Dendra

**What your company decides, your AI remembers and works by.**

[![Release](https://img.shields.io/github/v/release/FraxGen-Dev/dendra?label=release)](https://github.com/FraxGen-Dev/dendra/releases/latest) [![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) [![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey)](#install)

**English** | [한국어](README.ko.md) | [日本語](README.ja.md) | [简体中文](README.zh-CN.md)

**Early preview: Dendra is not 1.0 yet, and things may change or break before then.**

</div>

<img src="media/home.png" alt="Dendra's home screen: a greeting, the cards to look at, and three small dust friends">

Hand company work to an AI and you end up explaining everything again. How many days customers have to ask for a refund. Why you dropped the last sale. How you write to this client. Someone told it once, but that stays in one person's chat.

Dendra lets the company keep it. Prices, rules, decisions and what you already tried live in one repository you own. Whoever asks for the work, the AI starts by reading the lines that job needs. It is made for small teams, and for developers building a company on their own.

## Install

**Windows 10, 11.** Paste this into PowerShell. No administrator rights needed.

```powershell
irm https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.ps1 | iex
```

**Linux** (x86-64, Ubuntu 22.04 or later)

```sh
curl -fsSL https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.sh | sh
~/.local/bin/dndr
```

Your browser opens with the first question. Answer a few, then type what you need done in one line.

The work is done by [Claude Code](https://code.claude.com/) on your own PC. You need a paid Claude plan or an API key; Dendra itself is free. If you have [Codex](https://github.com/openai/codex), you can use it too. Company knowledge is kept in [git](https://git-scm.com/). On Windows, the first screen can install whatever is missing.

<details>
<summary>Download a file instead, or "Windows protected your PC"</summary>

Get [dendra-windows-x86_64.zip](https://github.com/FraxGen-Dev/dendra/releases/latest/download/dendra-windows-x86_64.zip), extract it and double-click `dendra.exe`. The `dndr.exe` next to it is the program itself, so keep the two in the same folder. Nothing gets installed: to remove it, delete the folder. Your company knowledge and history stay where they are.

If a blue "protected your PC" window appears, press **More info**, then **Run anyway**. It shows up because we don't have a paid signing certificate yet. The files are built from this source on GitHub, and their checksums are in [SHA256SUMS](https://github.com/FraxGen-Dev/dendra/releases/latest/download/SHA256SUMS).

</details>

## Start with the documents you have

You don't start from a blank page. Press **Fill from your documents** right after setup, or later in the **company notebook**, and add the guides, price lists and how-tos you already use. Dendra picks out the lines the company should know, each with the sentence it came from. Only what you choose goes in.

- **Differences show up side by side.** If the company says 15 minutes and the document says 10, you see the old line next to the changed one and decide. When a value changes from next month, the present one is kept for use until then.
- **Lines that look like passwords are left out.** The file you added isn't kept either.
- It reads text, tables (csv), web pages and Word files, and shows the estimated cost before it starts. It needs Claude Code.

## How it looks in use

Four scenes from a small team that makes a booking app.

### Say it once and it's a company rule

Say "from now on…" and press **Add**. Later, a different role doing a different job follows that rule too.

<img src="media/gif/en-1-rule.gif" width="100%" alt="Something said once becomes a company rule, and work done later by another role follows it">

### Change one place and see what else may need it

Change a price and Dendra has the AI read your company documents for other lines that are now wrong, even when they say it in other words. You see old next to new, pick, and one press updates those. It can still miss some, so check the important ones yourself.

<img src="media/gif/en-2-connected.gif" width="100%" alt="A price changes in the notebook, three connected places appear, one press updates them, and the next answer uses the new price">

### One goal reaches the whole team

Development, design and marketing do different work, but they inherit the same company rules and goals. When a goal changes, each lead adjusts their own team, and the changes are listed in one place.

<img src="media/gif/en-3-team.gif" width="100%" alt="One line in the goals goes to the development lead, then to the screen role, and the changes are listed in one place">

### The one who checks isn't the one who made it

Ask in one line and the work is split and put in order. Someone who didn't make it checks it and sends it back if it falls short. A person presses the final "done".

<img src="media/gif/en-4-split.gif" width="100%" alt="A one-line request is split into making and checking, and the finished web page opens">

<sub>These are real screens, and the agents' answers are unedited. Recorded with Claude Sonnet; an AI agent played the person. Waiting time and repeated clicks are cut, and usage figures are hidden.</sub>

## Finding it matters as much as keeping it

Once you have a thousand lines, or ten thousand, you can't make the AI read them all. Dendra reads the request and brings only the lines that job needs.

- **Different words still find it.** Ask "When can a customer get their money back?" and it can find "Refund period". The table it compares meanings with is inside the program, so searching calls no model and asks nothing online. It works in English and Korean for now.
- **It speaks up first.** If a request goes against something the company decided, it says so. When money, text for customers or safety is involved, it is told to ask before making anything.
- **News gets around.** Tell one conversation that a payment came in or that a deadline moved, and the others know it when you ask.
- **Letters get a second look.** When an answer contains text meant for customers or partners, a separate reading compares it with your company documents and points out lines that differ. One press fixes them. It misses things too, so read important letters yourself. You can turn it off.
- **Old values step aside.** When a value changes, the current line is used instead of the old one. If two lines disagree, Dendra asks which is right.
- **You see what was used.** Press the note under an answer to see which company knowledge went into it, who wrote it and when.

All of it is plain text in git that you can read and edit. New rules and values go in when a person approves them.

## Something it made

"The screen looks like a prototype. I can't show this to anyone." From that one remark, the design role drew three directions. We picked one; design made the artwork, development put it in the game, and testing played a level and sent it back once.

<p align="center">
<img src="media/game-1.jpg" width="24%" alt="Title screen of a dust-pushing puzzle game, with fluffy dust creatures and a start button">
<img src="media/game-2.jpg" width="24%" alt="Level 24, eight dust creatures and two brushes on the board">
<img src="media/game-3.jpg" width="24%" alt="Level cleared, three stars and dust gathered in a dustpan">
<img src="media/game-4.jpg" width="24%" alt="Level list, dust creatures joined by yarn">
</p>

<sub>Made by Claude Opus 5.6. A person picked the direction; an AI agent gave the other instructions. At API prices it comes to about $23.</sub>

## The three dust friends

| | Job | Now and then |
|---|---|---|
| **Pip** | Takes requests, writes drafts, and brings every decision to one place | Takes a bow |
| **Dusty** | Keeps company knowledge tidy and spots what's out of date | Sneezes at the duster |
| **Tuft** | Hires the roles your company needs and looks after the leads | Looks for good people through a spyglass |

Playing in the corner of the screen costs nothing, because no model is called. You can send them off for a rest in the settings.

## Compared with other tools

We gave the same café jobs to two other tools on the same Windows PC, names withheld. Company A makes an AI agent manager. Company B makes a task board for coding agents.

| | Dendra | Company A | Company B |
|---|---|---|---|
| Memory while idle | **about 30 MB** | about 1.5 GB | about 260 MB |
| Disk | **about 37 MB** | about 5.0 GB | about 0.7 GB |
| First launch to first result | **about 3 min** | about 13 min 30 s | about 3 min |
| Agent permissions | **only what each role is given** | "skip all checks" by default | "skip all checks" by default |
| A rule said once, in the next job | **followed** | not followed | followed (after 2 approvals and 3 merges) |

<details>
<summary>How we measured</summary>

<sub>All three were measured once on 2026-12-21 with the same model (Claude Sonnet) and the same requests. Dendra's memory and program size were measured again with this version on 2026-12-26. Companies A and B may have changed since. Memory is the program without its agents. Disk for A and B includes data and caches created during setup; about 0.5 GB of B is a separately downloaded copy of Claude Code. Time runs from first launch to first answer: A's includes a 3-minute install and working around a Windows setup step that got stuck, B's includes the first download and about 1 minute of settings. Dendra's program had been downloaded beforehand. The table lists the points where Dendra stood out. For the same three jobs, Dendra 0.2.1 took 15 clicks and about $0.41; B took 14 clicks and about $0.15.</sub>

</details>

## Good to know

- **It runs on your PC.** No sign-up, no Dendra server, no tracking. The text a job needs goes to the Claude or Codex you already use.
- **Usage comes out of your own plan.** Each card shows what Claude's work cost.
- **It doesn't run off on its own.** On a subscription, scheduled work is only prepared; it starts when a person presses start.
- **Teams can share it.** Connect a private GitHub or GitLab repository and everyone sees the same board and knowledge.
- The screens are in English and Korean. We recommend 8 GB of memory.

Commands, structure and how permissions work are in the [guide](GUIDE.md). If you are an AI agent looking through this repository, start there too.

## License

[MIT](LICENSE), Copyright (c) 2026 FraxGen Inc. Licenses for the bundled fonts, libraries and meaning table are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Made by FraxGen Inc., who also make [INGKM](https://ingkm.com) and [Hanjang](https://github.com/PavlovKim/hanjang). The name comes from dendrites, the branches of a nerve cell that take in signals. Claude is a product of Anthropic and Codex is a product of OpenAI; Dendra is independent of both.
