#!/usr/bin/env bash
# 在主機上把線上明文檔加密成 secrets/<host>/<name>.env.enc(明文不離開主機)。
# 用法:sudo scripts/host/secrets-encrypt.sh <name>|--all
# 加密後會立刻解回來比 sha256,不一致就不寫檔。
source "$(dirname "$0")/secrets-lib.sh"
[[ $# -eq 1 ]] || { echo "用法:$0 <name>|--all" >&2; exit 2; }
names=$([[ "$1" == --all ]] && secrets_names || echo "$1")
umask 077
for n in $names; do
  src=$(secrets_target "$n") || { echo "$n:targets.tsv 沒有這個名稱" >&2; exit 2; }
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  secrets_wrap < "$src" \
    | "$SOPS_BIN" --config "$REPO_ROOT/.sops.yaml" encrypt --filename-override "secrets/$SECRETS_HOST/$n.env.enc" \
        --input-type dotenv --output-type dotenv /dev/stdin > "$tmp"
  want=$(sha256sum < "$src" | cut -d' ' -f1)
  got=$("$SOPS_BIN" decrypt --input-type dotenv --output-type dotenv "$tmp" | secrets_unwrap | sha256sum | cut -d' ' -f1)
  [[ "$want" == "$got" ]] || { echo "$n:來回不一致,不寫檔" >&2; exit 1; }
  install -m 644 "$tmp" "$SECRETS_DIR/$n.env.enc"
  rm -f "$tmp"; trap - EXIT
  echo "$n:已加密(sha256 來回一致)"
done
