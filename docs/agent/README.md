# The DeepSeek agent

An autonomous coding agent works on Kinora around the clock: the DeepSeek model, driven by the
Claude Code CLI inside GitHub Actions. It is the same design as the agent in
[felixarvid2/Lodestone](https://github.com/felixarvid2/Lodestone/blob/main/docs/agent/README.md),
adapted to Kinora. Its changes go into the default branch, `claude/new-session-6dmhd7`, where
Claude sessions also work.

## How a run works

`.github/workflows/deepseek-agent.yml` starts at minutes 17 and 47 of every hour, or by hand
(Actions → DeepSeek agent → Run workflow). Only one run is active at a time; the next run waits
for it. Because GitHub's cron can start late or skip runs, each run whose agent produced a change
also starts the next run itself (the `next` job). A run that produced nothing does not chain, and
the schedule takes over.

0. **gate**: stops the run when it is paused (see below), and fails with a clear message when no
   model key is set.
1. **agent** (read-only repository access):
   - `.github/deepseek/choose.py` decides who runs: DeepSeek by default, or **Claude** (Sonnet 5.5
     through the Anthropic API) when the first open task was closed without merging twice by
     DeepSeek, Claude has not tried it yet, an `ANTHROPIC_API_KEY` secret exists, and fewer than
     `CLAUDE_ESCALATIONS_PER_DAY` (default 3) Claude runs started in the last 24 hours.
   - The agent reads `.github/deepseek/PROMPT.md` and takes the first unchecked task in
     `docs/agent/BACKLOG.md`. It implements it with tests and ticks it off.
   - The job then runs the frontend checks (typecheck, Vitest, build), `cargo fmt`, clippy and
     `cargo test --workspace` (`.github/deepseek/checks.sh`), the same as CI's linux job. The agent
     gets up to two rounds to fix failures.
   - The result becomes a patch artifact. This job cannot push.
2. **review** (read-only): `.github/deepseek/review.py` sends the patch, the PR text and the check
   results to Claude as data, with no tools, and gets `approve` or `request_changes`. Without an
   `ANTHROPIC_API_KEY` secret the verdict is `skipped`.
   - The review is also told which task the change ticked off and whether the rules allowed the
     agent to pass over the open tasks before it (each must have failed at least twice, or be
     claimed). The job works this out itself from the backlog and the PR history
     (`choose.py choice`). The review blocks on the choice of task only when that check says no,
     or, for an escalated task, when the change did another task.
3. **publish** (write access, fresh runner; it never runs the agent's code):
   - `.github/deepseek/guard.sh` rejects any change that touches a protected path (`.github/`,
     licences, `docs/agent/README.md`, `docs/agent/PAUSED`, the Tauri config and capabilities,
     `packaging/`, `e2e/`); removes Rust or frontend tests; adds `#[ignore]`, `.skip`, `.only`,
     `todo!()` or `unimplemented!()`; adds binary files; or changes more than 4000 lines.
   - It merges the current base branch into the change, pushes `deepseek/run-<id>`, opens a PR
     labelled `deepseek` and runs the full CI (`ci.yml`: Linux, Windows, macOS, 64-bit ARM and the
     `.deb` package) on it.
   - It merges the PR only if CI is green **and** the review said `approve` (or `skipped`). A
     conflict closes the PR with the label `conflict` (the next run starts the task again); failed
     CI or `request_changes` closes it with the reason; a review that could not run leaves it open
     with the label `needs-review` for a person.

Closed PRs are shown to the agent in the next run, so it does not repeat a failed approach.

## Setup (repository owner, once)

1. A model key as a repository secret (Settings → Secrets and variables → Actions):
   - `OPENSCALE_API_KEY`, the openscale key, as in Lodestone (model
     `deepseek/deepseek-v4.1-flash`); or
   - `DEEPSEEK_API_KEY`, a key from DeepSeek itself, used through DeepSeek's Anthropic-compatible
     API (`https://api.deepseek.com/anthropic`). The model is `deepseek-chat` unless the repository
     variable `DEEPSEEK_MODEL` names another.

   With both, openscale is used.
2. Settings → Actions → General → Workflow permissions: "Read and write permissions", and tick
   "Allow GitHub Actions to create and approve pull requests".
3. Recommended: a repository secret `ANTHROPIC_API_KEY` (from the Claude Console, with a spend
   limit) for the Claude review and escalation. **Without it, changes that pass the guard and CI
   are merged without a review.** Optional variables: `CLAUDE_ESCALATIONS_PER_DAY` (default 3; 0
   turns escalation off), `CLAUDE_AGENT_MODEL` and `CLAUDE_REVIEW_MODEL` (default
   `claude-sonnet-5-5`).

To see which keys Actions can read and whether each is accepted, run Actions → Agent keys check →
Run workflow (`.github/workflows/agent-keys.yml`; it prints only set or missing and an HTTP status).

## Pause or stop

- Pause: commit an empty file `docs/agent/PAUSED` to the default branch (a Claude session can do
  this when asked), or set the repository variable `DEEPSEEK_AGENT_PAUSED` to `true`. Remove it to
  resume. A run already in progress finishes.
- Stop for good: Actions → DeepSeek agent → "…" → Disable workflow.

## Steering

- Edit `docs/agent/BACKLOG.md`: reorder, add or remove tasks. The agent works from the top.
- A task marked `(claimed: claude)` is reserved for a Claude session; the agent skips it. Claim a
  task on the default branch before a Claude session starts it, and remove the mark to hand it
  back.
- The agent never works on the topics under "Never" in `.github/deepseek/PROMPT.md` (the security
  model, remote access, the Tauri permissions, installers and releases, CI and licensing).
- Logs of every run (the agent's transcript, the check report and the patch) are in the run's
  `agent-out` artifact for 14 days.

## Working alongside the agent

Claude sessions push to the same branch, so their changes can make an agent PR conflict. In the
shared docs (`ROADMAP.md`, `TECHNICAL_DECISIONS.md`, this backlog), change only the lines a task
needs. An agent PR that conflicts is closed and its task is started again from the new branch.

## Testing the scripts

```bash
python3 -m unittest discover -s .github/deepseek -p 'test_*.py'
```
