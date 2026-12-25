"""The publishing scripts against a fake `gh`. Needs bash and jq.

    python3 -I .github/scripts/tests/test_scripts.py
"""

import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

TESTS = pathlib.Path(__file__).resolve().parent
SCRIPTS = TESTS.parent
SHA = "a" * 40
OLD = "b" * 40
KEY = "c" * 64


def release(number, draft=False):
    return {"id": number, "tag_name": f"catalog-{number}", "draft": draft, "html_url": f"https://x/{number}"}


def catalog(number):
    return {"catalog.json": json.dumps({"number": number, "commit": OLD}), "catalog.json.sig": "00\n"}


class Case(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dir = pathlib.Path(temp.name)
        bin_dir = self.dir / "bin"
        bin_dir.mkdir()
        self.program(bin_dir / "gh", f'exec "{sys.executable}" -I "{TESTS}/fake_gh.py" "$@"')
        # publish-catalog.sh waits for GitHub between its attempts.
        self.program(bin_dir / "sleep", "exit 0")
        self.state = {
            "calls": [],
            "errors": [],
            "releases": [],
            "tags": [],
            "assets": [],
            "answers": {},
            "downloads": {},
            "digest": None,
        }
        self.env = {
            "PATH": f"{bin_dir}{os.pathsep}{os.environ['PATH']}",
            "FAKE_GH_STATE": str(self.dir / "state.json"),
            "GH_TOKEN": "none",
            "GITHUB_REPOSITORY": "o/r",
            "GITHUB_SHA": SHA,
            "GITHUB_REF": "refs/heads/main",
            "GITHUB_STEP_SUMMARY": str(self.dir / "summary.md"),
        }

    @staticmethod
    def program(path, line):
        path.write_text(f"#!/bin/sh\n{line}\n")
        path.chmod(0o755)

    def run_script(self, name, *args, cwd=None, **env):
        (self.dir / "state.json").write_text(json.dumps(self.state))
        ran = subprocess.run(
            ["bash", str(SCRIPTS / name), *args],
            cwd=cwd or self.dir,
            env=self.env | env,
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.state = json.loads((self.dir / "state.json").read_text())
        return ran

    def fails(self, ran, text):
        self.assertNotEqual(ran.returncode, 0, ran.stdout)
        self.assertIn(text, ran.stderr)

    def passes(self, ran):
        self.assertEqual(ran.returncode, 0, ran.stderr)


class PreviousCatalog(Case):
    def previous(self, mode):
        return self.run_script("previous-catalog.sh", str(self.dir / "previous"), mode)

    def test_api_error(self):
        self.state["errors"] = ["releases"]
        for mode in ("any", "first", "later"):
            self.fails(self.previous(mode), "did not list the releases")

    def test_no_release(self):
        ran = self.previous("any")
        self.passes(ran)
        self.assertEqual(ran.stdout, "previous=none\nnumber=0\ncommit=\n")
        self.passes(self.previous("first"))
        self.fails(self.previous("later"), "there is no published catalog")

    def test_draft_only(self):
        self.state["releases"] = [release(1, draft=True)]
        ran = self.previous("any")
        self.passes(ran)
        self.assertIn("number=0\n", ran.stdout)
        self.fails(self.previous("first"), "not the first catalog")
        self.fails(self.previous("later"), "there is no published catalog")

    def test_ten_is_after_nine(self):
        self.state["releases"] = [release(9), release(10), release(11, draft=True)]
        self.state["downloads"] = {"catalog-9": catalog(9), "catalog-10": catalog(10)}
        ran = self.previous("later")
        self.passes(ran)
        self.assertIn(f"number=10\ncommit={OLD}\n", ran.stdout)

    def test_wrong_number_inside(self):
        self.state["releases"] = [release(10)]
        self.state["downloads"] = {"catalog-10": catalog(9)}
        self.fails(self.previous("later"), "holds catalog number 9")


class Publish(Case):
    def publish(self):
        dist = self.dir / "dist"
        dist.mkdir()
        (dist / "catalog.json").write_text('{"number":2}\n')
        (dist / "catalog.json.sig").write_text("00\n")
        return self.run_script("publish-catalog.sh", str(dist), "2", "1")

    def called(self, *words):
        return any(all(w in call for w in words) for call in self.state["calls"])

    def test_publishes(self):
        self.passes(self.publish())
        self.assertTrue(self.called("PATCH"))

    def test_digest_mismatch(self):
        self.state["digest"] = "sha256:" + "0" * 64
        self.fails(self.publish(), "does not hold exactly the files")
        self.assertFalse(self.called("PATCH"))

    def test_existing_tag(self):
        self.state["tags"] = ["refs/tags/catalog-2"]
        self.fails(self.publish(), "the tag catalog-2 exists already")
        self.assertFalse(self.called("release", "create"))


class Settings(Case):
    def setUp(self):
        super().setUp()
        (self.dir / "keys").mkdir()
        (self.dir / "keys/catalog.pub").write_text(KEY + "\n")
        self.environment = {
            "protection_rules": [{"type": "required_reviewers", "reviewers": [{"type": "User"}]}],
            "deployment_branch_policy": {"protected_branches": False, "custom_branch_policies": True},
            "can_admins_bypass": False,
        }
        self.branches = [{"name": "main", "type": "branch"}]

    def check(self, **env):
        self.state["answers"] = {
            "environments/catalog": self.environment,
            "environments/catalog/deployment-branch-policies": {
                "total_count": len(self.branches),
                "branch_policies": self.branches,
            },
        }
        env = {"EM_APPS_PUBKEY": KEY, "PUBLISH_MODE": "first"} | env
        return self.run_script("check-settings.sh", **env)

    def test_good(self):
        ran = self.check(PREVIOUS_PUBKEY="d" * 64)
        self.passes(ran)
        self.assertEqual(ran.stdout, f"go=true\npubkey={KEY}\n")

    def test_wrong_branch_policy(self):
        main = {"name": "main", "type": "branch"}
        for branches in (
            [],
            [{"name": "dev", "type": "branch"}],
            [{"name": "main", "type": "tag"}],
            [{"name": "main"}],
            [main, {"name": "*", "type": "branch"}],
        ):
            self.branches = branches
            self.fails(self.check(), "exactly one branch rule")

    def test_protected_branches_instead(self):
        self.environment["deployment_branch_policy"] = {"protected_branches": True, "custom_branch_policies": False}
        self.fails(self.check(), "must allow only main")

    def test_admin_bypass(self):
        self.environment["can_admins_bypass"] = True
        self.fails(self.check(), "can bypass")
        del self.environment["can_admins_bypass"]
        self.fails(self.check(), "cannot see it")

    def test_branch_rules_unreadable(self):
        self.state["errors"] = ["environments/catalog/deployment-branch-policies"]
        self.fails(self.check(), "may not be allowed to see them")

    def test_previous_pubkey_form(self):
        for bad in ("D" * 64, "d" * 63, "d" * 64 + "\nx"):
            self.fails(self.check(PREVIOUS_PUBKEY=bad), "previous_pubkey")


class Commit(Case):
    def check(self, main, status="ahead"):
        self.state["answers"] = {
            "git/ref/heads/main": {"object": {"sha": main}},
            f"compare/{OLD}...{SHA}": {"status": status},
        }
        return self.run_script("check-commit.sh", OLD)

    def test_current(self):
        self.passes(self.check(SHA))

    def test_moved_main(self):
        self.fails(self.check("e" * 40), "start a new run")

    def test_behind_the_previous_catalog(self):
        self.fails(self.check(SHA, "diverged"), "does not follow")


if __name__ == "__main__":
    unittest.main()
