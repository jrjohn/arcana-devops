#!/usr/bin/env bash
# 逐一解密 secrets/<host>/ 下列在 targets.tsv 的檔,和線上檔比 sha256。
# 全部相同才 exit 0。不印任何內容。用法:sudo scripts/host/secrets-verify.sh
source "$(dirname "$0")/secrets-lib.sh"
[[ $EUID -eq 0 ]] || { echo "要用 sudo 跑(金鑰在 /root)" >&2; exit 2; }
fail=0
for n in $(secrets_names); do
  t=$(secrets_target "$n")
  if ! got=$(secrets_decrypt_to_stdout "$n" | sha256sum | cut -d" " -f1); then
    echo "FAIL $n 解密失敗"; fail=1; continue
  fi
  if [[ ! -f "$t" ]]; then echo "FAIL $n 線上檔不存在 $t"; fail=1; continue; fi
  want=$(sha256sum < "$t" | cut -d' ' -f1)
  if [[ "$got" == "$want" ]]; then echo "OK   $n  $t"; else echo "DIFF $n  $t"; fail=1; fi
done
[[ $fail -eq 0 ]] && echo "全部一致" || echo "有不一致"
exit $fail
