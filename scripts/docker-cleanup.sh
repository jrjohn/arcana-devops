#!/bin/bash
# Docker Cleanup Script — daily cleanup of images, cache, volumes
# Cron: 0 3,12 * * * /data/devops/scripts/docker-cleanup.sh
LOG="/data/devops/logs/docker-cleanup.log"

# Log rotation (keep last 500 lines)
if [ -f "$LOG" ] && [ "$(wc -l < "$LOG")" -gt 500 ]; then
  tail -200 "$LOG" > "${LOG}.tmp" && mv "${LOG}.tmp" "$LOG"
fi

usage=$(df /data --output=pcent | tail -1 | tr -d " %")
echo "=== $(date) === /data at ${usage}% ===" >> "$LOG"

# The registry is NOT cleaned here (steps 1 and 2, removed 2027-01-02).
# `registry garbage-collect` of 2.8.3 deletes parts that OCI indexes still need. The running registry
# remembers them as present, so the next push skips them too: every app image could be listed but not
# downloaded (0 bytes). Deleting old build tags goes by digest, and a version tag shares its digest
# with a build tag. Clean the registry only after an upgrade that is proven on a copy.

# 3. Remove images that no container uses and whose tag was last set more than 24 hours ago.
# Not `docker image prune -a --filter until=…`: with the containerd image store it uses the age of the
# NAME. A fixed tag such as node-app:1.0.0 was first set long ago, so a minutes-old image was removed
# before its build could push it (nodejs main #658, 2026-12-29).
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

remove_old_images() {
    local used now ref id tagged age
    # Keep what a container uses by ID, and also the name it was created from: the name may belong to
    # another image by now, but recreating the container needs it. docker leaves out ":latest".
    used=$(docker ps -aq | xargs -r docker inspect -f '{{.Image}}{{"\n"}}{{.Config.Image}}{{"\n"}}{{.Config.Image}}:latest')
    now=$(date +%s)
    docker images --format '{{.Repository}}:{{.Tag}}' | grep -v '<none>' | while read -r ref; do
        read -r id tagged < <(docker image inspect -f '{{.ID}} {{.Metadata.LastTagTime.Unix}}' "$ref" 2>/dev/null)
        [ -n "$id" ] || continue
        grep -qxF -e "$id" -e "$ref" <<< "$used" && continue
        # Unknown time (or the zero time, which is negative): keep the image.
        [[ "$tagged" =~ ^[1-9][0-9]*$ ]] || continue
        age=$(( (now - tagged) / 3600 ))
        [ "$age" -ge "${KEEP_HOURS:-24}" ] || continue
        # No -f: docker itself refuses while a container uses the image.
        docker rmi "$ref" >/dev/null 2>&1 && echo "  removed $ref (tag set ${age}h ago)"
    done
    docker image prune -f --filter 'until=24h'
}
echo "[3] Removing unused images..." >> "$LOG"
downloads_quiet || echo "  a download is still running, cleaning anyway" >> "$LOG"
remove_old_images >> "$LOG" 2>&1

# 4. Prune build cache
echo "[4] Pruning build cache..." >> "$LOG"
docker builder prune -a -f >> "$LOG" 2>&1

# 5. Prune unused volumes
echo "[5] Pruning unused volumes..." >> "$LOG"
docker volume prune -f >> "$LOG" 2>&1

after=$(df /data --output=pcent | tail -1 | tr -d " %")
echo "=== Done: ${usage}% -> ${after}% ===" >> "$LOG"
