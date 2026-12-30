#!/usr/bin/env python3
"""PreToolUse hook: the agent may stop a Jenkins build only through `jenkins-stop`, and never restarts Jenkins.

It reads the text of the command, so it catches a slip, not a determined attempt to get around it. The
real limit would be a Jenkins account without the right to stop builds.
"""
import json, re, sys

BAD = re.compile(
    r"/(stop|term|kill|doStop|doTerm|doKill|cancelItem|cancelQueue|script|scriptText|safeRestart|restart|safeExit|exit"
    r"|quietDown|doDisable|disable|doDelete)(?=[\s\"'?/;|&)\\]|$)", re.I)
JENKINS = re.compile(r"jenkins|/job/", re.I)


def denied(tool, args):
    text = str(args.get("command") or "") if tool == "Bash" else str(args.get("content") or args.get("new_string") or "")
    if not JENKINS.search(text):
        return None
    if tool != "Bash" and str(args.get("file_path", "")).endswith((".md", "Jenkinsfile")):
        return None
    hit = BAD.search(text)
    return hit and hit.group(0)


if __name__ == "__main__":
    try:
        d = json.load(sys.stdin)
        hit = denied(d.get("tool_name"), d.get("tool_input") or {})
    except Exception as e:
        hit = "unreadable call (%s)" % type(e).__name__
    if hit:
        print("Blocked: %s. Stop a build only with `jenkins-stop <job>/<branch> <number>`; it checks first whether "
              "the build is only waiting. Do not restart, disable or script Jenkins: write what you saw, with the "
              "evidence, under '## Needs human review'." % hit, file=sys.stderr)
        sys.exit(2)
