//! The individual checks. A check that cannot run reports `bad` ("無法檢查"), never `ok`:
//! a health check that silently skips a part is worse than none.

use std::collections::BTreeMap;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use postgres::Client;
use serde_json::Value;

use crate::{Item, Res, Status};

const DAY_MS: f64 = 86_400_000.0;
const HOUR_MS: f64 = 3_600_000.0;
/// Headings that agents/daily-ci-agent/scripts/daily-run.sh writes when there was no real run.
const AGENT_FAILED: [&str; 2] = ["### the agent did not run", "produced no report"];

fn env(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

fn sh(program: &str, args: &[&str]) -> Res<String> {
    let out = Command::new(program).args(args).output()?;
    if !out.status.success() {
        return Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What `find` listed. It fails when a file vanishes while it looks, and in the workspace of a running
/// build that is normal. Every other complaint stays an error: a folder it cannot read was not checked.
fn found(success: bool, listed: &str, complaints: &str) -> Res<String> {
    let mut lines = complaints
        .lines()
        .filter(|l| !l.trim().is_empty())
        .peekable();
    let only_vanished =
        lines.peek().is_some() && lines.all(|l| l.ends_with(": No such file or directory"));
    if success || only_vanished {
        Ok(listed.to_string())
    } else {
        Err(format!("find: {}", complaints.trim()).into())
    }
}

fn find(root: &str, args: &[&str]) -> Res<String> {
    std::fs::read_dir(root)?; // a missing root would look like a vanished file
    let out = Command::new("find").arg(root).args(args).output()?;
    found(
        out.status.success(),
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    )
}

fn now_ms() -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis()) as f64;
    ms
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

// ---- thresholds (pure, tested) ----

/// A main branch: red now = bad; over 7 days below 80 % success (with ≥ 3 builds) = warn.
pub fn main_branch(color: &str, ok: usize, total: usize) -> Status {
    if color.starts_with("red") {
        Status::Bad
    } else if total >= 3 && ok * 100 < total * 80 {
        Status::Warn
    } else {
        Status::Ok
    }
}

/// Disk use in percent: ≥ 85 bad (Sonar goes read-only near full, 2026-09), ≥ 75 warn.
pub fn disk(percent: f64) -> Status {
    if percent >= 85.0 {
        Status::Bad
    } else if percent >= 75.0 {
        Status::Warn
    } else {
        Status::Ok
    }
}

/// Swap in use: ≥ 95 % is warn only — it has sat full for weeks without an outage.
pub fn swap(used_percent: f64) -> Status {
    if used_percent >= 95.0 {
        Status::Warn
    } else {
        Status::Ok
    }
}

/// Today's daily-agent report is missing: still running = warn, finished without it = bad.
pub fn daily_report_missing(still_running: bool) -> Status {
    if still_running {
        Status::Warn
    } else {
        Status::Bad
    }
}

/// Hours a pull request may wait for its result before the report names it, and before it mails.
/// Mains go first in the shared build queue since 2026-12-31: this shows whether PRs starve.
const PR_WAIT_WARN_H: f64 = 6.0;
const PR_WAIT_BAD_H: f64 = 48.0;

/// The longest wait of a pull request build that has no result yet.
pub fn pr_wait(hours: f64) -> Status {
    if hours > PR_WAIT_BAD_H {
        Status::Bad
    } else if hours > PR_WAIT_WARN_H {
        Status::Warn
    } else {
        Status::Ok
    }
}

/// Pull requests ("seed #77") with the hours that a build took.
type Waits = Vec<(String, f64)>;

/// Repositories that the token can see, and whether each has a commit.
type Seen = Vec<(String, bool)>;

/// Pull request builds that took more than 6 hours from start to result, waiting for the shared
/// lock included: (without a result yet, finished in the last 24 hours), longest first.
/// Builds that a newer one replaced (`NOT_BUILT`, `ABORTED`) are left out.
pub fn slow_prs(jobs: &Value, now: f64) -> (Waits, Waits) {
    let (mut open, mut done) = (Waits::new(), Waits::new());
    for job in jobs["jobs"].as_array().into_iter().flatten() {
        let repo = job["name"].as_str().unwrap_or("?");
        let repo = repo.split("-app-").next().unwrap_or(repo);
        for branch in job["jobs"].as_array().into_iter().flatten() {
            let Some(pr) = branch["name"].as_str().and_then(|n| n.strip_prefix("PR-")) else {
                continue;
            };
            for b in branch["builds"].as_array().into_iter().flatten() {
                let Some(start) = b["timestamp"].as_f64() else {
                    continue;
                };
                let building = b["building"] == Value::Bool(true);
                let end = if building {
                    now
                } else {
                    start + b["duration"].as_f64().unwrap_or(0.0)
                };
                let hours = (end - start) / HOUR_MS;
                if hours <= PR_WAIT_WARN_H {
                    continue;
                }
                let entry = (format!("{repo} #{pr}"), hours);
                if building {
                    open.push(entry);
                } else if end > now - DAY_MS
                    && !matches!(b["result"].as_str(), None | Some("NOT_BUILT" | "ABORTED"))
                {
                    done.push(entry);
                }
            }
        }
    }
    open.sort_by(|a, b| b.1.total_cmp(&a.1));
    done.sort_by(|a, b| b.1.total_cmp(&a.1));
    (open, done)
}

fn list_waits(waits: &[(String, f64)]) -> String {
    waits
        .iter()
        .map(|(name, h)| format!("{name} {h:.0}h"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Written by daily-run.sh in place of a report when the agent did not do its work.
pub fn daily_report(text: &str) -> Status {
    if AGENT_FAILED.iter().any(|m| text.contains(m)) {
        Status::Bad
    } else {
        Status::Ok
    }
}

/// Age in days of something that should happen daily: > 1 bad.
pub fn freshness(age_days: i32) -> Status {
    if age_days > 1 {
        Status::Bad
    } else {
        Status::Ok
    }
}

// ---- checks ----

fn jenkins(items: &mut Vec<Item>) -> Res<()> {
    let url = env("JENKINS_URL", "http://jenkins:8080/jenkins");
    let cred_path = env("JENKINS_CRED", "/run/jenkins-cred");
    let cred = std::fs::read_to_string(&cred_path).map_err(|e| format!("{cred_path}: {e}"))?;
    let auth = format!("Basic {}", base64(cred.trim().as_bytes()));
    let get = |path: &str| -> Res<Value> {
        Ok(ureq::get(&format!("{url}{path}"))
            .header("Authorization", &auth)
            .config()
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .call()?
            .body_mut()
            .read_json::<Value>()?)
    };
    let since = now_ms() - 7.0 * DAY_MS;
    let jobs = get("/api/json?tree=jobs[name,jobs[name,color,builds[result,timestamp]{0,60}]]")?;
    let (mut ok_all, mut total_all) = (0usize, 0usize);
    for job in jobs["jobs"].as_array().into_iter().flatten() {
        let Some(main) = job["jobs"]
            .as_array()
            .and_then(|b| b.iter().find(|b| b["name"] == "main"))
        else {
            continue;
        };
        let color = main["color"].as_str().unwrap_or("");
        let builds: Vec<&Value> = main["builds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["timestamp"].as_f64().unwrap_or(0.0) > since && b["result"].is_string())
            .collect();
        let ok = builds.iter().filter(|b| b["result"] == "SUCCESS").count();
        ok_all += ok;
        total_all += builds.len();
        let name = job["name"]
            .as_str()
            .unwrap_or("?")
            .trim_end_matches("-pipeline-mb")
            .trim_end_matches("-mb");
        #[allow(clippy::cast_precision_loss)]
        let pct = (!builds.is_empty()).then(|| ok as f64 * 100.0 / builds.len() as f64);
        items.push(Item::new(
            "jenkins",
            name,
            main_branch(color, ok, builds.len()),
            pct,
            format!("main {color}, 7 天 {ok}/{}", builds.len()),
        ));
    }
    #[allow(clippy::cast_precision_loss)]
    let pct = (total_all > 0).then(|| ok_all as f64 * 100.0 / total_all as f64);
    items.push(Item::new(
        "jenkins",
        "全部 main(7 天)",
        Status::Ok,
        pct,
        format!("{ok_all}/{total_all}"),
    ));

    let recent = get(
        "/api/json?tree=jobs[name,jobs[name,builds[building,result,timestamp,duration]{0,8}]]",
    )?;
    let (open, done) = slow_prs(&recent, now_ms());
    #[allow(clippy::cast_precision_loss)]
    let count = open.len() as f64;
    items.push(Item::new(
        "jenkins",
        "PR 等超過 6 小時",
        pr_wait(open.first().map_or(0.0, |w| w.1)),
        Some(count),
        format!(
            "還沒考完 {}: {}; 24 小時內考完但花超過 6 小時 {}: {}",
            open.len(),
            list_waits(&open),
            done.len(),
            list_waits(&done)
        ),
    ));

    let nodes = get("/computer/api/json?tree=computer[displayName,offline]")?;
    for n in nodes["computer"].as_array().into_iter().flatten() {
        let name = n["displayName"].as_str().unwrap_or("?");
        let offline = n["offline"] == Value::Bool(true);
        items.push(Item::new(
            "node",
            name,
            if offline { Status::Bad } else { Status::Ok },
            None,
            if offline { "離線" } else { "在線" },
        ));
    }
    Ok(())
}

/// Results that make a main branch red, for commit statuses and for workflow runs. The merge step
/// of the pipeline uses the same list: a main that is red here also stops every merge there.
const RED_LAMPS: [&str; 7] = [
    "FAILURE",
    "ERROR",
    "CANCELLED",
    "TIMED_OUT",
    "ACTION_REQUIRED",
    "STARTUP_FAILURE",
    "STALE",
];

/// The red lamps of one commit: every commit status, and the newest run of each workflow.
///
/// # Errors
///
/// When the answer has no runs list, or GitHub has more runs than it returned.
pub fn red_lamps(target: &Value, runs: &Value) -> Res<Vec<String>> {
    let list = runs["workflow_runs"]
        .as_array()
        .ok_or("the answer has no workflow_runs")?;
    if runs["total_count"].as_u64() != Some(list.len() as u64) {
        return Err(format!("only {} of {} runs", list.len(), runs["total_count"]).into());
    }
    let mut newest: BTreeMap<u64, &Value> = BTreeMap::new();
    for run in list {
        let id = run["workflow_id"]
            .as_u64()
            .ok_or("a run without workflow_id")?;
        let number = |r: &Value| r["run_number"].as_u64().unwrap_or(0);
        if newest.get(&id).is_none_or(|old| number(run) > number(old)) {
            newest.insert(id, run);
        }
    }
    let statuses = target["status"]["contexts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| (&c["context"], &c["state"]));
    let runs = newest.values().map(|r| (&r["name"], &r["conclusion"]));
    Ok(statuses
        .chain(runs)
        .filter_map(|(name, result)| {
            let result = result.as_str()?.to_uppercase();
            RED_LAMPS
                .contains(&result.as_str())
                .then(|| format!("{} {}", name.as_str().unwrap_or("?"), result.to_lowercase()))
        })
        .collect())
}

/// What the report says about the lamps. `expected` is the list of repositories from the host
/// (`GITHUB_EXPECT_REPOS`): a token gets no hint that a private repository exists which it may not
/// read, so without that list nobody can tell whether all were looked at.
///
/// `seen`: name and whether the repository has a commit.
pub fn lamp_report(seen: &[(String, bool)], red: &[String], expected: &str) -> (Status, String) {
    let expected: Vec<&str> = expected
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    let unseen: Vec<&str> = expected
        .iter()
        .filter(|n| !seen.iter().any(|(s, _)| s == *n))
        .copied()
        .collect();
    let looked = seen.iter().filter(|(_, commit)| *commit).count();
    let mut parts = vec![if red.is_empty() {
        format!("看了 {looked} 個專案,都沒有紅燈")
    } else {
        format!(
            "看了 {looked} 個專案,{} 個有問題: {}",
            red.len(),
            red.join("; ")
        )
    }];
    if looked < seen.len() {
        parts.push(format!("{} 個是空的專案", seen.len() - looked));
    }
    if expected.is_empty() {
        parts.push("沒有名單可比對,不知道有沒有看不到的專案".into());
    } else if !unseen.is_empty() {
        parts.push(format!("看不到 {} 個: {}", unseen.len(), unseen.join("、")));
    }
    let status = if !red.is_empty() {
        Status::Bad
    } else if expected.is_empty() || !unseen.is_empty() {
        Status::Warn
    } else {
        Status::Ok
    };
    (status, parts.join("; "))
}

/// Every main branch on GitHub, not only its Jenkins job. 2027-01-01: a packaging job was
/// cancelled, the workflow was red and no pull request could merge, while Jenkins was blue.
///
/// Reads through the container that merges, so both see the same lamps and no new token is needed.
fn github_mains() -> Res<(Seen, Vec<String>)> {
    const QUERY: &str = "query=query($endCursor:String){viewer{repositories(first:100,after:$endCursor,\
        ownerAffiliations:OWNER,isArchived:false,isFork:false){pageInfo{hasNextPage endCursor} \
        nodes{nameWithOwner defaultBranchRef{target{... on Commit{oid status{contexts{context state}}}}}}}}}";
    let container = env("GITHUB_CONTAINER", "agent-task-node");
    let prefix = env("GITHUB_REPO_PREFIX", "arcana-");
    let gh = |args: &[&str]| -> Res<Value> {
        let all = [&["exec", &container, "timeout", "60", "gh", "api"], args].concat();
        Ok(serde_json::from_str(&sh("docker", &all)?)?)
    };
    let pages = gh(&["graphql", "--paginate", "--slurp", "-f", QUERY])?;
    let (mut seen, mut red) = (Vec::new(), Vec::new());
    for repo in pages
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["data"]["viewer"]["repositories"]["nodes"].as_array())
        .flatten()
    {
        let full = repo["nameWithOwner"].as_str().unwrap_or("");
        let name = full.split('/').nth(1).unwrap_or("");
        let target = &repo["defaultBranchRef"]["target"];
        if !name.starts_with(&prefix) {
            continue;
        }
        let sha = target["oid"].as_str();
        seen.push((name.to_string(), sha.is_some()));
        let Some(sha) = sha else { continue };
        let path = format!("repos/{full}/actions/runs?head_sha={sha}&per_page=100");
        match gh(&[&path]).and_then(|runs| red_lamps(target, &runs)) {
            Ok(lamps) if lamps.is_empty() => {}
            Ok(lamps) => red.push(format!("{name}: {}", lamps.join("、"))),
            Err(e) => red.push(format!("{name}: 無法檢查 {e}")),
        }
    }
    if seen.is_empty() {
        return Err("GitHub 沒有回任何專案".into());
    }
    Ok((seen, red))
}

fn github(items: &mut Vec<Item>) {
    let name = "主線的 GitHub 燈";
    items.push(match github_mains() {
        Ok((seen, red)) => {
            let (status, detail) = lamp_report(&seen, &red, &env("GITHUB_EXPECT_REPOS", ""));
            #[allow(clippy::cast_precision_loss)]
            Item::new("github", name, status, Some(red.len() as f64), detail)
        }
        Err(e) => Item::new("github", name, Status::Bad, None, format!("無法檢查: {e}")),
    });
}

/// The scanner images the builds download: each project names its version in `tools/safe-qube.version`.
fn scanner_images() -> Res<std::collections::BTreeSet<String>> {
    let container = env("GITHUB_CONTAINER", "agent-task-node");
    let owner = env("GH_OWNER", "jrjohn");
    let fields: Vec<String> = env("GITHUB_EXPECT_REPOS", "")
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .enumerate()
        .map(|(i, name)| {
            format!(
                "r{i}:repository(owner:\"{owner}\",name:\"{name}\"){{s:object(expression:\"HEAD:tools/safe-qube.version\"){{... on Blob{{text}}}}}}"
            )
        })
        .collect();
    if fields.is_empty() {
        return Err("沒有專案名單(GITHUB_EXPECT_REPOS)".into());
    }
    let query = format!("query=query{{{}}}", fields.join(" "));
    let args = [
        "exec", &container, "timeout", "60", "gh", "api", "graphql", "-f", &query,
    ];
    let answer: Value = serde_json::from_str(&sh("docker", &args)?)?;
    let images: std::collections::BTreeSet<String> = answer["data"]
        .as_object()
        .ok_or("GitHub 沒有回資料")?
        .values()
        .filter_map(|r| r["s"]["text"].as_str())
        .map(|v| format!("arcana/safe-qube:{}", v.trim()))
        .collect();
    if images.is_empty() {
        return Err("沒有任何專案寫掃描版本".into());
    }
    Ok(images)
}

fn containers(items: &mut Vec<Item>) {
    let names = env(
        "HEALTH_CONTAINERS",
        "jenkins,sonarqube,sonarqube-db,grafana,prometheus,daily-ci-agent,agent-task-node,aaf-task-worker,aaf-kogito-bpmn,aaf-data-index,gh-traffic-db",
    );
    for name in names.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let item = match sh("docker", &["inspect", "-f", "{{.State.Status}}", name]) {
            Ok(s) if s.trim() == "running" => {
                Item::new("container", name, Status::Ok, None, "running")
            }
            Ok(s) => Item::new("container", name, Status::Bad, None, s.trim()),
            Err(e) => Item::new(
                "container",
                name,
                Status::Bad,
                None,
                format!("無法檢查: {e}"),
            ),
        };
        items.push(item);
    }
}

fn claude(items: &mut Vec<Item>) {
    for name in env("CLAUDE_CONTAINERS", "daily-ci-agent,agent-task-node")
        .split(',')
        .map(str::trim)
    {
        let version = sh("docker", &["exec", name, "claude", "--version"])
            .map(|v| v.lines().next().unwrap_or("").to_string());
        let answer = sh(
            "docker",
            &[
                "exec",
                name,
                "sh",
                "-c",
                "cd /tmp && timeout 120 claude -p '只回覆兩個字:正常' 2>&1 | head -1",
            ],
        );
        let item = match (version, answer) {
            (Ok(v), Ok(a)) if a.contains("正常") => {
                Item::new("claude", name, Status::Ok, None, format!("{v},回答正常"))
            }
            (Ok(v), Ok(a)) => Item::new(
                "claude",
                name,
                Status::Bad,
                None,
                format!("{v},回答異常: {}", a.trim()),
            ),
            (Err(e), _) | (_, Err(e)) => {
                Item::new("claude", name, Status::Bad, None, format!("無法檢查: {e}"))
            }
        };
        items.push(item);
    }
}

fn ci_flow(items: &mut Vec<Item>) {
    // docker logs writes the worker's output to stderr as well; read both.
    let out = Command::new("docker")
        .args(["logs", "--since", "24h", "aaf-task-worker"])
        .output();
    let Ok(out) = out else {
        items.push(Item::new(
            "ci-flow",
            "24 小時處理量",
            Status::Bad,
            None,
            "無法檢查: docker logs",
        ));
        return;
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let count = |k: &str| text.matches(k).count();
    let budget = count("BUDGET EXCEEDED");
    let detail = format!(
        "合併 {}、發版 {}、修復 {}、預算上限 {budget}",
        count("✓ Merge"),
        count("✓ Release"),
        count("✓ Fix")
    );
    #[allow(clippy::cast_precision_loss)]
    let merges = Some(count("✓ Merge") as f64);
    items.push(Item::new(
        "ci-flow",
        "24 小時處理量",
        if budget > 0 { Status::Warn } else { Status::Ok },
        merges,
        detail,
    ));
}

/// `/data` use in percent, from `df -P` on the host mount.
///
/// # Errors
///
/// When `df` fails or its output cannot be read.
/// True when `path` is itself a mount point: it sits on a different device than its parent.
/// (Comparing `df`'s "Mounted on" name fails when one filesystem is bind-mounted twice.)
/// After the /data2 disk is removed, /host-root/data2 is a plain directory on the root
/// filesystem — same device as its parent — so it is reported as not mounted.
pub fn is_own_mount(path: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    let p = std::path::Path::new(path);
    let Some(parent) = p.parent() else {
        return true;
    };
    match (std::fs::metadata(p), std::fs::metadata(parent)) {
        (Ok(a), Ok(b)) => a.dev() != b.dev(),
        _ => false,
    }
}

pub fn data_disk_percent() -> Res<f64> {
    disk_percent(&env("HOST_DATA", "/host-data"))
}

/// Use in percent of the filesystem holding `path` (`df -P`).
///
/// # Errors
///
/// When `df` fails or its output cannot be read.
pub fn disk_percent(path: &str) -> Res<f64> {
    let out = sh("df", &["-P", path])?;
    out.lines()
        .nth(1)
        .and_then(|l| l.split_whitespace().nth(4))
        .and_then(|p| p.trim_end_matches('%').parse::<f64>().ok())
        .ok_or_else(|| "df 輸出看不懂".into())
}

/// What is using the disk, for the alert mail: docker's own summary and the largest containers.
pub fn disk_context() -> String {
    let df =
        sh("docker", &["system", "df"]).unwrap_or_else(|e| format!("docker system df 失敗: {e}"));
    let containers = sh(
        "docker",
        &[
            "ps",
            "-a",
            "-s",
            "--format",
            "{{.Size}}\t{{.Names}}\t{{.Status}}",
        ],
    )
    .map(|o| {
        let mut lines: Vec<&str> = o.lines().collect();
        lines.sort_by_key(|l| std::cmp::Reverse(size_bytes(l.split('\t').next().unwrap_or(""))));
        lines.into_iter().take(8).collect::<Vec<_>>().join("\n")
    })
    .unwrap_or_default();
    format!("{df}\n最大的容器(含停止的):\n{containers}")
}

/// "12.3GB (virtual 16.9GB)" -> bytes of the first number, for sorting only.
fn size_bytes(s: &str) -> u64 {
    let first = s.split_whitespace().next().unwrap_or("");
    let num: String = first
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let unit = &first[num.len()..];
    let mult: f64 = match unit.trim_start_matches('k').trim_start_matches('K') {
        _ if unit.starts_with("GB") => 1e9,
        _ if unit.starts_with("MB") => 1e6,
        _ if unit.starts_with("kB") || unit.starts_with("KB") => 1e3,
        _ => 1.0,
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bytes = (num.parse::<f64>().unwrap_or(0.0) * mult) as u64;
    bytes
}

/// Mail when `/data` is at or above 90 % and no disk mail went out in the last 3 hours.
/// 2026-11-17 it went 69 % -> 100 % within hours (failed coverage containers kept 20 GB
/// volumes) and the once-a-day check could not see it.
/// Disks the hourly watch covers: `DISK_WATCH="/data=/host-data,/=/host-root,/data2=/host-data2"`
/// (host mount point = path inside this container). Default: just /data.
pub fn watched_disks() -> Vec<(String, String)> {
    parse_disk_watch(&env("DISK_WATCH", "/data=/host-data"))
}

fn parse_disk_watch(s: &str) -> Vec<(String, String)> {
    s.split(',')
        .filter_map(|p| p.split_once('='))
        .map(|(host, inner)| (host.trim().to_string(), inner.trim().to_string()))
        .filter(|(h, i)| !h.is_empty() && !i.is_empty())
        .collect()
}

pub fn disk_alert_due(percent: f64, minutes_since_last_mail: Option<i64>) -> bool {
    percent >= 90.0 && minutes_since_last_mail.is_none_or(|m| m >= 180)
}

fn host(items: &mut Vec<Item>) {
    match data_disk_percent().map(Some) {
        Ok(pct) => match pct {
            Some(p) => items.push(Item::new(
                "host",
                "/data 磁碟",
                disk(p),
                Some(p),
                format!("{p:.0}%"),
            )),
            None => items.push(Item::new(
                "host",
                "/data 磁碟",
                Status::Bad,
                None,
                "無法檢查: df 輸出看不懂",
            )),
        },
        Err(e) => items.push(Item::new(
            "host",
            "/data 磁碟",
            Status::Bad,
            None,
            format!("無法檢查: {e}"),
        )),
    }
    let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |k: &str| {
        meminfo
            .lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<f64>().ok())
    };
    match (kb("SwapTotal:"), kb("SwapFree:")) {
        (Some(t), Some(f)) if t > 0.0 => {
            let used = (t - f) * 100.0 / t;
            items.push(Item::new(
                "host",
                "swap",
                swap(used),
                Some(used),
                format!("{used:.0}% 已用"),
            ));
        }
        _ => items.push(Item::new("host", "swap", Status::Ok, None, "沒有 swap")),
    }
}

fn reports(items: &mut Vec<Item>, today: &str) {
    let data = env("HOST_DATA", "/host-data");
    let path = format!("{data}/ci-reports/{today}.md");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let field = |start: &str, end: &str| {
            text.lines()
                .find(|l| l.contains(start) && l.contains(end))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        };
        let red = field("Red pipelines", "start of day").unwrap_or_default();
        let review = field("Needs human review", "").unwrap_or_default();
        items.push(Item::new(
            "daily-agent",
            "今天的巡檢報告",
            daily_report(&text),
            None,
            format!(
                "開工紅燈 {}; 待人處理 {}",
                red.chars().take(40).collect::<String>(),
                review.chars().take(50).collect::<String>()
            ),
        ));
    } else {
        // A run that is still going is not a failure: on 2026-11-13 the agent was 1 h 37 min in at
        // 10:30 and this check mailed John a false "bad". Only a finished run without a report is.
        {
            let running = sh(
                "docker",
                &[
                    "exec",
                    "daily-ci-agent",
                    "pgrep",
                    "-f",
                    "^bash /usr/local/bin/daily-run.sh",
                ],
            )
            .is_ok_and(|out| !out.trim().is_empty());
            items.push(Item::new(
                "daily-agent",
                "今天的巡檢報告",
                daily_report_missing(running),
                None,
                if running {
                    format!("{path} 還沒寫出來:巡檢仍在執行中")
                } else {
                    format!("{path} 不存在(巡檢沒跑或沒寫報告)")
                },
            ));
        }
    }
    let log = format!("{data}/projects/claude-agents-workflow/weekly-rebuild.log");
    let last = std::fs::read_to_string(&log).ok().and_then(|t| {
        t.lines()
            .rev()
            .find(|l| l.contains('✅') || l.contains('❌'))
            .map(str::to_string)
    });
    let item = match last {
        Some(l) if l.contains('❌') => {
            Item::new("daily-agent", "每週 Claude CLI 重建", Status::Bad, None, l)
        }
        Some(l) => Item::new(
            "daily-agent",
            "每週 Claude CLI 重建",
            Status::Ok,
            None,
            l.chars().take(80).collect::<String>(),
        ),
        None => Item::new(
            "daily-agent",
            "每週 Claude CLI 重建",
            Status::Bad,
            None,
            format!("無法檢查: {log}"),
        ),
    };
    items.push(item);
}

fn traffic(db: &mut Client, items: &mut Vec<Item>) {
    for (name, sql) in [
        (
            "GitHub 流量收集",
            "SELECT (CURRENT_DATE - MAX(snap_day))::int FROM account_snapshot",
        ),
        (
            "README 破圖檢查",
            "SELECT (CURRENT_DATE - MAX(check_day))::int FROM badge_run",
        ),
    ] {
        let age: Option<i32> = db.query_one(sql, &[]).ok().and_then(|r| r.get(0));
        items.push(match age {
            Some(a) => Item::new(
                "gh-traffic",
                name,
                freshness(a),
                None,
                format!("最後一次是 {a} 天前"),
            ),
            None => Item::new("gh-traffic", name, Status::Bad, None, "無法檢查:沒有資料"),
        });
    }
    if let Ok(row) = db.query_one(
        "SELECT broken FROM badge_run ORDER BY check_day DESC LIMIT 1",
        &[],
    ) {
        let broken: i32 = row.get(0);
        items.push(Item::new(
            "gh-traffic",
            "README 破圖數",
            if broken > 0 { Status::Bad } else { Status::Ok },
            Some(f64::from(broken)),
            format!("{broken} 張"),
        ));
    }
}

/// Files in Jenkins workspaces not owned by the Jenkins user: a container that ran as root wrote
/// them, and the next checkout cannot delete them ("Failed to delete workspace", esp32 main red
/// 5x on 2026-11-14). Warn before that happens.
fn workspaces(items: &mut Vec<Item>) {
    let ws = env("JENKINS_WORKSPACES", "/jenkins-workspace");
    let uid = env("JENKINS_UID", "1000");
    match find(&ws, &["!", "-user", &uid, "-print"]) {
        Ok(out) => {
            let mut per: std::collections::BTreeMap<String, usize> =
                std::collections::BTreeMap::new();
            for line in out.lines() {
                let rel = line.trim_start_matches(&ws).trim_start_matches('/');
                if let Some(top) = rel.split('/').next().filter(|s| !s.is_empty()) {
                    *per.entry(top.to_string()).or_default() += 1;
                }
            }
            let total: usize = per.values().sum();
            let detail = if per.is_empty() {
                "沒有".to_string()
            } else {
                per.iter()
                    .map(|(k, v)| format!("{k} {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            #[allow(clippy::cast_precision_loss)]
            let value = Some(total as f64);
            items.push(Item::new(
                "jenkins",
                "工作目錄的 root 檔案",
                if total > 0 { Status::Warn } else { Status::Ok },
                value,
                detail,
            ));
        }
        Err(e) => items.push(Item::new(
            "jenkins",
            "工作目錄的 root 檔案",
            Status::Bad,
            None,
            format!("無法檢查: {e}"),
        )),
    }
}

pub fn all(db: &mut Client) -> Vec<Item> {
    let today: String = db
        .query_one("SELECT (now() AT TIME ZONE 'Asia/Taipei')::date::text", &[])
        .map_or_else(|_| String::new(), |r| r.get(0));
    let mut items = Vec::new();
    if let Err(e) = jenkins(&mut items) {
        items.push(Item::new(
            "jenkins",
            "Jenkins API",
            Status::Bad,
            None,
            format!("無法檢查: {e}"),
        ));
    }
    github(&mut items);
    workspaces(&mut items);
    items.push(crate::registry::check(
        &env("REGISTRY_URL", "http://registry:5000"),
        scanner_images(),
        &env("REGISTRY_LOST", "")
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect(),
    ));
    containers(&mut items);
    claude(&mut items);
    ci_flow(&mut items);
    host(&mut items);
    reports(&mut items, &today);
    items.push(crate::nightly_scan::check(
        &env("HOST_DATA", "/host-data"),
        &today,
    ));
    traffic(db, &mut items);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_vanished_file_is_no_reason_to_fail() {
        let gone = "find: /w/a@tmp/durable-1: No such file or directory\n";
        let denied = "find: /w/b: Permission denied\n";
        assert_eq!(found(false, "/w/x\n", gone).expect("vanished"), "/w/x\n");
        assert!(found(true, "", "").is_ok());
        assert!(found(false, "", denied).is_err());
        assert!(found(false, "", &format!("{gone}{denied}")).is_err());
        assert!(found(false, "", "").is_err(), "failed without a reason");
        assert!(find("/does-not-exist", &["-print"]).is_err());
    }

    #[test]
    fn main_branch_thresholds() {
        assert_eq!(main_branch("red", 10, 10), Status::Bad);
        assert_eq!(main_branch("red_anime", 0, 0), Status::Bad);
        assert_eq!(main_branch("blue", 3, 5), Status::Warn); // windows on Wi-Fi: 60 %
        assert_eq!(main_branch("blue", 4, 5), Status::Ok); // exactly 80 %
        assert_eq!(main_branch("blue", 1, 2), Status::Ok); // too few builds to judge
        assert_eq!(main_branch("blue_anime", 9, 12), Status::Warn); // 75 %
    }

    #[test]
    fn host_thresholds() {
        assert_eq!(disk(65.0), Status::Ok);
        assert_eq!(disk(75.0), Status::Warn);
        assert_eq!(disk(85.0), Status::Bad);
        assert_eq!(swap(99.6), Status::Warn);
        assert_eq!(freshness(0), Status::Ok);
        assert_eq!(freshness(1), Status::Ok);
        assert_eq!(freshness(2), Status::Bad);
        assert!(disk_alert_due(90.0, None));
        assert!(!is_own_mount("/definitely/not/here"));
        assert_eq!(
            parse_disk_watch("/data=/host-data, /=/host-root,bad,/data2=/host-data2"),
            vec![
                ("/data".to_string(), "/host-data".to_string()),
                ("/".to_string(), "/host-root".to_string()),
                ("/data2".to_string(), "/host-data2".to_string()),
            ]
        );
        assert!(disk_alert_due(97.0, Some(181)));
        assert!(!disk_alert_due(97.0, Some(60))); // cooling down
        assert!(!disk_alert_due(89.9, None));
        assert_eq!(size_bytes("12.3GB (virtual 16.9GB)"), 12_300_000_000);
        assert_eq!(size_bytes("651kB (virtual 72.1MB)"), 651_000);
        assert_eq!(daily_report_missing(true), Status::Warn);
        assert_eq!(daily_report_missing(false), Status::Bad);
    }

    #[test]
    fn slow_pull_requests_are_named() {
        let now = 1_000.0 * HOUR_MS;
        let b = |building: bool, result: Value, age: f64, took: f64| {
            serde_json::json!({"building": building, "result": result,
                "timestamp": now - age * HOUR_MS, "duration": took * HOUR_MS})
        };
        let jobs = serde_json::json!({"jobs": [
            {"name": "devops-deploy-pipeline"},
            {"name": "seed-app-pipeline-mb", "jobs": [
                {"name": "main", "builds": [b(true, Value::Null, 30.0, 0.0)]},
                {"name": "PR-1", "builds": [b(true, Value::Null, 7.0, 0.0), b(false, "NOT_BUILT".into(), 20.0, 13.0)]},
                {"name": "PR-2", "builds": [b(true, Value::Null, 6.0, 0.0)]},
                {"name": "PR-3", "builds": [b(false, "SUCCESS".into(), 20.0, 9.0), b(false, "SUCCESS".into(), 60.0, 9.0)]},
                {"name": "PR-4", "builds": [b(false, "FAILURE".into(), 5.0, 4.0)]},
            ]},
            {"name": "rust-app-pipeline-mb", "jobs": [
                {"name": "PR-9", "builds": [b(true, Value::Null, 50.0, 0.0)]},
            ]},
        ]});
        let (open, done) = slow_prs(&jobs, now);
        assert_eq!(list_waits(&open), "rust #9 50h, seed #1 7h");
        assert_eq!(list_waits(&done), "seed #3 9h");
        assert_eq!(slow_prs(&serde_json::json!({}), now), (vec![], vec![]));
        assert_eq!(pr_wait(0.0), Status::Ok);
        assert_eq!(pr_wait(6.0), Status::Ok);
        assert_eq!(pr_wait(6.1), Status::Warn);
        assert_eq!(pr_wait(48.1), Status::Bad);
    }

    #[test]
    fn a_red_workflow_on_main_is_found() {
        const NONE: [&str; 0] = [];
        let target = |state: &str| serde_json::json!({"status": {"contexts": [{"context": "jenkins", "state": state}]}});
        let run = |id: u64, number: u64, conclusion: Value| serde_json::json!({"workflow_id": id, "run_number": number, "name": format!("w{id}"), "conclusion": conclusion});
        let runs = |list: Vec<Value>| serde_json::json!({"total_count": list.len(), "workflow_runs": list});
        let red = |state: &str, list: Vec<Value>| red_lamps(&target(state), &runs(list)).unwrap();

        // The case of 2027-01-01: Jenkins green, one workflow red
        assert_eq!(
            red("SUCCESS", vec![run(1, 5, "failure".into())]),
            ["w1 failure"]
        );
        for bad in [
            "cancelled",
            "timed_out",
            "action_required",
            "startup_failure",
            "stale",
        ] {
            assert_eq!(
                red("SUCCESS", vec![run(1, 1, bad.into())]).len(),
                1,
                "{bad}"
            );
        }
        assert_eq!(red("FAILURE", vec![]), ["jenkins failure"]);
        // Not red: good results, and a run without a result yet
        for good in [
            "success".into(),
            "neutral".into(),
            "skipped".into(),
            Value::Null,
        ] {
            assert_eq!(red("SUCCESS", vec![run(1, 1, good)]), NONE);
        }
        assert_eq!(red("PENDING", vec![]), NONE);
        // Only the newest run of a workflow counts, in any order
        let (old, new) = (run(1, 1, "failure".into()), run(1, 2, "success".into()));
        assert_eq!(red("SUCCESS", vec![old.clone(), new.clone()]), NONE);
        assert_eq!(red("SUCCESS", vec![new.clone(), old]), NONE);
        assert_eq!(
            red("SUCCESS", vec![new, run(2, 1, "failure".into())]),
            ["w2 failure"]
        );
        // Incomplete answers are errors, never "no red lamp"
        assert!(
            red_lamps(
                &target("SUCCESS"),
                &serde_json::json!({"message": "Not Found"})
            )
            .is_err()
        );
        assert!(
            red_lamps(
                &target("SUCCESS"),
                &serde_json::json!({"total_count": 2, "workflow_runs": []})
            )
            .is_err()
        );
    }

    #[test]
    fn repositories_that_cannot_be_seen_are_named() {
        let seen = [("a".to_string(), true), ("empty".to_string(), false)];
        let (status, text) = lamp_report(&seen, &[], "a, empty,hidden");
        assert_eq!(status, Status::Warn);
        assert!(text.contains("看不到 1 個: hidden"), "{text}");
        assert!(text.contains("看了 1 個專案"), "{text}");
        // Everything seen
        assert_eq!(lamp_report(&seen, &[], "a,empty").0, Status::Ok);
        // No list: not proven, so not green
        assert_eq!(lamp_report(&seen, &[], " ").0, Status::Warn);
        // A red lamp stays red, and the unseen one is still named
        let (status, text) = lamp_report(&seen, &["a: x failure".into()], "a,hidden");
        assert_eq!(status, Status::Bad);
        assert!(
            text.contains("a: x failure") && text.contains("hidden"),
            "{text}"
        );
    }

    #[test]
    fn a_report_about_a_failed_run_is_bad() {
        // The headings must be the ones that the script writes
        let script = include_str!("../../../agents/daily-ci-agent/scripts/daily-run.sh");
        for marker in AGENT_FAILED {
            assert!(script.contains(marker), "{marker}");
            assert_eq!(daily_report(&format!("# Report\n{marker}\n")), Status::Bad);
        }
        assert_eq!(daily_report("# Report\n- Fixed today: 0\n"), Status::Ok);
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(base64(b"admin:pw"), "YWRtaW46cHc=");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
    }
}
