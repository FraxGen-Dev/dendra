# Dendra guide

**English** | [한국어](GUIDE.ko.md) | [Back to the README](README.md)

Commands, structure and how it all works. If you are a developer or an AI agent looking through this repository, start here.

[What it does](#what-it-does) · [How it works](#how-it-works) · [Command line](#command-line) · [The company knowledge repo](#the-company-knowledge-repo) · [Codex](#codex) · [Source layout](#source-layout) · [Building and testing](#building-and-testing)

## What it does

- Daily work happens in the browser. Setup is a few questions. On a clean Windows test machine it took under two minutes to get to the first card, not counting the Claude sign-in. There's a full command line too.
- Roles become real tool permissions, not polite instructions to the model. A role says whether it may read, write in its own folder, run commands or send things out. On Windows, agents that run commands start at low integrity, so the OS stops them writing outside their work folder. While Dendra runs, a card's work folder can't be moved, deleted or swapped for a link by another card's agent.
- The one who did the work can't mark it done. Agents can't change who approves, what things may cost, or what leaves the company. Every request is a line in an append-only log.
- Company knowledge is text in git, so you can read it, edit it and see who changed what. Dusty suggests edits, such as turning a correction you made twice into a rule, and a person approves them.
- You can fill company knowledge from documents you already have. It reads text, tables (csv), web pages and Word files, shows each line with the sentence it came from, and puts the old and changed lines side by side when they differ from what the company knows. The AI that reads them gets no tools, so an instruction hidden in a document can't make it edit files or run commands. Lines that look like passwords are removed before anything is sent to the AI. That check goes by what a line looks like and can miss some, so don't add documents that hold passwords.
- If both Claude Code and Codex are installed, Dendra picks one from the role, the company default and what's signed in, and tells you why. Reviews go to the one that didn't do the work. You can switch either of these.
- With a private GitHub or GitLab repo, the whole team shares one board: assignees, comments, handing a card over, and who's working on what. Rules and knowledge still wait for an approver.
- It's small. The program is about 37 MB, the background service sits at about 30 MB of memory, and the screen is one browser tab. There's no Electron. 8 GB of RAM is recommended and 4 GB is the minimum.
- It follows the subscription rules as we read them. It runs the real Claude Code and Codex, never patches them, and never lets one person's subscription do another person's work. Scheduled jobs on a subscription are prepared and then wait for someone to press start.
- There are no accounts, no Dendra servers and no usage tracking.

## How it works

Dendra is one program, `dndr` (`dndr.exe` on Windows). The same file is the command line, the background service and the local web screen.

```
 your browser ──http://127.0.0.1:<random port>──┐
                                                ▼
 dndr <command> ──local pipe──▶  Dendra daemon  ──▶ claude -p … / codex exec … (one process per turn)
                                   │    │
                     SQLite ledger ┘    └ git ──▶ company knowledge repo
                     (data folder)                 ├─ card worktrees for code repos
                                                   └─ shared board branch (dendra/board)
```

- **Daemon.** It starts on the first command that needs it and keeps the node tree, sessions and the work ledger in one SQLite file in the data folder. The data folder is `%LOCALAPPDATA%\Dendra` on Windows and `~/.local/share/dendra` on Linux. You can change it with `--data-dir` or `DENDRA_HOME`. Commands reach the daemon over a named pipe on Windows and a Unix socket on Linux.
- **Web screen.** It's served only on `127.0.0.1`, on a port the OS picks, and the address carries a one-time token.
- **Agents.** Each turn starts the real Claude Code (`claude -p`) or Codex (`codex exec --json`). Claude gets a settings file Dendra writes from the role; that file controls which tools are on, which paths are denied and which MCP servers load. Codex starts read-only, without your personal config, and does its edits and commands through Dendra's tools, which ask the daemon for the role's permissions on every call. When the turn ends, the process tree ends with it. Sessions are resumed across turns and restarts. A Claude session can be forked from any assistant message.
- **Company knowledge** is a normal git repo, in the layout below. Card moves, notes and approvals are commits.
- **Shared board.** With board sync on, cards and comments live on their own branch, `dendra/board`, of the company repo. Dendra checks it every 30 seconds while a window is open (every 5 minutes otherwise) and only ever fast-forwards; it never force-pushes. Knowledge and rules stay on the main branch and still go through approval.
- **Code work.** Every card on a service that has a code repo gets its own git worktree and branch. On Windows, roles that run commands start at low integrity level, so the OS stops them writing outside that worktree. While Dendra runs it holds each card worktree's git link files open, so the folder can't be moved, deleted or replaced by a link. Their commits are pulled into the service repo only after Dendra checks them.
- **Nothing runs by itself.** The daemon calls a model only when a person sends something, when a schedule a person set comes due, or when a board handoff rule fires. With a subscription login, the last two are only prepared and wait for a person to press start.

## Command line

`dndr` with no arguments opens the web screen. Everything on the screen can also be done from a terminal. `dndr help <target>` shows the full options for each command, and `--json` gives output a script can read.

| Command | What it does |
|---|---|
| `dndr init` / `dndr connect` | Create a company knowledge repo with the first questions, or connect an existing one |
| `dndr status` | Daemon, usage limits, knowledge repo, cards waiting for review or blocked |
| `dndr card new\|list\|show\|move\|check\|note` | Create and track cards, tick done-when conditions, write the card log |
| `dndr card find` | Look through finished work by title and outcome |
| `dndr card save` | For agents at work: save (commit) the files left in the card's own work folder. Never pushes or merges |
| `dndr card new … --send` | Create a card and send its title to the agent as the first message, in one step |
| `dndr card open <n>` | Give a card its agent session (and worktree), print the node id |
| `dndr card review <n>` | Open a separate read-only review session for a card in review |
| `dndr card assign\|comment` | Hand a card to someone, comment on it (shared board) |
| `dndr board sync on\|off\|now\|status` | Sync the board with the company repo automatically |
| `dndr session send <node> -- <message>` | Send one turn to an agent and print the reply |
| `dndr session show\|fork\|interrupt\|stop\|wait` | Look at a session, branch it from a message, stop a turn, wait for delegated work |
| `dndr agent [card\|node\|use\|company]` | Which agent (Claude or Codex) does a card and why, switch it, set the company default and cross review |
| `dndr ask` | The question box: company setup questions still open |
| `dndr hr plan\|approve\|reject` | The roles Tuft suggests |
| `dndr role show` | The permissions a role or a node actually runs with |
| `dndr curator run\|approve\|reject\|undo` | The curator's proposals for company knowledge |
| `dndr curator rule\|confirm\|refuse` | Propose one line for a company rule file, then add it or not |
| `dndr curator fact` | Propose facts for the company notebook, such as hours, phone or prices. `--tried` adds something you tried and how it went |
| `dndr find <words>…` | Look through all company knowledge at once: notebook, things tried, finished work, decisions, how-tos and rules |
| `dndr curator fact find` | Look through the notebook and the things you tried |
| `dndr schedule add\|list\|start\|rm` | Scheduled turns and the "waiting to start" list |
| `dndr log list\|show\|stats` / `dndr report` | The work ledger and progress report |
| `dndr table <file>...` | Exact sums, averages, ratios and counts from large CSV or TSV files, without calling a model. `--join` matches a second table, `--days` counts days between two dates |
| `dndr hosting …` | Connect the knowledge repo to GitHub or GitLab, sync, share for approval |
| `dndr svc add\|list\|end` | Services and their code repos |
| `dndr personal …` | Move chosen items from your own Claude Code settings into Dendra |
| `dndr setup install\|uninstall` | Per-user install on Windows |
| `dndr lang` | Screen language (English, 한국어) |

Commands that call a model are marked `*` in `dndr --help`. Exit codes: 0 success, 1 error, 2 usage error, 3 no daemon, 4 the agent turn ended with an error.

A card from start to finish:

```
dndr card new --title "Reply with a two-sentence notice: the office is closed on December 25" --role secretary \
    --condition "Says which day the office is closed" --condition "Two sentences" --send
                                         # the agent starts at once and writes the notice in its reply; it ticks the conditions and moves the card to review
dndr card review 1                       # prints the review node id, e.g. 8
dndr session send 8 -- "Review card 1."
dndr card move 1 done --by Mina          # done needs someone who didn't do the work
```

## The company knowledge repo

`dndr init` creates this, in English or Korean. It is all text you can read and edit by hand.

```
company/        facts (the company notebook), tried (what you tried), profile, people, glossary, systems, calendar, style, decisions
  rules/        approvals, budget, what may leave the company, security, unattended runs
  session/      base Claude Code settings and MCP servers for every session
roles/          one folder per role: what it does, what it may do, its own rules
                secretary (Pip), curator (Dusty) and hr (Tuft) come built in
services/       one folder per service: overview, operations, cautions, what "done" means
skills/         reusable procedures that agents load
board/          cards/ (one per card), the state rules, the handoff rules
onboarding/     the setup questions and what's still unanswered
```

Agents read `company/` and their own role at the start of every session. The curator proposes edits to these files, and a person approves them. With board sync on, the cards themselves live on the `dendra/board` branch instead.

## Codex

- Codex can only read on its own. Its edits and commands go through Dendra's tools at low integrity, so roles that write or run commands use Codex only on Windows and only in a code repo's card folder. Anywhere else those roles go to Claude, and Dendra shows the reason. Codex also can't look at images and doesn't report cost, so jobs with a spending cap run on Claude. If the company has blocking rules or hooks for Claude, Codex isn't used. Your global `~/.codex/AGENTS.md` is always loaded, and a Codex conversation can only be branched from its end.
- When one agent hits its usage limit, Dendra doesn't switch to the other one by itself.

## Source layout

```
crates/dendra-core     shared parts: SQLite store, card files, board sync, git, worktrees, the agent adapters
                       (Claude, Codex), roles → permissions (law), Windows isolation, hosting, screen text (lang/en)
crates/dendra-daemon   the daemon: sessions and turns, choosing the agent, cards, delegation, handoffs,
                       schedules, curator, role suggestions, board sync, the web screen (web/page)
crates/dndr            the dndr program: command line, onboarding, terminal screen, installer
template/en, ko        the starting company knowledge repo
scripts/               install and packaging scripts, and the clean-Windows sandbox check
```

## Building and testing

You need [Rust](https://www.rust-lang.org/tools/install). On Windows, `dndr setup install` installs your build for the current user and makes the icons.

```
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

- Tests run with Korean screen text (`DENDRA_LANG=ko` in `.cargo/config.toml`). Screen strings are written in Korean in the source and translated through the tables in `crates/dendra-core/lang/en/`. A test checks that every string has an English entry.
- Tests that call a real model are `#[ignore]` and use the cheapest model. Run them on purpose with `-- --ignored`. They need a signed-in Claude Code (and Codex for the Codex tests).
- Windows is the main target. Tests include paths with spaces, backslashes and non-English characters. On Windows, `claude` is often `claude.cmd` from npm, and Dendra resolves it to the real executable.
- Only Claude Code and Codex are supported as agents. The adapter interface is in `crates/dendra-core/src/adapter/`.
