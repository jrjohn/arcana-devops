//! Can the images in our registry really be downloaded? 2027-01-02: every app image was listed, its
//! manifest answered 200 and so did `HEAD` for each part, but the parts were 0 bytes. So this check
//! reads every part to the end and compares its size with the manifest.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{Item, Res, Status};

const ACCEPT: &str = "application/vnd.oci.image.index.v1+json,\
    application/vnd.oci.image.manifest.v1+json,\
    application/vnd.docker.distribution.manifest.list.v2+json,\
    application/vnd.docker.distribution.manifest.v2+json";

/// One answer: the largest part has 500 MB and takes a few seconds.
const ONE_REQUEST: Duration = Duration::from_mins(2);
/// The whole check took 47 seconds. Without a limit a registry that accepts the call and then says
/// nothing would hold up the report, and nobody would see a red line.
const ALL_REQUESTS: Duration = Duration::from_mins(10);

/// Where the answers come from: the registry, or a broken one in the tests.
pub trait Source {
    /// # Errors
    /// When the registry does not answer with JSON.
    fn json(&self, path: &str) -> Res<Value>;
    /// The number of bytes that really arrive.
    ///
    /// # Errors
    /// When the download stops early.
    fn download(&self, path: &str) -> Res<u64>;
    /// The time for the whole check is used up.
    fn out_of_time(&self) -> bool;
}

pub struct Http {
    url: String,
    one_request: Duration,
    end: Instant,
}

impl Http {
    fn new(url: &str, one_request: Duration, all_requests: Duration) -> Self {
        Self {
            url: url.to_string(),
            one_request,
            end: Instant::now() + all_requests,
        }
    }

    /// The limit covers the whole answer, to the last byte.
    fn get(&self, path: &str) -> Res<ureq::http::Response<ureq::Body>> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("時間到了".into());
        }
        Ok(ureq::get(format!("{}{path}", self.url))
            .config()
            .timeout_global(Some(left.min(self.one_request)))
            .build()
            .header("Accept", ACCEPT)
            .call()?)
    }
}

impl Source for Http {
    fn json(&self, path: &str) -> Res<Value> {
        Ok(self.get(path)?.body_mut().read_json()?)
    }

    fn download(&self, path: &str) -> Res<u64> {
        let mut answer = self.get(path)?;
        let mut body = answer.body_mut().as_reader();
        let (mut buffer, mut total) = (vec![0_u8; 1 << 16], 0_u64);
        loop {
            match body.read(&mut buffer)? {
                0 => return Ok(total),
                n => total += n as u64,
            }
        }
    }

    fn out_of_time(&self) -> bool {
        Instant::now() >= self.end
    }
}

/// The tags to try: what deployments and builds use, and the build the nightly scan downloads.
pub fn tags_to_check(tags: &[String]) -> Vec<String> {
    let newest = tags
        .iter()
        .filter_map(|t| t.strip_prefix("build-")?.parse::<u64>().ok())
        .max()
        .map(|n| format!("build-{n}"));
    tags.iter()
        .filter(|t| *t == "1.0.0" || *t == "latest")
        .cloned()
        .chain(newest)
        .collect()
}

/// How many parts of one image do not arrive complete. `seen` holds the parts that were already
/// downloaded: images share many of them.
fn broken_parts(
    from: &dyn Source,
    repo: &str,
    tag: &str,
    seen: &mut BTreeMap<String, bool>,
) -> Res<usize> {
    let mut manifests = vec![from.json(&format!("/v2/{repo}/manifests/{tag}"))?];
    let (mut parts, mut broken) = (0_usize, 0_usize);
    while let Some(manifest) = manifests.pop() {
        for child in manifest["manifests"].as_array().into_iter().flatten() {
            let digest = child["digest"]
                .as_str()
                .ok_or("a manifest without digest")?;
            manifests.push(from.json(&format!("/v2/{repo}/manifests/{digest}"))?);
        }
        let layers = manifest["layers"].as_array().into_iter().flatten();
        for part in layers.chain(manifest.get("config")) {
            let digest = part["digest"].as_str().ok_or("a part without digest")?;
            let size = part["size"].as_u64().ok_or("a part without size")?;
            parts += 1;
            let good = *seen.entry(digest.to_string()).or_insert_with(|| {
                from.download(&format!("/v2/{repo}/blobs/{digest}"))
                    .is_ok_and(|got| got == size)
            });
            broken += usize::from(!good);
        }
    }
    if parts == 0 {
        return Err("沒有任何零件".into());
    }
    Ok(broken)
}

/// `in_use`: images (`repository:tag`) the builds download, besides the app images.
///
/// # Errors
///
/// When the registry does not list its images.
/// `gone` are images written down as lost for good. Only an old `build-N` that nothing uses can be one,
/// it is still tried each day, and the report names it.
pub fn verdict(
    from: &dyn Source,
    in_use: &BTreeSet<String>,
    gone: &BTreeSet<String>,
) -> Res<(Status, String)> {
    let catalog = from.json("/v2/_catalog?n=500")?;
    let mut images = in_use.clone();
    let mut skipped = Vec::new();
    for repo in catalog["repositories"]
        .as_array()
        .ok_or("no list of repositories")?
        .iter()
        .filter_map(Value::as_str)
    {
        let list = from.json(&format!("/v2/{repo}/tags/list"))?;
        let tags: Vec<String> = list["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect();
        let tags = tags_to_check(&tags);
        let used = |image: &String| image.rsplit_once(':').is_some_and(|(r, _)| r == repo);
        if tags.is_empty() && !in_use.iter().any(used) {
            skipped.push(repo);
        }
        images.extend(tags.iter().map(|t| format!("{repo}:{t}")));
    }
    if images.is_empty() {
        return Err("倉庫裡沒有要檢查的映像".into());
    }
    let (mut seen, mut bad, mut known) = (BTreeMap::new(), Vec::new(), Vec::new());
    let may_be_lost = |image: &String, tag: &str| {
        gone.contains(image) && tag.starts_with("build-") && !in_use.contains(image)
    };
    let all = images.len();
    for (done, image) in images.iter().enumerate() {
        let (repo, tag) = image.rsplit_once(':').ok_or("an image without tag")?;
        let result = broken_parts(from, repo, tag, &mut seen);
        if from.out_of_time() {
            // what failed now may have failed only because the time was up
            bad.insert(0, format!("沒檢查完,時間到了,只查了 {done} 個"));
            break;
        }
        match result {
            Ok(0) => {}
            _ if may_be_lost(image, tag) => known.push(image.as_str()),
            Ok(n) => bad.push(format!("{image} 壞 {n} 塊")),
            Err(e) => bad.push(format!("{image} 讀不到: {e}")),
        }
    }
    let mut note = if skipped.is_empty() {
        String::new()
    } else {
        let names = skipped.join("、");
        format!("; {} 個沒檢查(沒有要查的標籤): {names}", skipped.len())
    };
    if !known.is_empty() {
        let _ = write!(note, "; 已知救不回來: {}", known.join("、"));
    }
    Ok(if bad.is_empty() {
        let parts = seen.len();
        (
            Status::Ok,
            format!(
                "{} 個映像都下載得完整({parts} 塊零件){note}",
                all - known.len()
            ),
        )
    } else {
        let list = bad.join("; ");
        (Status::Bad, format!("{all} 個映像,有問題: {list}{note}"))
    })
}

pub fn check(url: &str, in_use: Res<BTreeSet<String>>, gone: &BTreeSet<String>) -> Item {
    look_at(&Http::new(url, ONE_REQUEST, ALL_REQUESTS), in_use, gone)
}

fn look_at(from: &dyn Source, in_use: Res<BTreeSet<String>>, gone: &BTreeSet<String>) -> Item {
    let (status, detail) = in_use
        .and_then(|images| verdict(from, &images, gone))
        .unwrap_or_else(|e| (Status::Bad, format!("沒檢查完: {e}")));
    Item::new("registry", "映像真的能下載", status, None, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A registry with one app: an index, its manifest, one layer of 10 bytes and a config of 2.
    struct Fake {
        layer: Option<u64>,
        manifest: bool,
        late: bool,
    }

    impl Source for Fake {
        fn json(&self, path: &str) -> Res<Value> {
            Ok(match path {
                "/v2/_catalog?n=500" => {
                    json!({"repositories": ["arcana/go-app", "arcana/worker"]})
                }
                "/v2/arcana/worker/tags/list" => json!({"tags": ["1.5.2"]}),
                "/v2/arcana/go-app/tags/list" => {
                    json!({"tags": ["build-9", "build-10", "1.0.0", "x.sig"]})
                }
                "/v2/arcana/go-app/manifests/sha256:m" if self.manifest => json!({
                    "config": {"digest": "sha256:c", "size": 2},
                    "layers": [{"digest": "sha256:l", "size": 10}]}),
                "/v2/arcana/go-app/manifests/1.0.0" | "/v2/arcana/go-app/manifests/build-10" => {
                    json!({"manifests": [{"digest": "sha256:m"}]})
                }
                _ => return Err(format!("404 {path}").into()),
            })
        }

        fn download(&self, path: &str) -> Res<u64> {
            if path.ends_with("sha256:c") {
                return Ok(2);
            }
            self.layer.ok_or_else(|| "unexpected end".into())
        }

        fn out_of_time(&self) -> bool {
            self.late
        }
    }

    fn look(layer: Option<u64>, manifest: bool) -> (Status, String) {
        let fake = Fake {
            layer,
            manifest,
            late: false,
        };
        verdict(&fake, &BTreeSet::new(), &BTreeSet::new()).expect("the fake lists its images")
    }

    #[test]
    fn a_complete_image_is_ok() {
        let (status, text) = look(Some(10), true);
        assert_eq!(status, Status::Ok, "{text}");
        assert!(text.starts_with("2 個映像"), "{text}");
    }

    #[test]
    fn a_part_that_is_empty_short_or_stops_is_bad_and_named() {
        for layer in [Some(0), Some(9), None] {
            let (status, text) = look(layer, true);
            assert_eq!(status, Status::Bad, "{layer:?}");
            assert!(text.contains("arcana/go-app:build-10 壞 1 塊"), "{text}");
        }
    }

    #[test]
    fn a_lost_manifest_is_bad() {
        assert_eq!(look(Some(10), false).0, Status::Bad);
    }

    #[test]
    fn an_image_the_builds_use_is_checked_too() {
        let fake = Fake {
            layer: Some(10),
            manifest: true,
            late: false,
        };
        let in_use = BTreeSet::from(["arcana/safe-qube:0.8.6".to_string()]);
        let (status, text) =
            verdict(&fake, &in_use, &BTreeSet::new()).expect("the fake lists its images");
        assert_eq!(status, Status::Bad);
        assert!(text.contains("safe-qube:0.8.6"), "{text}");
    }

    #[test]
    fn only_an_old_build_nothing_uses_can_be_written_down_as_lost() {
        let broken = Fake {
            layer: Some(0),
            manifest: true,
            late: false,
        };
        let set = |names: &[&str]| names.iter().map(ToString::to_string).collect();
        let look = |in_use: &[&str], gone: &[&str]| {
            verdict(&broken, &set(in_use), &set(gone)).expect("the fake lists its images")
        };
        let (build, release) = ("arcana/go-app:build-10", "arcana/go-app:1.0.0");
        // the release tag is broken as well, and writing it down does not help
        let (status, text) = look(&[], &[build, release]);
        assert_eq!(status, Status::Bad);
        assert!(text.contains("1.0.0 壞 1 塊"), "{text}");
        assert!(!text.contains("build-10 壞"), "{text}");
        assert!(
            text.contains("已知救不回來: arcana/go-app:build-10"),
            "{text}"
        );
        // not written down, or in use: bad
        assert!(look(&[], &[release]).1.contains("build-10 壞 1 塊"));
        assert!(look(&[build], &[build]).1.contains("build-10 壞 1 塊"));
    }

    #[test]
    fn a_registry_that_does_not_answer_is_bad() {
        let item = check("http://127.0.0.1:1", Ok(BTreeSet::new()), &BTreeSet::new());
        assert_eq!(item.status, Status::Bad);
        assert!(item.detail.contains("沒檢查完"), "{}", item.detail);
    }

    /// The limits are short here; the connection is accepted and no answer ever comes.
    #[test]
    fn a_registry_that_accepts_the_call_and_says_nothing_is_bad_in_time() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let url = format!("http://{}", silent.local_addr().expect("its address"));
        let (short, long) = (Duration::from_millis(300), Duration::from_mins(1));
        for (one_request, all_requests) in [(short, long), (long, short)] {
            let start = Instant::now();
            let from = Http::new(&url, one_request, all_requests);
            let item = look_at(&from, Ok(BTreeSet::new()), &BTreeSet::new());
            assert!(start.elapsed() < Duration::from_secs(10));
            assert_eq!(item.status, Status::Bad);
            assert!(item.detail.contains("沒檢查完"), "{}", item.detail);
        }
    }

    #[test]
    fn a_check_that_runs_out_of_time_is_bad_and_says_so() {
        let fake = Fake {
            layer: Some(10),
            manifest: true,
            late: true,
        };
        let (status, text) =
            verdict(&fake, &BTreeSet::new(), &BTreeSet::new()).expect("the fake lists its images");
        assert_eq!(status, Status::Bad);
        assert!(text.contains("沒檢查完"), "{text}");
    }

    #[test]
    fn a_project_without_a_tag_to_check_is_named() {
        let (status, text) = look(Some(10), true);
        assert_eq!(status, Status::Ok);
        assert!(
            text.contains("1 個沒檢查(沒有要查的標籤): arcana/worker"),
            "{text}"
        );
    }

    #[test]
    fn build_numbers_are_compared_as_numbers() {
        let tags = ["build-9", "build-10", "1.0.0", "build-x"].map(String::from);
        assert_eq!(tags_to_check(&tags), ["1.0.0", "build-10"]);
    }
}
