#!/usr/bin/env bash
# Nightly fleet security sweep (safe-qube). Writes one JSON per scan to
#   /data/safe-qube/nightly/<YYYY-MM-DD>/{source,image,history,dast}-<name>.json
# which `ci-health --safe-qube` loads into gh-traffic-db for the Grafana "Safe Qube" dashboard.
#   source  : the latest main-branch report each Jenkins pipeline already produced (no rescan)
#   image   : every app image at its newest build-N tag (OS / library CVEs). Pulled by docker first and
#             read through the docker socket: some shared base layers are gone from the registry
#             (1.0.0 tags are stale; trivy's remote fetch fails on them, docker has them cached).
#   history : full git history of every public repo (secrets committed then deleted)
#   dast    : the newest main-branch DAST report (ZAP + cross-account authz) for services that run one
set -uo pipefail
VER="${SAFE_QUBE_VERSION:-$(tr -d '[:space:]' < "$(dirname "${BASH_SOURCE[0]}")/../../tools/safe-qube.version")}"
[ -n "$VER" ] || { echo "no safe-qube version"; exit 1; }
IMG="arcana.boo/arcana/safe-qube:$VER"
DAY=$(date +%F); OUT=/data/safe-qube/nightly/$DAY; REPOS=/data2/safe-qube/repos
mkdir -p "$OUT" "$REPOS"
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
    -o "$OUT/source-$r.json" || echo "source $r: no report on main"
done

# dast: newest main build that archived a DAST report (aborted/early-failed builds have none,
# so walk back instead of trusting lastCompletedBuild)
for r in arcana-cloud-rust arcana-cloud-springboot; do
  n=$(curl -sgf -u "$JC" "$J/${JOB[$r]}/job/main/api/json?tree=builds[number,artifacts[relativePath]]{0,30}" | python3 -c "
import sys,json
b=[x['number'] for x in json.load(sys.stdin)['builds'] if any(a['relativePath']=='safe-qube-dast-reports/safe-qube.json' for a in x['artifacts'])]
print(b[0] if b else '')")
  [ -n "$n" ] || { echo "dast $r: no DAST report in the last 30 main builds"; continue; }
  curl -sgf -u "$JC" "$J/${JOB[$r]}/job/main/$n/artifact/safe-qube-dast-reports/safe-qube.json" \
    -o "$OUT/dast-$r.json" || echo "dast $r: download failed (build $n)"
done

# image: app images at their release tag
for i in $(curl -s localhost:5000/v2/_catalog?n=500 | python3 -c "import sys,json;print(' '.join(x for x in json.load(sys.stdin)['repositories'] if x.startswith('arcana/') and x.endswith('-app')))"); do
  n=${i#arcana/}
  tag=$(curl -s "localhost:5000/v2/$i/tags/list" | python3 -c "import sys,json;t=[x for x in json.load(sys.stdin).get('tags') or [] if x.startswith('build-') and x[6:].isdigit()];print(max(t,key=lambda x:int(x[6:])) if t else '')")
  [ -n "$tag" ] || { echo "image $n: no build-N tag"; continue; }
  ref="localhost:5000/$i:$tag"
  docker pull -q "$ref" >/dev/null || { echo "image $n: pull failed"; continue; }
  docker run --rm --entrypoint sh --user 0 -v /var/run/docker.sock:/var/run/docker.sock -v "$OUT:/out" "$IMG" -c \
    "safe-qube image $ref --format json -o /tmp/r >/dev/null 2>&1; cp /tmp/r/safe-qube.json /out/image-$n.json" \
    || echo "image $n failed"
done

# history: full clones of public repos (fetch to keep them current)
for r in "${!JOB[@]}"; do
  [ "$(curl -s -o /dev/null -w '%{http_code}' https://github.com/jrjohn/$r)" = 200 ] || { echo "history $r: not public, skipped"; continue; }
  docker run --rm --entrypoint sh --user 0 -v "$REPOS:/repos" -v "$OUT:/out" "$IMG" -c "
    set -e; cd /repos
    if [ -d $r/.git ]; then git -C $r fetch -q --all && git -C $r reset -q --hard origin/HEAD; else git clone -q https://github.com/jrjohn/$r; fi
    git config --global --add safe.directory /repos/$r
    safe-qube history /repos/$r --format json -o /tmp/r >/dev/null 2>&1; cp /tmp/r/safe-qube.json /out/history-$r.json" \
    || echo "history $r failed"
done
ls "$OUT" | wc -l
