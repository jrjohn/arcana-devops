//! Can the images in our registry really be downloaded? 2027-01-02: every app image was listed, its
//! manifest answered 200 and so did `HEAD` for each part, but the parts were 0 bytes. So this check
//! reads every part to the end and compares its size with the manifest.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use serde_json::Value;

use crate::{Item, Res, Status};

const ACCEPT: &str = "application/vnd.oci.image.index.v1+json,\
    application/vnd.oci.image.manifest.v1+json,\
    application/vnd.docker.distribution.manifest.list.v2+json,\
    application/vnd.docker.distribution.manifest.v2+json";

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
}

pub struct Http(pub String);

impl Source for Http {
    fn json(&self, path: &str) -> Res<Value> {
        let mut answer = ureq::get(format!("{}{path}", self.0))
            .header("Accept", ACCEPT)
            .call()?;
        Ok(answer.body_mut().read_json()?)
    }

    fn download(&self, path: &str) -> Res<u64> {
        let mut answer = ureq::get(format!("{}{path}", self.0)).call()?;
        let mut body = answer.body_mut().as_reader();
        let (mut buffer, mut total) = (vec![0_u8; 1 << 16], 0_u64);
        loop {
            match body.read(&mut buffer)? {
                0 => return Ok(total),
                n => total += n as u64,
            }
        }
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
pub fn verdict(from: &dyn Source, in_use: &BTreeSet<String>) -> Res<(Status, String)> {
    let catalog = from.json("/v2/_catalog?n=500")?;
    let mut images = in_use.clone();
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
        images.extend(tags_to_check(&tags).iter().map(|t| format!("{repo}:{t}")));
    }
    if images.is_empty() {
        return Err("倉庫裡沒有要檢查的映像".into());
    }
    let (mut seen, mut bad) = (BTreeMap::new(), Vec::new());
    for image in &images {
        let (repo, tag) = image.rsplit_once(':').ok_or("an image without tag")?;
        match broken_parts(from, repo, tag, &mut seen) {
            Ok(0) => {}
            Ok(n) => bad.push(format!("{image} 壞 {n} 塊")),
            Err(e) => bad.push(format!("{image} 讀不到: {e}")),
        }
    }
    let all = images.len();
    Ok(if bad.is_empty() {
        let parts = seen.len();
        (
            Status::Ok,
            format!("{all} 個映像都下載得完整({parts} 塊零件)"),
        )
    } else {
        let list = bad.join("; ");
        (
            Status::Bad,
            format!("{all} 個映像有 {} 個下載不完整: {list}", bad.len()),
        )
    })
}

pub fn check(url: &str, in_use: Res<BTreeSet<String>>) -> Item {
    let (status, detail) = in_use
        .and_then(|images| verdict(&Http(url.to_string()), &images))
        .unwrap_or_else(|e| (Status::Bad, format!("無法檢查: {e}")));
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
    }

    impl Source for Fake {
        fn json(&self, path: &str) -> Res<Value> {
            Ok(match path {
                "/v2/_catalog?n=500" => json!({"repositories": ["arcana/go-app"]}),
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
    }

    fn look(layer: Option<u64>, manifest: bool) -> (Status, String) {
        verdict(&Fake { layer, manifest }, &BTreeSet::new()).expect("the fake lists its images")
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
        };
        let in_use = BTreeSet::from(["arcana/safe-qube:0.8.6".to_string()]);
        let (status, text) = verdict(&fake, &in_use).expect("the fake lists its images");
        assert_eq!(status, Status::Bad);
        assert!(text.contains("safe-qube:0.8.6"), "{text}");
    }

    #[test]
    fn a_registry_that_does_not_answer_is_bad() {
        let item = check("http://127.0.0.1:1", Ok(BTreeSet::new()));
        assert_eq!(item.status, Status::Bad);
        assert!(item.detail.contains("無法檢查"), "{}", item.detail);
    }

    #[test]
    fn build_numbers_are_compared_as_numbers() {
        let tags = ["build-9", "build-10", "1.0.0", "build-x"].map(String::from);
        assert_eq!(tags_to_check(&tags), ["1.0.0", "build-10"]);
    }
}
