#!/usr/bin/env rust-script
//! 規格發佈 —— 把 main 上 docs/specs/<slug>/ 的每一次提交,變成文件中心(BookStack)的一個版本。
//!
//! 正本永遠是 git;這支只會「補上缺的版本」。書架 = 專案、書 = slug、頁 = SRS/SDD/…。
//! 版本數的定義:一頁的版本數 = main 上碰過那個檔案的提交數。對得上就什麼都不做,所以重跑安全。
//! SRS/SDD 每一版另附一份 Word,檔名帶版本(BookStack 附件不留舊版)。Word 轉出來會逐行核對,
//! 漏一行就不上傳(2026-08-28 發生過「只有封面和目錄」的空殼 Word)。
//!
//! 用法:
//!   spec-publisher.rs                 發佈(補上所有缺的版本)
//!   spec-publisher.rs --if-new        main 沒動、上次又全部成功 → 直接結束(排程用)
//!   spec-publisher.rs --only <slug>   只處理一個 slug
//!   spec-publisher.rs --check         只讀:逐頁比對版本數與內容,有差就 exit 1
//!   spec-publisher.rs --layout <SRS|SDD> <in.md> <out.docx>   本機試轉一份 Word
//!   rust-script --test spec-publisher.rs                      單元測試
//!
//! API 權杖在 Mac 鑰匙圈(service = arcana-boo-bookstack-api),不進 argv、不印。
//! 連線走 ssh 通道到 bluesea 的 127.0.0.1:6875,不經過對外的登入牆。
//!
//! ```cargo
//! [dependencies]
//! serde_json = "1"
//! ureq = { version = "2", features = ["json"] }
//! zip = { version = "2", default-features = false, features = ["deflate"] }
//! regex = "1"
//! ```

use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const REPO_URL: &str = "https://github.com/jrjohn/arcana-ai-bpm.git";
const SHELF: &str = "arcana-ai-bpm";
const SPECS: &str = "docs/specs";
const PAGES: [&str; 6] = ["SRS", "SDD", "UIUX", "PR-NOTES", "TEST-REPORT", "PM-REVIEW"];
const WORD: [&str; 2] = ["SRS", "SDD"];
const SSH_HOST: &str = "bluesea";
const LOCAL_PORT: u16 = 16875;
const KEYCHAIN: &str = "arcana-boo-bookstack-api";

type Res<T> = Result<T, String>;

// ── git 上的一個版本 ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
struct Commit { sha: String, date: String, subject: String }

impl Commit {
    /// squash 合併的主旨結尾是 (#884);沒有就是直接提交。
    fn pr(&self) -> Option<String> {
        Regex::new(r"\(#(\d+)\)\s*$").unwrap().captures(&self.subject).map(|c| c[1].to_string())
    }
    fn short(&self) -> &str { &self.sha[..8.min(self.sha.len())] }
}

fn header_field(md: &str, key: &str) -> Option<String> {
    let end = md.find("-->").unwrap_or(0);
    md[..end].lines().find_map(|l| l.trim().strip_prefix(key)?.strip_prefix(':').map(|v| v.trim().to_string()))
        .filter(|v| !v.is_empty())
}

/// BookStack 的版本說明上限 180 字。
fn changelog(c: &Commit, md: &str) -> String {
    let pr = c.pr().map_or("無 PR".into(), |n| format!("PR #{n}"));
    let inst = header_field(md, "Sdlc-Instance").unwrap_or_else(|| "無".into());
    format!("{pr} · {} · 流程實例 {inst} · git {}", c.date, c.short()).chars().take(180).collect()
}

fn attachment_name(kind: &str, version: usize, c: &Commit) -> String {
    match c.pr() { Some(n) => format!("{kind}_v{version}_PR{n}.docx"), None => format!("{kind}_v{version}_{}.docx", c.short()) }
}

/// 還缺哪幾版。遠端比 git 多 = 有人在網頁上改過或歷史被改寫,不能亂補。
fn missing(git: usize, remote: usize) -> Res<std::ops::Range<usize>> {
    if remote > git { return Err(format!("遠端有 {remote} 版、git 只有 {git} 版")); }
    Ok(remote..git)
}

// ── 規格 md 的結構 ───────────────────────────────────────────────────────────

/// 項目裡的屬性表:格子內容可以跨很多行(這在 markdown 表格裡是畫不出來的)。
#[derive(Debug, Default, PartialEq)]
struct Item { heading: String, rows: Vec<(String, String)>, tail: String }

fn is_item(l: &str) -> bool { Regex::new(r"^### (REQ|SDD|NFR)-[A-Z0-9-]*\d").unwrap().is_match(l) }

/// 屬性列的開頭 → (名稱, 其餘)
fn row_start(l: &str) -> Option<(String, String)> {
    let r = l.strip_prefix("| **")?;
    let (name, rest) = r.split_once("** | ")?;
    (!name.contains('|')).then(|| (name.to_string(), rest.to_string()))
}

/// 從 i 開始讀一列(可能跨行),回傳 (名稱, 內容, 下一行)。收尾 = 以 " |" 結束,而且後面是新的一列或空行。
fn read_row(ls: &[&str], i: usize) -> Option<(String, String, usize)> {
    let (name, first) = row_start(ls[i])?;
    let mut buf = vec![first];
    let mut j = i;
    loop {
        let closes = buf.last().unwrap().ends_with(" |")
            && ls.get(j + 1).map_or(true, |n| n.trim().is_empty() || row_start(n).is_some());
        if closes {
            let last = buf.pop().unwrap();
            buf.push(last[..last.len() - 2].to_string());
            return Some((name, buf.join("\n"), j + 1));
        }
        j += 1;
        let next = ls.get(j)?;
        if is_item(next) { return None; }
        buf.push(next.to_string());
    }
}

const NL: &str = "<br />";

/// 一般表格列裡的 | 可能是內文(`a|b`、`x | sort`)。欄位分隔 = 程式碼以外、兩邊有空白的 |;其他的換成 sub。
fn inner_pipes(row: &str, sub: &str) -> String {
    if !(row.starts_with("| ") && row.ends_with(" |")) { return row.to_string(); }
    let cs: Vec<char> = row.chars().collect();
    let ticks = cs.iter().filter(|c| **c == '`').count() % 2 == 0;   // 反引號沒成對就不拿來判斷
    let (mut out, mut code) = (String::new(), false);
    for (i, c) in cs.iter().enumerate() {
        if *c == '`' && ticks { code = !code; }
        let sep = !code && (i == 0 || cs[i - 1] == ' ') && (i + 1 == cs.len() || cs[i + 1] == ' ');
        if *c == '|' && !sep { out.push_str(sub); } else { out.push(*c); }
    }
    out
}

/// 網頁版:跨行的格子接成一行。可以完全還原(unweb),所以「和 main 一字不差」驗得出來。
fn web(md: &str) -> String {
    let ls: Vec<&str> = md.split('\n').collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < ls.len() {
        match read_row(&ls, i) {
            Some((n, v, next)) => {
                out.push(format!("| **{n}** | {} |", v.replace('|', "\\|").replace('\n', NL)));
                i = next;
            }
            None => { out.push(inner_pipes(ls[i], "\\|")); i += 1; }
        }
    }
    let s = out.join("\n");
    if unweb(&s) == md { s } else { md.to_string() }
}
fn unweb(page: &str) -> String {
    page.split('\n').map(|l| match row_start(l) {
        Some((n, r)) if r.ends_with(" |") => format!("| **{n}** | {} |", r[..r.len() - 2].replace(NL, "\n").replace("\\|", "|")),
        _ if l.starts_with("| ") && l.ends_with(" |") => l.replace("\\|", "|"),
        _ => l.to_string(),
    }).collect::<Vec<_>>().join("\n")
}

fn strip_comments(md: &str) -> String { Regex::new(r"(?s)^\s*<!--.*?-->\s*").unwrap().replace(md, "").into_owned() }

/// 依 `## ` 切章節;程式碼區塊與屬性表裡的 `## ` 不算。
fn sections(md: &str) -> Vec<(String, Vec<String>)> {
    let text = strip_comments(md);
    let ls: Vec<&str> = text.split('\n').collect();
    let mut out = vec![(String::new(), Vec::new())];
    let (mut i, mut fence) = (0, false);
    while i < ls.len() {
        if !fence { if let Some((_, _, next)) = read_row(&ls, i) {
            out.last_mut().unwrap().1.extend(ls[i..next].iter().map(|s| s.to_string())); i = next; continue;
        } }
        let l = ls[i];
        if l.starts_with("```") { fence = !fence; }
        if !fence && l.starts_with("## ") { out.push((l[3..].trim().to_string(), Vec::new())); }
        else { out.last_mut().unwrap().1.push(l.to_string()); }
        i += 1;
    }
    out
}

fn items(body: &[String]) -> (Vec<String>, Vec<Item>) {
    let ls: Vec<&str> = body.iter().map(String::as_str).collect();
    let (mut pre, mut out, mut i) = (Vec::new(), Vec::<Item>::new(), 0);
    while i < ls.len() {
        if is_item(ls[i]) { out.push(Item { heading: ls[i][4..].to_string(), ..Default::default() }); i += 1; continue; }
        match out.last_mut() {
            None => pre.push(ls[i].to_string()),
            Some(it) => {
                if let Some((n, v, next)) = read_row(&ls, i) { it.rows.push((n, v)); i = next; continue; }
                let t = ls[i].trim();
                if t != "| 屬性 | 內容 |" && !(t.starts_with("|--") && t.ends_with('|')) { it.tail.push_str(ls[i]); it.tail.push('\n'); }
            }
        }
        i += 1;
    }
    (pre, out)
}

// ── 依範本排版(Word 用) ─────────────────────────────────────────────────────

/// 內文放進轉檔器前先避開它的坑:`#` 開頭會變章節、`---` 整行會消失、含 `---` 的表格列會被略過、
/// 沒收尾的 ``` 會吞掉後面、粗體裡夾程式碼會重複印、`**/api/**` 會被當成粗體而漏字、表格列不能跨行。
fn safe(text: &str, literal: bool) -> String {
    let text = &if literal { text.to_string() } else { join_rows(text).lines().map(|l| inner_pipes(l, "\u{ff5c}")).collect::<Vec<_>>().join("\n") };
    let code = Regex::new(r"`[^`]+`").unwrap();
    let odd = text.lines().filter(|l| l.starts_with("```")).count() % 2 == 1;
    let bold = Regex::new(r"\*\*(.+?)\*\*").unwrap();
    let mut fence = false;
    text.lines().map(|l| {
        if l.starts_with("```") { if odd { return format!(" {l}"); } fence = !fence; return l.to_string(); }
        if fence { return l.to_string(); }
        let rule = Regex::new(r"^\|[\s:|-]+\|$").unwrap().is_match(l);
        let l = &code.replace_all(l, |c: &regex::Captures| if c[0].contains("**") { c[0].replace('*', "*\u{200b}") } else { c[0].to_string() });
        let mut s = bold.replace_all(l, |c: &regex::Captures| c[0].replace('`', "")).into_owned();
        if l.starts_with('|') && !rule { s = s.replace("---", "--\u{200b}-"); }
        if literal && ["#", "|", "---", "***"].iter().any(|p| l.starts_with(p)) { s = format!(" {s}"); }
        s
    }).collect::<Vec<_>>().join("\n")
}

/// 標題後面緊接表格時,轉檔器會先跳頁、留一大片空白;中間放一句話就不會。
fn lead(text: String) -> String { if text.trim_start().starts_with('|') { format!("如下表:\n\n{}", text.trim_start()) } else { text } }

/// 一般表格裡跨行的列接成一行;接不起來(找不到收尾的 |)就原樣留著。
fn join_rows(text: &str) -> String {
    let ls: Vec<&str> = text.lines().collect();
    let (mut out, mut i, mut fence) = (Vec::<String>::new(), 0, false);
    while i < ls.len() {
        if ls[i].starts_with("```") { fence = !fence; }
        let end = if !fence && ls[i].starts_with("| ") && !ls[i].ends_with('|') {
            (i + 1..ls.len()).take_while(|j| !ls[*j].starts_with("| ") && !ls[*j].starts_with('#')).find(|j| ls[*j].ends_with(" |"))
        } else { None };
        match end {
            Some(j) => { out.push(ls[i..=j].join(" ")); i = j + 1; }
            None => { out.push(ls[i].to_string()); i += 1; }
        }
    }
    out.join("\n")
}

/// 章節內的小標往下降一級(本來的 ## 變成 ###,所以 ### 要變 ####)。
fn demote(body: &[String]) -> String {
    let mut fence = false;
    body.iter().map(|l| {
        if l.starts_with("```") { fence = !fence; }
        let h = l.chars().take_while(|c| *c == '#').count();
        if !fence && (3..=4).contains(&h) && l[h..].starts_with(' ') { format!("#{l}") } else { l.clone() }
    }).collect::<Vec<_>>().join("\n")
}

/// (標籤, 屬性名);沒列到的屬性一律進「其他資訊」,不會不見。
const REQ_ROWS: [(&str, &str); 3] = [("需求敘述(Statement)", "描述"), ("緣由(Rationale)", "來源"), ("驗證方法(Verification Method)", "驗證方法")];
const SDD_ROWS: [(&str, &str); 4] = [("設計敘述(Design)", "描述"), ("元件(Components)", "components"), ("對應需求(Requirements)", "reqTrace"), ("風險(Risks)", "risks")];

fn render_item(it: &Item, sdd: bool) -> String {
    let labels: &[(&str, &str)] = if sdd { &SDD_ROWS } else { &REQ_ROWS };
    let (id, name) = it.heading.split_once(": ").or_else(|| it.heading.split_once(' ')).unwrap_or((&it.heading, ""));
    let mut o = format!("### [{id}] {name}\n\n");
    let mut put = |label: &str, text: &str| if !text.trim().is_empty() { o.push_str(&format!("**{label}**\n\n{}\n\n", safe(text, true))); };
    let tail = Regex::new(r"(?m)^\*\*接受標準\*\*[:\x{ff1a}]\s*$").unwrap().replace(&it.tail, "").into_owned();
    for (label, key) in labels {
        if *key == "驗證方法" { put("驗收標準(Acceptance Criteria)", &tail); }
        for (_, v) in it.rows.iter().filter(|r| r.0 == *key) { put(label, v); }
    }
    let rest: Vec<String> = it.rows.iter().filter(|r| r.0 != "ID" && r.0 != "名稱" && !labels.iter().any(|l| l.1 == r.0))
        .map(|(n, v)| format!("{n}:{v}")).collect();
    put("其他資訊(More Information)", &rest.join("\n"));
    if sdd { put("補充", &tail); }
    o
}

fn bare(title: &str) -> &str { title.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ') }

struct Doc<'a> { kind: &'a str, slug: &'a str, history: &'a [(Commit, String)] }

/// 依 app-requirements-skill 的 srs-template / sdd-template 重新排版。
fn layout(d: &Doc, md: &str) -> String {
    let sdd = d.kind == "SDD";
    let (cur, _) = d.history.last().expect("至少一版");
    let title = if sdd { "Software Design Description" } else { "Software Requirements Specification" };
    let zh = if sdd { "軟體設計規格書" } else { "軟體需求規格書" };
    let chapters: &[&str] = if sdd { &["Introduction(簡介)", "Design Overview(設計總覽)", "Design Views(設計項目)", "Decisions(實作決定)", "Appendixes(附錄)"] }
        else { &["Introduction(簡介)", "Requirements(需求)", "Quality of Service(非功能需求)", "Edge Cases(邊界情況)", "Verification(驗證)", "Appendixes(附錄)"] };
    let place = |t: &str| -> usize { match (sdd, bare(t)) {
        (false, "問題陳述") => 0, (false, "需求項目") => 1, (false, "非功能需求") => 2, (false, "邊界情況") => 3,
        (false, t) if t.contains("驗收條件") || t.contains("RTM") => 4,
        (true, "設計取向") => 1, (true, "設計項目") => 2, (true, "影響的檔案" | "實作步驟") => 3,
        _ => chapters.len() - 1,
    } };
    let mut body = vec![String::new(); chapters.len()];
    let purpose = if sdd { "說明這項功能「怎麼做」:元件、對應的需求、風險。給實作、審查和之後維護的人看。" }
        else { "說明這項功能「要做到什麼」:每條需求、驗收標準、怎麼驗證。給實作、測試和驗收的人看。" };
    body[0] = format!("### 文件目的\n\n{purpose}\n\n正本在 git:`{SPECS}/{}/{}.md`。這份 Word 由發佈程式依範本排版,內容沒有增減。\n\n", d.slug, d.kind);
    for (t, b) in sections(md) {
        if t.is_empty() {   // 只有大標題;其他文字放附錄
            let left: Vec<String> = b.into_iter().filter(|l| !l.starts_with("# ") && !l.trim().is_empty() && l.trim() != "---").collect();
            if !left.is_empty() { body.last_mut().unwrap().push_str(&format!("### 前言\n\n{}\n\n", safe(&left.join("\n"), true))); }
            continue;
        }
        if t == "文件資訊" { body[0].push_str(&format!("### 文件資訊\n\n{}\n\n", lead(safe(&b.join("\n"), false)))); continue; }
        let (pre, its) = items(&b);
        let slot = &mut body[place(&t)];
        if its.is_empty() { slot.push_str(&format!("### {}\n\n{}\n\n", bare(&t), lead(safe(&demote(&b), false)))); continue; }
        if pre.iter().any(|l| !l.trim().is_empty()) { slot.push_str(&format!("### 說明\n\n{}\n\n", safe(&demote(&pre), false))); }
        for it in &its { slot.push_str(&render_item(it, sdd)); }
    }
    let mut o = format!("# {title}\n## {zh}\n## For {}\n\n**文件編號:** {}-{}\n**版本:** {}.0\n**專案名稱:** {}\n**作者:** sdlc-code-flow\n**最後更新:** {}\n**文件狀態:** 已合併進 main({})\n\n## Table of Contents\n\n## Revision History\n\n| 版本 | 日期 | 變更原因 | 流程實例 |\n|---|---|---|---|\n",
        d.slug, d.kind, d.slug, d.history.len(), SHELF, cur.date, cur.pr().map_or(cur.short().to_string(), |n| format!("PR #{n}")));
    for (i, (c, inst)) in d.history.iter().enumerate() {
        o.push_str(&format!("| {}.0 | {} | {}(git {}) | {inst} |\n", i + 1, c.date, c.subject.replace('|', "/").replace("---", "—"), c.short()));
    }
    for (i, (t, b)) in chapters.iter().zip(&body).enumerate() {
        o.push_str(&format!("\n## {}. {t}\n\n{}", i + 1, if b.trim().is_empty() { "本版沒有這一節的內容。\n" } else { b }));
    }
    o
}

// ── Word:轉檔 + 逐行核對 ────────────────────────────────────────────────────

fn norm(s: &str) -> String { s.chars().filter(|c| !c.is_whitespace() && !"*`#|\u{ff5c}\u{200b}\\".contains(*c)).collect() }

fn docx_text(bytes: &[u8]) -> Res<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut x = String::new();
    z.by_name("word/document.xml").map_err(|e| e.to_string())?.read_to_string(&mut x).map_err(|e| e.to_string())?;
    let t = Regex::new(r"<w:t(?: [^>]*)?>([^<]*)</w:t>").unwrap();
    Ok(t.captures_iter(&x).map(|c| c[1].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")).collect())
}

fn item_ids(md: &str) -> Vec<String> {
    Regex::new(r"(?m)^### ((?:REQ|SDD|NFR)-[A-Z0-9-]*\d+)").unwrap().captures_iter(md).map(|c| c[1].to_string()).collect()
}

/// 每一條需求都在、每一行內文都在。回傳需求條數。
fn verify_docx(md: &str, bytes: &[u8]) -> Res<usize> {
    let have = norm(&docx_text(bytes)?);
    let ids = item_ids(md);
    if let Some(id) = ids.iter().find(|id| !have.contains(&format!("[{id}]"))) { return Err(format!("Word 少了 {id}")); }
    let (text, mut fence) = (strip_comments(md), None::<bool>);
    for l in text.lines().filter(|l| !l.starts_with("# ") && !is_item(l) && !(l.starts_with("## ") && ["需求項目", "設計項目"].contains(&bare(&l[3..])))) {
        if l.starts_with("```") { fence = if fence.is_some() { None } else { Some(l.contains("mermaid")) }; continue; }
        if fence == Some(true) { continue; }   // 流程圖會畫成圖
        // 表格一格一格比;屬性名稱換成範本的標籤了,只比內容
        let l = Regex::new(r"^\| \*\*[^*|]+\*\* \| ").unwrap().replace(l, "");
        for cell in if l.starts_with('|') { l.split('|').collect() } else { vec![l.as_ref()] } {
            let n = norm(bare(cell.trim_start_matches(['#', ' '])));
            if n.is_empty() || n.chars().all(|c| "-:".contains(c)) || ["屬性", "內容", "接受標準:", "接受標準\u{ff1a}"].contains(&n.as_str()) { continue; }
            if !have.contains(&n) { return Err(format!("Word 少了這一行:{}", cell.chars().take(80).collect::<String>())); }
        }
    }
    Ok(ids.len())
}

fn to_docx(dir: &Path, name: &str, laid: &str) -> Res<Vec<u8>> {
    let conv = home().join("Library/Application Support/spec-publisher/converter/md-to-docx.js");
    let (md, out) = (dir.join("in.md"), dir.join(name));
    std::fs::write(&md, laid).map_err(|e| e.to_string())?;
    let r = Command::new("node").arg(&conv).arg(&md).arg(&out).output().map_err(|e| format!("node:{e}"))?;
    if !r.status.success() { return Err(format!("轉檔失敗:{}", String::from_utf8_lossy(&r.stderr).chars().take(300).collect::<String>())); }
    std::fs::read(&out).map_err(|e| e.to_string())
}

// ── git ──────────────────────────────────────────────────────────────────────

fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").expect("HOME")) }
fn cache() -> PathBuf { home().join(".cache/spec-publisher") }

fn git(args: &[&str]) -> Res<String> {
    let o = Command::new("git").arg("--git-dir").arg(cache().join("aaf.git")).args(args).output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(format!("git {}:{}", args[0], String::from_utf8_lossy(&o.stderr).trim())); }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// 自己的一份 bare clone,不碰 ~/Documents(launchd 讀不到那裡,也不會和別人的工作目錄互相影響)。
fn sync_repo() -> Res<String> {
    let helper = "credential.helper=!gh auth git-credential";
    if !cache().join("aaf.git").exists() {
        std::fs::create_dir_all(cache()).map_err(|e| e.to_string())?;
        let ok = Command::new("git").args(["-c", helper, "clone", "-q", "--bare", "--single-branch", "--branch", "main", REPO_URL]).arg(cache().join("aaf.git")).status().map_err(|e| e.to_string())?;
        if !ok.success() { return Err("clone 失敗".into()); }
    }
    git(&["-c", helper, "fetch", "-q", REPO_URL, "+refs/heads/main:refs/heads/main"])?;
    Ok(git(&["rev-parse", "main"])?.trim().to_string())
}

/// 舊 → 新
fn commits(path: &str) -> Res<Vec<Commit>> {
    Ok(git(&["log", "--first-parent", "--reverse", "--diff-filter=AM", "--date=format:%Y-%m-%d", "--format=%H%x09%cd%x09%s", "main", "--", path])?
        .lines().filter_map(|l| { let mut p = l.splitn(3, '\t'); Some(Commit { sha: p.next()?.into(), date: p.next()?.into(), subject: p.next()?.into() }) }).collect())
}

fn specs() -> Res<BTreeMap<String, Vec<String>>> {
    let mut m = BTreeMap::<String, Vec<String>>::new();
    for p in git(&["ls-tree", "-r", "--name-only", "main", SPECS])?.lines() {
        let q: Vec<&str> = p.split('/').collect();
        if let [_, _, slug, f] = q[..] { if let Some(k) = f.strip_suffix(".md").filter(|k| PAGES.contains(k)) { m.entry(slug.into()).or_default().push(k.into()); } }
    }
    for v in m.values_mut() { v.sort_by_key(|k| PAGES.iter().position(|p| p == k)); }
    Ok(m)
}

// ── BookStack ────────────────────────────────────────────────────────────────

struct Tunnel(Child);
impl Drop for Tunnel { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
fn tunnel() -> Res<Tunnel> {
    let t = Tunnel(Command::new("ssh").args(["-N", "-o", "BatchMode=yes", "-o", "ExitOnForwardFailure=yes", "-o", "ConnectTimeout=15", "-L", &format!("127.0.0.1:{LOCAL_PORT}:127.0.0.1:6875"), SSH_HOST])
        .stdin(Stdio::null()).spawn().map_err(|e| e.to_string())?);
    for _ in 0..40 {
        if std::net::TcpStream::connect(("127.0.0.1", LOCAL_PORT)).is_ok() { return Ok(t); }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Err("ssh 通道 20 秒內沒接通".into())
}

struct Api { auth: String }
impl Api {
    fn new() -> Res<Api> {
        let o = Command::new("security").args(["find-generic-password", "-s", KEYCHAIN, "-w"]).output().map_err(|e| e.to_string())?;
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if t.is_empty() { return Err(format!("鑰匙圈沒有 {KEYCHAIN}")); }
        Ok(Api { auth: format!("Token {t}") })
    }
    fn req(&self, m: &str, path: &str) -> ureq::Request {
        ureq::request(m, &format!("http://127.0.0.1:{LOCAL_PORT}/api/{path}")).set("Authorization", &self.auth).set("Accept", "application/json").timeout(std::time::Duration::from_secs(90))
    }
    fn done(r: Result<ureq::Response, ureq::Error>, what: &str) -> Res<Value> {
        match r {
            Ok(r) => Ok(r.into_json().unwrap_or(Value::Null)),
            Err(ureq::Error::Status(c, r)) => Err(format!("{what} → {c} {}", r.into_string().unwrap_or_default().chars().take(200).collect::<String>())),
            Err(e) => Err(format!("{what} → {e}")),
        }
    }
    fn get(&self, p: &str) -> Res<Value> { Self::done(self.req("GET", p).call(), p) }
    fn send(&self, m: &str, p: &str, b: Value) -> Res<Value> { Self::done(self.req(m, p).send_json(b), p) }
    fn list(&self, kind: &str) -> Res<Vec<Value>> {
        let mut all = Vec::new();
        loop {
            let v = self.get(&format!("{kind}?count=500&sort=+id&offset={}", all.len()))?;
            let d = v["data"].as_array().cloned().ok_or_else(|| format!("{kind} 回應沒有 data"))?;
            all.extend(d.iter().cloned());
            if d.is_empty() || all.len() as u64 >= v["total"].as_u64().unwrap_or(0) { return Ok(all); }
        }
    }
    fn attach(&self, page: u64, name: &str, bytes: &[u8]) -> Res<()> {
        let b = "----spec-publisher-7f3a9c";
        let mut body = Vec::new();
        for (k, v) in [("name", name.to_string()), ("uploaded_to", page.to_string())] { write!(body, "--{b}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").unwrap(); }
        write!(body, "--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/vnd.openxmlformats-officedocument.wordprocessingml.document\r\n\r\n").unwrap();
        body.extend_from_slice(bytes);
        write!(body, "\r\n--{b}--\r\n").unwrap();
        Self::done(self.req("POST", "attachments").set("Content-Type", &format!("multipart/form-data; boundary={b}")).send_bytes(&body), "attachments").map(|_| ())
    }
}

fn id_of<'a>(v: &'a [Value], name: &str) -> Option<&'a Value> { v.iter().find(|x| x["name"] == name) }

struct Remote { books: Vec<Value>, pages: Vec<Value>, files: Vec<Value> }
impl Remote {
    fn load(api: &Api) -> Res<Remote> { Ok(Remote { books: api.list("books")?, pages: api.list("pages")?, files: api.list("attachments")? }) }
    fn page(&self, slug: &str, kind: &str) -> Option<&Value> {
        let b = id_of(&self.books, slug)?["id"].as_u64()?;
        self.pages.iter().find(|p| p["book_id"].as_u64() == Some(b) && p["name"] == kind)
    }
}

#[derive(Default)]
struct Tally { versions: usize, words: usize, items: usize, errors: Vec<String> }

fn publish_page(api: &Api, r: &Remote, book: u64, slug: &str, kind: &str, t: &mut Tally) -> Res<()> {
    let path = format!("{SPECS}/{slug}/{kind}.md");
    let cs = commits(&path)?;
    let old = r.page(slug, kind);
    let mut id = old.and_then(|p| p["id"].as_u64());
    let have = old.and_then(|p| p["revision_count"].as_u64()).unwrap_or(0) as usize;
    let todo = missing(cs.len(), have)?;
    let mut history = Vec::new();
    for (i, c) in cs.iter().enumerate() {
        let md = git(&["show", &format!("{}:{path}", c.sha)])?;
        history.push((c.clone(), header_field(&md, "Sdlc-Instance").unwrap_or_else(|| "—".into())));
        if todo.contains(&i) {
            let b = json!({"book_id": book, "name": kind, "markdown": web(&md), "changelog": changelog(c, &md),
                "priority": PAGES.iter().position(|p| *p == kind).unwrap_or(9) + 1,
                "tags": [{"name": "git", "value": c.short()}, {"name": "版本", "value": (i + 1).to_string()}, {"name": "PR", "value": c.pr().unwrap_or_else(|| "無".into())}]});
            let v = match id { None => api.send("POST", "pages", b)?, Some(n) => api.send("PUT", &format!("pages/{n}"), b)? };
            id = v["id"].as_u64();
            t.versions += 1;
        }
        let name = attachment_name(kind, i + 1, c);
        let page = id.ok_or("頁面沒有 id")?;
        if WORD.contains(&kind) && !r.files.iter().any(|f| f["name"] == name.as_str() && f["uploaded_to"].as_u64() == Some(page)) {
            let dir = cache().join("work").join(slug); std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let bytes = to_docx(&dir, &name, &layout(&Doc { kind, slug, history: &history }, &md))?;
            t.items += verify_docx(&md, &bytes)?;
            api.attach(page, &name, &bytes)?;
            t.words += 1;
        }
    }
    Ok(())
}

fn publish(only: Option<&str>) -> Res<Tally> {
    let (api, _t) = (Api::new()?, tunnel()?);
    let mut r = Remote::load(&api)?;
    let mut t = Tally::default();
    for (slug, kinds) in specs()?.into_iter().filter(|(s, _)| only.map_or(true, |o| o == s)) {
        let book = match id_of(&r.books, &slug).and_then(|b| b["id"].as_u64()) {
            Some(b) => b,
            None => { let b = api.send("POST", "books", json!({"name": slug, "description": format!("git 正本:{SPECS}/{slug}/")}))?; r.books.push(b.clone()); b["id"].as_u64().ok_or("書沒有 id")? }
        };
        for k in &kinds { if let Err(e) = publish_page(&api, &r, book, &slug, k, &mut t) { eprintln!("❌ {slug}/{k}:{e}"); t.errors.push(format!("{slug}/{k}")); } }
        println!("{slug}:{} 頁", kinds.len());
    }
    // 書架:有新書才更新,不動 John 另外放進去的書
    let shelves = api.list("shelves")?;
    let want: Vec<u64> = specs()?.keys().filter_map(|s| id_of(&r.books, s)?["id"].as_u64()).collect();
    match id_of(&shelves, SHELF).and_then(|s| s["id"].as_u64()) {
        None => { api.send("POST", "shelves", json!({"name": SHELF, "description": "AI-BPM 平台每個功能的規格,來自 git main", "books": want}))?; }
        Some(id) => {
            let mut now: Vec<u64> = api.get(&format!("shelves/{id}"))?["books"].as_array().into_iter().flatten().filter_map(|b| b["id"].as_u64()).collect();
            let n = now.len();
            now.extend(want.iter().filter(|w| !now.contains(w)).copied().collect::<Vec<_>>());
            if now.len() > n { api.send("PUT", &format!("shelves/{id}"), json!({"books": now}))?; }
        }
    }
    Ok(t)
}

/// 只讀核對:每頁版本數 = 提交數、最新內容還原後 = main 上的檔案、每版都有 Word。
fn check(only: Option<&str>) -> Res<(usize, usize, Vec<String>)> {
    let (api, _t) = (Api::new()?, tunnel()?);
    let r = Remote::load(&api)?;
    let (mut pages, mut versions, mut bad) = (0, 0, Vec::new());
    for (slug, kinds) in specs()?.into_iter().filter(|(s, _)| only.map_or(true, |o| o == s)) {
        for k in kinds {
            let path = format!("{SPECS}/{slug}/{k}.md");
            let cs = commits(&path)?;
            let Some(p) = r.page(&slug, &k) else { bad.push(format!("{slug}/{k}:沒有這一頁")); continue };
            let (id, n) = (p["id"].as_u64().unwrap_or(0), p["revision_count"].as_u64().unwrap_or(0) as usize);
            if n != cs.len() { bad.push(format!("{slug}/{k}:{n} 版,提交 {} 次", cs.len())); }
            let got = api.get(&format!("pages/{id}"))?["markdown"].as_str().unwrap_or("").replace("\r\n", "\n");
            if unweb(&got).trim() != git(&["show", &format!("main:{path}")])?.trim() { bad.push(format!("{slug}/{k}:內容和 main 不同")); }
            let w = r.files.iter().filter(|f| f["uploaded_to"].as_u64() == Some(id)).count();
            if WORD.contains(&k.as_str()) && w != cs.len() { bad.push(format!("{slug}/{k}:Word {w} 份,應有 {} 份", cs.len())); }
            pages += 1; versions += n;
        }
    }
    Ok((pages, versions, bad))
}

fn run() -> Res<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let only = a.iter().position(|x| x == "--only").and_then(|i| a.get(i + 1)).map(String::as_str);
    if let Some(i) = a.iter().position(|x| x == "--layout") {
        let [k, src, dst] = &a[i + 1..i + 4] else { return Err("--layout <SRS|SDD> <in.md> <out.docx>".into()) };
        let md = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let h = [(Commit { sha: "0".repeat(40), date: "—".into(), subject: "本機試轉".into() }, "—".to_string())];
        let slug = header_field(&md, "Sdlc-Slug").unwrap_or_default();
        let dst = PathBuf::from(dst);
        let b = to_docx(dst.parent().unwrap_or(Path::new(".")), &dst.file_name().unwrap().to_string_lossy(), &layout(&Doc { kind: k, slug: &slug, history: &h }, &md))?;
        println!("{} 條項目,每一行都在", verify_docx(&md, &b)?);
        return Ok(());
    }
    let tip = sync_repo()?;
    if a.iter().any(|x| x == "--check") {
        let (p, v, bad) = check(only)?;
        println!("核對 {p} 頁、{v} 版,不一致 {}", bad.len());
        for b in &bad { println!("  {b}"); }
        return if bad.is_empty() { Ok(()) } else { Err("有不一致".into()) };
    }
    let mark = cache().join("published-sha");
    if a.iter().any(|x| x == "--if-new") && std::fs::read_to_string(&mark).map_or(false, |s| s.trim() == tip) { return Ok(()); }
    let t = publish(only)?;
    println!("main {}:新增 {} 版、{} 份 Word({} 條項目),失敗 {}", &tip[..8], t.versions, t.words, t.items, t.errors.len());
    if !t.errors.is_empty() { return Err(t.errors.join(", ")); }
    if only.is_none() { std::fs::write(&mark, &tip).map_err(|e| e.to_string())?; }
    Ok(())
}

/// 排程每 10 分鐘一次;連續第 6 次失敗(約 1 小時)寄一封信,之後不再重複寄,成功後歸零。
fn should_alert(fails: u32) -> bool { fails == 6 }

fn main() {
    let scheduled = std::env::args().any(|a| a == "--if-new");
    let counter = cache().join("fails");
    let Err(e) = run() else { if scheduled { let _ = std::fs::remove_file(&counter); } return };
    eprintln!("❌ {e}");
    if scheduled {
        let n = std::fs::read_to_string(&counter).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0u32) + 1;
        let _ = std::fs::write(&counter, n.to_string());
        if should_alert(n) {
            let _ = Command::new("rust-script").arg(home().join("bin/alert-mail.rs")).arg("文件中心:規格自動發佈連續失敗 1 小時")
                .arg(format!("{e}\n\n紀錄:~/Library/Logs/spec-publisher.log")).status();
        }
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    const MD: &str = "<!-- x\n     Sdlc-Instance: abc-1\n -->\n\n# SRS —— s\n\n## 文件資訊\n\n| 項目 | 內容 |\n|---|---|\n| 專案 | `p` |\n\n---\n\n## 1. 問題陳述\n\n壞了\n\n## 2. 需求項目\n\n### REQ-A-001: 甲\n\n| 屬性 | 內容 |\n|-----|------|\n| **ID** | REQ-A-001 |\n| **描述** | 第一行 a | b\n# 不是標題\n--- 也不是線\n最後 |\n| **來源** | PM |\n| **驗證方法** | 測試 |\n\n**接受標準**:\n1. Given 甲\n\n### REQ-A-002: 乙\n\n| 屬性 | 內容 |\n|-----|------|\n| **描述** | 乙描述 |\n| **相關需求** | REQ-A-001 |\n\n## 9. 沒見過的章節\n\n不能不見\n";
    fn c(subject: &str) -> Commit { Commit { sha: "ec6e84b8ffff".into(), date: "2026-11-04".into(), subject: subject.into() } }
    fn laid(md: &str) -> String { layout(&Doc { kind: "SRS", slug: "s", history: &[(c("feat: s (#884)"), "abc-1".into())] }, md) }
    fn docx(text: &str) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        for l in text.lines() { write!(z, "<w:t xml:space=\"preserve\">{}</w:t>", l.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")).unwrap(); }
        z.finish().unwrap().into_inner()
    }
    #[test] fn pr_number() { assert_eq!(c("feat: x (#884)").pr().as_deref(), Some("884")); assert_eq!(c("fix #12 in place").pr(), None); }
    #[test] fn changelog_has_pr_instance_sha() { let s = changelog(&c("feat (#884)"), MD); assert!(s.contains("PR #884") && s.contains("abc-1") && s.contains("ec6e84b8")); assert!(changelog(&c(""), &format!("<!--\nSdlc-Instance: {}\n-->", "x".repeat(400))).chars().count() <= 180); }
    #[test] fn names() { assert_eq!(attachment_name("SRS", 3, &c("f (#884)")), "SRS_v3_PR884.docx"); assert_eq!(attachment_name("SDD", 1, &c("f")), "SDD_v1_ec6e84b8.docx"); }
    #[test] fn missing_is_idempotent() { assert_eq!(missing(3, 3).unwrap().count(), 0); assert_eq!(missing(3, 1).unwrap(), 1..3); assert!(missing(1, 2).is_err()); }
    #[test] fn web_joins_rows_and_reverses() { let w = web(MD); assert!(w.contains("第一行 a \\| b<br /># 不是標題")); assert_ne!(w, MD); assert_eq!(unweb(&w), MD); }
    #[test] fn web_falls_back_when_not_reversible() { let odd = "| **描述** | 已有 <br /> 標記 |\n"; assert_eq!(web(odd), odd); }
    #[test] fn layout_follows_template_and_keeps_all() {
        let l = laid(MD);
        for want in ["## Revision History", "| 1.0 | 2026-11-04 |", "## 2. Requirements", "### [REQ-A-001] 甲", "**需求敘述(Statement)**", "**緣由(Rationale)**", "**驗收標準(Acceptance Criteria)**", "**驗證方法(Verification Method)**", "相關需求:REQ-A-001", "不能不見", " # 不是標題", " --- 也不是線"] { assert!(l.contains(want), "少 {want}\n{l}"); }
        assert!(!l.contains("\n# 不是標題"));
    }
    #[test] fn pipes_inside_cells() {
        let r = "| a | `x | sort` 和 (p|q) | b |";
        assert_eq!(inner_pipes(r, "/"), "| a | `x / sort` 和 (p/q) | b |");
        assert!(web(r).contains("x \\| sort")); assert_eq!(unweb(&web(r)), r);
    }
    #[test] fn table_after_heading_has_a_lead_line() { assert!(laid(MD).contains("### 文件資訊\n\n如下表:\n\n| 項目")); assert_eq!(lead("文字".into()), "文字"); }
    #[test] fn alerts_once_after_an_hour() { assert_eq!((1..20).filter(|n| should_alert(*n)).count(), 1); }
    #[test] fn verify_accepts_full() { assert_eq!(verify_docx(MD, &docx(&laid(MD))).unwrap(), 2); }
    // 對照組:拿掉東西一定要紅
    #[test] fn verify_rejects_missing_item() { assert!(verify_docx(MD, &docx(&laid(MD).replace("[REQ-A-002]", ""))).unwrap_err().contains("REQ-A-002")); }
    #[test] fn verify_rejects_missing_line() { assert!(verify_docx(MD, &docx(&laid(MD).replace("不能不見", ""))).unwrap_err().contains("不能不見")); }
    #[test] fn verify_rejects_empty_shell() { assert!(verify_docx(MD, &docx("Software Requirements Specification\nTable of Contents")).is_err()); }
    #[test] fn safe_unclosed_fence_and_bold_code() { assert_eq!(safe("```\nx", true), " ```\nx"); assert_eq!(safe("**a `b` c**", true), "**a b c**"); assert!(safe("| x --- y | z |", false).contains("\u{200b}")); assert_eq!(safe("|---|---|", false), "|---|---|"); }
    #[test] fn safe_globs_and_split_rows() { assert_eq!(norm(&safe("用 `**/api/**` 攔", true)), "用/api/攔"); assert!(!safe("`**/a/**`", true).contains("**")); assert_eq!(safe("| a | 一\n二 |\n| b | 三 |", false), "| a | 一 二 |\n| b | 三 |"); }
}
