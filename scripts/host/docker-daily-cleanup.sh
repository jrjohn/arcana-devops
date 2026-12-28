#!/usr/bin/env bash
# Daily Docker cleanup on bluesea (cron 04:00). Removes only things that are rebuilt or re-pulled on
# demand. Never `docker image prune -a`: scheduled jobs' images are "unused" between runs and were
# once deleted that way (memory: mac-docker-deep-clean-kills-scheduled-images).
#   1. all build cache not in use              (rebuilt on next build; the first build of the day is
#      slower. "until=24h" and "--max-used-space" both freed 0 B on 2026-12-04)
#   2. dangling images, and <none>-tagged images older than 7 days not used by a container
#   3. localhost:5000/arcana/*:build-N except the newest N per repo (all still in the registry)
#   4. *_pr-<n>-test:latest older than 24h and not used by any container (rebuilt per PR build)
#   5. safe-qube images other than the version CI pins and the nightly sweep uses
# Usage: docker-daily-cleanup.sh [--dry-run]
set -uo pipefail
DRY=0; [ "${1:-}" = "--dry-run" ] && DRY=1
rmi() { if [ $DRY = 1 ]; then echo "would rmi $1"; else docker rmi "$1" >/dev/null 2>&1 && echo "rmi $1"; fi; }
before=$(df -h /data | awk 'NR==2{print $5" used, "$4" free"}')
used=$(docker ps -a --format '{{.Image}}')
in_use() { echo "$used" | grep -qxF "$1"; }

# Pruning makes containerd collect garbage, and that removes layers another build is still downloading:
# "rename .../ingest/...: no such file or directory" (2026-12: 10 of 13 failed downloads fell into the
# minutes of ci-disk-gc). So wait for a quiet moment: no download wrote anything for 20 seconds.
# Returns 1 if there is none within DOWNLOAD_WAIT seconds (default 600).
INGEST="${INGEST:-/data/containerd/io.containerd.content.v1.content/ingest}"
downloads_quiet() {
    local end=$(( $(date +%s) + ${DOWNLOAD_WAIT:-600} )) recent
    while :; do
        recent=$(find "$INGEST" -name data -newermt '-20 seconds' 2>/dev/null | head -1)
        [ -z "$recent" ] && return 0
        [ "$(date +%s)" -ge "$end" ] && return 1
        sleep 5
    done
}

if [ $DRY = 0 ]; then
  downloads_quiet || echo "a download is still running after ${DOWNLOAD_WAIT:-600} s, cleaning anyway"
  docker builder prune -f 2>&1 | tail -1
  docker image prune -f 2>&1 | tail -1
fi
docker images --format '{{.ID}} {{.Repository}}:{{.Tag}}' | awk '$2 ~ /:<none>$/' | while read -r id ref; do
  created=$(docker image inspect -f '{{.Created}}' "$id" 2>/dev/null | cut -c1-19)
  age=$(( $(date +%s) - $(date -d "$created" +%s 2>/dev/null || date +%s) ))
  [ "$age" -gt 604800 ] && ! echo "$used" | grep -q "$id" && rmi "$id"
done

# 3. old build-N tags: keep the newest per repository
docker images --format '{{.Repository}} {{.Tag}}' | awk '$1 ~ /^localhost:5000\/arcana\// && $2 ~ /^build-[0-9]+$/' \
  | sort -k1,1 -k2,2V | awk '{a[$1]=a[$1]" "$2} END{for(k in a){n=split(a[k],t," "); for(i=1;i<n;i++) print k":"t[i]}}' \
  | while read -r ref; do in_use "$ref" || rmi "$ref"; done

# 4. stale per-PR test images
now=$(date +%s)
docker images --format '{{.Repository}}:{{.Tag}}|{{.CreatedAt}}' | grep -E '_pr-[0-9]+-test:latest\|' \
  | while IFS='|' read -r ref created; do
      age=$(( now - $(date -d "${created% *}" +%s 2>/dev/null || echo "$now") ))
      [ "$age" -gt 86400 ] && ! in_use "$ref" && rmi "$ref"
    done

# 5. safe-qube: keep the CI-pinned version (fleet main) and the one of the nightly sweep
keep=$(tr -d '[:space:]' < /data/devops/tools/safe-qube.version)
pinned=$(curl -sf https://raw.githubusercontent.com/jrjohn/arcana-cloud-rust/main/tools/safe-qube.version | tr -d '[:space:]')
docker images --format '{{.Repository}}:{{.Tag}}' | grep -E '/arcana/safe-qube:' | while read -r ref; do
  v=${ref##*:}
  [ "$v" = "$keep" ] || [ "$v" = "$pinned" ] || in_use "$ref" || rmi "$ref"
done

echo "docker-daily-cleanup: /data $before -> $(df -h /data | awk 'NR==2{print $5" used, "$4" free"}')"
