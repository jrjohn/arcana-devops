#!/usr/bin/env bash
# secrets-*.sh 共用函式。由其他腳本 source,不直接執行。
#
# 為什麼要轉換:sops 的 dotenv 格式會「丟掉空行」,而且「註解照明文保存」。
# 線上 .env 的註解裡曾有被註解掉的連線字串(含密碼),所以註解也必須加密。
# 作法:加密前把每一個空行/註解行改成  __SOPS_LINE_<行號>=<原文> ,值就會被加密;
# 解密後再還原成原文。這樣 git 裡除了 sops 自己的 metadata,每一行都是 ENC[...]。
set -euo pipefail

SOPS_BIN="${SOPS_BIN:-/usr/local/bin/sops}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SECRETS_HOST="${SECRETS_HOST:-bluesea}"
SECRETS_DIR="$REPO_ROOT/secrets/$SECRETS_HOST"
export SOPS_AGE_KEY_FILE="${SOPS_AGE_KEY_FILE:-/root/.config/sops/age/keys.txt}"

# 名稱 → 線上路徑
secrets_target() {
  awk -F'\t' -v n="$1" '!/^#/ && $1==n {print $2; f=1} END{exit !f}' "$SECRETS_DIR/targets.tsv"
}
secrets_names() { awk -F'\t' '!/^#/ && NF>=2 {print $1}' "$SECRETS_DIR/targets.tsv"; }

# stdin 明文 → stdout 可交給 sops 的 dotenv(空行/註解變成 __SOPS_LINE_n=)
secrets_wrap() {
  awk '{ if ($0 ~ /^[[:space:]]*$/ || $0 ~ /^[[:space:]]*#/) printf "__SOPS_LINE_%05d=%s\n", NR, $0; else print }'
}
# 反向
secrets_unwrap() { sed -E 's/^__SOPS_LINE_[0-9]{5}=//'; }

# 解密 <name> 到 stdout(還原成原檔位元組)
secrets_decrypt_to_stdout() {
  local enc="$SECRETS_DIR/$1.env.enc"
  [[ -f "$enc" ]] || { echo "找不到 $enc" >&2; return 1; }
  "$SOPS_BIN" decrypt --input-type dotenv --output-type dotenv "$enc" | secrets_unwrap
}
