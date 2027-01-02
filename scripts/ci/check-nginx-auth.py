#!/usr/bin/env python3
"""Every location in nginx/arcana-devops.conf must ask for a login, refuse, or redirect.

Exceptions are listed in PUBLIC with the reason. A new path without a login fails until somebody
writes down why it may be open.   check-nginx-auth.py [--selftest]
"""
import re
import sys

CONF = "nginx/arcana-devops.conf"
PUBLIC = {
    "/jenkins/wsagents/": "build agents connect here with their own secret",
    "/jenkins/jnlpJars/": "agent program, the same file for everybody",
    "/jenkins/tcpSlaveAgentListener/": "agents ask for the connection settings",
    "/jenkins/github-webhook/": "GitHub sends events here",
    "/jenkins/administrativeMonitor/": "Jenkins tests its own reverse proxy",
}


def locations(text):
    """(path, body) of each location; comments are dropped so they cannot satisfy a rule."""
    lines = [re.sub(r"(^|\s)#.*", "", line) for line in text.split("\n")]
    found, i = [], 0
    while i < len(lines):
        head = re.match(r"\s*location\s+(.+?)\s*\{", lines[i])
        if head:
            depth, body = 0, []
            while i < len(lines):
                depth += lines[i].count("{") - lines[i].count("}")
                body.append(lines[i])
                if depth <= 0:
                    break
                i += 1
            found.append((head.group(1).split()[-1], "\n".join(body)))
        i += 1
    return found


def problems(text):
    found = locations(text)
    if not found:
        return ["no location found: nothing was checked"]
    bad = []
    for path, body in found:
        login = re.search(r"[\s{]auth_request\s+/", body)
        answers = re.search(r"[\s{]return\s+(30[1278]|40[134])\b", body)
        internal = re.search(r"[\s{]internal\s*;", body)
        if not (login or answers or internal or path in PUBLIC):
            bad.append(f"{path} has no login")
    return bad


def selftest():
    good = "location /a/ {\n  auth_request /x;\n  proxy_pass http://b;\n}\n"
    cases = [
        ("login", good, 0),
        ("refused", "location /a/ {\n  return 403;\n}", 0),
        ("open", "location /nexus/service/ {\n  proxy_pass http://b;\n}", 1),
        ("login only in a comment", "location /a/ {\n  # auth_request /x;\n  proxy_pass http://b;\n}", 1),
        ("auth_request off", "location /a/ {\n  auth_request off;\n  proxy_pass http://b;\n}", 1),
        ("open after a good one", good + "location = /b {\n  proxy_pass http://b;\n}", 1),
        ("one line", "location /a/ { proxy_pass http://b; }", 1),
        ("empty file", "", 1),
    ]
    wrong = [name for name, text, want in cases if len(problems(text)) != want]
    print(f"selftest: {len(cases) - len(wrong)}/{len(cases)}", *wrong)
    return not wrong


if __name__ == "__main__":
    if "--selftest" in sys.argv:
        sys.exit(0 if selftest() else 1)
    with open(CONF, encoding="utf-8") as conf:
        content = conf.read()
    bad = problems(content)
    print("\n".join(bad) or f"{len(locations(content))} locations, each has a login, a refusal or a written reason")
    sys.exit(1 if bad else 0)
