//! Did last night's security scan look at everything? `scripts/host/safe-qube-nightly.sh` lists what it
//! could not scan. 2027-01-02: five of eight app images could not be downloaded, and every check was
//! green because the script only printed a line and went on.

use std::path::Path;

use crate::{Item, Status};

/// `missing`: what the scan wrote down as not scanned; `None` when there is no such list.
/// `finished`: the scan reached its end. `images`: how many app images have a report.
pub fn verdict(missing: Option<&str>, finished: bool, images: usize) -> (Status, String) {
    let Some(missing) = missing else {
        return (
            Status::Bad,
            "昨晚沒有掃描,或是舊版腳本(沒有 missing.txt)".into(),
        );
    };
    let lines: Vec<&str> = missing
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !lines.is_empty() {
        return (
            Status::Bad,
            format!("{} 個沒掃到: {}", lines.len(), lines.join("; ")),
        );
    }
    if !finished {
        return (Status::Bad, "掃描沒有跑完".into());
    }
    if images == 0 {
        return (Status::Bad, "一個映像都沒掃到".into());
    }
    (Status::Ok, format!("都掃到了,其中映像 {images} 個"))
}

pub fn check(host_data: &str, day: &str) -> Item {
    let dir = Path::new(host_data).join("safe-qube/nightly").join(day);
    let missing = std::fs::read_to_string(dir.join("missing.txt")).ok();
    let images = std::fs::read_dir(&dir).map_or(0, |files| {
        files
            .flatten()
            .filter(|f| {
                let name = f.file_name().to_string_lossy().into_owned();
                name.starts_with("image-") && f.metadata().is_ok_and(|m| m.len() > 0)
            })
            .count()
    });
    let (status, detail) = verdict(
        missing.as_deref(),
        dir.join("finished.txt").exists(),
        images,
    );
    Item::new("security", "昨晚的安全掃描", status, None, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_complete_scan_is_ok() {
        assert_eq!(verdict(Some(""), true, 8).0, Status::Ok);
    }

    #[test]
    fn an_image_that_was_not_scanned_is_bad_and_named() {
        let (status, text) = verdict(Some("image go-app: pull failed\n"), true, 7);
        assert_eq!(status, Status::Bad);
        assert!(text.contains("go-app"), "{text}");
    }

    #[test]
    fn a_scan_that_did_not_run_or_stopped_half_way_is_bad() {
        assert_eq!(verdict(None, true, 8).0, Status::Bad);
        assert_eq!(verdict(Some(""), false, 8).0, Status::Bad);
        assert_eq!(verdict(Some(""), true, 0).0, Status::Bad);
    }

    #[test]
    fn a_day_without_a_folder_is_bad() {
        assert_eq!(check("/does/not/exist", "2027-01-02").status, Status::Bad);
    }
}
