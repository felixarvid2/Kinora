#!/usr/bin/env python3
"""Chooses who runs the next agent task: DeepSeek (default) or Claude (escalation).

A task is escalated to Claude when DeepSeek's PRs for it were closed without merging at least
twice (PRs closed only because they conflicted with main, labelled `conflict`, do not count),
Claude has not tried it yet, an Anthropic API key is configured, and fewer than the daily
cap of Claude runs started in the last 24 hours. Agent PRs carry a marker
`<!-- agent-task: KEY -->` (written by publish.sh) that ties them to a backlog task.

Usage:
  choose.py key TEXT
      Print the marker key for a task's first line.
  choose.py ticked --before OLD_BACKLOG.md --after NEW_BACKLOG.md
      Print the first line of the first task that is unchecked in OLD and checked in NEW (the
      task a change ticked off), or nothing. publish.sh keys a PR on it, because the agent's own
      TASK.txt is free text that can differ from run to run for the same task.
  choose.py choice --before OLD_BACKLOG.md --after NEW_BACKLOG.md --prs prs.json
      Print, as Markdown for the Claude review, which task the change ticked off and whether
      PROMPT.md allowed it to pass over the open tasks before that one.
  choose.py decide --backlog BACKLOG.md --prs prs.json [--cap N] [--has-key true|false]
      Print `mode=deepseek|claude` and `task=...` lines (also appended to $GITHUB_OUTPUT).
      prs.json is `gh pr list --label deepseek --state all --json
      number,state,mergedAt,labels,body,createdAt`.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import sys

MARKER = re.compile(r"<!-- agent-task: ([0-9a-f]{16}) -->")
FAILURES_BEFORE_ESCALATION = 2
# Tasks a Claude session is working on; agents skip them (see PROMPT.md).
CLAIMED = "(claimed: claude)"


def normalize(text):
    text = re.sub(r"^\s*-\s*\[[ xX]\]\s*", "", text or "")
    return " ".join(text.split())


def task_key(text):
    return hashlib.sha256(normalize(text).encode("utf-8")).hexdigest()[:16]


def first_open_task(backlog_text):
    """First line of the first unchecked, unclaimed task (`- [ ] ...`), or None."""
    for line in backlog_text.splitlines():
        if re.match(r"^\s*-\s*\[ \]\s+\S", line) and CLAIMED not in line:
            return normalize(line)
    return None


def ticked_task(before_text, after_text):
    """First line of the first task unchecked in `before_text` and checked in `after_text`."""
    checked = {
        normalize(line)
        for line in (after_text or "").splitlines()
        if re.match(r"^\s*-\s*\[[xX]\]\s+\S", line)
    }
    for line in (before_text or "").splitlines():
        if re.match(r"^\s*-\s*\[ \]\s+\S", line) and normalize(line) in checked:
            return normalize(line)
    return None


def open_tasks(backlog_text):
    """First lines of all unchecked tasks, claimed ones included, in backlog order."""
    return [normalize(line) for line in (backlog_text or "").splitlines()
            if re.match(r"^\s*-\s*\[ \]\s+\S", line)]


def task_choice(before_text, after_text, prs):
    """Whether the change took a task PROMPT.md allowed it to take, as (allowed, Markdown).

    PROMPT.md: take the first unchecked task not marked claimed; pass over one only if it failed
    at least twice (a closed, unmerged agent PR for it, as recent-failures.md shows the agent).
    `allowed` is None when the change ticked off no task that was open before (it may have split
    a task or added tasks), which this check cannot judge.
    """
    done = ticked_task(before_text, after_text)
    if not done:
        return None, ("The change ticked off no task that was open before it (it may have split a "
                      "task into smaller ones or added tasks). Task choice was not checked.")
    failures = {}
    for p in prs:
        if isinstance(p, dict) and p.get("state") == "CLOSED" and not p.get("mergedAt"):
            key = pr_key(p)
            if key:
                failures[key] = failures.get(key, 0) + 1
    lines = [f"The change ticked off: {done}"]
    allowed = True
    for task in open_tasks(before_text):
        if task == done:
            break
        if CLAIMED in task:
            lines.append(f"- passed over (claimed by a Claude session, as the rules require): {task}")
            continue
        n = failures.get(task_key(task), 0)
        if n >= FAILURES_BEFORE_ESCALATION:
            lines.append(f"- passed over, allowed (failed {n} times): {task}")
        else:
            allowed = False
            lines.append(f"- passed over, NOT allowed (failed {n} times, fewer than "
                         f"{FAILURES_BEFORE_ESCALATION}): {task}")
    if len(lines) == 1:
        lines.append("It was the first open task.")
    lines.append("Task choice allowed by the rules: " + ("yes" if allowed else "no"))
    return allowed, "\n".join(lines)


def labels(pr):
    return {l.get("name") for l in pr.get("labels") or [] if isinstance(l, dict)}


def pr_key(pr):
    # The last marker counts: publish.sh appends it after the agent-written PR text, which could
    # contain a forged one.
    keys = MARKER.findall(pr.get("body") or "")
    return keys[-1] if keys else None


def parse_time(s):
    try:
        return datetime.datetime.fromisoformat(str(s).replace("Z", "+00:00"))
    except ValueError:
        return None


def decide(backlog_text, prs, has_key, cap, now=None):
    now = now or datetime.datetime.now(datetime.timezone.utc)
    task = first_open_task(backlog_text)
    if not task or not has_key or cap <= 0:
        return "deepseek", task or ""
    key = task_key(task)
    mine = [p for p in prs if isinstance(p, dict) and pr_key(p) == key]
    deepseek_failures = sum(
        1 for p in mine
        if p.get("state") == "CLOSED" and not p.get("mergedAt")
        and not labels(p) & {"claude", "conflict"})
    claude_tried = any("claude" in labels(p) for p in mine)
    day_ago = now - datetime.timedelta(hours=24)
    recent_claude = sum(
        1 for p in prs
        if isinstance(p, dict) and "claude" in labels(p)
        and (parse_time(p.get("createdAt")) or now) >= day_ago)
    if deepseek_failures >= FAILURES_BEFORE_ESCALATION and not claude_tried and recent_claude < cap:
        return "claude", task
    return "deepseek", task


def read_prs(path):
    try:
        with open(path, encoding="utf-8") as f:
            prs = json.load(f)
    except (OSError, ValueError):
        return []
    return prs if isinstance(prs, list) else []


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    k = sub.add_parser("key")
    k.add_argument("text")
    t = sub.add_parser("ticked")
    t.add_argument("--before", required=True)
    t.add_argument("--after", required=True)
    c = sub.add_parser("choice")
    c.add_argument("--before", required=True)
    c.add_argument("--after", required=True)
    c.add_argument("--prs", required=True)
    d = sub.add_parser("decide")
    d.add_argument("--backlog", required=True)
    d.add_argument("--prs", required=True)
    d.add_argument("--cap", type=int, default=3)
    d.add_argument("--has-key", default="false")
    args = ap.parse_args(argv)

    if args.cmd == "key":
        print(task_key(args.text))
        return 0
    if args.cmd in ("ticked", "choice"):
        texts = []
        for path in (args.before, args.after):
            try:
                with open(path, encoding="utf-8") as f:
                    texts.append(f.read())
            except OSError:
                texts.append("")
        if args.cmd == "ticked":
            task = ticked_task(*texts)
            if task:
                print(task)
        else:
            print(task_choice(*texts, read_prs(args.prs))[1])
        return 0
    try:
        with open(args.backlog, encoding="utf-8") as f:
            backlog = f.read()
    except OSError:
        backlog = ""
    prs = read_prs(args.prs)
    mode, task = decide(backlog, prs, args.has_key == "true", args.cap)
    task = task.replace("\n", " ")[:500]
    lines = f"mode={mode}\ntask={task}\n"
    sys.stdout.write(lines)
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as f:
            f.write(lines)
    return 0


if __name__ == "__main__":
    sys.exit(main())
