#!/usr/bin/env bash
# Write the Jenkins secrets from .env into jenkins/secrets/, one file per secret.
# Jenkins (JCasC, SECRETS=/run/secrets/jenkins) reads them from there. They must not be environment
# variables of the container: every build on the controller inherits those, also builds of pull requests.
# Usage: scripts/host/jenkins-secrets-from-env.sh [project folder]   (then restart Jenkins)
set -euo pipefail
cd "${1:-$(dirname "$0")/../..}"
NAMES="JENKINS_ADMIN_PASSWORD GITHUB_TOKEN SONARQUBE_TOKEN ANDROID_KEYSTORE_B64 ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD ANDROID_STORE_PASSWORD GOOGLE_PLAY_KEY_B64"
umask 077
mkdir -p jenkins/secrets
for n in $NAMES; do
  v=$(sed -n "s/^$n=//p" .env | tail -1)
  # as compose reads it: no quotes around the value, no comment behind it
  case "$v" in
    \"*) v=${v#\"}; v=${v%%\"*} ;;
    \'*) v=${v#\'}; v=${v%%\'*} ;;
    *) v=$(printf '%s' "$v" | sed -E 's/(^|[[:space:]]+)#.*$//; s/[[:space:]]+$//') ;;
  esac
  if [ -z "$v" ]; then
    [ "$n" != JENKINS_ADMIN_PASSWORD ] || { echo "set JENKINS_ADMIN_PASSWORD in .env" >&2; exit 1; }
    echo "$n: not set in .env, skipped"; continue
  fi
  printf '%s' "$v" > "jenkins/secrets/$n"
  chmod 600 "jenkins/secrets/$n"
  echo "$n: written"
done
