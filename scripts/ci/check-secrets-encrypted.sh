#!/usr/bin/env bash
# 防呆:secrets/ 下每個 *.env.enc 的每一行(sops metadata 除外)都必須是 KEY=ENC[...]
# (例外:空值 KEY= 。sops 不加密空字串,裡面沒有資料;空行轉成的 __SOPS_LINE_n= 就是這種。)
# 也擋 secrets/ 下出現非 .env.enc / targets.tsv 的檔案(例如誤放的明文 .env)。
# CI(.github/workflows/secrets-guard.yml)與 pre-commit 共用:
#   ln -s ../../scripts/ci/check-secrets-encrypted.sh .git/hooks/pre-commit
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
fail=0
while IFS= read -r f; do
  case "$f" in
    secrets/*/targets.tsv) continue ;;
    secrets/*.env.enc) ;;
    *) echo "::error file=$f::secrets/ 下只允許 *.env.enc 與 targets.tsv"; fail=1; continue ;;
  esac
  grep -q '^sops_version=' "$f" || { echo "::error file=$f::沒有 sops metadata,不是 sops 加密檔"; fail=1; }
  bad=$(grep -vnE '^sops_[a-z0-9_]+=|^[A-Za-z_][A-Za-z0-9_]*=(ENC\[|$)' "$f" | cut -d: -f1 | tr '\n' ' ' || true)
  [[ -z "$bad" ]] || { echo "::error file=$f::第 $bad 行沒有加密(缺 ENC[ 前綴)"; fail=1; }
done < <(git ls-files --cached --others --exclude-standard -- secrets/)
[[ $fail -eq 0 ]] && echo "secrets/ 檢查通過"
exit $fail
