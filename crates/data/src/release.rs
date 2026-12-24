//! Truefill's own releases, as GitHub lists them, and the changelog its repository keeps: what the host's update
//! check (`truefill-host` `cmd/update.rs`) asks, at most once a day. The same bare request as every venue's: the
//! crate's `User-Agent`, no cookie, no key, nothing about the person or the machine.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::net::{json_of, Limiter, Req};
use crate::Error;

/// The repository's releases, newest first. A page of 20 reaches far back: the app's are one a few weeks.
const RELEASES: &str = "https://api.github.com/repos/tuantqse90/truefill/releases?per_page=20";
/// The changelog as committed on `main`: an entry is written there before its release (the page getchord.xyz/truefill
/// reads the same file).
const CHANGELOG: &str = "https://raw.githubusercontent.com/tuantqse90/truefill/main/CHANGELOG.md";
static PACE: Limiter = Limiter::new("github", 1_000, None, None);

/// One release of the app: a tag `v<major>.<minor>.<patch>`, not a draft, not a pre-release.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// The day it was published, `YYYY-MM-DD` (UTC).
    pub date: String,
    /// Its page on GitHub.
    pub page: String,
    /// Its downloads, as the release names them: the Mac disk images `Truefill_<version>_<aarch64|x64>.dmg` and the
    /// Windows installer `Truefill_<version>_x64-setup.exe`.
    pub images: Vec<Image>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub name: String,
    pub url: String,
    pub bytes: u64,
}

/// A version written `1.2.3` (or `v1.2.3`) as three numbers that compare.
pub fn version_of(s: &str) -> Option<(u64, u64, u64)> {
    let mut p = s.trim().trim_start_matches('v').split('.');
    let v = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    p.next().is_none().then_some(v)
}

/// Whether `a` is a later version than `b`. A version that can not be read is never later.
pub fn later(a: &str, b: &str) -> bool {
    matches!((version_of(a), version_of(b)), (Some(x), Some(y)) if x > y)
}

/// The app's releases out of GitHub's list, newest version first. Others (the tour film's, drafts, pre-releases)
/// are left out.
pub fn read_releases(v: &Value) -> Result<Vec<Release>, Error> {
    let list = v.as_array().ok_or_else(|| Error::Shape("GitHub's list of releases is not a list".into()))?;
    let mut out: Vec<Release> = list
        .iter()
        .filter(|r| r["draft"] != true && r["prerelease"] != true)
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            version_of(tag).filter(|_| tag.starts_with('v'))?;
            let images = r["assets"].as_array().map(|a| a.iter().filter_map(|x| {
                let name = x["name"].as_str()?;
                [".dmg", "-setup.exe", ".AppImage"].iter().any(|e| name.ends_with(e)).then(|| Image { name: name.into(), url: x["browser_download_url"].as_str().unwrap_or("").into(), bytes: x["size"].as_u64().unwrap_or(0) })
            }).filter(|i| i.url.starts_with("https://github.com/tuantqse90/truefill/releases/download/")).collect()).unwrap_or_default();
            Some(Release {
                version: tag.trim_start_matches('v').into(),
                date: r["published_at"].as_str().unwrap_or("").chars().take(10).collect(),
                page: r["html_url"].as_str().filter(|u| u.starts_with("https://github.com/tuantqse90/truefill/releases/")).unwrap_or("").into(),
                images,
            })
        })
        .collect();
    out.sort_by(|a, b| version_of(&b.version).cmp(&version_of(&a.version)));
    Ok(out)
}

/// How the download for a system ends (`std::env::consts::OS`, `ARCH`): the Mac image for its chip, `aarch64`
/// (Apple silicon) or `x64` (Intel), the Windows installer, or the AppImage, which runs on any distribution.
pub fn download_end(os: &str, arch: &str) -> &'static str {
    match (os, arch) {
        ("windows", _) => "_x64-setup.exe",
        ("linux", "x86_64") => "_amd64.AppImage",
        ("linux", _) => "_aarch64.AppImage",
        (_, "x86_64") => "_x64.dmg",
        _ => "_aarch64.dmg",
    }
}

/// The download for the system this app was built for.
pub fn image_for<'a>(r: &'a Release, os: &str, arch: &str) -> Option<&'a Image> {
    let end = download_end(os, arch);
    r.images.iter().find(|i| i.name.ends_with(end))
}

/// The app's releases on GitHub, newest version first.
pub fn releases() -> Result<Vec<Release>, Error> {
    let bytes = PACE.call(&Req { url: RELEASES, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, "/repos/tuantqse90/truefill/releases"))?;
    read_releases(&json_of(&bytes)?)
}

/// The changelog as it stands on GitHub.
pub fn changelog() -> Result<String, Error> {
    let bytes = PACE.call(&Req { url: CHANGELOG, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, "/CHANGELOG.md"))?;
    String::from_utf8(bytes).map_err(|_| Error::Shape("the changelog is not text".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(later("0.1.10", "0.1.9"));
        assert!(later("v0.2.0", "0.1.9"));
        assert!(!later("0.1.1", "0.1.1"));
        assert!(!later("0.1", "0.0.9"), "two numbers are not a version");
        assert!(!later("tour-2026-12-12", "0.1.0"));
        assert_eq!(version_of("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(version_of("1.2.3.4"), None);
    }

    #[test]
    fn the_apps_releases_only_newest_first() {
        let v = json!([
            { "tag_name": "tour-2026-12-12", "draft": false, "prerelease": false, "published_at": "2026-12-12T15:14:51Z", "html_url": "https://github.com/tuantqse90/truefill/releases/tag/tour-2026-12-12", "assets": [] },
            { "tag_name": "v0.1.0", "draft": false, "prerelease": false, "published_at": "2026-12-17T18:09:57Z", "html_url": "https://github.com/tuantqse90/truefill/releases/tag/v0.1.0",
              "assets": [
                { "name": "Truefill_0.1.0_aarch64.dmg", "size": 45966370, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/Truefill_0.1.0_aarch64.dmg" },
                { "name": "Truefill_0.1.0_x64.dmg", "size": 46332085, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/Truefill_0.1.0_x64.dmg" },
                { "name": "Truefill_0.1.0_x64-setup.exe", "size": 9000000, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/Truefill_0.1.0_x64-setup.exe" },
                { "name": "Truefill_0.1.0_amd64.AppImage", "size": 90000000, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/Truefill_0.1.0_amd64.AppImage" },
                { "name": "truefill-0.1.0-linux-x86_64.tar.gz", "size": 40000000, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/truefill-0.1.0-linux-x86_64.tar.gz" },
                { "name": "notes.txt", "size": 10, "browser_download_url": "https://github.com/tuantqse90/truefill/releases/download/v0.1.0/notes.txt" }
              ] },
            { "tag_name": "v0.1.10", "draft": false, "prerelease": false, "published_at": "2027-01-02T10:00:00Z", "html_url": "https://github.com/tuantqse90/truefill/releases/tag/v0.1.10", "assets": [] },
            { "tag_name": "v0.2.0", "draft": true, "prerelease": false, "published_at": null, "html_url": "x", "assets": [] },
            { "tag_name": "v0.3.0", "draft": false, "prerelease": true, "published_at": "2027-02-01T00:00:00Z", "html_url": "x", "assets": [] }
        ]);
        let r = read_releases(&v).unwrap();
        assert_eq!(r.iter().map(|x| x.version.as_str()).collect::<Vec<_>>(), ["0.1.10", "0.1.0"]);
        assert_eq!(r[1].date, "2026-12-17");
        assert_eq!(r[1].images.len(), 4, "only the app's own files");
        assert_eq!(image_for(&r[1], "macos", "aarch64").unwrap().bytes, 45966370);
        assert_eq!(image_for(&r[1], "macos", "x86_64").unwrap().name, "Truefill_0.1.0_x64.dmg");
        assert_eq!(image_for(&r[1], "windows", "x86_64").unwrap().name, "Truefill_0.1.0_x64-setup.exe");
        assert!(image_for(&r[0], "macos", "aarch64").is_none());
        assert_eq!(image_for(&r[1], "linux", "x86_64").unwrap().name, "Truefill_0.1.0_amd64.AppImage");
        assert!(image_for(&r[1], "linux", "aarch64").is_none(), "never another system's file");
        assert!(read_releases(&json!({ "message": "API rate limit exceeded" })).is_err());
    }
}
