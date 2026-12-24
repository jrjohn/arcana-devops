# spec-publisher

把 `arcana-ai-bpm` main 上 `docs/specs/<slug>/` 的每一次提交,發佈成文件中心(BookStack)的一個版本。
正本永遠是 git;文件中心只能讀和留言。

- 書架 = 專案、書 = slug、頁 = SRS / SDD / TEST-CASES / UIUX / PR-NOTES / TEST-REPORT / PM-REVIEW。
- 一頁的版本數 = main 上碰過那個檔案的提交數,所以重跑不會多出版本。
- 《產品總規格》:把每份 SRS 依 `docs/specs/product-map.json` 的分區合成一本,含需求 → 設計 → 測試案例的追溯表;內容有變的頁才寫新版本。
- SRS / SDD / TEST-CASES 每一版附一份 Word(照 `app-requirements-skill` 的範本排版)。逐行核對過才上傳。

```bash
rust-script spec-publisher.rs            # 補上缺的版本
rust-script spec-publisher.rs --check    # 只讀:和 git 逐頁核對
rust-script --test spec-publisher.rs     # 測試
```

## 安裝在 Mac(launchd 讀不到 ~/Documents,所以要複製一份)

```bash
cp spec-publisher.rs ~/bin/
C=~/Library/Application\ Support/spec-publisher/converter; mkdir -p "$C"
cp -R <arcana-skills>/app-requirements-skill/{md-to-docx.js,package.json,package-lock.json,node_modules} "$C/"
cp com.jrjohn.spec-publisher.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.jrjohn.spec-publisher.plist
```

權杖在鑰匙圈 `arcana-boo-bookstack-api`。每 10 分鐘看一次 main,有新提交才發佈;連續失敗 1 小時寄信。

## 主機端(bluesea)

- `docker-compose.bookstack.yml`,只綁 `127.0.0.1:6875`;祕密在 `/data/bookstack/.env`(0600)。
- 登入:nginx `auth_request` + authelia OIDC。authelia 必須用 `server.address: tcp://0.0.0.0:9091/authelia`,
  而且 nginx 的 `/authelia/` 轉送**不能**去掉前綴,否則 OIDC issuer 對不上。
