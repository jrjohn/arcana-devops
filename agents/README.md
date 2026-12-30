# bluesea agent files under version control

These files run on bluesea but used to exist **only** there (no git history). They are kept
here so a rebuild of the host does not lose them and every change has a commit.

| Repo path | Live path on bluesea | What it is |
|---|---|---|
| `daily-ci-agent/prompts/daily.md` | `/data/projects/daily-ci-agent/prompts/daily.md` (bind-mounted read-only into the `daily-ci-agent` container) | The daily CI remediation agent's instructions (09:00 run) |
| `daily-ci-agent/scripts/daily-run.sh` | `/data/projects/daily-ci-agent/scripts/daily-run.sh` (**single-file** bind mount into the container as `/usr/local/bin/daily-run.sh`) | Cron wrapper that runs the agent (3 h limit), writes a placeholder report when the agent wrote none, mails John. Secrets come from the environment, never argv. **After copying a new version, recreate the `daily-ci-agent` container**: a single-file bind mount keeps the old inode. |
| `daily-ci-agent/scripts/jenkins-stop`, `guard-jenkins.py`, `agent-settings.json` | `/data/projects/daily-ci-agent/scripts/` (mounted read-only as `/opt/agent`: add `- /data/projects/daily-ci-agent/scripts:/opt/agent:ro` to the volumes in `docker-compose.ci-agent.yml`, then recreate the container) | The only way for the agent to stop a Jenkins build, and the hook that blocks the direct way. `daily-run.sh` does not start the agent without them. Tests: `python3 agents/daily-ci-agent/tests/test_jenkins_stop.py` |
| `claude-agents-workflow/weekly-rebuild-agent.sh` | `/data/projects/claude-agents-workflow/weekly-rebuild-agent.sh` (rocky crontab, Sunday 04:00) | Rebuilds `daily-ci-agent` and `agent-task-node` with the latest Claude CLI, rolling back on failure |

**Deploy a change:** edit here, merge, then copy to the live path, e.g.

```bash
scp agents/daily-ci-agent/prompts/daily.md bluesea:/tmp/daily.md && \
  ssh bluesea 'sudo cp -p /data/projects/daily-ci-agent/prompts/daily.md{,.bak-$(date +%m%d%H%M)} && sudo install -m 644 /tmp/daily.md /data/projects/daily-ci-agent/prompts/daily.md'
```

**After every recreation of the `daily-ci-agent` container** (first seen on 2026-12-30):

1. `/var/log/daily-run.log` starts empty, because it is not on a volume. Save it before and put it back after;
   `ci-watchdog.sh` reads the time of the last good run from it.
   ```bash
   docker exec daily-ci-agent cat /var/log/daily-run.log > /tmp/daily-run.log          # before
   docker exec -i daily-ci-agent sh -c 'cat >> /var/log/daily-run.log' < /tmp/daily-run.log   # after
   ```
2. `pgsearchd` (search in old conversations) does not start with the container: the entrypoint does not find `crs` in its
   `PATH`. `ci-watchdog.sh` starts it within 15 minutes; check with `docker exec daily-ci-agent pgrep -af "crs pgsearchd"`.
3. The schedule is part of the image. Check that it is there and that cron runs:
   `docker exec daily-ci-agent sh -c 'grep daily-run /etc/cron.d/daily-ci-agent; pgrep -a cron'`.

No secrets belong in these files: tokens are read from environment variables at run time.
