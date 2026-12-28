#!/bin/bash
# Docker Cleanup Script — daily cleanup of images, registry, cache, volumes
# Cron: 0 3 * * * /data/devops/scripts/docker-cleanup.sh
LOG="/data/devops/logs/docker-cleanup.log"
REGISTRY="http://localhost:5000"
ACCEPT="Accept: application/vnd.oci.image.index.v1+json"
KEEP_BUILDS=3

# Log rotation (keep last 500 lines)
if [ -f "$LOG" ] && [ "$(wc -l < "$LOG")" -gt 500 ]; then
  tail -200 "$LOG" > "${LOG}.tmp" && mv "${LOG}.tmp" "$LOG"
fi

usage=$(df /data --output=pcent | tail -1 | tr -d " %")
echo "=== $(date) === /data at ${usage}% ===" >> "$LOG"

# 1. Clean old registry tags (keep version + latest N build tags)
echo "[1] Cleaning old registry tags..." >> "$LOG"
for repo in $(curl -s $REGISTRY/v2/_catalog | python3 -c "import sys,json; [print(r) for r in json.load(sys.stdin).get('repositories',[])]" 2>/dev/null); do
  tags=$(curl -s $REGISTRY/v2/$repo/tags/list | python3 -c "
import sys, json
data = json.load(sys.stdin)
for t in (data.get('tags') or []):
    print(t)
" 2>/dev/null)

  [ -z "$tags" ] && continue

  build_tags=()
  while IFS= read -r tag; do
    [[ "$tag" == build-* ]] && build_tags+=("$tag")
  done <<< "$tags"

  [ ${#build_tags[@]} -le $KEEP_BUILDS ] && continue

  sorted=($(printf '%s\n' "${build_tags[@]}" | sort -t'-' -k2 -n))
  total=${#sorted[@]}
  del_build=("${sorted[@]:0:$((total-KEEP_BUILDS))}")

  for tag in "${del_build[@]}"; do
    digest=$(curl -s -I -H "$ACCEPT" "$REGISTRY/v2/$repo/manifests/$tag" 2>/dev/null | grep -i "Docker-Content-Digest" | tr -d '\r' | awk '{print $2}')
    if [ -n "$digest" ]; then
      curl -s -o /dev/null -X DELETE "$REGISTRY/v2/$repo/manifests/$digest"
      echo "  DEL $repo:$tag" >> "$LOG"
    fi
  done
done

# 2. Registry garbage collection (remove unreferenced blobs)
# ⚠ --delete-untagged strips the child manifests of buildx OCI INDEXES (the
# attestation/provenance children have no tag of their own), turning `latest`
# into a dangling index whose pulls 404 (2026-06-07: silently broke arch-qube
# across all pipelines the day after a rebuild). RULE: any image pushed to this
# registry must be a SINGLE manifest, not an index — build with
# `--provenance=false --sbom=false` (see arcana-arch-qube/build-and-push.sh).
# Single manifests are immune; their layers are referenced by the tagged manifest.
echo "[2] Registry garbage collection..." >> "$LOG"
docker exec registry bin/registry garbage-collect /etc/docker/registry/config.yml --delete-untagged >> "$LOG" 2>&1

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
