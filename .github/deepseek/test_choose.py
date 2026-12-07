"""Offline tests for choose.py."""

import datetime
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import choose  # noqa: E402

BACKLOG = """# Agent backlog

## HTML

- [x] Done thing.
- [ ] `template`: template contents as a separate document fragment, the "in template" insertion
  mode and the template stack.
- [ ] Fragment parsing.
"""
TASK = "`template`: template contents as a separate document fragment, the \"in template\" insertion"
NOW = datetime.datetime(2026, 12, 5, 20, 0, tzinfo=datetime.timezone.utc)


def pr(state, merged=False, claude=False, task=TASK, created="2026-12-05T19:00:00Z"):
    labels = [{"name": "deepseek"}] + ([{"name": "claude"}] if claude else [])
    body = "text\n<!-- agent-task: %s -->\n" % choose.task_key(task) if task else "no marker"
    return {"state": state, "mergedAt": "2026-12-05T19:30:00Z" if merged else None,
            "labels": labels, "body": body, "createdAt": created}


class ChooseTest(unittest.TestCase):
    def decide(self, prs, has_key=True, cap=3):
        return choose.decide(BACKLOG, prs, has_key, cap, now=NOW)

    def test_first_open_task_and_key(self):
        self.assertEqual(choose.first_open_task(BACKLOG), TASK)
        self.assertEqual(choose.task_key("- [ ]  " + TASK + "  "), choose.task_key(TASK))
        self.assertEqual(len(choose.task_key(TASK)), 16)

    def test_claimed_tasks_are_skipped(self):
        backlog = BACKLOG.replace("- [ ] `template`", "- [ ] (claimed: claude) `template`")
        self.assertEqual(choose.first_open_task(backlog), "Fragment parsing.")

    def test_two_deepseek_failures_escalate(self):
        self.assertEqual(self.decide([pr("CLOSED"), pr("CLOSED")]), ("claude", TASK))

    def test_one_failure_or_merged_does_not(self):
        self.assertEqual(self.decide([pr("CLOSED")])[0], "deepseek")
        self.assertEqual(self.decide([pr("CLOSED"), pr("MERGED", merged=True)])[0], "deepseek")
        self.assertEqual(self.decide([pr("CLOSED"), pr("OPEN")])[0], "deepseek")

    def test_closes_for_a_conflict_with_main_do_not_count(self):
        conflict = pr("CLOSED")
        conflict["labels"].append({"name": "conflict"})
        self.assertEqual(self.decide([conflict, pr("CLOSED")])[0], "deepseek")
        self.assertEqual(self.decide([conflict, pr("CLOSED"), pr("CLOSED")])[0], "claude")

    def test_failures_for_other_tasks_do_not_count(self):
        other = [pr("CLOSED", task="Fragment parsing."), pr("CLOSED", task=None)]
        self.assertEqual(self.decide(other + [pr("CLOSED")])[0], "deepseek")

    def test_claude_tries_a_task_only_once(self):
        prs = [pr("CLOSED"), pr("CLOSED"), pr("CLOSED", claude=True)]
        self.assertEqual(self.decide(prs)[0], "deepseek")

    def test_no_key_or_cap_reached(self):
        prs = [pr("CLOSED"), pr("CLOSED")]
        self.assertEqual(self.decide(prs, has_key=False)[0], "deepseek")
        self.assertEqual(self.decide(prs, cap=0)[0], "deepseek")
        busy = [pr("MERGED", merged=True, claude=True, task="x%d" % i) for i in range(3)]
        self.assertEqual(self.decide(prs + busy, cap=3)[0], "deepseek")
        old = [pr("MERGED", merged=True, claude=True, task="y%d" % i,
                  created="2026-12-03T10:00:00Z") for i in range(3)]
        self.assertEqual(self.decide(prs + old, cap=3)[0], "claude")

    def test_forged_marker_in_agent_text_is_ignored(self):
        forged = pr("CLOSED", task="Fragment parsing.")
        forged["body"] = "<!-- agent-task: %s -->\n" % choose.task_key(TASK) + forged["body"]
        self.assertEqual(self.decide([forged, pr("CLOSED")])[0], "deepseek")

    def test_ticked_task_is_the_one_the_change_checked(self):
        # The agent skipped the first task and did the second one.
        after = BACKLOG.replace("- [ ] Fragment parsing.", "- [x] Fragment parsing.\n  Done: yes.")
        self.assertEqual(choose.ticked_task(BACKLOG, after), "Fragment parsing.")
        first = BACKLOG.replace("- [ ] `template`", "- [X] `template`")
        self.assertEqual(choose.ticked_task(BACKLOG, first), TASK)
        self.assertEqual(choose.task_key(choose.ticked_task(BACKLOG, first)),
                         choose.task_key(choose.first_open_task(BACKLOG)))

    def test_no_ticked_task(self):
        self.assertIsNone(choose.ticked_task(BACKLOG, BACKLOG))
        self.assertIsNone(choose.ticked_task(BACKLOG, ""))
        # A task that was already done before does not count.
        self.assertIsNone(choose.ticked_task(BACKLOG, BACKLOG + "\n- [x] Done thing.\n"))
        # Rewording the line while ticking it is not a match.
        self.assertIsNone(choose.ticked_task(BACKLOG, BACKLOG.replace(
            "- [ ] Fragment parsing.", "- [x] Fragment parsing, all of it.")))

    def test_task_choice_first_task(self):
        after = BACKLOG.replace("- [ ] `template`", "- [x] `template`")
        allowed, text = choose.task_choice(BACKLOG, after, [])
        self.assertTrue(allowed)
        self.assertIn("first open task", text)

    def test_task_choice_skip_after_two_failures_is_allowed(self):
        after = BACKLOG.replace("- [ ] Fragment parsing.", "- [x] Fragment parsing.")
        allowed, text = choose.task_choice(BACKLOG, after, [pr("CLOSED"), pr("CLOSED", claude=True)])
        self.assertTrue(allowed)
        self.assertIn("allowed (failed 2 times)", text)
        self.assertTrue(text.endswith("yes"))

    def test_task_choice_skip_without_two_failures_is_not(self):
        after = BACKLOG.replace("- [ ] Fragment parsing.", "- [x] Fragment parsing.")
        for prs in ([], [pr("CLOSED")], [pr("CLOSED"), pr("OPEN")],
                    [pr("CLOSED"), pr("CLOSED", merged=True)],
                    [pr("CLOSED"), pr("CLOSED", task="Fragment parsing.")]):
            allowed, text = choose.task_choice(BACKLOG, after, prs)
            self.assertFalse(allowed, prs)
            self.assertIn("NOT allowed", text)

    def test_task_choice_claimed_tasks_may_be_passed_over(self):
        before = BACKLOG.replace("insertion\n  mode", "insertion (claimed: claude)\n  mode")
        after = before.replace("- [ ] Fragment parsing.", "- [x] Fragment parsing.")
        self.assertTrue(choose.task_choice(before, after, [])[0])

    def test_task_choice_without_a_ticked_task_is_not_judged(self):
        self.assertIsNone(choose.task_choice(BACKLOG, BACKLOG, [])[0])

    def test_bad_input_is_harmless(self):
        self.assertEqual(choose.decide("", [], True, 3, now=NOW), ("deepseek", ""))
        self.assertEqual(self.decide(["junk", {"labels": "x"}, {}])[0], "deepseek")


if __name__ == "__main__":
    unittest.main()
