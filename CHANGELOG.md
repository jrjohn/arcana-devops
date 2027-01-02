# Changelog

## [1.15.3](https://github.com/jrjohn/arcana-devops/compare/v1.15.2...v1.15.3) (2027-01-02)


### Bug Fixes

* **ci-health:** a vanished file is no red line ([#202](https://github.com/jrjohn/arcana-devops/issues/202)) ([601f415](https://github.com/jrjohn/arcana-devops/commit/601f415f975f159ff8707647547d087fdef0ae6d))

## [1.15.2](https://github.com/jrjohn/arcana-devops/compare/v1.15.1...v1.15.2) (2027-01-02)


### Bug Fixes

* **host:** bring ci-remediate.sh and ci-watchdog.sh up to the installed versions ([#201](https://github.com/jrjohn/arcana-devops/issues/201)) ([7d47d5a](https://github.com/jrjohn/arcana-devops/commit/7d47d5a01dd1efd8039a30d9d596d848bbac8fff))

## [1.15.1](https://github.com/jrjohn/arcana-devops/compare/v1.15.0...v1.15.1) (2027-01-02)


### Bug Fixes

* **nginx:** do not serve the Nexus API and repositories from outside ([#199](https://github.com/jrjohn/arcana-devops/issues/199)) ([f12210c](https://github.com/jrjohn/arcana-devops/commit/f12210cdd8d3092c5078af658338591a99e40c19))

## [1.15.0](https://github.com/jrjohn/arcana-devops/compare/v1.14.1...v1.15.0) (2027-01-02)


### Features

* **ci-health:** download every part of the images in the registry ([#196](https://github.com/jrjohn/arcana-devops/issues/196)) ([27da176](https://github.com/jrjohn/arcana-devops/commit/27da176050e5a94ac5f182530b810edcc14e065c))

## [1.14.1](https://github.com/jrjohn/arcana-devops/compare/v1.14.0...v1.14.1) (2027-01-02)


### Bug Fixes

* stop cleaning the registry, and a scan that did not happen is red ([#195](https://github.com/jrjohn/arcana-devops/issues/195)) ([0673261](https://github.com/jrjohn/arcana-devops/commit/067326198f2c886b3c9d8d7d72e9f8c149228d19))

## [1.14.0](https://github.com/jrjohn/arcana-devops/compare/v1.13.0...v1.14.0) (2027-01-01)


### Features

* **ci-health:** name the repositories the lamp check cannot see ([#190](https://github.com/jrjohn/arcana-devops/issues/190)) ([0e98f24](https://github.com/jrjohn/arcana-devops/commit/0e98f24e6d02283587552cc0fe756a18932d071f))

## [1.13.0](https://github.com/jrjohn/arcana-devops/compare/v1.12.0...v1.13.0) (2027-01-01)


### Features

* **ci-health:** report red GitHub lamps of every main branch ([#188](https://github.com/jrjohn/arcana-devops/issues/188)) ([76772e2](https://github.com/jrjohn/arcana-devops/commit/76772e2459c394b4681e9a56d00fe6fda487544f))

## [1.12.0](https://github.com/jrjohn/arcana-devops/compare/v1.11.10...v1.12.0) (2026-12-31)


### Features

* **ci-health:** name pull requests that wait more than 6 hours; a report about a failed agent run is red ([#186](https://github.com/jrjohn/arcana-devops/issues/186)) ([84bb6eb](https://github.com/jrjohn/arcana-devops/commit/84bb6eb96f19a01f275df4e2e77975ad2c4921ed))

## [1.11.10](https://github.com/jrjohn/arcana-devops/compare/v1.11.9...v1.11.10) (2026-12-30)


### Bug Fixes

* **daily-agent:** report and mail when Claude is missing or not signed in ([#177](https://github.com/jrjohn/arcana-devops/issues/177)) ([626e8c6](https://github.com/jrjohn/arcana-devops/commit/626e8c6814c38bf97d8fe6658aa3efe8c49f2b6a))

## [1.11.9](https://github.com/jrjohn/arcana-devops/compare/v1.11.8...v1.11.9) (2026-12-30)


### Bug Fixes

* **daily-agent:** a crashed run still leaves a report and sends the mail ([#175](https://github.com/jrjohn/arcana-devops/issues/175)) ([d172eb4](https://github.com/jrjohn/arcana-devops/commit/d172eb4abefdedc58caa5bac65e32f37787d03e4))

## [1.11.8](https://github.com/jrjohn/arcana-devops/compare/v1.11.7...v1.11.8) (2026-12-30)


### Bug Fixes

* **daily-agent:** never stop builds that only wait for a lock ([#173](https://github.com/jrjohn/arcana-devops/issues/173)) ([9d6393a](https://github.com/jrjohn/arcana-devops/commit/9d6393a071a71ff5736833ed311858d929bb6cf2))

## [1.11.7](https://github.com/jrjohn/arcana-devops/compare/v1.11.6...v1.11.7) (2026-12-28)


### Bug Fixes

* **host:** the image clean-up looks at the age of the tag, not of the name ([#166](https://github.com/jrjohn/arcana-devops/issues/166)) ([8223b98](https://github.com/jrjohn/arcana-devops/commit/8223b98a0560b9084879ceedd0e5009ad87c555c))

## [1.11.6](https://github.com/jrjohn/arcana-devops/compare/v1.11.5...v1.11.6) (2026-12-28)


### Bug Fixes

* **host:** the disk clean-up waits for running image downloads ([#164](https://github.com/jrjohn/arcana-devops/issues/164)) ([dd0f62a](https://github.com/jrjohn/arcana-devops/commit/dd0f62ae400ab2a8ad14c88336384f1759cc7226))

## [1.11.5](https://github.com/jrjohn/arcana-devops/compare/v1.11.4...v1.11.5) (2026-12-28)


### Bug Fixes

* **security:** keep passwords and tokens out of command lines ([#162](https://github.com/jrjohn/arcana-devops/issues/162)) ([8ca005a](https://github.com/jrjohn/arcana-devops/commit/8ca005a421798632d17949f281b9c4592d3b4df6))

## [1.11.4](https://github.com/jrjohn/arcana-devops/compare/v1.11.3...v1.11.4) (2026-12-28)


### Bug Fixes

* **jenkins:** read passwords from files, not from the container environment ([#160](https://github.com/jrjohn/arcana-devops/issues/160)) ([7644efc](https://github.com/jrjohn/arcana-devops/commit/7644efc6fde868ffeaeeb86cd2739fc8f9c12588))

## [1.11.3](https://github.com/jrjohn/arcana-devops/compare/v1.11.2...v1.11.3) (2026-12-28)


### Bug Fixes

* **monitoring:** require a Grafana admin password ([#158](https://github.com/jrjohn/arcana-devops/issues/158)) ([8cd99e9](https://github.com/jrjohn/arcana-devops/commit/8cd99e989f9e583f4e269c29a8d772683f629bc0))

## [1.11.2](https://github.com/jrjohn/arcana-devops/compare/v1.11.1...v1.11.2) (2026-12-27)


### Bug Fixes

* **security:** require a Jenkins admin password instead of a default one ([#156](https://github.com/jrjohn/arcana-devops/issues/156)) ([9f0a30b](https://github.com/jrjohn/arcana-devops/commit/9f0a30b0d211b12b69770c56679215a6e53fa3c4))

## [1.11.1](https://github.com/jrjohn/arcana-devops/compare/v1.11.0...v1.11.1) (2026-12-25)


### Bug Fixes

* **ci-disk-gc:** 日誌上限改看對的路徑;沒名字的映像滿 24 小時才刪 ([#142](https://github.com/jrjohn/arcana-devops/issues/142)) ([5057105](https://github.com/jrjohn/arcana-devops/commit/50571058514419a6b0736d948e838c554c787338))

## [1.11.0](https://github.com/jrjohn/arcana-devops/compare/v1.10.0...v1.11.0) (2026-12-24)


### Features

* **spec-publisher:** 合成《產品總規格》,編號可從需求追到設計與測試案例 ([#137](https://github.com/jrjohn/arcana-devops/issues/137)) ([aadfc39](https://github.com/jrjohn/arcana-devops/commit/aadfc393edcc41d0e2db9115af111febac601d37))

## [1.10.0](https://github.com/jrjohn/arcana-devops/compare/v1.9.0...v1.10.0) (2026-12-23)


### Features

* **bookstack:** 文件中心 —— main 上的規格自動發佈成有版本的網頁與 Word ([#134](https://github.com/jrjohn/arcana-devops/issues/134)) ([2e865f2](https://github.com/jrjohn/arcana-devops/commit/2e865f2129da79f5864cd94962ebea62233f0919))

## [1.9.0](https://github.com/jrjohn/arcana-devops/compare/v1.8.0...v1.9.0) (2026-12-08)


### Features

* **secrets:** bluesea .env 用 sops+age 加密納管,附解密/驗證腳本與防呆 ([#112](https://github.com/jrjohn/arcana-devops/issues/112)) ([0802330](https://github.com/jrjohn/arcana-devops/commit/0802330e617b579e48ce9758602b5c438a6acdda))

## [1.8.0](https://github.com/jrjohn/arcana-devops/compare/v1.7.1...v1.8.0) (2026-12-04)


### Features

* **host:** bluesea 每天 04:00 自動清 Docker(只清可重建的) ([453dfcf](https://github.com/jrjohn/arcana-devops/commit/453dfcf4a38b16f896ccc9fa607a75a8535c6d3c))
* **host:** bluesea 每天自動清 Docker ([49f83e1](https://github.com/jrjohn/arcana-devops/commit/49f83e14dfd01b94f4002dd8afab60218729edae))

## [1.7.1](https://github.com/jrjohn/arcana-devops/compare/v1.7.0...v1.7.1) (2026-12-02)


### Bug Fixes

* **safe-qube:** 每晚載入日期對不上 ([05d0842](https://github.com/jrjohn/arcana-devops/commit/05d0842fd7964ab3c009fdee0e0e1e98c361ecc7))
* **safe-qube:** 每晚載入用主機日期(容器是 UTC,02:30 台灣時間會載到前一天) ([9646e84](https://github.com/jrjohn/arcana-devops/commit/9646e84d4dbaa6776fda0ac2182a356f2100be83))

## [1.7.0](https://github.com/jrjohn/arcana-devops/compare/v1.6.0...v1.7.0) (2026-11-30)


### Features

* **safe-qube:** 每晚全艦隊安全掃描 + Grafana 看板 ([0ec839c](https://github.com/jrjohn/arcana-devops/commit/0ec839c0d3cc0c66d5a0213be38a45eb4f118635))
* **safe-qube:** 每晚全艦隊安全掃描 + Grafana 看板 ([2543339](https://github.com/jrjohn/arcana-devops/commit/25433391785d754455b4fac7f23fae396ee28c0d))

## [1.6.0](https://github.com/jrjohn/arcana-devops/compare/v1.5.2...v1.6.0) (2026-11-25)


### Features

* **ci-health:** 每小時磁碟檢查加上系統碟與 /data2 ([#87](https://github.com/jrjohn/arcana-devops/issues/87)) ([39d60af](https://github.com/jrjohn/arcana-devops/commit/39d60afddc712ccbb5effe1102fa70ea3337d16a))

## [1.5.2](https://github.com/jrjohn/arcana-devops/compare/v1.5.1...v1.5.2) (2026-11-22)


### Bug Fixes

* **dashboard:** 每週訪客趨勢的點畫在該週週日,不是週一 ([#68](https://github.com/jrjohn/arcana-devops/issues/68)) ([9c5850e](https://github.com/jrjohn/arcana-devops/commit/9c5850e76682470c7647cf15107a6ad2610f4a55))

## [1.5.1](https://github.com/jrjohn/arcana-devops/compare/v1.5.0...v1.5.1) (2026-11-22)


### Bug Fixes

* **jenkins:** websocket 閒置逾時 60→600 秒、ping 30→15 秒 ([#82](https://github.com/jrjohn/arcana-devops/issues/82)) ([6b60b64](https://github.com/jrjohn/arcana-devops/commit/6b60b645f879bc01a988a74f737318d265460b30))

## [1.5.0](https://github.com/jrjohn/arcana-devops/compare/v1.4.0...v1.5.0) (2026-11-18)


### Features

* **ci-health:** 每小時檢查 /data,&gt;=90% 寄信(3 小時內不重寄) ([#74](https://github.com/jrjohn/arcana-devops/issues/74)) ([42e0236](https://github.com/jrjohn/arcana-devops/commit/42e02360b733c591ffffda34c266f38c4be3670e))

## [1.4.0](https://github.com/jrjohn/arcana-devops/compare/v1.3.1...v1.4.0) (2026-11-14)


### Features

* **ci-health:** 偵測 Jenkins 工作目錄裡的 root 檔案(下一次 checkout 會失敗) ([#71](https://github.com/jrjohn/arcana-devops/issues/71)) ([e20f79c](https://github.com/jrjohn/arcana-devops/commit/e20f79c86d7054a961d421669f6685ee99b95017))

## [1.3.1](https://github.com/jrjohn/arcana-devops/compare/v1.3.0...v1.3.1) (2026-11-13)


### Bug Fixes

* **daily-agent:** 沒寫報告不再無聲、token 不再出現在指令參數、健康檢查不誤報「還在跑」 ([#69](https://github.com/jrjohn/arcana-devops/issues/69)) ([35db0ec](https://github.com/jrjohn/arcana-devops/commit/35db0ec5cba21e4edb95d373a3ed4d7ab7800d80))

## [1.3.0](https://github.com/jrjohn/arcana-devops/compare/v1.2.0...v1.3.0) (2026-11-09)


### Features

* **ci-health:** 每天 10:30 自動做 CI/CD 健康檢查;巡檢指令與每週重建腳本納入版控 ([#66](https://github.com/jrjohn/arcana-devops/issues/66)) ([20709d9](https://github.com/jrjohn/arcana-devops/commit/20709d9ebb6d4dcc18dbeb07391b8fe2b682c3e0))

## [1.2.0](https://github.com/jrjohn/arcana-devops/compare/v1.1.0...v1.2.0) (2026-11-09)


### Features

* **gh-traffic:** 記錄「不穩」的圖(第一次失敗、重試才好),儀表板顯示,不寄信 ([#64](https://github.com/jrjohn/arcana-devops/issues/64)) ([fa5355e](https://github.com/jrjohn/arcana-devops/commit/fa5355ed454b3efbea4437a32adffd272ca7e03f))


### Bug Fixes

* **token-alert:** 每日巡檢與其他工作分開算門檻,停掉每天早上的誤報 ([#63](https://github.com/jrjohn/arcana-devops/issues/63)) ([9772fce](https://github.com/jrjohn/arcana-devops/commit/9772fcecd1de0696f71b2464876e2c28f466f88c))

## [1.1.0](https://github.com/jrjohn/arcana-devops/compare/v1.0.0...v1.1.0) (2026-11-06)


### Features

* **monitoring:** GitHub 流量長期儀表板 ([#60](https://github.com/jrjohn/arcana-devops/issues/60)) ([52a05ad](https://github.com/jrjohn/arcana-devops/commit/52a05ad5e80f962e72a6d1a39ac8cfd36378cf3f))

## 1.0.0 (2026-10-13)


### Features

* add MySQL service to devops stack for CI/CD integration tests ([a1b03c5](https://github.com/jrjohn/arcana-devops/commit/a1b03c594592bfa25824cc0f45f975102d81e5dd))
* **ci:** auto-push Architecture Qube metrics to Prometheus Pushgateway ([9eb4107](https://github.com/jrjohn/arcana-devops/commit/9eb410700550d84f4cbe9cadc15843ae45037e7e))
* **ci:** B2 trigger v5 — 6h per-job cooldown kills the remediation perpetual-motion loop ([6e83c47](https://github.com/jrjohn/arcana-devops/commit/6e83c47e11c6319d43ac5615d5ba8cde3c33646f))
* **host:** monthly Jenkins auto-upgrade with verification and rollback ([#29](https://github.com/jrjohn/arcana-devops/issues/29)) ([8a1414e](https://github.com/jrjohn/arcana-devops/commit/8a1414e444aaeb47449c8a7426e252798e4cc2d2))
* **ops:** devops-deploy-pipeline — GitOps-lite auto-deploy for infra tag bumps ([eccfc60](https://github.com/jrjohn/arcana-devops/commit/eccfc60f5e5902fc3f22b0b75f4743581f66fa18))
* **ops:** plugin-update-bot — Renovate-style weekly PR for Jenkins plugins ([67c8f83](https://github.com/jrjohn/arcana-devops/commit/67c8f833940093737281c40e85b2ad375e49f487))


### Bug Fixes

* archiveArtifacts path + add mapping.txt for R8 deobfuscation ([54add35](https://github.com/jrjohn/arcana-devops/commit/54add35b48e0f4b128916781a480e786c6d602f7))
* change cleanup log path to /data/devops/logs/ (writable by rocky) ([cd1a95e](https://github.com/jrjohn/arcana-devops/commit/cd1a95e1e403d444fc3856ac5abeeaa8cb39f813))
* **ci-disk-gc:** age-based CI network reaper — idle /16 nets exhaust Docker default pool ([#13](https://github.com/jrjohn/arcana-devops/issues/13)) ([93fa918](https://github.com/jrjohn/arcana-devops/commit/93fa918926e477d88d8a7c0529a83051e055e86b))
* **ci-disk-gc:** network reaper never matched docker's Created format ([#24](https://github.com/jrjohn/arcana-devops/issues/24)) ([8cc28aa](https://github.com/jrjohn/arcana-devops/commit/8cc28aa5c6b8d572eded80c9be48d26f5e39ae08))
* **ci:** arch-qube-metrics never pushed real numbers — and pushed wrong ones ([#32](https://github.com/jrjohn/arcana-devops/issues/32)) ([703a0d5](https://github.com/jrjohn/arcana-devops/commit/703a0d5c3304bbdf5718cb8990df902e5db3dd35))
* **ci:** fix node and react pipeline failures ([20ea354](https://github.com/jrjohn/arcana-devops/commit/20ea3548e95c5b14339401fc6f5d458305adb206))
* **compose:** postgres 18 volume must mount /var/lib/postgresql (PGDATA moved) ([29b1dff](https://github.com/jrjohn/arcana-devops/commit/29b1dff06c48857d45316e895c1fe5e0b55da6a4))
* **deploy:** findAll().size() — CPS silently breaks count{closure} (run [#3](https://github.com/jrjohn/arcana-devops/issues/3) no-op'd) ([7300562](https://github.com/jrjohn/arcana-devops/commit/7300562fbd31806eae228d74f485a3f14d62e813))
* **deploy:** HOST_WS 指向 jenkins_home 的現址,deploy pipeline 自 06-08 起找不到 plan.py ([#41](https://github.com/jrjohn/arcana-devops/issues/41)) ([19d3011](https://github.com/jrjohn/arcana-devops/commit/19d301151a3ac3567815f7f5df2871185d0fb00d))
* **deploy:** translate workspace to its host-side path for docker -v ([f92f5b1](https://github.com/jrjohn/arcana-devops/commit/f92f5b14b943057b6b0ae717920a514de9173cad))
* **deploy:** TSV plan protocol — readJSON needs pipeline-utility-steps (not installed) ([356841b](https://github.com/jrjohn/arcana-devops/commit/356841bad9db51ffb64c727f225eaf9038f75f9a))
* **deploy:** zero-closure plan parsing — CPS also breaks findAll/collect over split() arrays ([165256d](https://github.com/jrjohn/arcana-devops/commit/165256df4a63befa5180e7e0328013c2f27beedb))
* **deps:** update golang docker tag to v1.27 ([#33](https://github.com/jrjohn/arcana-devops/issues/33)) ([165ef6a](https://github.com/jrjohn/arcana-devops/commit/165ef6a974d5f172fd3b13741cc67a7d85eff0f1))
* **deps:** update sonarqube docker tag to v26.10.0.133078 ([#40](https://github.com/jrjohn/arcana-devops/issues/40)) ([4767983](https://github.com/jrjohn/arcana-devops/commit/47679839d804164a27f5e63c10c8fe7e1131fc8a))
* **deps:** update sonarqube docker tag to v26.9.0.129388 ([#11](https://github.com/jrjohn/arcana-devops/issues/11)) ([5a763eb](https://github.com/jrjohn/arcana-devops/commit/5a763ebdd4d247f028c436cc82653c675a2e46fc))
* **deps:** update sonatype/nexus3 docker tag to v3.96.4 ([#10](https://github.com/jrjohn/arcana-devops/issues/10)) ([d71bf38](https://github.com/jrjohn/arcana-devops/commit/d71bf38c4c9d7c37d0eb7b83aa34c09d6eda4571))
* **host:** builds_running always returned 0, so emergency prune wiped live builds ([#18](https://github.com/jrjohn/arcana-devops/issues/18)) ([909b300](https://github.com/jrjohn/arcana-devops/commit/909b300ee44731e1dde2a5d8bd97148d1c0af187))
* **host:** reap dangling anonymous docker volumes in ci-disk-gc ([#19](https://github.com/jrjohn/arcana-devops/issues/19)) ([ee1bbc0](https://github.com/jrjohn/arcana-devops/commit/ee1bbc0b6885ddd76ff7c6bce1d23f55b7477496))
* **host:** retry the monthly Jenkins pull and the weekly macmini check ([#37](https://github.com/jrjohn/arcana-devops/issues/37)) ([7c46cb7](https://github.com/jrjohn/arcana-devops/commit/7c46cb7d32607999f103f58dd136c3143f4aa99c))
* **ios:** add match-password credential and locale for TestFlight deploy ([600a8a0](https://github.com/jrjohn/arcana-devops/commit/600a8a05ba5a3b9b5007a9ca51eeb79095d7532c))
* MySQL uses host bind mounts matching production config ([71938f2](https://github.com/jrjohn/arcana-devops/commit/71938f210ccbd54a7d0123ba305257d5b65d9736))
* properly resolve Jenkins admin monitors ([0176960](https://github.com/jrjohn/arcana-devops/commit/01769609a601f2f42c44ae7eafa5c96449bc509d))
* resolve Jenkins admin warnings ([3fbb859](https://github.com/jrjohn/arcana-devops/commit/3fbb859d4ba44cef2e4876092d7c2b09bcafc595))
* sync SonarQube config with actual server settings ([606ddc9](https://github.com/jrjohn/arcana-devops/commit/606ddc9598116238d7488e2f3ac796cb6cb2a4a9))
* update Jenkins pipeline SonarQube configs for all projects ([a5d62eb](https://github.com/jrjohn/arcana-devops/commit/a5d62ebcdd8afd6cf614d579498ffc36b1376935))
