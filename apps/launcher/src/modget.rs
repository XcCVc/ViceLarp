//! Getting a mod ViceLarp has not checked: asking GitHub for a repository's
//! releases, choosing the file to take, downloading it into a quarantine
//! folder beside the launcher, hashing it, looking inside it without running
//! it ([`crate::modfacts`]), and laying out what an install would copy.
//!
//! The download is untrusted from start to end. Nothing here runs it or
//! loads it; no path in it or in GitHub's answer is used as it is; every
//! size has a ceiling. Only `.asi` and `.dll` files (and the plain data
//! files beside them in a zip) are ever laid out for an install; a program
//! or script in a zip is never unpacked, and its presence is said.
//!
//! The network is used through Windows PowerShell, as the rest of the
//! launcher does ([`RELEASES_PS1`], [`DOWNLOAD_PS1`]): no account, no token,
//! the proxy and TLS left to Windows. Both run only when the player asks
//! (Info, Download, Refresh), never while the game runs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::modfacts::{self, Facts};
use crate::update::sha256::{self, Sha256};
use crate::update::zip::Zip;

/// The folder downloads wait in, beside the launcher: never a mods folder.
pub const QUARANTINE: &str = "mod-quarantine";
/// The most one download may be.
pub const MAX_ASSET: u64 = 256 << 20;
/// The most a zip may unpack to, and hold.
pub const MAX_UNPACKED: u64 = 512 << 20;
pub const MAX_FILES: usize = 512;
/// The most folders deep a file may sit in a zip.
const MAX_DEPTH: usize = 8;
/// Releases looked at, the newest first.
const RELEASES_ASKED: usize = 10;
/// How long asking for releases, and a download, may take.
const ASK_LIMIT: Duration = Duration::from_secs(60);
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(20 * 60);

// -------------------------------------------------------------- releases ---

/// A file of a release, as GitHub lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// Cleaned for showing ([`crate::modlib::plain`]); a file name only.
    pub name: String,
    pub size: u64,
    /// Its download address, checked to be this repository's on github.com.
    pub url: String,
    /// The SHA-256 GitHub lists for it (hex, upper case), when it does.
    pub digest: Option<String>,
}

/// A release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// When it was published, seconds since 1970 (0: unknown).
    pub published: u64,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

/// What GitHub said of a repository's releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Its releases, the newest first (none: it has no release).
    Releases(Vec<Release>),
    /// GitHub's limit is reached: when it resets, if it said.
    Limited(Option<u64>),
    /// The repository is gone, or private now.
    Gone,
    Failed(String),
}

/// Asks GitHub for `-Repo`'s releases and prints, a line each: `REL` with
/// the tag, the time and whether it is a pre-release (apart by tabs), then
/// an `ASSET` line for each of its files (name, size, address, digest), and
/// `END <count>` once all are said. Or `LIMIT <reset>`, `GONE`, `ERROR <why>`.
pub const RELEASES_PS1: &str = r#"param([Parameter(Mandatory=$true)][string]$Repo)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
# No account, no token, nothing about the player: GitHub asks for a User-Agent.
$headers = @{ 'User-Agent' = 'ViceLarp-launcher'; 'Accept' = 'application/vnd.github+json' }
function Say([string]$s) { [Console]::Out.WriteLine($s); [Console]::Out.Flush() }
function Flat($v) { if ($null -eq $v) { return '' }; return ([string]$v -replace '[\t\r\n]+', ' ').Trim() }
function Header($resp, [string]$name) {
    try { $v = $resp.Headers[$name]; if ($v) { return [string]$v } } catch {}
    try { return [string]($resp.Headers.GetValues($name) | Select-Object -First 1) } catch {}
    return ''
}
if ($Repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') { Say 'ERROR not a repository name'; exit 2 }
$url = "https://api.github.com/repos/$Repo/releases?per_page=@COUNT@"
try {
    $r = Invoke-RestMethod -Uri $url -Headers $headers -UseBasicParsing -TimeoutSec 30
} catch {
    $resp = $_.Exception.Response
    $code = 0
    if ($resp) { $code = [int]$resp.StatusCode }
    $left = Header $resp 'X-RateLimit-Remaining'
    $retry = Header $resp 'Retry-After'
    if ($code -eq 429 -or ($code -eq 403 -and ($left -eq '0' -or $retry))) {
        $reset = Header $resp 'X-RateLimit-Reset'
        if (-not $reset -and $retry) { $reset = [string]([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + [int]$retry) }
        Say "LIMIT $reset"
        exit 3
    }
    if ($code -eq 404 -or $code -eq 451) { Say 'GONE'; exit 4 }
    Say ("ERROR " + (Flat $_.Exception.Message))
    exit 2
}
$n = 0
foreach ($rel in @($r)) {
    if ($null -eq $rel -or $rel.draft) { continue }
    $when = $rel.published_at
    if ($when -is [DateTime]) { $when = $when.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ') }
    $pre = '0'
    if ($rel.prerelease) { $pre = '1' }
    Say ("REL " + (@((Flat $rel.tag_name), (Flat $when), $pre) -join "`t"))
    foreach ($a in @($rel.assets)) {
        if ($null -eq $a) { continue }
        Say ("ASSET " + (@((Flat $a.name), [string]$a.size, (Flat $a.browser_download_url), (Flat $a.digest)) -join "`t"))
    }
    $n++
}
Say "END $n"
"#;

/// Downloads `-Url` into `-Out` (through `<Out>.part`), following at most
/// six redirects by hand so each hop can be checked: https, the default
/// port, and one of GitHub's own hosts. Stops past `-Max` bytes. Prints
/// `PROGRESS <got> <of>` as it goes, then `GOT <bytes>`; or
/// `TOOBIG <bytes>`, or `ERROR <why>`. The file is written, never opened.
pub const DOWNLOAD_PS1: &str = r#"param(
    [Parameter(Mandatory=$true)][string]$Url,
    [Parameter(Mandatory=$true)][string]$Out,
    [Parameter(Mandatory=$true)][long]$Max
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
function Say([string]$s) { [Console]::Out.WriteLine($s); [Console]::Out.Flush() }
function Flat($v) { if ($null -eq $v) { return '' }; return ([string]$v -replace '[\t\r\n]+', ' ').Trim() }
$allowed = @(@HOSTS@)
$part = "$Out.part"
$said = ''
$resp = $null
$fs = $null
try {
    $u = [Uri]$Url
    for ($hop = 0; $hop -le 6; $hop++) {
        if ($u.Scheme -ne 'https' -or -not $u.IsDefaultPort -or ($allowed -notcontains $u.Host.ToLowerInvariant())) {
            $said = "ERROR the download led to $(Flat $u.Host), which is not one of GitHub's download hosts: stopped"
            break
        }
        $req = [Net.WebRequest]::Create($u)
        $req.Method = 'GET'
        $req.AllowAutoRedirect = $false
        $req.UserAgent = 'ViceLarp-launcher'
        $req.Accept = 'application/octet-stream'
        $req.Timeout = 30000
        $req.ReadWriteTimeout = 60000
        $resp = $req.GetResponse()
        $code = [int]$resp.StatusCode
        if ($code -ge 300 -and $code -lt 400) {
            $loc = [string]$resp.Headers['Location']
            $resp.Close(); $resp = $null
            if (-not $loc) { $said = 'ERROR GitHub sent the download on to nowhere'; break }
            if ($hop -eq 6) { $said = 'ERROR the download was sent on too many times'; break }
            $u = New-Object Uri($u, $loc)
            continue
        }
        if ($code -ne 200) { $said = "ERROR GitHub answered $code"; break }
        $total = [long]$resp.ContentLength
        if ($total -gt $Max) { $said = "TOOBIG $total"; break }
        $in = $resp.GetResponseStream()
        $fs = [IO.File]::Create($part)
        $buf = New-Object byte[] 65536
        $got = [long]0
        $told = [long]0
        while ($true) {
            $n = $in.Read($buf, 0, $buf.Length)
            if ($n -le 0) { break }
            $got += $n
            if ($got -gt $Max) { $said = "TOOBIG $got"; break }
            $fs.Write($buf, 0, $n)
            if ($got - $told -ge 1048576) { $told = $got; Say "PROGRESS $got $total" }
        }
        $fs.Close(); $fs = $null
        if (-not $said) {
            if ($total -ge 0 -and $got -ne $total) { $said = "ERROR the download was cut short ($got of $total bytes)" }
            else {
                if (Test-Path -LiteralPath $Out) { Remove-Item -LiteralPath $Out -Force }
                [IO.File]::Move($part, $Out)
                $said = "GOT $got"
            }
        }
        break
    }
    if (-not $said) { $said = 'ERROR the download did not start' }
} catch {
    $said = "ERROR " + (Flat $_.Exception.Message)
} finally {
    if ($fs) { try { $fs.Close() } catch {} }
    if ($resp) { try { $resp.Close() } catch {} }
    Remove-Item -LiteralPath $part -Force -ErrorAction SilentlyContinue
}
Say $said
if ($said.StartsWith('GOT ')) { exit 0 } else { exit 2 }
"#;

/// The hosts a download may come from: the address GitHub lists, and the
/// two it sends a release file's download on to.
pub const HOSTS: [&str; 3] = ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];

pub fn releases_script() -> String {
    RELEASES_PS1.replace("@COUNT@", &RELEASES_ASKED.to_string())
}

pub fn download_script() -> String {
    let hosts = HOSTS.iter().map(|h| format!("'{h}'")).collect::<Vec<_>>().join(", ");
    DOWNLOAD_PS1.replace("@HOSTS@", &hosts)
}

/// A tag or file name as GitHub may give it and the launcher may show it:
/// no path, no control characters, nothing over 120 bytes.
fn clean_name(raw: &str) -> Option<String> {
    let name = crate::modlib::plain(raw);
    let ok = !name.is_empty()
        && name.len() <= 120
        && name != "."
        && name != ".."
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'));
    ok.then_some(name)
}

/// Whether `url` is a release file of `full_name` on github.com, over
/// https, with nothing odd in it.
pub fn asset_url_ok(url: &str, full_name: &str) -> bool {
    let prefix = format!("https://github.com/{full_name}/releases/download/");
    let Some(head) = url.get(..prefix.len()) else {
        return false;
    };
    let rest = &url[prefix.len()..];
    head.eq_ignore_ascii_case(&prefix)
        && url.len() <= 600
        && !rest.is_empty()
        && rest.split('/').count() == 2
        && rest.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '%' | '~' | '/' | '@' | '!' | '(' | ')' | ','))
}

/// What the releases script printed, as releases of `full_name`. An asset
/// whose name or address is not as it should be is left out; a release
/// whose tag is not is left out whole.
pub fn parse_releases(out: &str, full_name: &str) -> Answer {
    let mut releases: Vec<Release> = Vec::new();
    // Whether the release being read is kept.
    let mut open = false;
    let mut ended = false;
    for line in out.lines() {
        let line = line.trim_end_matches('\r');
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "LIMIT" => return Answer::Limited(rest.trim().parse().ok()),
            "GONE" => return Answer::Gone,
            "ERROR" => return Answer::Failed(crate::modlib::plain(rest)),
            "END" => ended = true,
            "REL" => {
                let f: Vec<&str> = rest.split('\t').collect();
                open = false;
                if releases.len() >= RELEASES_ASKED {
                    continue;
                }
                let [tag, when, pre] = f[..] else { continue };
                let Some(tag) = clean_name(tag) else { continue };
                releases.push(Release {
                    tag,
                    published: crate::modlib::parse_time(when.trim()).unwrap_or(0),
                    prerelease: pre.trim() == "1",
                    assets: Vec::new(),
                });
                open = true;
            }
            "ASSET" if open => {
                let f: Vec<&str> = rest.split('\t').collect();
                let [name, size, url, digest] = f[..] else { continue };
                let (Some(name), Ok(size)) = (clean_name(name), size.trim().parse::<u64>()) else {
                    continue;
                };
                let url = url.trim();
                if !asset_url_ok(url, full_name) {
                    continue;
                }
                let digest = digest
                    .trim()
                    .strip_prefix("sha256:")
                    .and_then(sha256::parse_hex)
                    .map(|d| sha256::hex(&d).to_ascii_uppercase());
                if let Some(r) = releases.last_mut()
                    && r.assets.len() < 64
                {
                    r.assets.push(Asset { name, size, url: url.to_owned(), digest });
                }
            }
            _ => {}
        }
    }
    if ended {
        Answer::Releases(releases)
    } else {
        Answer::Failed("GitHub's answer was cut short".into())
    }
}

// ---------------------------------------------------------- asset choice ---

/// What kind of file an asset is, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Asi,
    Dll,
    Zip,
}

pub fn asset_kind(name: &str) -> Option<AssetKind> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".asi") {
        Some(AssetKind::Asi)
    } else if lower.ends_with(".dll") {
        Some(AssetKind::Dll)
    } else if lower.ends_with(".zip") {
        Some(AssetKind::Zip)
    } else {
        None
    }
}

/// Letters and digits only, lower case: how a mod's name and a file's are
/// compared.
fn key(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// The file to take from a release, and the others that would do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Choice {
    /// The one to download: its place in the release's assets.
    pub pick: Option<usize>,
    /// Others that fit, best first.
    pub others: Vec<usize>,
}

/// Chooses among `assets` for the mod named `repo_name`: only `.asi`,
/// `.dll` and `.zip` files of a size that can be taken. One whose name
/// matches the mod's comes first; then a `.asi`, a `.zip`, a `.dll`; one
/// named for debugging, symbols, sources or another system comes last.
pub fn choose(assets: &[Asset], repo_name: &str) -> Choice {
    let mod_key = key(repo_name);
    let mut fits: Vec<(i32, usize)> = assets
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let kind = asset_kind(&a.name)?;
            if a.size == 0 || a.size > MAX_ASSET {
                return None;
            }
            let lower = a.name.to_ascii_lowercase();
            let stem = key(lower.rsplit_once('.').map_or(lower.as_str(), |(s, _)| s));
            let mut score = match kind {
                AssetKind::Asi => 30,
                AssetKind::Zip => 20,
                AssetKind::Dll => 10,
            };
            if !mod_key.is_empty() && (stem.contains(&mod_key) || (stem.len() >= 4 && mod_key.contains(&stem))) {
                score += 100;
            }
            if ["larp", "x64", "win64", "windows"].iter().any(|w| lower.contains(w)) {
                score += 5;
            }
            if ["debug", "pdb", "symbols", "source", "src", "linux", "macos", "arm64", "x86.", "win32", "sdk", "dev"].iter().any(|w| lower.contains(w)) {
                score -= 200;
            }
            Some((score, i))
        })
        .collect();
    fits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut order = fits.into_iter().map(|(_, i)| i);
    Choice { pick: order.next(), others: order.collect() }
}

/// The newest release with a file that can be taken, and the choice in it.
pub fn pick_release<'a>(releases: &'a [Release], repo_name: &str) -> Option<(&'a Release, Choice)> {
    releases.iter().find_map(|r| {
        let c = choose(&r.assets, repo_name);
        c.pick.is_some().then_some((r, c))
    })
}

// ------------------------------------------------------- archive screen ---

/// File kinds that are never installed, wherever they are in a zip.
pub const NEVER: &[&str] = &[
    "exe", "bat", "cmd", "ps1", "vbs", "js", "msi", "scr", "lnk", "com", "pif", "hta", "jse", "vbe", "wsf", "wsh", "msc", "cpl", "reg", "psm1",
    "jar", "sys",
];
/// Archives inside the archive: refused.
const NESTED: &[&str] = &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "cab", "iso", "tgz", "zst"];
/// DLLs that stand in for a Windows one beside a program to get loaded
/// first. ViceLarp loads mods itself, so these are never needed in `mods\`.
const PROXIES: &[&str] = &[
    "xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll", "dinput8.dll", "dinput.dll", "winmm.dll", "version.dll", "dxgi.dll", "d3d11.dll",
    "d3d12.dll", "d3d9.dll", "dsound.dll", "winhttp.dll", "wininet.dll", "dbghelp.dll", "msimg32.dll", "wsock32.dll",
];

fn extension(name: &str) -> String {
    name.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map_or_else(String::new, |(_, e)| e.to_ascii_lowercase())
}

fn is_mod_file(name: &str) -> bool {
    matches!(extension(name).as_str(), "asi" | "dll")
}

/// Why an archive is refused whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    UnsafePath(String),
    TooManyFiles(usize),
    TooLarge(u64),
    Nested(String),
    TooDeep(String),
    /// Nothing in it is a `.asi` or `.dll`.
    NoMod,
    /// Its only DLL is a stand-in for a Windows one (a loader): named.
    OnlyStandIn(String),
}

impl Refused {
    pub fn words(&self) -> String {
        match self {
            Refused::UnsafePath(n) => format!("A path in it would land outside its folder ({}): not unpacked.", crate::modlib::plain(n)),
            Refused::TooManyFiles(n) => format!("It holds {n} files, more than a mod has ({MAX_FILES} at most): not unpacked."),
            Refused::TooLarge(b) => format!(
                "It unpacks to {}, more than a mod is ({} at most): not unpacked.",
                crate::fmt::bytes(*b),
                crate::fmt::bytes(MAX_UNPACKED)
            ),
            Refused::Nested(n) => format!("It holds another archive ({}), which cannot be looked into: not unpacked.", crate::modlib::plain(n)),
            Refused::TooDeep(n) => format!("A file in it sits too many folders deep ({}): not unpacked.", crate::modlib::plain(n)),
            Refused::NoMod => "It holds no .asi or .dll file: there is nothing in it the game could load.".into(),
            Refused::OnlyStandIn(n) => format!(
                "Its only DLL, {}, stands in for a Windows DLL to load mods. ViceLarp loads mods itself: nothing to install.",
                crate::modlib::plain(leaf(n))
            ),
        }
    }
}

/// What an archive's listing comes to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Screen {
    /// The files to install: (its path in the zip, its place under the
    /// mods folder, its size), in the zip's order.
    pub install: Vec<(String, String, u64)>,
    /// Files that are not installed, and why.
    pub left_out: Vec<(String, String)>,
    /// Programs and scripts in it: never unpacked, and a warning.
    pub programs: Vec<String>,
}

/// Screens a zip's listing: `(name, size, is a folder)` as the archive has
/// them. Refuses the archive whole for a path that leaves its folder (or is
/// absolute, or names a device), too many files or bytes, an archive
/// inside, or no mod file at all. Otherwise: the mod's folder is `mods/`
/// when the zip has one (at its top or one folder down), else the folder of
/// its shallowest `.asi`/`.dll`; the files under it are installed with
/// their places kept, the rest left out. Programs and scripts are never
/// installed; nor is a stand-in for a Windows DLL.
pub fn screen(entries: &[(String, u64, bool)]) -> Result<Screen, Refused> {
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut total = 0u64;
    for (raw, size, dir) in entries {
        let Some(name) = crate::update::safe_path(raw) else {
            return Err(Refused::UnsafePath(raw.clone()));
        };
        // `safe_path` drops a leading `./`; anything else it changed but
        // the separators was not a plain relative path.
        if raw.starts_with(['/', '\\']) || raw.contains(':') {
            return Err(Refused::UnsafePath(raw.clone()));
        }
        if *dir {
            continue;
        }
        if name.split('/').count() > MAX_DEPTH {
            return Err(Refused::TooDeep(name));
        }
        if NESTED.contains(&extension(&name).as_str()) {
            return Err(Refused::Nested(name));
        }
        total = total.saturating_add(*size);
        files.push((name, *size));
        if files.len() > MAX_FILES {
            return Err(Refused::TooManyFiles(entries.iter().filter(|e| !e.2).count()));
        }
    }
    if total > MAX_UNPACKED {
        return Err(Refused::TooLarge(total));
    }
    let folder_of = |name: &str| name.rsplit_once('/').map_or(String::new(), |(d, _)| format!("{d}/"));
    // With no mod file but stand-ins, the reason names the stand-in.
    let no_mod = if files.iter().any(|(n, _)| is_mod_file(n) && !is_proxy(n)) {
        Refused::NoMod
    } else {
        files.iter().find(|(n, _)| is_mod_file(n)).map_or(Refused::NoMod, |(n, _)| Refused::OnlyStandIn(n.clone()))
    };
    // The mod's folder: `mods/` or `<one folder>/mods/`, else the folder
    // of the shallowest mod file.
    let mods_folder = files.iter().find_map(|(n, _)| {
        let parts: Vec<&str> = n.split('/').collect();
        match parts.as_slice() {
            [m, _, ..] if m.eq_ignore_ascii_case("mods") => Some(format!("{m}/")),
            [top, m, _, ..] if m.eq_ignore_ascii_case("mods") => Some(format!("{top}/{m}/")),
            _ => None,
        }
    });
    let root = match mods_folder {
        Some(r) => r,
        None => files
            .iter()
            .filter(|(n, _)| is_mod_file(n) && !is_proxy(n))
            .min_by_key(|(n, _)| n.split('/').count())
            .map(|(n, _)| folder_of(n))
            .ok_or(no_mod.clone())?,
    };
    let mut out = Screen::default();
    for (name, size) in files {
        let ext = extension(&name);
        if NEVER.contains(&ext.as_str()) {
            out.programs.push(name);
            continue;
        }
        let Some(rel) = name.strip_prefix(root.as_str()) else {
            out.left_out.push((name, "outside the mod's folder in the zip".into()));
            continue;
        };
        if is_proxy(rel) {
            out.left_out.push((name, "stands in for a Windows DLL: ViceLarp loads mods itself".into()));
            continue;
        }
        // A switched-off mod, or one of the launcher's own kept-aside names.
        if rel.to_ascii_lowercase().ends_with(".off") || rel.contains(".before-install") || rel.ends_with(".part") {
            out.left_out.push((name, "not a name a mod's file has".into()));
            continue;
        }
        out.install.push((name.clone(), rel.to_owned(), size));
    }
    if !out.install.iter().any(|(_, rel, _)| is_mod_file(rel)) {
        return Err(no_mod);
    }
    Ok(out)
}

fn is_proxy(name: &str) -> bool {
    let leaf = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    PROXIES.contains(&leaf.as_str())
}

// ------------------------------------------------------------- prepared ---

/// A file laid out for an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedFile {
    /// Its place under the mods folder, `/` between parts.
    pub rel: String,
    pub size: u64,
    /// Where it waits in the quarantine.
    pub from: PathBuf,
    /// What the look inside found, for a `.asi` or `.dll`.
    pub facts: Option<Facts>,
}

impl PreparedFile {
    pub fn is_mod(&self) -> bool {
        is_mod_file(&self.rel)
    }
}

/// A download looked at and laid out: what the confirmation sheet shows and
/// an install copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// `owner/name`.
    pub repo: String,
    pub repo_id: u64,
    pub tag: String,
    pub asset: String,
    pub asset_size: u64,
    /// The download's SHA-256, hex, upper case.
    pub sha256: String,
    /// Whether it is the one GitHub lists (`None`: GitHub lists none).
    pub digest_matches: Option<bool>,
    pub files: Vec<PreparedFile>,
    pub left_out: Vec<(String, String)>,
    pub programs: Vec<String>,
}

impl Prepared {
    /// Why this install asks for a second click: empty when nothing does.
    pub fn strong(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.programs.is_empty() {
            let names: Vec<String> = self.programs.iter().take(4).map(|p| crate::modlib::plain(p)).collect();
            let more = self.programs.len().saturating_sub(names.len());
            out.push(format!(
                "The zip also holds {} that {} not installed and that you should not run: {}{}",
                if self.programs.len() == 1 { "a program or script" } else { "programs or scripts" },
                if self.programs.len() == 1 { "is" } else { "are" },
                names.join(", "),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ));
        }
        if self.digest_matches == Some(false) {
            out.push("The download is not the file GitHub lists for this release (its SHA-256 differs)".into());
        }
        for f in &self.files {
            if let Some(facts) = &f.facts {
                for why in facts.strong() {
                    out.push(format!("{}: {why}", leaf(&f.rel)));
                }
            }
        }
        out
    }

    /// What its mod files can do, each once.
    pub fn can(&self) -> Vec<modfacts::Capability> {
        let mut all: Vec<_> = self.files.iter().filter_map(|f| f.facts.as_ref()).flat_map(|f| f.can.iter().copied()).collect();
        all.sort();
        all.dedup();
        all
    }

    #[cfg(test)]
    pub fn total(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

pub fn leaf(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// The first twelve and last four of a SHA-256, for showing.
pub fn short_sha(hex: &str) -> String {
    if hex.len() == 64 && hex.is_ascii() {
        format!("{}…{}", &hex[..12], &hex[60..])
    } else {
        hex.to_owned()
    }
}

/// A folder name made of `s`: letters, digits, `-`, `_` and `.`, nothing
/// else, never empty, never dots alone.
pub fn folder_name(s: &str) -> String {
    let mut out: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).take(80).collect();
    if out.trim_matches('.').is_empty() {
        out = "_".into();
    }
    out
}

/// Where a download of `repo` at `tag` waits: `<root>\mod-quarantine\<owner>_<name>\<tag>`.
pub fn quarantine_dir(root: &Path, repo: &str, tag: &str) -> PathBuf {
    root.join(QUARANTINE).join(folder_name(&repo.replace('/', "_"))).join(folder_name(tag))
}

/// A file's SHA-256, read in pieces: hex, upper case.
pub fn file_sha256(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::default();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(sha256::hex(&h.finish()).to_ascii_uppercase())
}

/// Reads a file whole when it is at most `most` bytes.
fn read_capped(path: &Path, most: u64) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if len > most {
        return Err(format!("it is {} and too large to look at", crate::fmt::bytes(len)));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

/// Looks at the download `file` (named `asset.name` by GitHub) in `dir`,
/// its quarantine folder, and lays out what an install would copy: the
/// file itself for a `.asi` or `.dll`; for a zip, what [`screen`] lets
/// through, unpacked into `dir\files`. Nothing is run.
pub fn prepare(repo: &str, repo_id: u64, tag: &str, asset: &Asset, file: &Path, dir: &Path) -> Result<Prepared, String> {
    let size = std::fs::metadata(file).map_err(|e| format!("The download could not be read ({e})."))?.len();
    if size == 0 || size > MAX_ASSET {
        return Err(format!("The download is {}: not a size a mod's file has.", crate::fmt::bytes(size)));
    }
    let sha = file_sha256(file).map_err(|e| format!("The download could not be read ({e})."))?;
    let digest_matches = asset.digest.as_ref().map(|d| d.eq_ignore_ascii_case(&sha));
    let mut out = Prepared {
        repo: repo.to_owned(),
        repo_id,
        tag: tag.to_owned(),
        asset: asset.name.clone(),
        asset_size: size,
        sha256: sha,
        digest_matches,
        files: Vec::new(),
        left_out: Vec::new(),
        programs: Vec::new(),
    };
    let look = |path: &Path| -> Option<Facts> { read_capped(path, modfacts::MAX_FILE as u64).ok().map(|b| modfacts::look(&b)) };
    match asset_kind(&asset.name) {
        Some(AssetKind::Asi | AssetKind::Dll) => {
            let rel = crate::update::safe_path(&asset.name).filter(|n| !n.contains('/')).ok_or("The file's name is not one Windows can hold.")?;
            if is_proxy(&rel) {
                return Err(format!("{rel} stands in for a Windows DLL beside a program. ViceLarp loads mods itself, so it is not installed."));
            }
            out.files.push(PreparedFile { rel, size, from: file.to_path_buf(), facts: look(file) });
        }
        Some(AssetKind::Zip) => {
            let (mut zip, entries) = Zip::open(file).map_err(|e| format!("The zip could not be read: {e}"))?;
            let listing: Vec<(String, u64, bool)> = entries.iter().map(|e| (e.name.clone(), e.size, e.dir)).collect();
            let screened = screen(&listing).map_err(|r| r.words())?;
            let files_dir = dir.join("files");
            let _ = std::fs::remove_dir_all(&files_dir);
            for (name, rel, size) in &screened.install {
                let Some(entry) = entries.iter().find(|e| !e.dir && &e.name == name) else {
                    return Err("The zip's listing changed while it was read.".into());
                };
                let to = rel.split('/').fold(files_dir.clone(), |p, part| p.join(part));
                if let Some(parent) = to.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("The quarantine folder could not be made ({e})."))?;
                }
                let mut f = std::fs::File::create(&to).map_err(|e| format!("{} could not be unpacked ({e}).", leaf(rel)))?;
                let unpacked = zip.stream(entry, |piece| {
                    use std::io::Write as _;
                    f.write_all(piece).map_err(|e| crate::update::Error::Unreadable(format!("the disk refused it ({e})")))
                });
                drop(f);
                if let Err(e) = unpacked {
                    let _ = std::fs::remove_dir_all(&files_dir);
                    return Err(format!("{} could not be unpacked: {e}", leaf(rel)));
                }
                let facts = is_mod_file(rel).then(|| look(&to)).flatten();
                out.files.push(PreparedFile { rel: rel.clone(), size: *size, from: to, facts });
            }
            out.left_out = screened.left_out;
            out.programs = screened.programs;
        }
        None => return Err("Not a .asi, .dll or .zip file.".into()),
    }
    Ok(out)
}

// ------------------------------------------------------------ the network ---

/// How a script's run ended.
#[derive(Debug, Default)]
pub struct Ran {
    pub code: Option<i32>,
    pub out: String,
    pub timed_out: bool,
    pub cancelled: bool,
    /// It could not be started.
    pub failed: Option<String>,
}

/// Runs `script` through Windows PowerShell with no window, handing each
/// line it prints to `on_line`, for `limit` at most or until `cancel` is
/// set; then it is ended.
pub fn run_script(tag: &str, script: &str, args: &[std::ffi::OsString], limit: Duration, cancel: &AtomicBool, mut on_line: impl FnMut(&str)) -> Ran {
    use std::io::BufRead;
    use std::process::Stdio;
    let file = std::env::temp_dir().join(format!("vicelarp-{tag}-{}.ps1", std::process::id()));
    if let Err(e) = std::fs::write(&file, script) {
        return Ran { failed: Some(format!("could not write {}: {e}", file.display())), ..Ran::default() };
    }
    let mut cmd = crate::run::windows_powershell();
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&file)
        .args(args)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&file);
            return Ran { failed: Some(format!("could not start Windows PowerShell: {e}")), ..Ran::default() };
        }
    };
    let (send, lines) = std::sync::mpsc::channel::<String>();
    if let Some(out) = child.stdout.take() {
        let _ = std::thread::Builder::new().name("mod-get-read".into()).spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let began = Instant::now();
    let mut ran = Ran::default();
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                let line = crate::run::strip_ansi(&line);
                on_line(&line);
                if ran.out.len() < 256 * 1024 {
                    ran.out.push_str(&line);
                    ran.out.push('\n');
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        if cancel.load(Ordering::Relaxed) {
            ran.cancelled = true;
            break;
        }
        if began.elapsed() >= limit {
            ran.timed_out = true;
            break;
        }
    }
    if ran.cancelled || ran.timed_out {
        let _ = child.kill();
    }
    ran.code = child.wait().ok().and_then(|s| s.code());
    let _ = std::fs::remove_file(&file);
    ran
}

/// Asks GitHub for `full_name`'s releases. One request, no account. A mod
/// file you added yourself is never asked about.
pub fn ask(full_name: &str, cancel: &AtomicBool) -> Answer {
    if crate::modlib::is_local(full_name) {
        return Answer::Failed("a mod file you added has no GitHub releases".into());
    }
    let ran = run_script("mod-releases", &releases_script(), &["-Repo".into(), full_name.into()], ASK_LIMIT, cancel, |_| {});
    if let Some(why) = ran.failed {
        return Answer::Failed(why);
    }
    if ran.cancelled {
        return Answer::Failed("stopped".into());
    }
    if ran.timed_out {
        return Answer::Failed("GitHub did not answer in a minute".into());
    }
    parse_releases(&ran.out, full_name)
}

/// A line the download script printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadLine {
    Progress { got: u64, of: Option<u64> },
    Got(u64),
    TooBig(u64),
    Error(String),
}

pub fn parse_download_line(line: &str) -> Option<DownloadLine> {
    let line = line.trim();
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    match word {
        "PROGRESS" => {
            let mut it = rest.split_whitespace();
            let got = it.next()?.parse().ok()?;
            let of = it.next().and_then(|v| v.parse::<i64>().ok()).and_then(|v| u64::try_from(v).ok()).filter(|&v| v > 0);
            Some(DownloadLine::Progress { got, of })
        }
        "GOT" => rest.trim().parse().ok().map(DownloadLine::Got),
        "TOOBIG" => Some(DownloadLine::TooBig(rest.trim().parse().unwrap_or(0))),
        "ERROR" => Some(DownloadLine::Error(crate::modlib::plain(rest))),
        _ => None,
    }
}

/// Downloads `asset` of `repo` at `tag` into its quarantine folder under
/// `root`, then looks at it ([`prepare`]). `progress` is told the bytes so
/// far. The address is checked again here, and every hop of the download
/// in the script.
pub fn download(
    root: &Path,
    repo: &str,
    repo_id: u64,
    tag: &str,
    asset: &Asset,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Prepared, String> {
    if !asset_url_ok(&asset.url, repo) {
        return Err("The file's address is not this mod's release on github.com: nothing was downloaded.".into());
    }
    if asset.size > MAX_ASSET {
        return Err(format!("The file is {}: more than a mod is. Nothing was downloaded.", crate::fmt::bytes(asset.size)));
    }
    let dir = quarantine_dir(root, repo, tag);
    std::fs::create_dir_all(&dir).map_err(|e| format!("The quarantine folder could not be made ({e})."))?;
    // Never under a name Windows would run or load by a double click.
    let file = dir.join(format!("{}.download", folder_name(&asset.name)));
    let _ = std::fs::remove_file(&file);
    let mut last = None;
    let ran = run_script(
        "mod-download",
        &download_script(),
        &["-Url".into(), asset.url.as_str().into(), "-Out".into(), file.clone().into(), "-Max".into(), MAX_ASSET.to_string().into()],
        DOWNLOAD_LIMIT,
        cancel,
        |line| {
            if let Some(l) = parse_download_line(line) {
                if let DownloadLine::Progress { got, of } = &l {
                    progress(*got, *of);
                }
                last = Some(l);
            }
        },
    );
    let fail = |why: String| {
        let _ = std::fs::remove_file(&file);
        Err(why)
    };
    if let Some(why) = ran.failed {
        return fail(format!("The download could not start: {why}."));
    }
    if ran.cancelled {
        return fail("Download stopped. Nothing was installed.".into());
    }
    if ran.timed_out {
        return fail("The download did not finish in 20 minutes and was stopped. Nothing was installed.".into());
    }
    match last {
        Some(DownloadLine::Got(_)) => {}
        Some(DownloadLine::TooBig(n)) => {
            return fail(format!(
                "The file is larger than a mod is ({} or more; {} at most). Nothing was installed.",
                crate::fmt::bytes(n),
                crate::fmt::bytes(MAX_ASSET)
            ));
        }
        Some(DownloadLine::Error(e)) => return fail(format!("The download failed: {e}. Nothing was installed.")),
        _ => return fail("The download ended without a word. Nothing was installed.".into()),
    }
    prepare(repo, repo_id, tag, asset, &file, &dir)
}

/// Removes a download's quarantine folder (after an install, or Cancel).
pub fn clear_quarantine(root: &Path, repo: &str, tag: &str) {
    let dir = quarantine_dir(root, repo, tag);
    let _ = std::fs::remove_dir_all(&dir);
    // Its parents, when they are empty now.
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir(parent);
        if let Some(top) = parent.parent() {
            let _ = std::fs::remove_dir(top);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::modfacts::tests::Pe;

    fn asset(name: &str, size: u64) -> Asset {
        Asset { name: name.into(), size, url: format!("https://github.com/maker/Palm-Menu/releases/download/v1/{name}"), digest: None }
    }

    // ---------------------------------------------------------- releases ---

    #[test]
    fn a_release_answer_is_read_line_by_line() {
        let sha = "ab".repeat(32);
        let out = format!(
            "REL v1.2.0\t2026-11-30T10:00:00Z\t0\r\n\
             ASSET PalmMenu.asi\t123456\thttps://github.com/maker/Palm-Menu/releases/download/v1.2.0/PalmMenu.asi\tsha256:{sha}\n\
             ASSET notes.txt\t12\thttps://github.com/maker/Palm-Menu/releases/download/v1.2.0/notes.txt\t\n\
             REL v1.1.0-beta\t\t1\n\
             END 2\n"
        );
        let Answer::Releases(r) = parse_releases(&out, "maker/Palm-Menu") else { panic!("releases") };
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].tag.as_str(), r[0].prerelease, r[0].assets.len()), ("v1.2.0", false, 2));
        assert_eq!(r[0].published, crate::modlib::parse_time("2026-11-30T10:00:00Z").unwrap());
        assert_eq!(r[0].assets[0].digest.as_deref(), Some(sha.to_ascii_uppercase().as_str()));
        assert_eq!(r[0].assets[1].digest, None);
        assert_eq!((r[1].tag.as_str(), r[1].prerelease, r[1].published), ("v1.1.0-beta", true, 0));
        assert!(r[1].assets.is_empty());
    }

    #[test]
    fn the_other_answers_are_told_apart() {
        assert_eq!(parse_releases("END 0\n", "a/b"), Answer::Releases(Vec::new()));
        assert_eq!(parse_releases("LIMIT 1800000000\n", "a/b"), Answer::Limited(Some(1_800_000_000)));
        assert_eq!(parse_releases("LIMIT \n", "a/b"), Answer::Limited(None));
        assert_eq!(parse_releases("GONE\n", "a/b"), Answer::Gone);
        assert_eq!(parse_releases("ERROR The remote name could not be resolved\n", "a/b"), Answer::Failed("The remote name could not be resolved".into()));
        // Cut off before END: not "no releases".
        assert_eq!(parse_releases("REL v1\t\t0\n", "a/b"), Answer::Failed("GitHub's answer was cut short".into()));
        assert_eq!(parse_releases("", "a/b"), Answer::Failed("GitHub's answer was cut short".into()));
    }

    #[test]
    fn what_github_says_is_not_trusted() {
        let ok = "https://github.com/maker/Palm-Menu/releases/download/v1/a.asi";
        let lines = [
            // Another host, another repository, plain http, a path that climbs, a query.
            "ASSET a.asi\t5\thttps://evil.example/maker/Palm-Menu/releases/download/v1/a.asi\t".to_owned(),
            "ASSET a.asi\t5\thttps://github.com/other/thing/releases/download/v1/a.asi\t".to_owned(),
            "ASSET a.asi\t5\thttp://github.com/maker/Palm-Menu/releases/download/v1/a.asi\t".to_owned(),
            "ASSET a.asi\t5\thttps://github.com/maker/Palm-Menu/releases/download/../../x/a.asi\t".to_owned(),
            "ASSET a.asi\t5\thttps://github.com/maker/Palm-Menu/releases/download/v1/a.asi?x=1\t".to_owned(),
            "ASSET a.asi\t5\thttps://github.com.evil.example/maker/Palm-Menu/releases/download/v1/a.asi\t".to_owned(),
            // A name with a path, a size that is not one, too few fields.
            format!("ASSET ..\\..\\a.asi\t5\t{ok}\t"),
            format!("ASSET a.asi\tmany\t{ok}\t"),
            format!("ASSET a.asi\t5\t{ok}"),
            // A good one, its name cleaned of what the fonts cannot draw.
            format!("ASSET \u{1F525}a.asi\t5\t{ok}\tsha256:nothex"),
        ];
        let out = format!("REL v1\t\t0\n{}\nEND 1\n", lines.join("\n"));
        let Answer::Releases(r) = parse_releases(&out, "maker/Palm-Menu") else { panic!("releases") };
        assert_eq!(r[0].assets.len(), 1);
        assert_eq!((r[0].assets[0].name.as_str(), r[0].assets[0].digest.clone()), ("a.asi", None));
        // A tag with a path in it: the release is left out, with its assets.
        let out = format!("REL ../v1\t\t0\nASSET a.asi\t5\t{ok}\t\nEND 1\n");
        assert_eq!(parse_releases(&out, "maker/Palm-Menu"), Answer::Releases(Vec::new()));
        // An asset before any release belongs to none.
        let out = format!("ASSET a.asi\t5\t{ok}\t\nEND 0\n");
        assert_eq!(parse_releases(&out, "maker/Palm-Menu"), Answer::Releases(Vec::new()));
    }

    #[test]
    fn asset_addresses_are_this_repositorys_on_github() {
        assert!(asset_url_ok("https://github.com/maker/Palm-Menu/releases/download/v1.0/Palm.Menu-1.0.zip", "maker/Palm-Menu"));
        assert!(asset_url_ok("https://GitHub.com/Maker/palm-menu/releases/download/v1/a.dll", "maker/Palm-Menu"));
        assert!(asset_url_ok("https://github.com/a/b/releases/download/v1%2Bx/a.dll", "a/b"));
        for bad in [
            "",
            "https://github.com/maker/Palm-Menu/releases/download/",
            "https://github.com/maker/Palm-Menu/releases/download/v1",
            "https://github.com/maker/Palm-Menu/releases/download/v1/",
            "https://github.com/maker/Palm-Menu/releases/download/v1/a/b.dll",
            "https://github.com/maker/Palm-Menu/releases/download/v1/a.dll#x",
            "https://github.com/maker/Palm-Menu/releases/download/v1/a b.dll",
            "https://github.com/maker/Palm-Menu/archive/refs/heads/main.zip",
            "https://user@github.com/maker/Palm-Menu/releases/download/v1/a.dll",
            "https://github.com:8443/maker/Palm-Menu/releases/download/v1/a.dll",
        ] {
            assert!(!asset_url_ok(bad, "maker/Palm-Menu"), "{bad}");
        }
    }

    #[test]
    fn the_scripts_are_filled_in_and_ask_only_github() {
        let r = releases_script();
        assert!(r.contains("https://api.github.com/repos/$Repo/releases?per_page=10"));
        assert!(!r.contains("@COUNT@"));
        let d = download_script();
        assert!(d.contains("$allowed = @('github.com', 'objects.githubusercontent.com', 'release-assets.githubusercontent.com')"));
        assert!(d.contains("$req.AllowAutoRedirect = $false"));
        for s in [&r, &d] {
            // No token, no account, nothing started or opened.
            for word in ["Authorization", "Bearer", "Start-Process", "Invoke-Expression", "iex ", "Invoke-Item", "& $", "Add-Type"] {
                assert!(!s.contains(word), "{word}");
            }
            let addresses = s.matches("http").count();
            assert!(addresses <= 2, "{addresses}");
        }
    }

    #[test]
    fn download_lines_are_read() {
        assert_eq!(parse_download_line("PROGRESS 1048576 5000000"), Some(DownloadLine::Progress { got: 1_048_576, of: Some(5_000_000) }));
        assert_eq!(parse_download_line("PROGRESS 1048576 -1"), Some(DownloadLine::Progress { got: 1_048_576, of: None }));
        assert_eq!(parse_download_line("GOT 77"), Some(DownloadLine::Got(77)));
        assert_eq!(parse_download_line("TOOBIG 999999999999"), Some(DownloadLine::TooBig(999_999_999_999)));
        assert_eq!(parse_download_line("ERROR the download led to evil.example"), Some(DownloadLine::Error("the download led to evil.example".into())));
        assert_eq!(parse_download_line("GOT many"), None);
        assert_eq!(parse_download_line("hello"), None);
    }

    // ------------------------------------------------------ asset choice ---

    #[test]
    fn the_asset_named_for_the_mod_wins_then_asi_zip_dll() {
        let a = [asset("readme.txt", 10), asset("helper.dll", 10), asset("Palm-Menu-1.2.zip", 10), asset("other.asi", 10)];
        let c = choose(&a, "Palm-Menu");
        assert_eq!(c.pick, Some(2));
        assert_eq!(c.others, [3, 1]);
        // Without a name that matches: a .asi, then a zip, then a dll.
        let c = choose(&a, "Sunset");
        assert_eq!((c.pick, c.others), (Some(3), vec![2, 1]));
    }

    #[test]
    fn debug_symbols_sources_and_other_systems_come_last() {
        let a = [
            asset("PalmMenu-debug.zip", 10),
            asset("PalmMenu-linux.zip", 10),
            asset("PalmMenu-src.zip", 10),
            asset("PalmMenu.zip", 10),
            asset("PalmMenu-win64.zip", 10),
        ];
        let c = choose(&a, "PalmMenu");
        assert_eq!(c.pick, Some(4));
        assert_eq!(c.others[0], 3);
        assert_eq!(c.others.len(), 4);
    }

    #[test]
    fn what_cannot_be_taken_is_not_chosen() {
        let a = [asset("setup.exe", 10), asset("mod.7z", 10), asset("mod.rar", 10), asset("empty.asi", 0), asset("huge.zip", MAX_ASSET + 1), asset("notes.md", 5)];
        assert_eq!(choose(&a, "mod"), Choice::default());
        assert_eq!(choose(&[], "mod"), Choice::default());
        let a = [asset("MOD.ASI", MAX_ASSET)];
        assert_eq!(choose(&a, "x").pick, Some(0));
    }

    #[test]
    fn the_newest_release_with_a_file_is_the_one() {
        let rel = |tag: &str, assets: Vec<Asset>| Release { tag: tag.into(), published: 0, prerelease: false, assets };
        let releases = [rel("v3", vec![asset("notes.txt", 5)]), rel("v2", vec![asset("mod.zip", 5)]), rel("v1", vec![asset("mod.asi", 5)])];
        let (r, c) = pick_release(&releases, "mod").unwrap();
        assert_eq!((r.tag.as_str(), c.pick), ("v2", Some(0)));
        assert!(pick_release(&releases[..1], "mod").is_none());
        assert!(pick_release(&[], "mod").is_none());
    }

    // ----------------------------------------------------------- screen ---

    fn listing(names: &[&str]) -> Vec<(String, u64, bool)> {
        names.iter().map(|n| ((*n).to_owned(), 10, n.ends_with('/'))).collect()
    }

    fn installed(s: &Screen) -> Vec<&str> {
        s.install.iter().map(|(_, rel, _)| rel.as_str()).collect()
    }

    #[test]
    fn a_flat_zip_installs_its_mod_and_data_and_never_its_programs() {
        let s = screen(&listing(&["Palm.asi", "Palm.ini", "readme.txt", "install.bat", "tools/setup.exe", "data/", "data/cars.json"])).unwrap();
        assert_eq!(installed(&s), ["Palm.asi", "Palm.ini", "readme.txt", "data/cars.json"]);
        assert_eq!(s.programs, ["install.bat", "tools/setup.exe"]);
        assert!(s.left_out.is_empty());
    }

    #[test]
    fn a_mods_folder_in_the_zip_is_the_mod_and_the_rest_is_left_out() {
        let s = screen(&listing(&["bin/xinput1_4.dll", "mods/ViceHook.dll", "mods/Menu.asi", "mods/Menu/settings.ini", "licenses/MIT.txt", "README.md"])).unwrap();
        assert_eq!(installed(&s), ["ViceHook.dll", "Menu.asi", "Menu/settings.ini"]);
        let left: Vec<&str> = s.left_out.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(left, ["bin/xinput1_4.dll", "licenses/MIT.txt", "README.md"]);
        // One wrapper folder down.
        let s = screen(&listing(&["Menu-1.0/README.md", "Menu-1.0/Mods/Menu.asi"])).unwrap();
        assert_eq!(installed(&s), ["Menu.asi"]);
    }

    #[test]
    fn without_a_mods_folder_the_shallowest_mod_files_folder_is_the_mod() {
        let s = screen(&listing(&["Menu-1.0/Menu.dll", "Menu-1.0/lang/en.json", "Menu-1.0/extras/Other.asi", "notes.txt"])).unwrap();
        assert_eq!(installed(&s), ["Menu.dll", "lang/en.json", "extras/Other.asi"]);
        assert_eq!(s.left_out, [("notes.txt".to_owned(), "outside the mod's folder in the zip".to_owned())]);
    }

    #[test]
    fn stand_ins_for_windows_dlls_and_odd_names_are_left_out() {
        let s = screen(&listing(&["dinput8.dll", "Menu.asi", "Old.asi.off", "Menu.asi.before-install", "half.part"])).unwrap();
        assert_eq!(installed(&s), ["Menu.asi"]);
        assert_eq!(s.left_out.len(), 4);
        // Only a stand-in: nothing to install, and the reason names it.
        assert_eq!(screen(&listing(&["winmm.dll", "readme.txt"])), Err(Refused::OnlyStandIn("winmm.dll".into())));
        let r = screen(&listing(&["Loader/version.dll", "Loader/readme.txt"])).unwrap_err();
        assert_eq!(r, Refused::OnlyStandIn("Loader/version.dll".into()));
        assert!(r.words().starts_with("Its only DLL, version.dll, stands in for a Windows DLL"), "{}", r.words());
        // No DLL at all is another reason.
        assert_eq!(screen(&listing(&["readme.txt", "setup.exe"])), Err(Refused::NoMod));
    }

    #[test]
    fn github_is_never_asked_about_a_file_you_added() {
        // Answered here, before any script runs: no request is made.
        let Answer::Failed(why) = ask(&format!("{}/police-mod", crate::modlib::LOCAL_OWNER), &AtomicBool::new(false)) else {
            panic!("a file you added was asked about")
        };
        assert!(why.contains("you added"), "{why}");
    }

    #[test]
    fn archives_that_leave_their_folder_are_refused_whole() {
        for bad in ["../evil.dll", "mods/../../evil.dll", "/abs/evil.dll", "\\abs\\evil.dll", "C:/evil.dll", "C:evil.dll", "a/CON.dll", "a/nul", "a/b:stream.dll", "a/evil.dll.", "a/ evil .dll /x"] {
            let r = screen(&listing(&["Menu.asi", bad]));
            assert!(matches!(r, Err(Refused::UnsafePath(_))), "{bad}: {r:?}");
        }
    }

    #[test]
    fn too_much_nested_archives_and_nothing_to_load_are_refused() {
        let many: Vec<String> = (0..=MAX_FILES).map(|i| format!("f{i}.asi")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(screen(&listing(&many)), Err(Refused::TooManyFiles(MAX_FILES + 1)));
        let big = vec![("Menu.asi".to_owned(), MAX_UNPACKED, false), ("data.bin".to_owned(), 1, false)];
        assert_eq!(screen(&big), Err(Refused::TooLarge(MAX_UNPACKED + 1)));
        let huge = vec![("Menu.asi".to_owned(), u64::MAX, false), ("data.bin".to_owned(), u64::MAX, false)];
        assert_eq!(screen(&huge), Err(Refused::TooLarge(u64::MAX)));
        for nested in ["inner.zip", "data/more.7z", "x.RAR", "a.tar.gz"] {
            assert!(matches!(screen(&listing(&["Menu.asi", nested])), Err(Refused::Nested(_))), "{nested}");
        }
        assert_eq!(screen(&listing(&["readme.txt", "setup.exe"])), Err(Refused::NoMod));
        assert_eq!(screen(&[]), Err(Refused::NoMod));
        assert_eq!(screen(&listing(&["a/b/c/d/e/f/g/h/Menu.asi"])), Err(Refused::TooDeep("a/b/c/d/e/f/g/h/Menu.asi".into())));
        for r in [Refused::UnsafePath("../x".into()), Refused::TooManyFiles(9), Refused::TooLarge(9), Refused::Nested("a.zip".into()), Refused::TooDeep("a".into()), Refused::NoMod] {
            assert!(!r.words().is_empty());
        }
    }

    #[test]
    fn every_never_installed_kind_is_a_program_whatever_its_case() {
        for ext in ["exe", "bat", "cmd", "ps1", "vbs", "js", "msi", "scr", "lnk"] {
            assert!(NEVER.contains(&ext), "{ext}");
            let name = format!("Tool.{}", ext.to_ascii_uppercase());
            let s = screen(&listing(&["Menu.asi", &name])).unwrap();
            assert_eq!(s.programs, [name]);
            assert_eq!(installed(&s), ["Menu.asi"]);
        }
    }

    // ---------------------------------------------------------- prepare ---

    /// A zip with stored files, as `update/tests.rs` builds them.
    pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut dir = Vec::new();
        for (name, data) in files {
            let mut crc = crate::crc32::Crc32::default();
            crc.update(data);
            let crc = crc.value();
            let at = out.len() as u32;
            let head = |sig: u32, out: &mut Vec<u8>| {
                out.extend_from_slice(&sig.to_le_bytes());
            };
            head(0x0403_4b50, &mut out);
            out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            head(0x0201_4b50, &mut dir);
            dir.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            dir.extend_from_slice(&crc.to_le_bytes());
            dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
            dir.extend_from_slice(&[0; 12]);
            dir.extend_from_slice(&at.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let dir_at = out.len() as u32;
        out.extend_from_slice(&dir);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&dir_at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    pub(crate) fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vicelarp-modget-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_loose_asi_is_hashed_and_looked_at() {
        let dir = temp("loose");
        let bytes = Pe { imports: vec![("WININET.dll", vec!["InternetOpenW"])], ..Pe::default() }.build();
        let file = dir.join("Palm.asi.download");
        std::fs::write(&file, &bytes).unwrap();
        let sha = sha256::hex(&sha256::digest(&bytes)).to_ascii_uppercase();
        let mut a = asset("Palm.asi", bytes.len() as u64);
        a.digest = Some(sha.clone());
        let p = prepare("maker/Palm-Menu", 7, "v1", &a, &file, &dir).unwrap();
        assert_eq!((p.sha256.as_str(), p.digest_matches), (sha.as_str(), Some(true)));
        assert_eq!(p.files.len(), 1);
        assert_eq!((p.files[0].rel.as_str(), p.files[0].from.as_path()), ("Palm.asi", file.as_path()));
        assert_eq!(p.can(), [modfacts::Capability::Internet]);
        assert!(p.strong().is_empty());
        // The digest GitHub lists is another: said, and a second click.
        a.digest = Some("0".repeat(64));
        let p = prepare("maker/Palm-Menu", 7, "v1", &a, &file, &dir).unwrap();
        assert_eq!(p.digest_matches, Some(false));
        assert_eq!(p.strong().len(), 1);
        assert_eq!(short_sha(&p.sha256).chars().count(), 17);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_zip_is_unpacked_into_the_quarantine_without_its_programs() {
        let dir = temp("zip");
        let dll = Pe { imports: vec![("CRYPT32.dll", vec!["CryptUnprotectData"])], ..Pe::default() }.build();
        let zip = zip_of(&[("Menu/Menu.asi", &dll), ("Menu/Menu.ini", b"key=F4\n"), ("Menu/setup.exe", b"MZ not run"), ("readme.txt", b"hi")]);
        let file = dir.join("Menu.zip.download");
        std::fs::write(&file, &zip).unwrap();
        let p = prepare("maker/Menu", 7, "v2", &asset("Menu.zip", zip.len() as u64), &file, &dir).unwrap();
        let rels: Vec<&str> = p.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, ["Menu.asi", "Menu.ini"]);
        assert_eq!(std::fs::read(&p.files[0].from).unwrap(), dll);
        assert_eq!(std::fs::read(&p.files[1].from).unwrap(), b"key=F4\n");
        assert!(p.files[0].from.starts_with(dir.join("files")));
        assert!(p.files[0].facts.is_some() && p.files[1].facts.is_none());
        assert_eq!(p.programs, ["Menu/setup.exe"]);
        // The program was never written anywhere.
        assert!(!dir.join("files").join("setup.exe").exists());
        assert_eq!(p.left_out.len(), 1);
        assert_eq!(p.digest_matches, None);
        // A program inside and saved passwords: two reasons for a second click.
        let strong = p.strong();
        assert_eq!(strong.len(), 2, "{strong:?}");
        assert!(strong[0].contains("setup.exe") && strong[1].contains("can read saved passwords"));
        assert_eq!(p.total(), dll.len() as u64 + 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_that_are_not_what_they_say_are_refused() {
        let dir = temp("bad");
        let file = dir.join("x.download");
        // Not a zip at all.
        std::fs::write(&file, b"<html>Not Found</html>").unwrap();
        let e = prepare("a/b", 1, "v1", &asset("Menu.zip", 22), &file, &dir).unwrap_err();
        assert!(e.starts_with("The zip could not be read"), "{e}");
        // A zip with a path that climbs out: the reader refuses it.
        let zip = zip_of(&[("../Menu.asi", b"x"), ("Menu.asi", b"y")]);
        std::fs::write(&file, &zip).unwrap();
        assert!(prepare("a/b", 1, "v1", &asset("Menu.zip", zip.len() as u64), &file, &dir).is_err());
        assert!(!dir.join("files").exists());
        // A zip whose file fails its CRC: nothing of it is kept.
        let mut zip = zip_of(&[("Menu.asi", b"0123456789")]);
        let at = zip.windows(10).position(|w| w == b"0123456789").unwrap();
        zip[at] = b'X';
        std::fs::write(&file, &zip).unwrap();
        let e = prepare("a/b", 1, "v1", &asset("Menu.zip", zip.len() as u64), &file, &dir).unwrap_err();
        assert!(e.contains("could not be unpacked"), "{e}");
        assert!(!dir.join("files").exists());
        // An empty file, a kind that is not taken, a stand-in.
        std::fs::write(&file, b"").unwrap();
        assert!(prepare("a/b", 1, "v1", &asset("Menu.asi", 0), &file, &dir).is_err());
        std::fs::write(&file, b"x").unwrap();
        assert!(prepare("a/b", 1, "v1", &asset("Menu.exe", 1), &file, &dir).is_err());
        assert!(prepare("a/b", 1, "v1", &asset("dinput8.dll", 1), &file, &dir).is_err());
        // A loose file that is not a DLL is laid out, and says so.
        let p = prepare("a/b", 1, "v1", &asset("Menu.asi", 1), &file, &dir).unwrap();
        assert_eq!(p.strong(), ["Menu.asi: Not a Windows DLL: the game cannot load it"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantine_folders_are_made_of_plain_names() {
        let root = Path::new("root");
        assert_eq!(quarantine_dir(root, "maker/Palm-Menu", "v1.2"), root.join(QUARANTINE).join("maker_Palm-Menu").join("v1.2"));
        assert_eq!(folder_name("..\\..\\x y"), ".._.._x_y");
        assert_eq!(folder_name(".."), "_");
        assert_eq!(folder_name(""), "_");
        assert_eq!(folder_name("a/b:c"), "a_b_c");
    }
}
