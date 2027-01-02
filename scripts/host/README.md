# Host-level CI substrate defenses (bluesea)

These run on the bluesea **host** (not in containers — they must keep working
when /data is 100% full or docker itself is wedged). Synced from the live host
2026-06-05; this directory is the source of truth going forward.

| file | install path | cadence | role |
|---|---|---|---|
| `ci-watchdog.sh` | `/usr/local/bin/` | cron */15 | self-heal + SendGrid alert (Jenkins offline, agent dead, disk pressure, SonarQube ES read-only) |
| `ci-disk-gc.sh` | `/usr/local/bin/` | cron */20 | age-based (>6h) `*:build-N` image GC + stale `arcana-ci-*` test-container reaper + idle CI network reaper; waits while a docker download runs |
| `ci-remediate.sh` | `/usr/local/bin/` | on demand (watchdog) | remediation actions: prune-disk, online-builtin, restart-sonarqube, … |
| `jenkins-auto-upgrade.sh` | `/usr/local/bin/` | cron 1st Sunday 04:00 | Jenkins core + plugin upgrade, verified by a real build, automatic rollback (see below) |
| `cron.d/*` | `/etc/cron.d/` | — | cron definitions for the above |

Install/update:

```bash
sudo cp scripts/host/ci-*.sh scripts/host/jenkins-auto-upgrade.sh /usr/local/bin/ && sudo chmod +x /usr/local/bin/ci-*.sh /usr/local/bin/jenkins-auto-upgrade.sh
sudo cp scripts/host/cron.d/* /etc/cron.d/
```

## Disk-pressure defense layers (post 2026-06-04 incident)

`/data` filling to 100% corrupts docker network state (kafka lost its endpoint
→ workflow Data Index froze → zombie RUNNING instances). Layers, inner to outer:

1. **ci-disk-gc** (*/20 min): removes `*:build-N` images older than 6 h — age,
   not count, is the safe criterion (multibranch jobs share one tag space, so
   keep-N-highest deleted in-progress PR builds).
2. **docker-cleanup.sh** (03:00 and 12:00 daily, `scripts/`): images no container uses and whose
   tag is older than 24 h, builder cache, volumes. It does not touch the registry: its garbage
   collection removed parts of images that were still tagged (2027-01-02).
3. **ci-watchdog** (*/15 min): at ≥88 % runs `ci-remediate.sh prune-disk`; at
   ≥95 % **pre-prune** sends a SendGrid alert immediately (added 2026-06-05 —
   the old post-prune-only condition stayed silent through three 100 % spikes).

These buy time; they do not add capacity. Sustained build-storm peaks reaching
~96 % mean /data needs to grow.

## Monthly Jenkins upgrade (2026-10-01)

The controller image is built from `jenkins/Dockerfile` (`FROM jenkins/jenkins:lts-jdk25`) and only
moves when someone rebuilds it — it once sat 4 months behind with open security advisories.
`jenkins-auto-upgrade.sh` runs on the first Sunday of each month:

check (core vs base image, pending plugins; nothing new -> exit) -> backup home (minus workspace) to
`/data/backup/jenkins-home-pre-upgrade.tgz` + tag running image `devops-jenkins:rollback` -> build
`devops-jenkins:candidate` -> wait for idle, then quietDown (max 90 min, else skip; quietDown first would
pause running pipelines and never become idle) -> deploy + all plugin
updates + safeRestart -> verify: no failed/inactive plugins, no security warnings, agents back,
`vue-app-pipeline-mb/main` green. Any failure restores image + home and restarts.

Result: one `[jenkins-upgrade]` issue per run (closed on success, open on rollback/failure).
Log: `/var/log/jenkins-auto-upgrade.log`. Test: `UPGRADE_DRY=1` (report only), `FORCE=1` (run even if
up to date), `FORCE=1 FORCE_FAIL=1` (exercise rollback). Replaces the retired `plugin-update-bot.sh`.

## Jenkins job seeding (resurrection trap)

`init/create-jobs.groovy` re-imports every `jobs/*.xml` at **every Jenkins
boot** (creates any job that doesn't exist). Therefore:

- deleting a job in the UI is NOT durable — also delete its `jobs/*.xml` (both
  in this repo and in the deployed `/data/devops/jobs/`), or it resurrects on
  the next restart (2026-06-04: a stale deployed jobs dir resurrected all 15
  retired legacy single-branch pipelines).
- `jobs/` here holds only the 14 active `-mb` multibranch seeds; keep the
  deployed dir in sync with it.

Retired legacy seeds live on the host at `/data/devops/jobs-retired-20260605/`.

## CI network address-pool defense (2026-08-08 incident)

Each multibranch/compose build creates a network that grabs a **full /16**, and
Docker's default pool is only `172.17.0.0/16`–`172.31.0.0/16` (~15 nets). Idle
per-branch/`arcana-ci-*` nets that leak on aborted runs accumulate until the pool
is exhausted — a build then dies at `docker compose build` with
`all predefined address pools have been fully subnetted` (node-app PR-102 held a
release a full day; code + deps were fine, proven by a local build).

Fix lives in **`ci-disk-gc.sh`** as an *age-based* reaper (>2h, 0-container,
CI-named nets only) — **not** a blanket `docker network prune -f`, which races
in-flight compose builds (2026-05-29 killed rust main #11). The old
"idle nets are metadata-only" assumption was wrong: they cost address-pool space,
not disk. Optional robustness (needs a `dockerd` restart): set
`default-address-pools` with `size: 24` in `daemon.json` so each net takes a /24
(256 per /16) instead of a /16.
