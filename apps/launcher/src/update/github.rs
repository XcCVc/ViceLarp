//! New ViceLarp builds on GitHub, in the public releases repository
//! ([`REPO`]): the newest build is the files in its `latest/` folder (the
//! zip, `build.txt`, `SHA256SUMS.txt`, `release.txt` naming the zip and its
//! size, and the source archives), read as plain files from
//! raw.githubusercontent.com; a GitHub release there is read too, and the
//! newer of the two is the one. On the beta channel ([`CHANNELS`]) its
//! `beta/` folder is read too, the same files: builds that passed every
//! check but are out before they go to `latest/`; again the newest wins, so
//! a beta player gets the stable build once it is the newer. `build.txt` is
//! read first, so nothing is
//! downloaded unless the build is newer than this one; then its zip comes
//! down into `updates\` in the Larp folder, checked by size and against
//! `SHA256SUMS.txt` before it is kept. From there the installer takes it like
//! any zip it finds, checking every file against the zip's own manifest.
//!
//! The web requests go through Windows PowerShell, as the launcher's other
//! downloads do (`crate::ready::powershell`); what it prints is read here,
//! so the reading is tested off Windows.

use std::path::{Path, PathBuf};

use super::{Build, MAX_ZIP, zip_name};

/// The public repository the builds are in.
pub const REPO: &str = "XcCVc/ViceLarp-releases";

/// The folder in the Larp folder the downloads go to (the installer looks
/// there too).
pub const FOLDER: &str = "updates";

/// How long a check is good for: the launcher looks again at a start after
/// (updating by itself, it looks at every start, and this often while open).
pub const CHECK_EVERY_SECS: u64 = 3600;

/// A newer build is downloaded and put in by itself (`ui/updates/auto.rs`).
pub const AUTO: &str = "auto";

/// When the launcher looks, and what it does with a newer build
/// (`Settings::github_updates`).
pub const MODES: &[crate::config::Choice] = &[
    (AUTO, "Update by itself"),
    ("download", "Check and download new builds"),
    ("check", "Check, and ask before downloading"),
    ("off", "Off: only zips I download"),
];

/// Which builds the launcher takes (`Settings::update_channel`).
pub const CHANNELS: &[crate::config::Choice] = &[
    ("stable", "Stable"),
    ("beta", "Beta: newer builds first"),
];

/// The `-Channel` the check script is given: `beta`, or `stable` for
/// anything else (the setting is read from a file).
pub fn channel_arg(channel: &str) -> &'static str {
    if channel == "beta" { "beta" } else { "stable" }
}

/// A file of the build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub url: String,
}

/// The newest build on GitHub, as far as the launcher needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// Its page: the `latest/` folder, or the release.
    pub page: String,
    pub build: Build,
    pub zip: Asset,
    /// The zip's SHA-256 from `SHA256SUMS.txt`, lowercase.
    pub sha256: String,
    /// From the `beta/` folder: a beta build.
    pub beta: bool,
}

impl Release {
    /// Where its zip goes in the Larp folder `root`.
    pub fn path(&self, root: &Path) -> PathBuf {
        root.join(FOLDER).join(&self.zip.name)
    }

    /// The zip's size, in MB with one digit.
    pub fn megabytes(&self) -> String {
        format!("{:.1} MB", self.zip.size as f64 / 1_048_576.0)
    }
}

/// Whether `url` is a download from the releases repository, its `latest/`
/// or `beta/` folder or a release (nothing else is fetched).
pub fn from_repo(url: &str) -> bool {
    let places = [
        format!("https://raw.githubusercontent.com/{REPO}/main/latest/"),
        format!("https://raw.githubusercontent.com/{REPO}/main/beta/"),
        format!("https://github.com/{REPO}/releases/download/"),
    ];
    places.iter().any(|p| {
        url.strip_prefix(p.as_str())
            .is_some_and(|rest| !rest.is_empty() && !rest.contains("..") && !rest.contains(['?', '#', '\\']))
    })
}

/// A zip's name safe to write as a file: a ViceLarp zip's, with no folder.
pub fn safe_zip(name: &str) -> bool {
    zip_name(name) && !name.contains(['/', '\\', ':']) && !name.contains("..") && name.len() < 128
}

/// The SHA-256 `sums` (`sha256sum`'s lines) gives for `name`.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        let leaf = file.rsplit(['/', '\\']).next()?;
        (leaf == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

/// The newest build from what [`CHECK_PS1`] printed: for each place it
/// looked (`source=`, `source=beta` for the beta folder), `none=` (nothing published there), `error=` (why it
/// could not be read), or `tag=`, `page=`, an `asset=` line for each file
/// (size, name and link, by tabs), then the build's `build.txt` and
/// `SHA256SUMS.txt` with each line marked `build:` or `sums:`. The newest
/// build found wins; errors say why in the player's words.
pub fn parse_check(out: &str) -> Result<Release, String> {
    let mut places: Vec<(bool, Vec<&str>)> = Vec::new();
    for line in out.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(source) = line.strip_prefix("source=") {
            places.push((source.trim() == "beta", Vec::new()));
        } else if let Some((_, lines)) = places.last_mut() {
            lines.push(line);
        }
    }
    if places.is_empty() {
        // Not the script's answer: PowerShell did not run, or failed first.
        let last = out.lines().map(str::trim).rfind(|l| !l.is_empty());
        return Err(match last {
            None => "PowerShell did not answer".to_owned(),
            Some(l) => format!("PowerShell said: {}", l.chars().take(160).collect::<String>()),
        });
    }
    let mut newest: Option<Release> = None;
    let mut failed: Option<String> = None;
    for (beta, lines) in &places {
        match parse_place(lines, *beta) {
            Ok(Some(r)) => {
                if newest.as_ref().is_none_or(|n| r.build.time > n.build.time) {
                    newest = Some(r);
                }
            }
            Ok(None) => {}
            Err(why) => {
                failed.get_or_insert(why);
            }
        }
    }
    newest.ok_or_else(|| failed.unwrap_or_else(|| "GitHub has no ViceLarp build yet".to_owned()))
}

/// In the answer when the files of a place are of two builds, or not all there yet.
pub const GOING_ONLINE: &str = "is still going online";

/// One place's answer: its build, none published there, or why not.
fn parse_place(lines: &[&str], beta: bool) -> Result<Option<Release>, String> {
    let (mut tag, mut page) = (None, None);
    let mut assets = Vec::new();
    let (mut build, mut sums) = (String::new(), String::new());
    for line in lines {
        if line.starts_with("none=") {
            return Ok(None);
        } else if let Some(v) = line.strip_prefix("error=") {
            return Err(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("tag=") {
            tag = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("page=") {
            page = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("asset=") {
            let mut parts = v.split('\t');
            if let (Some(size), Some(name), Some(url)) = (parts.next(), parts.next(), parts.next()) {
                assets.push(Asset {
                    name: name.trim().to_owned(),
                    size: size.trim().parse().unwrap_or(0),
                    url: url.trim().to_owned(),
                });
            }
        } else if let Some(v) = line.strip_prefix("build:") {
            build.push_str(v);
            build.push('\n');
        } else if let Some(v) = line.strip_prefix("sums:") {
            sums.push_str(v);
            sums.push('\n');
        }
    }
    let tag = tag.filter(|t| !t.is_empty()).ok_or("GitHub's answer was cut short")?;
    let build = Build::parse(&build).map_err(|e| format!("the build {tag} is not usable: {e}"))?;
    let zip = assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
        .cloned()
        .ok_or_else(|| format!("the build {tag} has no zip"))?;
    if !safe_zip(&zip.name) || !from_repo(&zip.url) {
        return Err(format!("the build {tag}'s zip is not a ViceLarp zip from {REPO}"));
    }
    if zip.size == 0 || zip.size >= MAX_ZIP {
        return Err(format!("the build {tag}'s zip has no usable size"));
    }
    // GitHub hands out each file as it was up to five minutes ago: right after a build is published some are the
    // build before's.
    let sha256 = sum_for(&sums, &zip.name)
        .ok_or_else(|| format!("the build {tag} {GOING_ONLINE}: it lists no SHA-256 for its zip"))?;
    let named = tag.strip_prefix("vicelarp-").filter(|t| t.len() == 8 && t.bytes().all(|b| b.is_ascii_hexdigit()));
    if named.is_some_and(|t| !build.commit.starts_with(t)) {
        return Err(format!("the build {tag} {GOING_ONLINE}: build.txt is another build's"));
    }
    Ok(Some(Release {
        tag,
        page: page.unwrap_or_else(|| format!("https://github.com/{REPO}")),
        build,
        zip,
        sha256,
        beta,
    }))
}

/// Reads the newest build in two places: the `latest/` folder (plain files)
/// and the newest GitHub release, and on the beta channel the `beta/`
/// folder too. Each place says what it found.
const CHECK_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$Repo, [string]$Channel = 'stable')
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$headers = @{ 'Accept' = 'application/vnd.github+json'; 'User-Agent' = 'ViceLarp-launcher' }
# A small file's text; $null when it is not there (404).
function Get-Text([string]$url) {
    $tmp = [IO.Path]::GetTempFileName()
    try {
        # curl.exe first; Windows' own web client when it is missing or
        # cannot connect (a proxy curl.exe does not see).
        $done = $false
        if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
            $code = & curl.exe --location --silent --show-error --connect-timeout 20 --max-time 60 --user-agent ViceLarp-launcher --output $tmp --write-out '%{http_code}' $url
            if ($LASTEXITCODE -eq 0) {
                if ($code -eq '404') { return $null }
                if ($code -ne '200') { throw "HTTP $code" }
                $done = $true
            }
        }
        if (-not $done) {
            try { Invoke-WebRequest -Uri $url -OutFile $tmp -UseBasicParsing -Headers $headers -TimeoutSec 60 }
            catch {
                $c = $null
                try { $c = [int]$_.Exception.Response.StatusCode } catch {}
                if ($c -eq 404) { return $null }
                throw
            }
        }
        return [IO.File]::ReadAllText($tmp)
    } finally { Remove-Item -LiteralPath $tmp -ErrorAction SilentlyContinue }
}
function Show-Lists([string]$build, [string]$sums) {
    foreach ($pair in @(@('build:', $build), @('sums:', $sums))) {
        $url = $pair[1]
        if (-not $url) { continue }
        $t = Get-Text $url
        if ($null -ne $t) { $t -split "`r?`n" | ForEach-Object { "$($pair[0])$_" } }
    }
}
# A folder of the repository holding one build as plain files.
function Show-Folder([string]$source, [string]$name) {
    "source=$source"
    $raw = "https://raw.githubusercontent.com/$Repo/main/$name"
    try {
        $rel = Get-Text "$raw/release.txt"
        if ($null -eq $rel) { "none=" } else {
            $f = @{}
            foreach ($l in ($rel -split "`r?`n")) {
                $kv = $l -split '=', 2
                if ($kv.Count -eq 2) { $f[$kv[0].Trim()] = $kv[1].Trim() }
            }
            "tag=$($f['tag'])"
            "page=https://github.com/$Repo/tree/main/$name"
            "asset=$($f['size'])`t$($f['zip'])`t$raw/$($f['zip'])"
            Show-Lists "$raw/build.txt" "$raw/SHA256SUMS.txt"
        }
    } catch { "error=GitHub did not answer: $($_.Exception.Message)" }
}
Show-Folder 'folder' 'latest'
if ($Channel -eq 'beta') { Show-Folder 'beta' 'beta' }
"source=releases"
try {
    $r = $null
    try {
        $r = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $headers -UseBasicParsing -TimeoutSec 30
    } catch {
        $c = $null
        try { $c = [int]$_.Exception.Response.StatusCode } catch {}
        if ($c -ne 404) { throw }
    }
    if ($null -eq $r) { "none=" } else {
        "tag=$($r.tag_name)"
        "page=$($r.html_url)"
        foreach ($a in $r.assets) { "asset=$($a.size)`t$($a.name)`t$($a.browser_download_url)" }
        $small = { param($n) $r.assets | Where-Object { $_.name -eq $n -and $_.size -le 1048576 } | Select-Object -First 1 }
        $b = & $small 'build.txt'
        $s = & $small 'SHA256SUMS.txt'
        Show-Lists $(if ($b) { $b.browser_download_url }) $(if ($s) { $s.browser_download_url })
    }
} catch { "error=GitHub did not answer: $($_.Exception.Message)" }
"#;

/// Downloads the zip to `-Out`, through a `.part` file checked by size and
/// SHA-256 before it takes the name. Nothing unchecked is kept.
const DOWNLOAD_PS1: &str = r#"param(
    [Parameter(Mandatory=$true)][string]$Url,
    [Parameter(Mandatory=$true)][string]$Out,
    [Parameter(Mandatory=$true)][long]$Size,
    [Parameter(Mandatory=$true)][string]$Sha
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
$part = "$Out.part"
try {
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Out)) | Out-Null
    # curl.exe writes the .part as it goes (the card shows how far it got),
    # and gives up on a stalled connection; Windows' own web client is the
    # second try, into a temporary name copied over.
    $got = $false
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        & curl.exe --location --fail --silent --show-error --connect-timeout 30 --speed-limit 1024 --speed-time 60 --retry 2 --user-agent ViceLarp-launcher --output $part $Url
        $got = ($LASTEXITCODE -eq 0)
    }
    if (-not $got) {
        $tmp = Join-Path ([IO.Path]::GetTempPath()) ("vicelarp-zip-" + [guid]::NewGuid().ToString('N') + ".part")
        try {
            Invoke-WebRequest -Uri $Url -OutFile $tmp -UseBasicParsing -TimeoutSec 60 -Headers @{ 'User-Agent' = 'ViceLarp-launcher' }
            [IO.File]::Copy($tmp, $part, $true)
        } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
    }
    $got = (Get-Item -LiteralPath $part).Length
    if ($got -ne $Size) { throw "it is $got bytes, not the release's $Size" }
    $hash = (Get-FileHash -LiteralPath $part -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $Sha.ToLowerInvariant()) { throw "its SHA-256 is not the release's" }
    Move-Item -LiteralPath $part -Destination $Out -Force
    "ok=$Out"
} catch {
    Remove-Item -LiteralPath $part -ErrorAction SilentlyContinue
    "error=$($_.Exception.Message)"
}
"#;

/// Reads the newest build on GitHub for `channel` ([`CHANNELS`]; on a
/// thread: it waits on the network).
pub fn check(channel: &str) -> Result<Release, String> {
    #[cfg(not(windows))]
    if std::env::var_os("LARPCITY_PREVIEW_GITHUB").is_some() {
        return parse_check(&preview_answer());
    }
    let args = ["-Repo".into(), REPO.into(), "-Channel".into(), channel_arg(channel).into()];
    let (_, out) = crate::ready::powershell("github-check", CHECK_PS1, &args);
    parse_check(&out)
}

/// The preview's stand-in for GitHub (`LARPCITY_PREVIEW_GITHUB`): a build
/// made now, so it is newer than any.
#[cfg(not(windows))]
fn preview_answer() -> String {
    let at = format!("https://raw.githubusercontent.com/{REPO}/main/latest");
    format!(
        "source=folder\ntag=vicelarp-0a1b2c3d\npage=https://github.com/{REPO}/tree/main/latest\n\
         asset=28468946\tViceLarp-0a1b2c3d.zip\t{at}/ViceLarp-0a1b2c3d.zip\n\
         build:product=ViceLarp\nbuild:version=2.0.0-amd\nbuild:commit=0a1b2c3d{}\nbuild:time={}\n\
         sums:{}  ViceLarp-0a1b2c3d.zip\nsource=releases\nnone=\n",
        "0".repeat(32),
        crate::fmt::now(),
        "0".repeat(64)
    )
}

/// Downloads `release`'s zip into `updates\` under `root` (on a thread);
/// the zip's path once it is there and checked.
pub fn download(release: &Release, root: &Path) -> Result<PathBuf, String> {
    // Checked again here: the release came from the network.
    if !safe_zip(&release.zip.name) || !from_repo(&release.zip.url) {
        return Err("the release's zip is not a ViceLarp zip from the releases repository".into());
    }
    let out = release.path(root);
    let args: Vec<std::ffi::OsString> = vec![
        "-Url".into(),
        release.zip.url.clone().into(),
        "-Out".into(),
        out.clone().into(),
        "-Size".into(),
        release.zip.size.to_string().into(),
        "-Sha".into(),
        release.sha256.clone().into(),
    ];
    let (_, text) = crate::ready::powershell("github-zip", DOWNLOAD_PS1, &args);
    download_result(&text, &out)
}

fn download_result(text: &str, out: &Path) -> Result<PathBuf, String> {
    for line in text.lines() {
        if let Some(why) = line.strip_prefix("error=") {
            return Err(why.trim().to_owned());
        }
        if line.starts_with("ok=") {
            return Ok(out.to_owned());
        }
    }
    Err(match text.trim() {
        "" => "PowerShell did not run".to_owned(),
        other => other.lines().last().unwrap_or(other).to_owned(),
    })
}

/// How far a download is: the bytes in its `.part` file so far.
pub fn downloaded(release: &Release, root: &Path) -> u64 {
    let mut part = release.path(root).into_os_string();
    part.push(".part");
    std::fs::metadata(PathBuf::from(part)).map_or(0, |m| m.len())
}

/// Whether a check is due: never checked, or longer ago than
/// [`CHECK_EVERY_SECS`] (a clock set back counts as due).
pub fn due(last: u64, now: u64) -> bool {
    last == 0 || now < last || now - last >= CHECK_EVERY_SECS
}

/// How many of the zips in `updates\` are kept: the newest, and one before
/// it to go back to.
const KEEP: usize = 2;

/// The zips in `updates\` to remove: past the newest [`KEEP`], and older
/// than the `running` build (each holds a whole build). None for a local
/// build, and nothing anywhere else.
pub fn old_downloads(found: &[super::Candidate], root: &Path, running: Option<&super::Stamp>) -> Vec<PathBuf> {
    if running.is_none() {
        return Vec::new();
    }
    let dir = root.join(FOLDER);
    let mut ours: Vec<&super::Candidate> = found.iter().filter(|c| c.path.parent() == Some(dir.as_path())).collect();
    ours.sort_by_key(|c| std::cmp::Reverse(c.time));
    ours.into_iter()
        .skip(KEEP)
        .filter(|c| c.relation(running) == super::Relation::Older)
        .map(|c| c.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "e729af8bb1d4569a3758aaf425a231980886b4be";
    const ZIP_SHA: &str = "9fad27f4e08acd9b283873965d704b70501a2a0c1e0970ce036a6ed98d066b4f";

    /// What the script prints for the `latest/` folder holding build `SHA`.
    fn folder() -> String {
        let raw = format!("https://raw.githubusercontent.com/{REPO}/main/latest");
        format!(
            "source=folder\r\ntag=vicelarp-e729af8b\r\npage=https://github.com/{REPO}/tree/main/latest\r\n\
             asset=28468946\tViceLarp-e729af8b.zip\t{raw}/ViceLarp-e729af8b.zip\r\n\
             build:product=ViceLarp\r\nbuild:version=2.0.0-amd\r\nbuild:commit={SHA}\r\nbuild:time=1797000000\r\nbuild:\r\n\
             sums:{}  ViceLarp-e729af8b.zip\r\nsums:{}  build.txt\r\nsums:\r\n",
            ZIP_SHA.to_ascii_uppercase(),
            "a".repeat(64)
        )
    }

    /// What it prints for a GitHub release of build `commit` made at `time`.
    fn release(commit: &str, time: u64) -> String {
        let short = &commit[..8];
        let at = format!("https://github.com/{REPO}/releases/download/vicelarp-{short}");
        format!(
            "source=releases\r\ntag=vicelarp-{short}\r\npage=https://github.com/{REPO}/releases/tag/vicelarp-{short}\r\n\
             asset=99\tbuild.txt\t{at}/build.txt\r\n\
             asset=28000000\tViceLarp-{short}.zip\t{at}/ViceLarp-{short}.zip\r\n\
             build:product=ViceLarp\r\nbuild:commit={commit}\r\nbuild:time={time}\r\n\
             sums:{}  ViceLarp-{short}.zip\r\n",
            "c".repeat(64)
        )
    }

    const NO_RELEASE: &str = "source=releases\r\nnone=\r\n";

    /// What it prints for the `beta/` folder holding build `commit`.
    fn beta(commit: &str, time: u64) -> String {
        let short = &commit[..8];
        let raw = format!("https://raw.githubusercontent.com/{REPO}/main/beta");
        format!(
            "source=beta\r\ntag=vicelarp-{short}\r\npage=https://github.com/{REPO}/tree/main/beta\r\n\
             asset=27000000\tViceLarp-{short}.zip\t{raw}/ViceLarp-{short}.zip\r\n\
             build:product=ViceLarp\r\nbuild:commit={commit}\r\nbuild:time={time}\r\n\
             sums:{}  ViceLarp-{short}.zip\r\n",
            "d".repeat(64)
        )
    }

    #[test]
    fn the_folders_build_is_read_from_what_powershell_printed() {
        let r = parse_check(&(folder() + NO_RELEASE)).unwrap();
        assert_eq!(r.tag, "vicelarp-e729af8b");
        assert_eq!(r.page, format!("https://github.com/{REPO}/tree/main/latest"));
        assert_eq!(r.build.commit, SHA);
        assert_eq!(r.build.time, 1797000000);
        assert_eq!(r.zip.name, "ViceLarp-e729af8b.zip");
        assert_eq!(r.zip.size, 28468946);
        assert_eq!(r.sha256, ZIP_SHA);
        assert_eq!(r.megabytes(), "27.2 MB");
        assert_eq!(r.path(Path::new("C:/Larp")), Path::new("C:/Larp").join("updates").join("ViceLarp-e729af8b.zip"));
    }

    #[test]
    fn the_newer_of_the_folder_and_a_release_wins() {
        let newer = "1".repeat(40);
        let r = parse_check(&(folder() + &release(&newer, 1797000001))).unwrap();
        assert_eq!(r.build.commit, newer);
        assert!(r.zip.url.contains("/releases/download/"));
        let r = parse_check(&(folder() + &release(&newer, 1796999999))).unwrap();
        assert_eq!(r.build.commit, SHA, "the folder's is newer");
        let r = parse_check(&("source=folder\r\nnone=\r\n".to_owned() + &release(&newer, 5))).unwrap();
        assert_eq!(r.build.commit, newer, "a release alone");
    }

    #[test]
    fn a_newer_beta_build_wins_and_says_it_is_one() {
        let newer = "2".repeat(40);
        let r = parse_check(&(folder() + &beta(&newer, 1797000500) + NO_RELEASE)).unwrap();
        assert_eq!(r.build.commit, newer);
        assert!(r.beta);
        assert_eq!(r.page, format!("https://github.com/{REPO}/tree/main/beta"));
        assert!(from_repo(&r.zip.url));
        // Stable caught up: the newer stable build is the one, not a beta.
        let r = parse_check(&(folder() + &beta(&newer, 1796000000) + NO_RELEASE)).unwrap();
        assert_eq!(r.build.commit, SHA);
        assert!(!r.beta);
        // No beta folder, or one that did not answer: stable as before.
        let r = parse_check(&(folder() + "source=beta\r\nnone=\r\n" + NO_RELEASE)).unwrap();
        assert!(!r.beta);
        let r = parse_check(&(folder() + "source=beta\r\nerror=GitHub did not answer: HTTP 500\r\n" + NO_RELEASE)).unwrap();
        assert_eq!(r.build.commit, SHA);
        assert!(!parse_check(&(folder() + NO_RELEASE)).unwrap().beta, "the stable folder is not beta");
    }

    #[test]
    fn only_beta_asks_for_the_beta_folder() {
        assert_eq!(channel_arg("beta"), "beta");
        assert_eq!(channel_arg("stable"), "stable");
        assert_eq!(channel_arg(""), "stable");
        assert_eq!(channel_arg("Beta; rm"), "stable", "anything else is stable");
        assert!(CHANNELS.iter().any(|c| c.0 == "stable") && CHANNELS.iter().any(|c| c.0 == "beta"));
        assert!(CHECK_PS1.contains("if ($Channel -eq 'beta') { Show-Folder 'beta' 'beta' }"));
    }

    #[test]
    fn nothing_published_or_not_reachable_says_so() {
        let nothing = "source=folder\r\nnone=\r\nsource=releases\r\nnone=\r\n";
        assert_eq!(parse_check(nothing).unwrap_err(), "GitHub has no ViceLarp build yet");
        let down = "source=folder\r\nerror=GitHub did not answer: HTTP 503\r\nsource=releases\r\nnone=\r\n";
        assert_eq!(parse_check(down).unwrap_err(), "GitHub did not answer: HTTP 503");
        let one_down = folder() + "source=releases\r\nerror=GitHub did not answer: rate limit\r\n";
        assert_eq!(parse_check(&one_down).unwrap().build.commit, SHA, "the other place still counts");
        assert_eq!(parse_check("").unwrap_err(), "PowerShell did not answer");
        assert_eq!(parse_check("oops\r\n\r\n").unwrap_err(), "PowerShell said: oops");
        assert_eq!(parse_check("source=folder\r\n").unwrap_err(), "GitHub's answer was cut short");
    }

    /// The first minutes after a build is published, when GitHub still hands out some of the files before it.
    #[test]
    fn files_of_two_builds_are_a_build_going_online() {
        let old_sums = folder().replace("  ViceLarp-e729af8b.zip", "  ViceLarp-0a1b2c3d.zip");
        assert!(parse_check(&old_sums).unwrap_err().contains(GOING_ONLINE));
        let old_build = folder().replace(&format!("build:commit={SHA}"), &format!("build:commit={}", "0a1b2c3d".repeat(5)));
        assert!(parse_check(&old_build).unwrap_err().contains(GOING_ONLINE));
        assert!(parse_check(&folder()).is_ok());
    }

    #[test]
    fn a_build_that_is_not_whole_or_not_ours_is_refused() {
        let no_sum = folder().replace(&ZIP_SHA.to_ascii_uppercase(), "nothex");
        assert!(parse_check(&no_sum).unwrap_err().contains("SHA-256"));
        let elsewhere = folder().replace(
            &format!("https://raw.githubusercontent.com/{REPO}/main/latest/ViceLarp-e729af8b.zip"),
            "https://example.com/ViceLarp-e729af8b.zip",
        );
        assert!(parse_check(&elsewhere).unwrap_err().contains("not a ViceLarp zip"));
        let other_product = folder().replace("build:product=ViceLarp", "build:product=Other");
        assert!(parse_check(&other_product).is_err());
        let huge = folder().replace("asset=28468946", &format!("asset={}", MAX_ZIP));
        assert!(parse_check(&huge).is_err());
        let no_size = folder().replace("asset=28468946", "asset=");
        assert!(parse_check(&no_size).unwrap_err().contains("size"));
    }

    #[test]
    fn only_the_repositorys_downloads_and_plain_zip_names_pass() {
        assert!(from_repo(&format!("https://github.com/{REPO}/releases/download/t/ViceLarp-1.zip")));
        assert!(from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/latest/ViceLarp-1.zip")));
        assert!(from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/beta/ViceLarp-1.zip")));
        assert!(!from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/beta/../x/ViceLarp-1.zip")));
        assert!(!from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/betax/ViceLarp-1.zip")));
        assert!(!from_repo(&format!("https://raw.githubusercontent.com/{REPO}/other/latest/ViceLarp-1.zip")));
        assert!(!from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/latest/")));
        assert!(!from_repo(&format!("https://raw.githubusercontent.com/{REPO}/main/latest/a?b.zip")));
        assert!(!from_repo(&format!("http://github.com/{REPO}/releases/download/t/ViceLarp-1.zip")));
        assert!(!from_repo("https://github.com/someone/else/releases/download/t/ViceLarp-1.zip"));
        assert!(!from_repo(&format!("https://github.com/{REPO}/releases/download/../x.zip")));
        assert!(!from_repo(&format!("https://github.com/{REPO}-evil/releases/download/t/x.zip")));
        assert!(safe_zip("ViceLarp-e729af8b.zip"));
        assert!(!safe_zip("..\\ViceLarp.zip"));
        assert!(!safe_zip("ViceLarp/../x.zip"));
        assert!(!safe_zip("other.zip"));
    }

    #[test]
    fn sums_are_found_by_file_name_in_either_form() {
        let h = "B".repeat(64);
        assert_eq!(sum_for(&format!("{h} *ViceLarp-1.zip\n"), "ViceLarp-1.zip"), Some("b".repeat(64)));
        assert_eq!(sum_for(&format!("{h}  dist/ViceLarp-1.zip"), "ViceLarp-1.zip"), Some("b".repeat(64)));
        assert_eq!(sum_for(&format!("{h}  ViceLarp-2.zip"), "ViceLarp-1.zip"), None);
    }

    #[test]
    fn a_download_says_where_it_went_or_why_not() {
        let out = Path::new("C:/Larp/updates/ViceLarp-1.zip");
        assert_eq!(download_result("ok=C:/Larp/updates/ViceLarp-1.zip\r\n", out), Ok(out.to_owned()));
        assert_eq!(download_result("error=its SHA-256 is not the release's", out).unwrap_err(), "its SHA-256 is not the release's");
        assert!(download_result("", out).is_err());
    }

    fn zip_at(path: PathBuf, time: u64) -> super::super::Candidate {
        super::super::Candidate {
            path,
            version: String::new(),
            commit: format!("{time:040x}"),
            time,
            whats_new: None,
        }
    }

    #[test]
    fn only_old_github_zips_past_the_newest_two_go() {
        let root = Path::new("C:/Larp");
        let ours = root.join(FOLDER);
        let found = vec![
            zip_at(ours.join("ViceLarp-5.zip"), 500),
            zip_at(ours.join("ViceLarp-4.zip"), 400),
            zip_at(ours.join("ViceLarp-3.zip"), 300),
            zip_at(ours.join("ViceLarp-2.zip"), 200),
            zip_at(Path::new("C:/Users/me/Downloads/ViceLarp-1.zip").to_owned(), 100),
        ];
        let stamp = |time: u64| super::super::Stamp { commit: format!("{time:040x}"), time };
        assert_eq!(
            old_downloads(&found, root, Some(&stamp(350))),
            vec![ours.join("ViceLarp-3.zip"), ours.join("ViceLarp-2.zip")],
            "past the newest two, older than this build; Downloads is not ours"
        );
        assert_eq!(
            old_downloads(&found, root, Some(&stamp(250))),
            vec![ours.join("ViceLarp-2.zip")],
            "a zip newer than this build stays"
        );
        assert!(old_downloads(&found, root, None).is_empty(), "a local build removes nothing");
    }

    #[test]
    fn a_check_is_due_once_an_hour() {
        assert!(due(0, 100));
        assert!(!due(1000, 1000 + CHECK_EVERY_SECS - 1));
        assert!(due(1000, 1000 + CHECK_EVERY_SECS));
        assert!(due(5000, 4000), "a clock set back");
    }
}
