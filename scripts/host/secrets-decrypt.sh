#!/usr/bin/env bash
# 解密 secrets/<host>/<name>.env.enc,和線上檔比對;加 --apply 才替換。
# 用法:sudo scripts/host/secrets-decrypt.sh <name> [--apply]
#   不加 --apply:只報告「相同 / 不同」,不改任何檔案,不印內容。
#   加 --apply  :舊檔備份到 /root/env-backups/<name>.<時間>,新檔保留原擁有者與 600,
#                 用同目錄暫存檔 + mv 原子替換。
source "$(dirname "$0")/secrets-lib.sh"
name="${1:-}"; apply="${2:-}"
[[ -n "$name" && ( -z "$apply" || "$apply" == --apply ) ]] || { echo "用法:$0 <name> [--apply]" >&2; exit 2; }
[[ $EUID -eq 0 ]] || { echo "要用 sudo 跑(金鑰在 /root)" >&2; exit 2; }
target=$(secrets_target "$name") || { echo "$name:targets.tsv 沒有這個名稱" >&2; exit 2; }

umask 077
tmp=$(mktemp "$(dirname "$target")/.secrets-decrypt.XXXXXX")
trap 'rm -f "$tmp"' EXIT
secrets_decrypt_to_stdout "$name" > "$tmp"
new=$(sha256sum < "$tmp" | cut -d' ' -f1)

if [[ -f "$target" ]]; then
  old=$(sha256sum < "$target" | cut -d' ' -f1)
  if [[ "$old" == "$new" ]]; then echo "$name:與線上相同($target),不需替換"; exit 0; fi
  echo "$name:與線上不同($target)"
  owner=$(stat -c '%u:%g' "$target")
else
  echo "$name:線上檔不存在($target)"
  owner=$(stat -c '%u:%g' "$(dirname "$target")")
fi

if [[ "$apply" != --apply ]]; then echo "(預覽模式,未替換;要替換請加 --apply)"; exit 1; fi

if [[ -f "$target" ]]; then
  mkdir -p /root/env-backups && chmod 700 /root/env-backups
  bak="/root/env-backups/$name.$(date +%Y%m%d-%H%M%S)"
  cp -p "$target" "$bak"
  echo "舊檔備份:$bak"
fi
chown "$owner" "$tmp"
chmod 600 "$tmp"
mv -f "$tmp" "$target"
trap - EXIT
echo "$name:已替換 $target(owner $owner, 600)"
