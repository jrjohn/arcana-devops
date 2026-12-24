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
//!   spec-publisher.rs --layout <SRS|SDD|TEST-CASES> <in.md> <out.docx>   本機試轉一份 Word
//!   spec-publisher.rs --product <map.json> <資料夾>   本機試合成《產品總規格》(用本機那份 main)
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
const PAGES: [&str; 7] = ["SRS", "SDD", "TEST-CASES", "UIUX", "PR-NOTES", "TEST-REPORT", "PM-REVIEW"];
const WORD: [&str; 3] = ["SRS", "SDD", "TEST-CASES"];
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

fn is_item(l: &str) -> bool { Regex::new(r"^### (REQ|SDD|NFR|TC)-[A-Z0-9-]*\d").unwrap().is_match(l) }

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
    let stc = d.kind == "TEST-CASES";
    let title = if stc { "Software Test Cases" } else if sdd { "Software Design Description" } else { "Software Requirements Specification" };
    let zh = if stc { "軟體測試案例" } else if sdd { "軟體設計規格書" } else { "軟體需求規格書" };
    let chapters: &[&str] = if stc { &["Introduction(簡介)", "Traceability(追溯表)", "Test Cases(測試案例)", "Appendixes(附錄)"] } else if sdd { &["Introduction(簡介)", "Design Overview(設計總覽)", "Design Views(設計項目)", "Decisions(實作決定)", "Appendixes(附錄)"] }
        else { &["Introduction(簡介)", "Requirements(需求)", "Quality of Service(非功能需求)", "Edge Cases(邊界情況)", "Verification(驗證)", "Appendixes(附錄)"] };
    let place = |t: &str| -> usize { if stc { return if t.contains("追溯") { 1 } else if bare(t) == "測試案例" { 2 } else { 3 }; } match (sdd, bare(t)) {
        (false, "問題陳述") => 0, (false, "需求項目") => 1, (false, "非功能需求") => 2, (false, "邊界情況") => 3,
        (false, t) if t.contains("驗收條件") || t.contains("RTM") => 4,
        (true, "設計取向") => 1, (true, "設計項目") => 2, (true, "影響的檔案" | "實作步驟") => 3,
        _ => chapters.len() - 1,
    } };
    let mut body = vec![String::new(); chapters.len()];
    let purpose = if stc { "每一條需求怎麼驗:測試案例的編號,以及它對應的需求與設計。給測試和驗收的人看。" } else if sdd { "說明這項功能「怎麼做」:元件、對應的需求、風險。給實作、審查和之後維護的人看。" }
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
    Regex::new(r"(?m)^### ((?:REQ|SDD|NFR|TC)-[A-Z0-9-]*\d+)").unwrap().captures_iter(md).map(|c| c[1].to_string()).collect()
}

/// 每一條需求都在、每一行內文都在。回傳需求條數。
fn verify_docx(md: &str, bytes: &[u8]) -> Res<usize> {
    let have = norm(&docx_text(bytes)?);
    let ids = item_ids(md);
    if let Some(id) = ids.iter().find(|id| !have.contains(&format!("[{id}]"))) { return Err(format!("Word 少了 {id}")); }
    let (text, mut fence) = (strip_comments(md), None::<bool>);
    for l in text.lines().filter(|l| !l.starts_with("# ") && !is_item(l) && !(l.starts_with("## ") && ["需求項目", "設計項目", "design", "測試案例"].contains(&bare(&l[3..])))) {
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
fn cache() -> PathBuf { std::env::var_os("SPEC_CACHE").map_or_else(|| home().join(".cache/spec-publisher"), PathBuf::from) }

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
    if only.is_none() {
        let tip = git(&["rev-parse", "main"])?;
        if let Err(e) = publish_product(&api, &mut r, tip.trim(), &mut t) { eprintln!("❌ {PRODUCT}:{e}"); t.errors.push(PRODUCT.into()); }
    }
    // 書架:有新書才更新,不動 John 另外放進去的書
    let shelves = api.list("shelves")?;
    let want: Vec<u64> = std::iter::once(PRODUCT.to_string()).chain(specs()?.into_keys()).filter_map(|s| id_of(&r.books, &s)?["id"].as_u64()).collect();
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

// ── 產品總規格:把每個功能的 SRS 合成一本 ───────────────────────────────────
//
// 內文全部直接取自各功能的 SRS / SDD / TEST-CASES(不改寫);怎麼分區、哪條被取代、哪條只是當輪的工作,
// 寫在 git 的 docs/specs/product-map.json。對照表沒寫到的新功能會自己出現在「還沒分區的新功能」,不會不見。
//
// 編號:各功能的編號會撞(兩個功能都有 REQ-GATE-001),所以這一本前面加功能號 F001、F002…。
// 功能號 = SRS 進 main 的先後,只會往後加,不會變。

const PRODUCT: &str = "產品總規格";
const OVERVIEW: &str = "總覽";
const RETIRED: &str = "已被取代的需求";
const TRACE: &str = "追溯表(需求 → 設計 → 測試案例)";
const TRACE_BACK: &str = "追溯表(設計 → 需求)";

struct Case { id: String, text: String, auto: String }
struct Need { id: String, name: String, text: String, designs: Vec<String>, cases: Vec<Case> }
struct Design { id: String, name: String, needs: Vec<String> }
struct Feature { no: String, slug: String, title: String, area: String, needs: Vec<Need>, designs: Vec<Design> }

fn split_id(h: &str) -> (&str, &str) { h.split_once(": ").or_else(|| h.split_once(' ')).unwrap_or((h, "")) }
fn cell_row(l: &str) -> Vec<String> { inner_pipes(l, "\u{1}").trim_matches('|').split('|').map(|c| c.replace('\u{1}', "|").trim().to_string()).collect() }
fn list(c: &str) -> Vec<String> { c.split('、').map(str::trim).filter(|x| !x.is_empty() && *x != "—").map(String::from).collect() }

/// SRS 給描述,TEST-CASES 給編號、設計與測試案例(它是由 SRS + SDD 產生、CI 驗過一致的)。
fn needs_of(srs: &str, tc: &str) -> (Vec<Need>, Vec<Design>) {
    let mut text = BTreeMap::new();
    for (_, b) in sections(srs) { for it in items(&b).1 {
        let (id, _) = split_id(&it.heading);
        text.insert(id.to_string(), it.rows.iter().find(|r| r.0 == "描述").map(|r| r.1.clone()).unwrap_or_default());
    } }
    let mut cases = BTreeMap::<String, Vec<Case>>::new();
    let (mut needs, mut designs) = (Vec::new(), Vec::new());
    for (t, b) in sections(tc) {
        for it in items(&b).1 {
            let get = |k: &str| it.rows.iter().find(|r| r.0 == k).map(|r| r.1.clone()).unwrap_or_default();
            cases.entry(get("對應需求")).or_default().push(Case { id: split_id(&it.heading).0.into(), text: get("步驟與預期"), auto: get("自動測試") });
        }
        for r in b.iter().filter(|l| l.starts_with("| REQ-") || l.starts_with("| NFR-") || l.starts_with("| SDD-")).map(|l| cell_row(l)).filter(|r| r.len() == 4) {
            if bare(&t).starts_with("追溯表") { needs.push(Need { id: r[0].clone(), name: r[1].clone(), text: String::new(), designs: list(&r[2]), cases: vec![] }); }
            else if bare(&t).starts_with("反向追溯") { designs.push(Design { id: r[0].clone(), name: r[1].clone(), needs: list(&r[2]) }); }
        }
    }
    for n in &mut needs {
        n.text = text.get(&n.id).cloned().unwrap_or_default();
        n.cases = cases.remove(&n.id).unwrap_or_default();
    }
    (needs, designs)
}

fn features(map: &Value) -> Res<Vec<Feature>> {
    let log = git(&["log", "--first-parent", "--reverse", "--diff-filter=A", "--name-only", "--format=", "main", "--", &format!("{SPECS}/*/SRS.md")])?;
    let mut order = Vec::<String>::new();
    for s in log.lines().filter_map(|l| l.split('/').nth(2)) { if !order.iter().any(|o| o == s) { order.push(s.into()); } }
    let mut out = Vec::new();
    for (slug, kinds) in specs()? {
        if !kinds.iter().any(|k| k == "SRS") { continue; }
        let show = |k: &str| git(&["show", &format!("main:{SPECS}/{slug}/{k}.md")]);
        let (needs, designs) = needs_of(&show("SRS")?, &if kinds.iter().any(|k| k == "TEST-CASES") { show("TEST-CASES")? } else { String::new() });
        if needs.is_empty() { return Err(format!("{slug} 沒有 TEST-CASES.md 或裡面沒有需求")); }
        let f = &map["features"][&slug];
        let known = map["areas"].as_array().into_iter().flatten().any(|a| a["id"] == f["area"]);
        let no = order.iter().position(|o| *o == slug).ok_or_else(|| format!("{slug} 找不到進 main 的時間"))? + 1;
        out.push(Feature { no: format!("F{no:03}"), title: f["title"].as_str().unwrap_or(&slug).into(), area: if known { f["area"].as_str().unwrap_or("").into() } else { String::new() }, needs, designs, slug });
    }
    out.sort_by(|a, b| a.no.cmp(&b.no));
    Ok(out)
}

#[derive(PartialEq, Debug)]
enum State<'a> { Live, Task, Replaced(&'a str) }
fn state<'a>(map: &'a Value, slug: &str, id: &str) -> State<'a> {
    let v = &map["items"][format!("{slug}/{id}")];
    if let Some(by) = v["supersededBy"].as_str() { State::Replaced(by) } else if v["kind"] == "task" { State::Task } else { State::Live }
}

/// 這一條放在哪一區:對照表可以把單獨一條改放別區。
fn area_of<'a>(map: &'a Value, f: &'a Feature, id: &str) -> &'a str { map["items"][format!("{}/{id}", f.slug)]["area"].as_str().unwrap_or(&f.area) }

/// 網頁版才有的連結;Word 版一律純文字。
struct Web { book: String, src: BTreeMap<(String, String), String> }   // (slug, 編號或頁名) → 網址
fn anchor(full: &str) -> String { format!("bkmrk-{}", full.to_lowercase()) }

struct Book<'a> { map: &'a Value, fs: &'a [Feature], web: Option<&'a Web>, page_of: BTreeMap<String, String> }
impl Book<'_> {
    fn head(&self, full: &str, name: &str) -> String {
        let name = if name.is_empty() { String::new() } else { format!(":{name}") };
        match self.web {
            Some(_) => format!("<h3 id=\"{}\">{full}{}</h3>", anchor(full), name.replace('`', "").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")),
            None => format!("### {full}{name}"),
        }
    }
    /// 原始規格(SRS / SDD / 測試案例)裡的那一條。
    fn src(&self, f: &Feature, key: &str, show: &str) -> String {
        let find = |k: &str| self.web.and_then(|w| w.src.get(&(f.slug.clone(), k.to_string())));
        // 非功能需求在 SRS 裡是表格的一列,沒有自己的標題可以跳,所以連到那一頁
        match find(key).or_else(|| if key.starts_with("NFR-") { find("SRS") } else { None }) { Some(u) => format!("[{show}]({u})"), None => show.to_string() }
    }
    /// 這一本裡的那一條需求。
    fn need(&self, f: &Feature, id: &str) -> String {
        let full = format!("{}-{id}", f.no);
        match (self.web, self.page_of.get(&full)) {
            (Some(w), Some(p)) => format!("[{full}]({}/page/{p}#{})", w.book, anchor(&full)),
            _ => self.src(f, id, &full),
        }
    }
    fn join(&self, f: &Feature, ids: &[String]) -> String { if ids.is_empty() { "—".into() } else { ids.iter().map(|i| self.src(f, i, &format!("{}-{i}", f.no))).collect::<Vec<_>>().join("、") } }
    fn body(&self, f: &Feature, n: &Need) -> String {
        let mut s = if n.text.is_empty() { String::new() } else { format!("{}\n\n", safe(&n.text, true)) };
        if let Some(t) = self.map["items"][format!("{}/{}", f.slug, n.id)]["note"].as_str() { s.push_str(&format!("**後來改了:** {t}\n\n")); }
        s.push_str(&format!("**設計:** {}\n\n**怎樣算做到(測試案例):**\n\n", self.join(f, &n.designs)));
        for c in &n.cases {
            let auto = if c.auto.starts_with('`') { format!("(自動測試:{})", c.auto) } else { String::new() };
            s.push_str(&format!("- {}:{}{auto}\n", self.src(f, &c.id, &format!("{}-{}", f.no, c.id)), safe(&c.text, true).trim()));
        }
        s
    }
}

fn plain(t: &str) -> String { t.replace('|', "/").replace('\n', " ") }

/// (頁名, 內容)。`web` 沒給就是 Word 用的純文字版。
fn product_pages(map: &Value, fs: &[Feature], web: Option<&Web>) -> Vec<(String, String)> {
    let mut areas: Vec<(String, String, String)> = map["areas"].as_array().into_iter().flatten()
        .map(|a| (a["id"].as_str().unwrap_or("").into(), a["name"].as_str().unwrap_or("").into(), a["intro"].as_str().unwrap_or("").into())).collect();
    areas.push((String::new(), "還沒分區的新功能".into(), "剛合併、還沒放進分區對照表的功能。內容一樣有效。".into()));
    let live = |f: &Feature, id: &str, a: &str| state(map, &f.slug, id) == State::Live && area_of(map, f, id) == a;
    let title = |i: usize| format!("{:02} {}", i + 1, areas[i].1);
    let mut k = Book { map, fs, web, page_of: BTreeMap::new() };
    for (i, (a, _, _)) in areas.iter().enumerate() { for f in fs { for n in f.needs.iter().filter(|n| live(f, &n.id, a)) {
        k.page_of.insert(format!("{}-{}", f.no, n.id), format!("{:02}", i + 1));
    } } }
    let (mut pages, mut table, mut total) = (Vec::new(), String::new(), 0);
    for (i, (id, name, intro)) in areas.iter().enumerate() {
        let mine: Vec<(&Feature, Vec<&Need>)> = fs.iter().map(|f| (f, f.needs.iter().filter(|n| live(f, &n.id, id)).collect::<Vec<_>>())).filter(|x| !x.1.is_empty()).collect();
        if mine.is_empty() { continue; }
        let n: usize = mine.iter().map(|x| x.1.len()).sum();
        total += n;
        table.push_str(&format!("| {name} | {} | {n} | {intro} |\n", mine.len()));
        let mut o = format!("{intro}\n\n這一區有 {} 個功能、{n} 條需求。\n", mine.len());
        for (f, ns) in mine {
            o.push_str(&format!("\n## {} {}\n\n原始文件:{}、{}、{}\n", f.no, f.title, k.src(f, "SRS", "需求 SRS"), k.src(f, "SDD", "設計 SDD"), k.src(f, "TEST-CASES", "測試案例")));
            for r in ns { o.push_str(&format!("\n{}\n\n{}", k.head(&format!("{}-{}", f.no, r.id), &r.name), k.body(f, r))); }
        }
        pages.push((title(i), o));
    }
    let (mut gone, mut ng, mut tasks) = (String::new(), 0, 0);
    let (mut fwd, mut back, mut nr, mut nd, mut nc, mut na) = (String::new(), String::new(), 0, 0, 0, 0);
    for f in fs {
        for r in &f.needs {
            nr += 1; nc += r.cases.len(); na += r.cases.iter().filter(|c| c.auto.starts_with('`')).count();
            let st = match state(map, &f.slug, &r.id) {
                State::Live => "有效".to_string(),
                State::Task => { tasks += 1; "開發工作".into() }
                State::Replaced(by) => {
                    ng += 1;
                    let (bs, bid) = by.split_once('/').unwrap_or((by, ""));
                    let to = fs.iter().find(|x| x.slug == bs).map_or(by.to_string(), |x| format!("{} {}", k.need(x, bid), plain(x.needs.iter().find(|n| n.id == bid).map_or("", |n| &n.name))));
                    gone.push_str(&format!("| {} {} | {to} | {} |\n", k.src(f, &r.id, &format!("{}-{}", f.no, r.id)), plain(&r.name), k.map["items"][format!("{}/{}", f.slug, r.id)]["why"].as_str().unwrap_or("")));
                    "已被取代".into()
                }
            };
            let ids: Vec<String> = r.cases.iter().map(|c| c.id.clone()).collect();
            fwd.push_str(&format!("| {} | {} | {} | {} | {st} |\n", k.need(f, &r.id), plain(&r.name), k.join(f, &r.designs), k.join(f, &ids)));
        }
        for d in &f.designs {
            nd += 1;
            back.push_str(&format!("| {} | {} | {} |\n", k.src(f, &d.id, &format!("{}-{}", f.no, d.id)), plain(&d.name), d.needs.iter().map(|i| k.need(f, i)).collect::<Vec<_>>().join("、")));
        }
    }
    let index: String = k.fs.iter().map(|f| format!("| {} | {} | {} |\n", f.no, f.title, k.src(f, "SRS", &format!("`{}`", f.slug)))).collect();
    let (en, ei, ec) = fs.iter().flat_map(|f| f.needs.iter().map(move |n| (f, n))).find(|(f, n)| n.cases.len() > 1 && n.id.starts_with("REQ-") && state(map, &f.slug, &n.id) == State::Live)
        .map_or(("F001", "REQ-A-001", "TC-A-001-2"), |(f, n)| (f.no.as_str(), n.id.as_str(), n.cases[1].id.as_str()));
    let eg = format!("例:`{en}-{ei}` = 第 {} 個功能的需求 {}。它的第 2 個測試案例是 `{en}-{ec}`。", en[1..].trim_start_matches('0'), &ei[4..]);
    let over = format!("這一本把每個功能的需求合在一起,說明 **AI-BPM 現在應該做到什麼**。\n\n每次有新規格合併進 main,這一本會自動更新。要改內容請走流程,不要在這裡改。\n\n## 分區\n\n| 分區 | 功能數 | 需求數 | 這一區是什麼 |\n|---|---|---|---|\n{table}\n**合計:{total} 條有效的需求。**\n\n沒有放進分區的:\n\n- 被新需求取代的 {ng} 條,列在「{RETIRED}」。\n- 只在開發當下有用的工作事項 {tasks} 條(例如「重新量測」「只改這幾個檔」),列在追溯表,內容在各功能自己的規格裡。\n\n## 編號怎麼追\n\n{eg}\n\n全部 {nr} 條需求、{nd} 段設計、{nc} 個測試案例都在「追溯表」,用 Ctrl+F(Mac 是 ⌘F)找編號。其中 {na} 個測試案例已經對到自動測試,其他的要人工檢視,或測試還沒寫上編號。\n\n## 功能號\n\n| 功能號 | 功能 | 原始規格 |\n|---|---|---|\n{index}");
    pages.insert(0, (OVERVIEW.into(), over));
    if ng > 0 { pages.push((RETIRED.into(), format!("這些需求已經不算數,以右邊那一條為準。\n\n| 舊的 | 現在看這條 | 為什麼 |\n|---|---|---|\n{gone}"))); }
    pages.push((TRACE.into(), format!("每一條需求對應的設計與測試案例。\n\n| 需求 | 名稱 | 設計 | 測試案例 | 狀態 |\n|---|---|---|---|---|\n{fwd}")));
    pages.push((TRACE_BACK.into(), format!("每一段設計是為了哪一條需求。\n\n| 設計 | 名稱 | 需求 |\n|---|---|---|\n{back}")));
    pages
}

fn product_docx(pages: &[(String, String)], version: usize, date: &str) -> Res<Vec<u8>> {
    let mut o = format!("# Software Requirements Specification\n## {PRODUCT}\n## For {SHELF}\n\n**文件編號:** SRS-{SHELF}\n**版本:** {version}.0\n**專案名稱:** {SHELF}\n**作者:** sdlc-code-flow\n**最後更新:** {date}\n**文件狀態:** 已合併進 main\n\n## Table of Contents\n");
    for (i, (t, b)) in pages.iter().enumerate() {
        let t = t.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
        let down: Vec<String> = b.split('\n').map(|l| if l.starts_with("## ") || l.starts_with("### ") { format!("#{l}") } else { l.to_string() }).collect();
        o.push_str(&format!("\n## {}. {t}\n\n{}\n", i + 1, down.join("\n")));
    }
    let dir = cache().join("work").join("product"); std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bytes = to_docx(&dir, &format!("{PRODUCT}.docx"), &o)?;
    let have = norm(&docx_text(&bytes)?);
    let full = Regex::new(r"F\d{3}-(?:REQ|NFR|SDD|TC)-[A-Z0-9-]*\d+").unwrap();
    for (_, b) in pages {
        for l in b.lines().filter(|l| l.starts_with("## ") || l.starts_with("### ")) {
            if !have.contains(&norm(l.trim_start_matches(['#', ' ']))) { return Err(format!("總規格 Word 少了:{l}")); }
        }
        if let Some(m) = full.find_iter(b).find(|m| !have.contains(m.as_str())) { return Err(format!("總規格 Word 少了編號 {}", m.as_str())); }
    }
    Ok(bytes)
}

fn product_map() -> Res<Option<Value>> {
    let path = format!("{SPECS}/product-map.json");
    if git(&["ls-tree", "--name-only", "main", &path])?.trim().is_empty() { return Ok(None); }
    serde_json::from_str(&git(&["show", &format!("main:{path}")])?).map(Some).map_err(|e| format!("product-map.json:{e}"))
}

/// 各功能的頁面裡,每個編號的標題錨點(BookStack 自己取的,所以要讀回來)。
fn sources(api: &Api, r: &Remote, fs: &[Feature]) -> Res<BTreeMap<(String, String), String>> {
    let id = Regex::new(r#"<h\d id="([^"]+)"[^>]*>\s*((?:REQ|SDD|NFR|TC)-[A-Z0-9-]*\d+)"#).unwrap();
    let mut out = BTreeMap::new();
    for f in fs { for kind in ["SRS", "SDD", "TEST-CASES"] {
        let Some(p) = r.page(&f.slug, kind) else { continue };
        let url = format!("/bookstack/books/{}/page/{}", p["book_slug"].as_str().unwrap_or(""), p["slug"].as_str().unwrap_or(""));
        let html = api.get(&format!("pages/{}", p["id"]))?["html"].as_str().unwrap_or("").to_string();
        for c in id.captures_iter(&html) { out.insert((f.slug.clone(), c[2].to_string()), format!("{url}#{}", &c[1])); }
        out.insert((f.slug.clone(), kind.to_string()), url);
    } }
    Ok(out)
}

/// 內容有變的頁才寫;沒變就不增加版本。
fn publish_product(api: &Api, r: &mut Remote, tip: &str, t: &mut Tally) -> Res<()> {
    let Some(map) = product_map()? else { return Ok(()) };
    let fs = features(&map)?;
    r.pages = api.list("pages")?;
    let (book, slug) = {
        if id_of(&r.books, PRODUCT).is_none() { let b = api.send("POST", "books", json!({"name": PRODUCT, "description": "整個產品的需求合成一本,由各功能的 SRS 自動組成"}))?; r.books.push(b); }
        let b = id_of(&r.books, PRODUCT).ok_or("沒有總規格這本書")?;
        (b["id"].as_u64().ok_or("書沒有 id")?, b["slug"].as_str().unwrap_or("").to_string())
    };
    let mut old: Vec<Value> = r.pages.iter().filter(|p| p["book_id"].as_u64() == Some(book)).cloned().collect();
    let mut web = Web { book: format!("/bookstack/books/{slug}"), src: sources(api, r, &fs)? };
    let draft = product_pages(&map, &fs, Some(&web));
    // 頁面之間互相連結要用 BookStack 給的網址代稱,所以新的頁先開空的
    for (i, (name, _)) in draft.iter().enumerate() {
        if id_of(&old, name).is_none() { old.push(api.send("POST", "pages", json!({"book_id": book, "name": name, "markdown": "(產生中)", "priority": i + 1}))?); }
    }
    let base = web.book.clone();
    let real = |md: &str| Regex::new(r"/page/(\d\d)#").unwrap().replace_all(md, |c: &regex::Captures| {
        let s = old.iter().find(|p| p["name"].as_str().is_some_and(|n| n.starts_with(&format!("{} ", &c[1])))).and_then(|p| p["slug"].as_str()).unwrap_or("");
        format!("/page/{s}#")
    }).into_owned();
    web.book = base;
    let pages: Vec<(String, String)> = draft.iter().map(|(n, b)| (n.clone(), real(b))).collect();
    let date = git(&["log", "-1", "--format=%cd", "--date=format:%Y-%m-%d", "main"])?.trim().to_string();
    let mut changed = 0;
    // 總覽最後寫:它的版本就是整本的版本,任何一頁變了都要跟著加一
    for i in (1..pages.len()).chain([0]) {
        let (name, md) = &pages[i];
        let id = id_of(&old, name).and_then(|p| p["id"].as_u64()).ok_or("頁面沒有 id")?;
        let same = api.get(&format!("pages/{id}"))?["markdown"].as_str().unwrap_or("").replace("\r\n", "\n").trim() == md.trim();
        if same && !(i == 0 && changed > 0) { continue; }
        api.send("PUT", &format!("pages/{id}"), json!({"book_id": book, "name": name, "markdown": md, "priority": i + 1, "changelog": format!("{date} · git {}", &tip[..8])}))?;
        changed += 1;
    }
    for p in old.iter().filter(|p| !pages.iter().any(|(n, _)| p["name"] == n.as_str())) {   // 分區改名後留下的舊頁(進資源回收桶,可還原)
        Api::done(api.req("DELETE", &format!("pages/{}", p["id"])).call(), "刪除舊分區頁")?;
    }
    let over = id_of(&old, OVERVIEW).and_then(|p| p["id"].as_u64()).ok_or("沒有總覽")?;
    let had = r.files.iter().filter(|f| f["uploaded_to"].as_u64() == Some(over)).count();
    if changed > 0 || had == 0 {
        let bytes = product_docx(&product_pages(&map, &fs, None), had + 1, &date)?;
        api.attach(over, &format!("{PRODUCT}_v{}_{date}.docx", had + 1), &bytes)?;
        t.words += 1;
    }
    t.versions += changed;
    println!("{PRODUCT}:{} 頁,更新 {changed} 頁", pages.len());
    Ok(())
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
        let [k, src, dst] = &a[i + 1..i + 4] else { return Err("--layout <SRS|SDD|TEST-CASES> <in.md> <out.docx>".into()) };
        let md = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let h = [(Commit { sha: "0".repeat(40), date: "—".into(), subject: "本機試轉".into() }, "—".to_string())];
        let slug = header_field(&md, "Sdlc-Slug").unwrap_or_default();
        let dst = PathBuf::from(dst);
        let b = to_docx(dst.parent().unwrap_or(Path::new(".")), &dst.file_name().unwrap().to_string_lossy(), &layout(&Doc { kind: k, slug: &slug, history: &h }, &md))?;
        println!("{} 條項目,每一行都在", verify_docx(&md, &b)?);
        return Ok(());
    }
    if let Some(i) = a.iter().position(|x| x == "--product") {   // 看的是快取裡的那份 main
        let [map, out] = &a[i + 1..i + 3] else { return Err("--product <product-map.json> <輸出資料夾>".into()) };
        let map: Value = serde_json::from_str(&std::fs::read_to_string(map).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let pages = product_pages(&map, &features(&map)?, None);
        std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
        for (n, b) in &pages { std::fs::write(Path::new(out).join(format!("{}.md", n.replace(' ', "_"))), b).map_err(|e| e.to_string())?; println!("{n}:{} 字", b.chars().count()); }
        std::fs::write(Path::new(out).join("product.docx"), product_docx(&pages, 1, "本機試轉")?).map_err(|e| e.to_string())?;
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
    const TC: &str = "# 測試案例 —— s\n\n## 1. 追溯表(需求 → 設計 → 測試案例)\n\n| 需求 | 名稱 | 設計 | 測試案例 |\n|---|---|---|---|\n| REQ-A-001 | 甲 | SDD-A-001 | TC-A-001-1 |\n| REQ-A-002 | 乙 | SDD-A-001、SDD-A-002 | TC-A-002-1 |\n\n## 2. 反向追溯(設計 → 需求 → 測試案例)\n\n| 設計 | 名稱 | 需求 | 測試案例 |\n|---|---|---|---|\n| SDD-A-001 | 設計一 | REQ-A-001、REQ-A-002 | TC-A-001-1 |\n\n## 3. 測試案例\n\n### TC-A-001-1: 甲(1/1)\n\n| 屬性 | 內容 |\n|-----|------|\n| **對應需求** | REQ-A-001 |\n| **步驟與預期** | Given `x|y` |\n| **自動測試** | `a.spec.ts` |\n\n### TC-A-002-1: 乙(1/1)\n\n| 屬性 | 內容 |\n|-----|------|\n| **對應需求** | REQ-A-002 |\n| **步驟與預期** | Given 乙 |\n| **自動測試** | 沒有找到 |\n";
    fn feats() -> Vec<Feature> { [("F001", "s", "a"), ("F002", "o", "")].map(|(no, s, a)| { let (needs, designs) = needs_of(MD, TC); Feature { no: no.into(), slug: s.into(), title: format!("功能{s}"), area: a.into(), needs, designs } }).into() }
    #[test] fn needs_carry_design_and_cases() {
        let f = feats();
        assert_eq!(f[0].needs[1].designs, ["SDD-A-001", "SDD-A-002"]);
        assert_eq!((f[0].needs[0].cases[0].id.as_str(), f[0].needs[0].cases[0].text.as_str()), ("TC-A-001-1", "Given `x|y`"));
        assert_eq!(f[0].designs[0].needs, ["REQ-A-001", "REQ-A-002"]);
        assert!(f[0].needs[0].text.contains("最後"));
    }
    #[test] fn product_keeps_live_moves_the_rest() {
        let map = json!({"areas": [{"id": "a", "name": "甲區", "intro": "介紹"}], "items": {"s/REQ-A-002": {"note": "只剩一半"}, "s/REQ-A-001": {"supersededBy": "s/REQ-A-002", "why": "改了"}, "o/REQ-A-001": {"kind": "task"}}});
        let p = product_pages(&map, &feats(), None);
        let all = |n: &str| p.iter().find(|x| x.0.contains(n)).map(|x| x.1.clone()).unwrap_or_default();
        assert!(all("甲區").contains("### F001-REQ-A-002:乙") && !all("甲區").contains("### F001-REQ-A-001"));
        assert!(all("甲區").contains("**設計:** F001-SDD-A-001、F001-SDD-A-002") && all("甲區").contains("- F001-TC-A-002-1:Given 乙\n"));
        assert!(all("甲區").contains("**後來改了:** 只剩一半"));
        assert!(all(RETIRED).contains("| F001-REQ-A-001 甲 | F001-REQ-A-002 乙 | 改了 |"));
        assert!(all("還沒分區").contains("### F002-REQ-A-002") && !all("還沒分區").contains("### F002-REQ-A-001"));   // 對照表沒寫到的功能不能不見
        assert!(all(OVERVIEW).contains("合計:2 條有效"));
        // 追溯表要有全部,包括被取代的和開發工作
        assert!(all(TRACE).contains("| F001-REQ-A-001 | 甲 | F001-SDD-A-001 | F001-TC-A-001-1 | 已被取代 |") && all(TRACE).contains("| F002-REQ-A-001 | 甲 | F002-SDD-A-001 | F002-TC-A-001-1 | 開發工作 |"));
        assert!(all(TRACE_BACK).contains("| F001-SDD-A-001 | 設計一 | F001-REQ-A-001、F001-REQ-A-002 |"));
    }
    #[test] fn product_links_on_the_web() {
        let map = json!({"areas": [{"id": "a", "name": "甲區", "intro": "介紹"}], "items": {}});
        let web = Web { book: "/b".into(), src: [(("s".to_string(), "SDD-A-001".to_string()), "/sdd#x".to_string())].into() };
        let p = product_pages(&map, &feats(), Some(&web));
        let t = &p.iter().find(|x| x.0 == TRACE).unwrap().1;
        let f = &feats()[0]; let w2 = Web { book: "/b".into(), src: [(("s".to_string(), "SRS".to_string()), "/srs".to_string())].into() };
        let k = Book { map: &map, fs: &[], web: Some(&w2), page_of: BTreeMap::new() };
        assert_eq!((k.src(f, "NFR-A-1", "n"), k.src(f, "REQ-A-1", "r")), ("[n](/srs)".into(), "r".into()));   // 只有 NFR 退回整頁
        assert!(t.contains("[F001-REQ-A-001](/b/page/01#bkmrk-f001-req-a-001)") && t.contains("[F001-SDD-A-001](/sdd#x)"));
        assert!(p.iter().any(|x| x.1.contains("<h3 id=\"bkmrk-f001-req-a-001\">F001-REQ-A-001:甲</h3>")));
    }
    #[test] fn test_case_word_keeps_every_number() {
        let l = layout(&Doc { kind: "TEST-CASES", slug: "s", history: &[(c("feat (#1)"), "i".into())] }, TC);
        assert!(l.contains("# Software Test Cases") && l.contains("### [TC-A-001-1]"));
        assert_eq!(verify_docx(TC, &docx(&l)).unwrap(), 2);
        assert!(verify_docx(TC, &docx(&l.replace("[TC-A-002-1]", ""))).is_err());
    }
}
