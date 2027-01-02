#!/usr/bin/env bash
# Nightly fleet security sweep (safe-qube). Writes one JSON per scan to
#   /data/safe-qube/nightly/<YYYY-MM-DD>/{source,image,history}-<name>.json
# which `ci-health --safe-qube` loads into gh-traffic-db for the Grafana "Safe Qube" dashboard.
#   source  : the latest main-branch report each Jenkins pipeline already produced (no rescan)
#   image   : every app image at its newest build-N tag (OS / library CVEs). Pulled by docker first and
#             read through the docker socket.
#   history : full git history of every public repo (secrets committed then deleted)
# A scan that did not happen is a line in missing.txt, and finished.txt is written last. The daily
# health check is red when there is a line or when finished.txt is not there: "not scanned" is not "clean".
set -uo pipefail
VER="${SAFE_QUBE_VERSION:-$(tr -d '[:space:]' < "$(dirname "${BASH_SOURCE[0]}")/../../tools/safe-qube.version")}"
[ -n "$VER" ] || { echo "no safe-qube version"; exit 1; }
IMG="arcana.boo/arcana/safe-qube:$VER"
DAY=$(date +%F); OUT=/data/safe-qube/nightly/$DAY; REPOS=/data2/safe-qube/repos
mkdir -p "$OUT" "$REPOS"
rm -f "$OUT/finished.txt"; : > "$OUT/missing.txt"
miss() { echo "$1"; echo "$1" >> "$OUT/missing.txt"; }
JC=$(cat /etc/ci-jenkins-cred); J=http://localhost:8080/jenkins/job
docker pull -q "$IMG" >/dev/null || { echo "$IMG not pullable"; exit 1; }

# source: repo name -> Jenkins multibranch job
declare -A JOB=(
  [arcana-cloud-rust]=rust-app-pipeline-mb [arcana-android]=android-app-pipeline-mb [arcana-angular]=angular-app-pipeline-mb
  [arcana-cloud-go]=go-app-pipeline-mb [arcana-cloud-nodejs]=node-app-pipeline-mb [arcana-cloud-python]=python-app-pipeline-mb
  [arcana-cloud-springboot]=springboot-app-pipeline-mb [arcana-desktop-rust]=desktop-rust-app-pipeline-mb
  [arcana-embedded-esp32]=esp32-app-pipeline-mb [arcana-embedded-stm32]=stm32-app-pipeline-mb
  [arcana-harmonyos]=harmonyos-app-pipeline-mb [arcana-react]=react-app-pipeline-mb [arcana-vue]=vue-app-pipeline-mb
  [arcana-ios]=ios-app-mb
)
for r in "${!JOB[@]}"; do
  printf 'user = "%s"\n' "$JC" | curl -sgf -K - "$J/${JOB[$r]}/job/main/lastCompletedBuild/artifact/safe-qube-reports/safe-qube.json" \
    -o "$OUT/source-$r.json" || miss "source $r: no report on main"
done

# image: app images at their release tag
images=$(curl -s localhost:5000/v2/_catalog?n=500 | python3 -c "import sys,json;print(' '.join(x for x in json.load(sys.stdin)['repositories'] if x.startswith('arcana/') and x.endswith('-app')))")
[ -n "$images" ] || miss "image: the registry lists no app image"
for i in $images; do
  n=${i#arcana/}
  tag=$(curl -s "localhost:5000/v2/$i/tags/list" | python3 -c "import sys,json;t=[x for x in json.load(sys.stdin).get('tags') or [] if x.startswith('build-') and x[6:].isdigit()];print(max(t,key=lambda x:int(x[6:])) if t else '')")
  [ -n "$tag" ] || { miss "image $n: no build-N tag"; continue; }
  ref="localhost:5000/$i:$tag"
  docker pull -q "$ref" >/dev/null || { miss "image $n: pull failed"; continue; }
  docker run --rm --entrypoint sh --user 0 -v /var/run/docker.sock:/var/run/docker.sock -v "$OUT:/out" "$IMG" -c \
    "safe-qube image $ref --format json -o /tmp/r >/dev/null 2>&1; cp /tmp/r/safe-qube.json /out/image-$n.json" \
    || miss "image $n: scan failed"
done

# history: full clones of public repos (fetch to keep them current)
for r in "${!JOB[@]}"; do
  code=$(curl -s -o /dev/null -w '%{http_code}' "https://github.com/jrjohn/$r")
  [ "$code" = 404 ] && { echo "history $r: not public, skipped"; continue; }
  [ "$code" = 200 ] || { miss "history $r: GitHub answered $code"; continue; }
  docker run --rm --entrypoint sh --user 0 -v "$REPOS:/repos" -v "$OUT:/out" "$IMG" -c "
    set -e; cd /repos
    if [ -d $r/.git ]; then git -C $r fetch -q --all && git -C $r reset -q --hard origin/HEAD; else git clone -q https://github.com/jrjohn/$r; fi
    git config --global --add safe.directory /repos/$r
    safe-qube history /repos/$r --format json -o /tmp/r >/dev/null 2>&1; cp /tmp/r/safe-qube.json /out/history-$r.json" \
    || miss "history $r: scan failed"
done
date +%FT%T > "$OUT/finished.txt"
echo "$(ls "$OUT" | grep -c '\.json$') reports, $(wc -l < "$OUT/missing.txt") missing"
