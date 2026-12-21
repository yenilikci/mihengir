"""Coverage checks for the hosted corpus matrix."""

import unittest

import shards


class Coverage(unittest.TestCase):
    def test_incomplete_or_duplicate_assignments_fail(self):
        plan = shards.plan()
        shards.validate(plan)
        for broken in ([], plan[:-1], plan + plan[:1], [plan[0]] * 6,
                       [dict(plan[0], tests=[])] + plan[1:]):
            with self.assertRaises(ValueError):
                shards.validate(broken)

    def test_unassigned_ignored_test_fails(self):
        with self.assertRaises(ValueError):
            shards.validate(shards.plan(), shards.inventory() + ["future_test"])

    def test_gate(self):
        complete = {row["id"]: "ok" for row in shards.plan()}
        self.assertTrue(shards.passed("success", "true", "success", complete))
        self.assertTrue(shards.passed("success", "false", "skipped", {}))
        for status in ("failure", "cancelled", "skipped"):
            self.assertFalse(shards.passed("success", "true", status, complete))
        complete.popitem()
        self.assertFalse(shards.passed("success", "true", "success", complete))


if __name__ == "__main__":
    unittest.main()
