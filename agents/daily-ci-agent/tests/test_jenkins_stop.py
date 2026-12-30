#!/usr/bin/env python3
"""python3 agents/daily-ci-agent/tests/test_jenkins_stop.py"""
import importlib.util, json, os, re, shutil, subprocess, sys, tempfile, unittest
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
S = os.path.join(HERE, "..", "scripts")
sys.dont_write_bytecode = True


def load(name, file):
    l = SourceFileLoader(name, os.path.join(S, file))
    m = importlib.util.module_from_spec(importlib.util.spec_from_loader(name, l))
    l.exec_module(m)
    return m


js, guard = load("jenkins_stop", "jenkins-stop"), load("guard", "guard-jenkins.py")
LOG754 = open(os.path.join(HERE, "springboot-main-754.txt")).read()   # the real log, up to the moment it was stopped
DEAD = ("[Pipeline] lock\nTrying to acquire lock on [Resource: ci-heavy-build]\nLock acquired on [Resource: ci-heavy-build]\n"
        "Still waiting to schedule task\nRunning on Jenkins in /w\n+ cargo test\nResuming build after Jenkins restart\n")
ME, H = "job/springboot-app-pipeline-mb/job/PR-613/10/", 3600


def ask(branch="PR-613", building=True, log=DEAD, waiting=frozenset(), idle=30, seen=True, size=None):
    s = {"size": len(log) if size is None else size, "at": 0} if seen else None
    return js.decide(branch, building, log, waiting, ME, s, idle * H)


class Decide(unittest.TestCase):
    def test_a_really_dead_build_may_be_stopped(self):
        self.assertTrue(ask()[0], ask()[1])

    def test_springboot_main_754_is_not_stopped(self):
        self.assertFalse(ask(branch="main", log=LOG754, waiting={ME})[0])

    # Each rule alone must hold: everything else says "dead".
    def test_main_and_release_branches(self):
        for b in ("main", "master", "release%2F1.2", "release-1.2"):
            self.assertIn("never stopped", ask(branch=b)[1])

    def test_the_log_of_754_alone_is_enough(self):
        ok, why = ask(log=LOG754)
        self.assertFalse(ok)
        self.assertIn("asks for a lock", why)

    def test_the_waiting_list_alone_is_enough(self):
        self.assertIn("waits for a lock", ask(waiting={ME})[1])

    def test_unreadable_waiting_list(self):
        self.assertIn("could not be read", ask(waiting=None)[1])

    def test_second_lock_and_executor(self):
        self.assertFalse(ask(log=DEAD + "Trying to acquire lock on [Resource: ci-kind-global]\n")[0])
        self.assertIn("executor", ask(log=DEAD + "Still waiting to schedule task\n")[1])

    def test_silence(self):
        self.assertIn("less than", ask(idle=js.HOURS - 1)[1])
        self.assertIn("first look", ask(seen=False)[1])
        self.assertIn("first look", ask(size=5)[1])
        self.assertFalse(ask(building=False)[0])
        self.assertFalse(ask(log="")[0])


class WaitingList(unittest.TestCase):
    def pages(self, *pages):
        def fetch(path, data):
            return json.dumps(pages[json.loads(data)["page"] - 1])
        return js.waiting_builds(fetch)

    def page(self, urls, total, pages):
        return {"items": [{"requestedByUrl": u} for u in urls], "total": total, "pages": pages}

    def test_reads_every_page(self):
        self.assertEqual(self.pages(self.page(["a", "b"], 3, 2), self.page(["c"], 3, 2)), {"a", "b", "c"})
        self.assertEqual(self.pages(self.page([], 0, 1)), set())

    def test_incomplete_or_broken_is_none(self):
        self.assertIsNone(self.pages(self.page(["a", "b"], 3, 1)))
        self.assertIsNone(self.pages(self.page(["a", "b"], 4, 2), self.page(["a", "b"], 4, 2)))
        self.assertIsNone(js.waiting_builds(lambda p, d: "<html>login</html>"))
        self.assertIsNone(self.pages({"items": []}))


class Guard(unittest.TestCase):
    def bash(self, c):
        return guard.denied("Bash", {"command": c})

    def test_the_real_command_of_12_30_is_blocked(self):
        self.assertTrue(self.bash('source /tmp/agent.env\ncurl -fsS -u "$JENKINS_USER:$JENKINS_TOKEN" -X POST '
                                  '"http://jenkins:8080/jenkins/job/springboot-app-pipeline-mb/job/main/754/stop" -w "HTTP"'))

    def test_other_ways(self):
        for p in ("job/x/1/term", "job/x/1/kill", "scriptText", "safeRestart", "quietDown", "queue/cancelItem?id=3", "job/x/disable"):
            self.assertTrue(self.bash("curl -X POST http://jenkins:8080/jenkins/" + p), p)
        self.assertTrue(guard.denied("Write", {"file_path": "/tmp/s.sh", "content": "curl $JENKINS/job/a/1/stop"}))

    def test_normal_work_is_not_blocked(self):
        for c in ("jenkins-stop rust-app-pipeline-mb/PR-374 6", "docker stop x; docker exec jenkins ls",
                  "curl http://jenkins:8080/jenkins/job/x/build", "curl http://jenkins:8080/jenkins/job/x/3/consoleText",
                  "sed -n 1,9p jenkins/scripts/a.sh", "curl -X POST http://other/stop"):
            self.assertIsNone(self.bash(c), c)
        self.assertIsNone(guard.denied("Write", {"file_path": "/data/ci-reports/r.md", "content": "jenkins /stop"}))

    def test_as_a_hook(self):
        def run(text):
            return subprocess.run([sys.executable, os.path.join(S, "guard-jenkins.py")], input=text, text=True, capture_output=True).returncode
        self.assertEqual(run(json.dumps({"tool_name": "Bash", "tool_input": {"command": "curl $J/job/a/1/stop"}})), 2)
        self.assertEqual(run(json.dumps({"tool_name": "Bash", "tool_input": {"command": "ls"}})), 0)
        self.assertEqual(run("not json"), 2)


class StartCheck(unittest.TestCase):
    """daily-run.sh starts the agent only when the guard is there and really blocks."""
    def guarded(self, change):
        run = open(os.path.join(S, "daily-run.sh")).read()
        block = run[run.index("GUARDED=yes"):run.index("[ -x \"$CLAUDE_BIN\" ]")]
        block += re.search(r"^AGENT_TOOLS=.*?^fi$", run, re.M | re.S).group(0)
        with tempfile.TemporaryDirectory() as t:
            tools = os.path.join(t, "tools")
            shutil.copytree(S, tools)
            change(tools)
            env = dict(os.environ, AGENT_TOOLS=tools, REPORT_DATE="d", REPORT_PATH=os.path.join(t, "r.md"))
            out = subprocess.run(["bash", "-euo", "pipefail", "-c", block + '\necho "guarded=$GUARDED"'], env=env, text=True, capture_output=True)
            report = open(env["REPORT_PATH"]).read() if os.path.exists(env["REPORT_PATH"]) else ""
        return "guarded=yes" in out.stdout, "Needs human review: 1" in report

    def test_start_check(self):
        self.assertEqual(self.guarded(lambda d: None), (True, False))
        for f in ("guard-jenkins.py", "jenkins-stop", "agent-settings.json"):
            self.assertEqual(self.guarded(lambda d: os.remove(os.path.join(d, f))), (False, True), f)
        self.assertEqual(self.guarded(lambda d: open(os.path.join(d, "guard-jenkins.py"), "w").close()), (False, True))


class MailAfterCrash(unittest.TestCase):
    """An agent that crashes or runs out of time still leaves a report, and the mail part is reached."""
    def run_tail(self, agent):
        run = open(os.path.join(S, "daily-run.sh")).read()
        part = run[run.index("PROMPT_CONTENT="):run.index("# ── Release orchestration")]
        part = re.sub(r"timeout --kill-after=60 10800 /usr/sbin/runuser.*?\"\$PROMPT_CONTENT\"", lambda m: agent, part, flags=re.S)
        part = re.sub(r"python3 - \"\$NEED\".*?\nPY\n", lambda m: 'echo "MAIL need=$NEED"\n', part, flags=re.S)
        with tempfile.TemporaryDirectory() as t:
            env = dict(os.environ, GUARDED="yes", REPORT_DATE="d", REPORT_PATH=os.path.join(t, "r.md"), PROMPT_FILE="/dev/null")
            return subprocess.run(["bash", "-euo", "pipefail", "-c", part], env=env, text=True, capture_output=True).stdout

    def test_mail(self):
        for agent in ("(exit 1)", "(exit 124)", "true"):
            self.assertIn("MAIL need=1", self.run_tail(agent), agent)
        self.assertNotIn("MAIL", self.run_tail('echo "- Needs human review: 0" > "$REPORT_PATH"'))


class CannotRun(unittest.TestCase):
    """No Claude CLI, no login, no instructions: a report and a mail, and the agent is not started."""
    def test_reasons(self):
        run = open(os.path.join(S, "daily-run.sh")).read()
        part = run[run.index("# When the agent cannot run"):run.index("# ── Release orchestration")]
        part = re.sub(r"^AGENT_ENV=.*?^echo \"  tokens written.*?$", "", part, flags=re.S | re.M)
        part = re.sub(r"timeout --kill-after=60 10800 /usr/sbin/runuser.*?\"\$PROMPT_CONTENT\"", lambda m: "echo AGENT STARTED", part, flags=re.S)
        part = re.sub(r"python3 - \"\$NEED\".*?\nPY\n", lambda m: 'echo "MAIL need=$NEED"\n', part, flags=re.S)
        for gone, says in ((None, None), ("cli", "CLI is missing"), ("prompt", "instructions are missing"), ("login", "not signed in")):
            with tempfile.TemporaryDirectory() as t:
                f = {k: os.path.join(t, k) for k in ("cli", "prompt", "login")}
                for k, v in f.items():
                    if k != gone:
                        open(v, "w").close()
                        os.chmod(v, 0o755)
                env = dict(os.environ, AGENT_TOOLS=S, REPORT_DATE="d", REPORT_PATH=os.path.join(t, "r.md"), CLAUDE_BIN=f["cli"],
                           PROMPT_FILE=f["prompt"], CLAUDE_LOGIN=f["login"], GH_TOKEN="", CLAUDE_CODE_OAUTH_TOKEN="")
                r = subprocess.run(["bash", "-euo", "pipefail", "-c", part], env=env, text=True, capture_output=True)
                self.assertEqual("AGENT STARTED" in r.stdout, gone is None, r.stdout + r.stderr)
                self.assertIn("MAIL need=1", r.stdout, r.stderr)
                if says:
                    self.assertIn(says, open(env["REPORT_PATH"]).read())


if __name__ == "__main__":
    unittest.main()
