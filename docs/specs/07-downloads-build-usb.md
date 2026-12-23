# 07. Downloads, build pipeline and installer USB

Status: draft for implementation. Subsystem name: `downloads-usb`. Sources read on 22 December 2026.

Labels used on rules:

- **VERIFIED (source)**: confirmed in the named primary source. Links are in section 11.
- **REFERENCE-ONLY**: seen only in OpCore Simplify (the "reference").
- **UNCERTAIN**: not checked, or sources disagree. The reason is given.
- **DESIGN**: our own engineering decision. It needs review and testing, not a citation.

Source keys: **OC-DOC** is the OpenCore Configuration manual. **MACREC** is `Utilities/macrecovery` in OpenCorePkg (`macrecovery.py`, `recovery_urls.txt`, `boards.json`). **DORT-WIN**, **DORT-LIN** and **DORT-INST** are Dortania's Windows, Linux and general installer pages. **MSDOC** is Microsoft Learn. **UDISKS** is the UDisks2 API reference and source. **GHDOC** is GitHub's documentation. **OBSERVED** means we read the public page, JSON file or response headers ourselves on the date above.

## 1. Purpose

This subsystem does four jobs:

1. **Get** OpenCore, kexts and other third-party files, and prove that they are the files we tested.
2. **Build** the EFI folder so that a half-finished or damaged result can never look finished.
3. **Get** the macOS recovery image from Apple and prove that Apple signed it.
4. **Create** a bootable USB stick without ever erasing the wrong drive.

If rules conflict, this order decides: do not lose user data; do not write an unverified file; do not claim success without checking; then speed and convenience.

### 1.1 Decisions in brief

| Question | Decision |
| :-- | :-- |
| Which versions do we install? | A fixed, tested set in our own signed catalogue. Never "whatever is newest today". |
| Does the app call the GitHub API or read GitHub web pages? | No. Only our maintainers' tooling does. Users cannot hit an API limit. |
| What if a file has no known SHA-256? | It cannot be in the catalogue, so it cannot be used. |
| Where is the EFI built? | In a new staging folder, renamed when every check passes. Earlier builds are never overwritten. |
| Is recovery bundled? | No. The user's PC downloads it directly from Apple after the user asks. |
| Which drives can be erased? | Only a USB drive with removable media, up to 256 GiB, that the app saw being plugged in while the USB screen was open. |
| What needs administrator rights? | Windows: one small helper that can erase and format one checked stick, and nothing else. Linux: nothing. If Linux asks for administrator rights, we stop. |
| Can an advanced user override the drive rules? | Not in version 1. They can save the folder and use another tool. |

### 1.2 Out of scope

Choosing kexts, kernel patches, drivers, ACPI tables and config values belongs to other specs. This module receives a finished plan and supplies files. It never decides whether hardware is supported.

## 2. Inputs and outputs

### 2.1 Catalogue

```rust
/// Embedded in the app. A newer signed copy may be fetched.
pub struct Catalogue {
    pub format: u32,                      // 1
    pub sequence: u64,                    // increases by at least 1 on each publication
    pub published_utc: String,            // RFC 3339
    pub min_app_version: String,
    pub opencore_version: String,         // for example "1.0.8"
    pub config_schema: String,            // must be one the config writer supports
    pub components: Vec<Component>,
    pub recovery: Vec<RecoveryRow>,       // section 4.2
    pub revoked_sha256: Vec<Sha256Hex>,   // never use, even if cached
}

pub struct Component {
    pub id: ComponentId,                  // stable, for example "lilu"
    pub display_name: String,
    pub version: String,
    pub origin: Origin,                   // evidence for reviewers, not used at run time
    pub urls: Vec<HttpsUrl>,              // tried in order, all must give the same bytes
    pub size: u64,                        // exact byte count
    pub sha256: Sha256Hex,                // of the downloaded file
    pub kind: PayloadKind,                // ZipArchive | SingleFile | PatchPlist
    pub extract: Vec<ExtractRule>,        // empty unless ZipArchive
    pub licence: LicenceInfo,
    pub notes: Vec<String>,
}

pub enum Origin {
    OfficialRelease { repo: String, tag: String },
    DortaniaBuild  { product: String, commit: String },
    PinnedCommit   { repo: String, commit: String, path: String },
    VendorUrl      { page: HttpsUrl },
}

pub struct ExtractRule {
    pub archive_path: Vec<String>,        // more than one item means a zip inside a zip
    pub source: String,                   // exact path, for example "Lilu.kext"
    pub output: String,                   // logical name used by the build plan
    pub is_dir: bool,
    pub tree_sha256: Sha256Hex,           // defined in rule C6
}

pub struct LicenceInfo {
    pub spdx: Option<String>,             // None if we could not establish one
    pub text_url: Option<HttpsUrl>,
    pub may_mirror: bool,                 // default false, only a reviewer may set true
    pub notice: Option<String>,
}
```

### 2.2 Build

```rust
pub struct BuildPlan {
    pub plan_id: Uuid,
    pub display_name: String,             // chosen by us, for example "Desktop PC, macOS Sequoia"
    pub target_macos: MacOsMajor,
    pub components: Vec<ComponentId>,     // complete, including dependencies
    pub acpi_files: Vec<GeneratedFile>,
    pub kexts: Vec<KextPlacement>,        // ordered, plugin kexts keep their nested path
    pub drivers: Vec<FilePlacement>,
    pub tools: Vec<FilePlacement>,
    pub resources: Vec<FilePlacement>,
    pub config: GeneratedFile,            // final config.plist bytes. Contains serials: private.
}

pub struct BuildResult {
    pub build_id: Uuid,
    pub folder: PathBuf,                  // contains EFI/
    pub manifest: TreeManifest,
    pub warnings: Vec<UserMessage>,
}

pub struct TreeManifest { pub entries: Vec<TreeEntry> } // sorted by path
pub struct TreeEntry { pub path: String, pub size: u64, pub sha256: Sha256Hex }
```

### 2.3 Recovery image

```rust
pub struct RecoveryRow {
    pub macos: MacOsMajor,
    pub board_id: String,                 // "Mac-" plus hexadecimal digits
    pub mlb: String,                      // exactly 17 characters, never the user's own
    pub os_type: OsType,                  // Default | Latest
}

pub struct VerifiedRecovery {
    pub requested: MacOsMajor,
    pub apple_product: String,            // field "AP" from Apple's answer
    pub dmg: PathBuf,                     // stored as BaseSystem.dmg
    pub chunklist: PathBuf,               // stored as BaseSystem.chunklist
    pub dmg_size: u64,
    pub dmg_sha256: Sha256Hex,
    pub chunklist_sha256: Sha256Hex,
}
```

### 2.4 USB

```rust
pub struct UsbCandidate {
    pub token: CandidateToken,            // random. The UI only ever sends this back.
    pub label: String,                    // "SanDisk Ultra"
    pub size_bytes: u64,
    pub volumes: Vec<VolumeSummary>,
    pub contents: ContentState,           // Empty | HasFiles | CannotRead | MadeByThisApp
    pub verdict: DriveVerdict,
}

pub struct VolumeSummary {
    pub mount_name: Option<String>,       // "E:" or "/media/..."
    pub label: Option<String>,
    pub file_system: Option<String>,
    pub used_bytes: Option<u64>,
    pub sample_names: Vec<String>,        // up to 8 top-level names, shown to the user only
}

pub enum DriveVerdict {
    Eligible,
    NeedsReplug,                          // passes, but we did not see it arrive
    Blocked(BlockReason),                 // shown, cannot be selected
    Hidden(BlockReason),                  // counted only
}

/// Kept in the Rust core. Never sent to the web view, never logged in full.
pub struct DriveIdentity {
    pub os_instance: String,              // Windows device interface path, or UDisks drive object path
    pub vendor: String, pub product: String, pub serial: Option<String>,
    pub usb_vid_pid: Option<(u16, u16)>,
    pub size_bytes: u64,
    pub logical_sector: u32,
    pub arrival: ArrivalStamp,            // session counter, plus UDisks TimeDetected on Linux
    pub table_digest: [u8; 32],           // partition offsets, sizes, types, ids, volume serials
}

pub struct UsbJob {
    pub build: BuildResult,
    pub recovery: Option<VerifiedRecovery>, // None for "EFI only"
    pub mode: UsbMode,                    // EraseAndCreate | UpdateOwnStick
}
```

### 2.5 Progress events and errors

```rust
pub struct JobEvent {
    pub job_id: Uuid,
    pub seq: u64,                         // starts at 1, no gaps
    pub stage: Stage,
    pub state: StageState,                // Waiting | Running | Done | Failed | Cancelled
    pub item: Option<String>,             // "Lilu"
    pub done: u64,
    pub total: Option<u64>,               // None means indeterminate. Never invent a total.
    pub unit: Unit,                       // Bytes | Files | Steps
    pub can_cancel: bool,
    pub message: MessageKey,
}

pub struct JobSnapshot { pub last_seq: u64, pub stages: Vec<StageSummary>, pub finished: Option<Outcome> }

pub struct UserError {
    pub code: ErrorCode,                  // section 8
    pub message: MessageKey,
    pub data_state: DataState,            // NothingChanged | UsbErased | UsbPartlyWritten | UsbUpdatePartial
    pub retry: RetryKind,                 // Retry | ChooseAgain | None
    pub technical: String,                // for the log, redacted
}
```

`data_state` is required on every error. The UI must always be able to say whether anything was changed.

## 3. Rules: downloads and cache

### 3.1 Where files come from

**S1. The catalogue is the only source of versions, addresses and hashes.** (DESIGN)

The reference looks up versions while the user waits. It prefers Dortania's `latest.json` and otherwise reads GitHub release pages. We found these problems:

| Finding | Evidence | Consequence |
| :-- | :-- | :-- |
| Dortania's "latest" builds are snapshots of the newest commit, not releases. | OBSERVED: the catalogue offered OpenCore 1.0.9, Lilu 1.7.3, WhateverGreen 1.7.2, VirtualSMC 1.3.9, AppleALC 1.9.9 and NVMeFix 1.1.4. The newest official releases were 1.0.8, 1.7.2, 1.7.1, 1.3.8, 1.9.8 and 1.1.3. | Two users on the same day can get different, untested sets. |
| A version number does not identify a build. | OBSERVED: Dortania's history holds many different OpenCore builds, all labelled 1.0.8, with different hashes. | Pin by commit and hash, not by version. |
| The reference installs OpenCore 1.0.9 from its author's own fork. There is no official 1.0.9 release. | OBSERVED, and reference `gathering_files.py:101-106`. The fork's hash differs from Dortania's 1.0.9. | An unofficial bootloader build. We found no evidence that it is harmful, but we must not use it. |
| Files without a known hash are accepted. | Reference `resource_fetcher.py:190-192`. | A damaged or replaced file can reach the boot drive. |

**S2. Choosing a source when preparing the catalogue.** For each component use the first that applies:

1. the project's official GitHub release;
2. a Dortania build pinned to a commit, only if the official release lacks a fix we need. Record the reason in `notes`;
3. a file at a fixed commit of the original repository;
4. another vendor address.

Never use a branch address such as `master.zip`, an address containing `nightly`, or a personal fork when the original project has a usable release.

**S3. OpenCore and `config.plist` move together.** `ocvalidate` states that OpenCore versions have little backward compatibility and that its version must match. **VERIFIED** (ocvalidate README). A catalogue may therefore change OpenCore only to a `config_schema` that the installed app supports. Otherwise ask the user to update the app.

**S4. Dortania catalogue format, for maintainers' tooling only.** `https://raw.githubusercontent.com/dortania/build-repo/builds/latest.json` holds the newest build of each product. `config.json` on the same branch holds the full history. **VERIFIED** (OBSERVED).

- The top level is an object. Keys that start with `_` are metadata: `_version` was the number `4`. Skip them.
- Each product has `type` and `versions[]`. `latest.json` had one version per product.
- Each version has `version`, `commit.sha`, `date_built`, `date_committed`, `links.release`, `links.debug`, `hashes.release.sha256`, `release.id` and `release.url`.
- There were 36 products. Most kexts in the reference's list are not among them.
- Some names mislead. `RealtekRTL8111` and `VoodooPS2-Alps` date from 2021 and 2020. Check the date and do not assume "listed" means "current".

**S5. Maintainers' catalogue tool.** A separate command-line tool, run in CI and never by users:

1. Look up official releases through the GitHub REST API with a token. Release assets carry a SHA-256 `digest`. **VERIFIED** (GHDOC, GitHub changelog of June 2025).
2. Download each file. Compute its size and SHA-256. Compare with the publisher's hash if there is one. A mismatch stops the run.
3. Unpack with the same Rust code that the app uses. Create `ExtractRule`s and tree hashes.
4. Check each kext: `Info.plist` parses, the bundle identifier is expected, the executable exists if named, x86_64 code is present, and `OSBundleLibraries` can be met by the chosen Lilu and VirtualSMC versions.
5. Open a pull request with old and new versions. A person reviews and signs. No automatic publication.
6. Before publication, build the test-PC set and run every validator.
7. Weekly, check that every URL still answers and that recovery rows still give the expected macOS version (rule R9).

### 3.2 Trusting and refreshing the catalogue

**T1.** Sign the exact file bytes with Ed25519. Embed two public keys: current and spare. Keep private keys offline. Do not reuse the app-update key.

**T2.** At start, load the embedded copy and the saved refreshed copy. Check the signature on both. Use the one with the higher `sequence`.

**T3.** Try a refresh at most once every 24 hours, and when the user presses "Check for updates". Limit it to 10 seconds and 4 MiB. Send `If-None-Match`. A failed refresh is not an error: carry on.

**T4.** Accept a refreshed copy only if: the signature is valid; `format` is known; `sequence` is higher than any already accepted; `min_app_version` and `config_schema` are supported. Otherwise keep the current copy. A signature failure is logged and shown in the advanced view.

**T5.** Fix the catalogue for the whole job. A refresh never changes a running build.

**T6.** Anything in `revoked_sha256` is refused in cache, download and build.

### 3.3 GitHub limits

- Without a token, the REST API allows 60 requests an hour for each IP address, not for each user. **VERIFIED** (GHDOC). People behind a shared address share the limit. While we wrote this spec, our own address had already used all 60.
- A `304 Not Modified` answer is free of the limit only when the request is authenticated. **VERIFIED** (GHDOC). Caching with ETags does not rescue an app without a token.
- Reading release web pages instead is fragile. The reference does this (`github.py:44-125`) and even invents a random asset number if a date cannot be read (`github.py:121-125`).

**G1.** The app never calls `api.github.com`, never parses GitHub HTML, and never contains or asks for a token.

**G2.** The app downloads release files from their normal addresses. These redirect to a storage server. In our check the final answer had status 200, `accept-ranges: bytes`, an `etag` and a length. **VERIFIED** (OBSERVED). We found no published numeric limit for these downloads. **UNCERTAIN**. Handle `403`, `429` and `Retry-After` in any case.

**G3.** The maintainers' tool waits until `x-ratelimit-reset` when `x-ratelimit-remaining` is 0. It obeys `retry-after`. Otherwise it waits at least one minute and then backs off exponentially. **VERIFIED** (GHDOC).

### 3.4 Download rules

**D1. Order.** Collect the components, remove duplicates, drop those already valid in the cache, check disk space, then download.

**D2. Parallel downloads.** At most 4 at once, and 2 per host. The recovery image downloads alone.

**D3. Connections.** HTTPS only, except the Apple case in rule R5. Use the operating system's certificate store and proxy settings. Never offer to ignore certificate errors. Allow at most 5 redirects, never from HTTPS to HTTP. The first host must be the catalogue host. Allowed redirect hosts for GitHub are `github.com` and names ending in `.githubusercontent.com`.

**D4. Privacy.** The `User-Agent` is the app name and version. Send no hardware data, machine identifier, serial or account.

**D5. Time limits.** 15 seconds to connect and 30 seconds without any data. There is no total limit, because some connections are slow.

**D6. Retries.** Up to 4 attempts per address with waits of about 1, 3 and 9 seconds plus a small random amount. Retry on connection failure, timeout, short body, `408`, `429` and `5xx`. If `Retry-After` is over 60 seconds, stop and tell the user when to retry. Do not retry `401`, `404`, `410` or `451`: go to the next address.

**D7. Partial files.** Write to `<sha256>.part` with a small sidecar holding the catalogue URL, `ETag` and expected size.

- To resume, start again from the catalogue URL, because redirect addresses expire. Send `Range` with `If-Range` set to the saved strong ETag.
- `206` with the correct `Content-Range` start: append. `200`: start again from zero. `416`: delete the partial file and start again.
- With no strong ETag, start again from zero.
- Before appending, hash the existing bytes from disk. Do not trust a saved hash state.

**D8. Size guard.** Stop as soon as more than `size` bytes arrive. A shorter body is an incomplete download.

**D9. Hash check.** Compare the SHA-256 of the whole file with the catalogue. On mismatch, delete it, then try once more from zero, then the next address. After a second mismatch at the last address, stop with `DL-HASH`. There is no "continue anyway".

**D10. Finish.** Flush the file to disk, close it, then rename it into the cache.

### 3.5 Cache

```
<app local data>/
  catalogue/          saved signed catalogue
  cache/blobs/<first 2 hex>/<sha256>
  cache/recovery/<apple_product>/{BaseSystem.dmg, BaseSystem.chunklist, info.json}
  partial/
  builds/<build folder>/
  jobs/<job_id>.jsonl
```

Local data is `%LOCALAPPDATA%\<app>` on Windows and `$XDG_DATA_HOME/<app>` on Linux, falling back to `~/.local/share/<app>`. Do not work in Documents: Windows controlled folder access can block unknown apps there, and sync tools can lock files.

**C1.** The name of a blob is its hash. There is no history file to become wrong.

**C2.** Hash a blob again every time a build uses it. If it is wrong, delete it and download again. A saved manifest alone does not prove anything if it can change together with the files.

**C3.** Use one lock for the cache and one for the USB engine. A second app window shows "already running".

**C4.** Always unpack fresh into the current staging folder. Do not keep unpacked copies.

**C5.** Clean up at start: remove partial files older than 14 days, unused blobs older than 90 days, and staging folders whose job is not running. Keep blobs used by the current catalogue. Keep at most two recovery images. Delete only inside folders we created that contain our marker file, and never follow links. The reference deletes every folder in the shared temporary directory whose name starts with `ocs_` (`utils.py:17-29`). Do not copy that.

**C6. Tree hash.** List all files, sorted by path as bytes, with `/` separators. For each, write path, a zero byte, the size in decimal, a zero byte, the SHA-256 in lower-case hex and a newline. The tree hash is the SHA-256 of that text.

### 3.6 Unpacking

Treat every archive as hostile, even after the hash check.

**X1.** Copy out only the paths named in `ExtractRule`s. Do not search for things that look like kexts. The reference searches and filters by words such as "debug" and "research" (`gathering_files.py:120-130`).

**X2.** Refuse the archive if any entry is absolute, contains `..`, a backslash, a drive letter, a control character or a colon; is a link or special file; is encrypted; ends in a dot or space; or uses a Windows device name such as `CON` or `NUL`. Two entries that differ only in letter case are also refused.

**X3.** Limits: 20,000 entries, 1 GiB unpacked in total, 512 MiB for one file, zip-in-zip depth 2. Count real unpacked bytes, not the header value.

**X4.** Ignore `__MACOSX`, `.DS_Store` and names that start with `._`.

**X5.** After unpacking, compare the tree hash. A mismatch is `DL-UNPACK`.

### 3.7 Working offline

| Situation | Behaviour |
| :-- | :-- |
| No internet, all blobs cached | Build normally. Say "Using files already on this computer". |
| No internet, some missing | List what is missing before starting. Keep the user's choices. Offer "Try again". |
| Catalogue cannot refresh | Continue silently. If it is over 90 days old, show a quiet note. |
| Connected, but a login page is returned | The size or hash check fails. If the body starts as HTML, show `DL-PORTAL`. |
| Recovery needed, none cached | EFI can still be built. The USB step waits. |

The macOS recovery installer itself downloads macOS from Apple after it starts, so the target PC needs a connection that macOS supports. **VERIFIED** (DORT-INST). Say this before the USB is made, not after.

## 4. Rules: macOS recovery

### 4.1 Protocol

This is the behaviour of MACREC, described in our own words. MACREC is BSD 3-Clause.

**R1. Ask first.** Start only after the user presses a clearly named button. Show the licence notice in rule L4.

**R2. Session.** `GET https://osrecovery.apple.com/` with `User-Agent: InternetRecovery/1.0`. The answer has an empty body and a `Set-Cookie` header. Keep only the part that starts `session=` up to the first semicolon.

MACREC uses plain HTTP. We saw the same answer over HTTPS with a valid certificate. **VERIFIED for the GET** (OBSERVED). We did not send the next request, so HTTPS for R3 is **UNCERTAIN**. Test it before release. If only HTTP works, it is acceptable here, because rule R6 checks Apple's signature.

**R3. Ask for an image.** `POST` to `/InstallationPayload/RecoveryImage` with the session cookie, the same user agent and `Content-Type: text/plain`. The body has `key=value` lines separated by newlines, with no final newline and no URL encoding:

| Key | Value |
| :-- | :-- |
| `cid` | 16 random upper-case hexadecimal characters |
| `sn` | the 17-character `mlb` from the table |
| `bid` | the `board_id` from the table |
| `k` | 64 random upper-case hexadecimal characters |
| `fg` | 64 random upper-case hexadecimal characters |
| `os` | `default` or `latest` |

**VERIFIED** (MACREC). Create new random values for each request. Never send the serial or MLB generated for the user's PC, and never send anything taken from their hardware.

**R4. Read the answer.** Lines have the form `KEY: value`. All of these must be present: `AP` product, `AU` image address, `AH` image hash, `AT` image token, `CU` chunklist address, `CH` chunklist hash, `CT` chunklist token. **VERIFIED** (MACREC). MACREC does not use `AH` or `CH`, and we do not know their format. Log them, but do not rely on them. Limit the answer to 64 KiB.

**R5. Download.** Get the chunklist first (limit 1 MiB), then the image. Send the header `Cookie: AssetToken=<token>` with the matching token. Both addresses must have a host that ends in `.apple.com`.

These addresses may use plain HTTP. In our check, `oscdn.apple.com` presented a certificate that did not match its name. OBSERVED; that this is the image host is **UNCERTAIN**. HTTP is allowed only for this step and only to `.apple.com`. The signature check is what makes it safe, so it can never be skipped.

**R6. Check the signature.** The chunklist is little-endian:

| Offset | Size | Field | Required value |
| --: | --: | :-- | :-- |
| 0 | 4 | magic | `CNKL` |
| 4 | 4 | header size | 36 |
| 8 | 1 | file version | 1 |
| 9 | 1 | chunk method | 1 (SHA-256) |
| 10 | 1 | signature method | 1 |
| 11 | 1 | padding | ignore |
| 12 | 8 | chunk count | 1 to 10,000 |
| 20 | 8 | chunk offset | 36 |
| 28 | 8 | signature offset | 36 + 36 x count |

Then come `count` records of 36 bytes: a 4-byte chunk size and a 32-byte SHA-256. Then a 256-byte signature, and then the file must end.

The signature is RSA-2048, PKCS#1 v1.5 with SHA-256, exponent 65537, stored with the least significant byte first. It covers everything before it (header and records). **VERIFIED** (MACREC). Method 2 carries only a hash and no signature: refuse it, as MACREC does. The count limit is ours.

Check the signature **before** using any chunk size or downloading the image. Take the public key from MACREC (section 5.1). Never fetch it at run time.

**R7. Check the image.** The chunk sizes must add up to the image length. Hash each chunk while downloading. Apple documents that the chunklist holds hashes for 10 MB chunks. **VERIFIED** (Apple Platform Security). Read sizes from the file and do not assume 10 MB. Allow at most 64 MiB for one chunk and 4 GiB minus 1 byte in total, because FAT32 cannot hold a larger file.

**R8. Resume.** Chunks already checked are safe to keep. Ask Apple for a new session. If the new chunklist is byte-for-byte the same, send `Range` from the last checked chunk. If the server ignores `Range`, start again. Range support on Apple's server is **UNCERTAIN**.

**R9. What the signature does not prove.** It proves that Apple made the image. It does not prove which macOS version is inside. Apple chooses the version from the board identifier, and this can change. Version 1 relies on the weekly maintainer check (S5) and shows "macOS Sequoia (requested)". Later, read the version from the image and refuse a mismatch.

**R10. Store.** Save as `BaseSystem.dmg` and `BaseSystem.chunklist`. Apple may use the name `RecoveryImage` for some versions. Both work the same way. **VERIFIED** (DORT-LIN). OC-DOC asks for the `.dmg` and `.chunklist` in `com.apple.recovery.boot` on a FAT32 partition. **VERIFIED**. Renaming both files to `BaseSystem` matches MACREC's option to choose the base name.

**R11. Size.** Dortania gives about 500 MB. **VERIFIED** as an approximate figure only. Always use the real length from the server for space checks and progress.

### 4.2 Recovery table

Source: `recovery_urls.txt` in MACREC, compared with Dortania's Linux page and the board list in `boards.json`. All rows are **VERIFIED** as published commands. We did not send the requests, so the macOS version returned today is **UNCERTAIN** until tested.

| macOS | `board_id` | `mlb` | `os` |
| :-- | :-- | :-- | :-- |
| High Sierra 10.13 | `Mac-7BA5B2D9E42DDD94` | `00000000000J80300` | default |
| Mojave 10.14 | `Mac-7BA5B2DFE22DDD8C` | `00000000000KXPG00` | default |
| Catalina 10.15 | `Mac-00BE6ED71E35EB86` | `00000000000000000` | default |
| Big Sur 11 | `Mac-2BD1B31983FE1663` | `00000000000000000` | default |
| Monterey 12 | `Mac-E43C1C25D4880AD6` | `00000000000000000` | default |
| Ventura 13 | `Mac-B4831CEBD52A0C4C` | `00000000000000000` | default |
| Sonoma 14 | `Mac-827FAC58A8FDFA22` | `00000000000000000` | default |
| Sequoia 15 | `Mac-7BA5B2D9E42DDD94` | `00000000000000000` | default |
| Tahoe 26 | `Mac-CFF7D910A743CAAF` | `00000000000000000` | latest |

Notes:

- With an all-zero `mlb`, Apple returns the newest version for that board. MACREC documents this server logic. For Catalina to Sequoia, `boards.json` lists each board's newest version as the one named in the row. High Sierra and Mojave instead use a product code inside `mlb` to get an older version.
- **A row can go out of date.** The Tahoe row means "newest". When Apple releases another version for that board, the same request may return it. Rows are therefore in the signed catalogue, not in the program code.
- Dortania's Windows page uses other boards for macOS 11 to 15. The newest versions listed for them in `boards.json` match, so they are possible spares. Do not switch automatically without the version check in R9.
- Catalina has a second published command: `Mac-CFF7D910A743CAAF` with `00000000000PHCD00`.

## 5. Data tables and conversion

### 5.1 Data to convert mechanically

| Source | Symbol | Count | Use |
| :-- | :-- | :-- | :-- |
| Reference `Scripts/datasets/kext_data.py` | `kexts` | 96 entries, 61 distinct GitHub repositories | A checklist of components to look up. Fields: name, `github_repo.owner`, `github_repo.repo`, `download_info.url`. Target: draft catalogue rows. **Do not carry over `download_info.id`**: it is not a version. One id is random at each start (`kext_data.py:122`), so that item downloads every time. |
| Same file | `download_info` and `AMFIPassModDownloadInfo` | 22 direct URLs plus 1 | Only 2 of the 23 have a hash (`:770`, `:782`). Every other one needs a pinned commit and a computed hash. |
| MACREC `macrecovery.py` | `Apple_EFI_ROM_public_key_1` | one 2048-bit integer | RSA public key. Convert to a byte array. Unit-test that it is 256 bytes. |
| MACREC `boards.json` | whole file | 77 | Board identifier to newest macOS. Used by the maintainers' weekly check only. |

### 5.2 Fixed numbers

| Name | Value | Reason |
| :-- | :-- | :-- |
| `USB_MIN_BYTES` | 3,500,000,000 | Dortania asks for a 4 GB stick. Real sticks hold slightly less than the label. |
| `USB_MAX_BYTES` | 274,877,906,944 (256 GiB) | Allows sticks sold as 256 GB. Keeps most backup drives out. |
| `PART_START` | 1,048,576 | 1 MiB alignment |
| `PART_MAX` | 17,179,869,184 (16 GiB) | Under the usual 32 GB limit of Windows FAT32 formatting |
| `WRITE_HEADROOM` | 268,435,456 (256 MiB) | Room for later EFI updates |
| `OC_PATH_MAX` | 192 bytes including the final zero byte | OpenCore's own limit. **VERIFIED** (ocvalidate README) |

Partition size = the smaller of `PART_MAX` and `(floor(disk bytes / 1 MiB) - 2) x 1 MiB`.

FAT32 needs at least 65,527 clusters. **VERIFIED** (MSDOC `format`). The smallest partition here is about 3.3 GiB, so 4 KiB clusters are safe. Let the operating system choose the cluster size.

The 32 GB limit: Windows preview builds from August 2024 raised it for the command line only. Which released versions have the change is **UNCERTAIN**. The 16 GiB cap avoids the question. Tell the user that the rest of a large stick will be unused.

### 5.3 Licences: bundle or download?

This is an engineering summary, not legal advice. "Bundle" includes hosting a mirror.

| Item | Licence we found | In our installer? | At run time |
| :-- | :-- | :-- | :-- |
| OpenCorePkg | BSD 3-Clause. **VERIFIED** | Allowed with notice. Version 1 downloads it. | Yes |
| Lilu, VirtualSMC, WhateverGreen, AppleALC, AirportBrcmFixup, RestrictEvents, NVMeFix, CpuTopologyRebuild, RealtekCardReader | BSD-style text in each repository. **VERIFIED**. OpenCore Legacy Patcher lists NVMeFix as GPL 2, so confirm that one. | Allowed with notice | Yes |
| itlwm, BrcmPatchRAM, IntelMausi | GPL 2. **VERIFIED** | Only with GPL duties, including source. Do not bundle. | Yes |
| IntelBluetoothFirmware, VoodooI2C | GPL 3. **VERIFIED** | As above | Yes |
| VoodooPS2 | Apple Public Source License 2.0. **VERIFIED** | Do not bundle without review | Yes |
| RealtekRTL8111 | README says GPL 2, no licence file at the usual names. **VERIFIED** | No | Yes |
| NootedRed, NootRX | ChefKiss Open Knowledge License 1: no derivative works, non-commercial distribution, and extra terms for making the work available to others. **VERIFIED** | **No** | **Hold until a person has reviewed the terms.** They may also cover an app that delivers the files. |
| LucyRTL8125Ethernet, USBToolBox kext, AMD_Vanilla (both copies), Aquantia patches, OcBinaryData | No licence file found at the usual names | **No** | Only from the author's address. Ask the authors for permission. |
| `HfsPlus.efi` in OcBinaryData | OC-DOC calls it proprietary, from Apple firmware. **VERIFIED** | **Never** | From the original repository only. See below. |
| Kexts in OpenCore Legacy Patcher `payloads` | Mixed. Its licence page lists Apple binaries as Apple's and AMFIPass as all rights reserved. **VERIFIED** | **Never** | Needs review for each file |
| macOS recovery | Apple licence. Section 2.J of the Sequoia licence forbids installing on computers that are not Apple-branded, enabling others to do so, and redistribution. **VERIFIED** | **Never** | From Apple to the user's PC, see L4 |

**L1.** Default for a new component: `may_mirror = false`. No licence means no permission to redistribute.

**L2.** An EFI folder combines files under many licences. Put `Licences/` beside `EFI/` in each build, with names, versions, sources and licence texts. Warn users not to publish their EFI folder: it also contains their serials.

**L3. HFS driver.** Recovery images use HFS+, so a driver is required. **VERIFIED** (OC-DOC). OC-DOC recommends `HfsPlus` and describes the open-source `OpenHfsPlus` as about three times slower and not yet security audited. The 1.0.9 development changelog also fixes `OpenHfsPlus` failing on files with more than 8 fragments. **VERIFIED**. With OpenCore 1.0.8, supply `HfsPlus` from a pinned commit. The driver spec chooses between it and `HfsPlusLegacy`.

**L4. Apple licence notice.** Show it before the first recovery download, in plain words: "Apple's licence allows macOS only on Apple-branded computers. This app does not give you a licence. Installing macOS on this PC may break Apple's terms." The buttons are "I understand, download from Apple" and "Cancel". Whether to offer this function at all is a project-owner decision (section 13). Keep recovery behind a build flag, so that it can be removed without touching the rest.

## 6. Rules: build pipeline

### 6.1 Order of work

| # | Stage | What happens | Can cancel |
| --: | :-- | :-- | :-- |
| 1 | `Preflight` | Check the plan, the catalogue and disk space | yes |
| 2 | `Download` | Section 3.4, only missing blobs | yes |
| 3 | `Unpack` | Hash blobs again, unpack to staging | yes |
| 4 | `Assemble` | Copy files named in the plan | yes |
| 5 | `Config` | Write ACPI files, then `config.plist` last | yes |
| 6 | `Check` | Section 6.3 | yes |
| 7 | `Finish` | Write the manifest, flush, rename | no, under a second in normal use |

**B1. The plan is final before downloads start.** Every decision that could add a kext must be made by then. In the reference, an ACPI battery check during the build can switch on ECEnabler after downloads have finished (`OpCore-Simplify.py:218-223`). A kext selected that late has no downloaded copy. Our ACPI module must report this need in the plan.

**B2. Copy only what the plan names.** Start with an empty folder. Do not copy the whole OpenCore package and delete what is unused. The reference does that and ignores failed deletions (`OpCore-Simplify.py:199` and `:246-291`).

**B3. Missing patches stop the build.** The reference returns an empty list if AMD kernel patches cannot be downloaded (`gathering_files.py:301-314`), then builds an EFI that cannot start macOS on an AMD PC. Dortania says these patches are needed to boot macOS on AMD, and AMD_Vanilla says its core-count patch must be edited for the PC to boot. **VERIFIED**. Patch files are normal catalogue components with fixed hashes. If one is missing, stop.

**B4. Never destroy an earlier build.** The reference empties its `Results` folder first (`OpCore-Simplify.py:193`), so a failed build also loses the previous one.

### 6.2 Staging and finishing

1. Create `builds/.staging-<job_id>/` with a marker file. It is on the same volume as the final folder.
2. Do all work there. Create files with "must not exist" semantics.
3. After all checks pass, write `build-manifest.json` with the tree manifest, component versions and catalogue sequence. Do not include serials, UUID, ROM or user names.
4. Flush every file. On Linux, flush the folders too.
5. Rename staging to `builds/<date>-<time>-<short id>/`. The name must not exist. On Linux, use `renameat2` with `RENAME_NOREPLACE`, where supported.
6. On Windows, retry a sharing or access error for up to 10 seconds, because antivirus tools can hold new files. If it still fails, report `BD-LOCKED` and keep staging for "Try again".
7. Flush the parent folder on Linux. Only then send `Done`.

If the app stops before step 5, no build exists and staging is removed at next start. If it stops after step 5, the build is complete. A `builds/` entry without a valid manifest is never offered for USB.

"Save a copy" follows the same steps in the folder the user picks. It creates a new sub-folder and never merges with or replaces anything.

### 6.3 Checks before finishing

All must pass. There is no override in version 1.

1. Required files: `EFI/BOOT/BOOTx64.efi`, `EFI/OC/OpenCore.efi`, `EFI/OC/config.plist`. Both `.efi` files are x86-64 EFI programs (PE header, machine `0x8664`).
2. `config.plist` parses, and every enabled file in it exists: ACPI, Kexts (bundle, `Info.plist` and executable), Drivers and Tools. Compare names case-sensitively.
3. The reverse: every file in those folders is named in the config.
4. Kext dependencies are present and appear earlier in the list. Lilu comes before its plugins.
5. An HFS driver is enabled. `DmgLoading` is not `Disabled`, because manually downloaded recovery images would not load. **VERIFIED** (OC-DOC). For the installer stick, `ScanPolicy` must be 0, which shows all boot options. **VERIFIED** (Dortania). Our FAT32 partition uses the basic data type, and OC-DOC ties that type to a separate NTFS permission bit, so a restrictive value could hide the installer.
6. Every path relative to `EFI/OC` is under `OC_PATH_MAX`, plain ASCII, and unique without regard to case.
7. `ocvalidate` from the same OpenCore version reports no error. Ship it as a signed sidecar built or copied from the pinned package. Do not run a program from the download cache. If versions differ, the build fails.
8. No unedited placeholder serial from the OpenCore sample remains.
9. All unpacked files still match their tree hashes.

### 6.4 Events and recovery after a restart

**E1.** The Rust job owns the state. The UI only displays it.

**E2.** On start or reload, the UI asks for `JobSnapshot`, then for events after `last_seq`. If the requested events are gone, send a new snapshot. An event with a `seq` already seen is ignored.

**E3.** Send at most 10 progress events a second for each item. Always send state changes.

**E4.** Weight total progress by real bytes for downloads, writes and checks. Progress never goes backwards. If a download restarts, keep the bar still until it catches up.

**E5.** Write stage changes to `jobs/<job_id>.jsonl`. After a crash:

- download or build job: offer to continue. Blobs are reused and staging starts again;
- USB job before erasing: forget it. Nothing was changed;
- USB job after erasing began: never continue automatically. Show `US-INTERRUPTED` and ask the user to begin again, including drive selection and confirmation.

**E6.** Logs keep the last 10 jobs. Remove user names from paths, and never log serials, tokens, cookies, USB serial numbers or file names found on the user's stick.

## 7. Rules: installer USB

### 7.1 Safety principles

- **P1.** An internal drive can never be selected, by any route.
- **P2.** The web view never sends a drive path or number. It sends a random token that only the Rust core can match to a drive.
- **P3.** Unknown means no. If any safety fact cannot be read, the drive is not eligible.
- **P4.** Check again immediately before erasing. If anything has changed, stop. Do not search for "the same" drive.
- **P5.** Never force. Do not force an unmount or close other programs.
- **P6.** The app never selects a drive for the user, even if there is only one.
- **P7.** No code path, setting, command-line option or environment variable turns these rules off. One setting changes a single test: "Show external hard drives and SSDs" (owner decision, 2026-12-23). It is off by default, only changes tests 4 and 7 of U2, and brings the stricter question of U6. Tests use virtual drives behind a test-only build feature that is absent from release builds.

### 7.2 Choosing the drive

The screen says: **"Plug in the USB stick you want to use. If it is already plugged in, take it out and put it back in."**

**U1.** Start watching for new drives before showing this text. Only a drive that arrives after that can become `Eligible`. This stops a permanently connected backup drive from being chosen by mistake. If the PC sleeps, the screen closes or 15 minutes pass, arrivals expire.

**U2.** Test in this order and use the first result:

| # | Test | If it fails |
| --: | :-- | :-- |
| 1 | It is a whole physical disk, not a partition, virtual disk, disk image, RAID, storage pool, LVM or device-mapper device | Hidden |
| 2 | It holds no part of the running system: no OS, boot, EFI, recovery, page file, swap, hibernation or crash-dump volume. It does not hold this app, the cache or the build | Hidden |
| 3 | The connection is USB. Unknown, SATA, NVMe, SCSI, RAID, SD, MMC, iSCSI and virtual are refused | Hidden |
| 4 | The device reports removable media, or external drives are allowed in the settings | Hidden: "external hard drive or SSD" |
| 5 | Media is present and size is not zero | Hidden |
| 6 | Size is at least `USB_MIN_BYTES` and at least what this job needs plus `WRITE_HEADROOM` | Blocked: `US-SMALL` |
| 7 | Size is at most `USB_MAX_BYTES`, or external drives are allowed in the settings | Blocked: `US-LARGE` |
| 8 | Not write-protected | Blocked: `US-READONLY` |
| 9 | Logical sector size is 512 bytes | Blocked: `US-UNSUPPORTED` |
| 10 | No BitLocker, LUKS, FileVault or other encrypted volume | Blocked: `US-ENCRYPTED` |
| 11 | No Windows or other installed system, and no backup markers: `Windows\System32`, `WindowsImageBackup`, `FileHistory`, `Backups.backupdb`, or an APFS volume | Blocked: `US-IMPORTANT` |
| 12 | No volume on it also uses another disk | Blocked: `US-IMPORTANT` |
| 13 | It arrived during this session | `NeedsReplug` |
| 14 | Everything passes | `Eligible` |

Rule 4 also excludes some USB sticks that report themselves as fixed disks. That is a deliberate cost. Rufus uses a scoring method for this and hides likely hard drives by default. We prefer a strict rule in version 1. We read Rufus only for ideas. It is GPL 3, so do not copy its code.

Hidden drives are never named in the main view. Show: "2 other drives are hidden to protect them", with a "Why?" link.

**U3. Reading facts on Windows.** Do not rely on one source:

- List disks with SetupAPI (`GUID_DEVINTERFACE_DISK`). Open each with zero requested access, which should not need administrator rights (**UNCERTAIN**, test it), and call `IOCTL_STORAGE_QUERY_PROPERTY`. Require `BusType == BusTypeUsb` (7) and `RemovableMedia == TRUE`.
- Cross-check with `MSFT_Disk` in the Windows storage management interface. Require `BusType == 7` and that `IsBoot`, `IsSystem`, `BootFromDisk`, `IsClustered`, `IsReadOnly` and `IsOffline` are all false. **VERIFIED** (MSDOC) that these properties exist. Whether a standard user can always read them is **UNCERTAIN**. If testing shows that they cannot, the list uses the other sources in this rule, and the helper must read these properties before erasing. The helper check is required in either case.
- `BootFromDisk` is not set for any disk if several disks have an EFI system partition. **VERIFIED** (MSDOC). It is not enough alone. Also map the Windows folder, the system partition and every page file to a disk with `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`.
- `GetDriveType` alone is not safe. Microsoft says to look at the device's properties to find out whether it is USB. **VERIFIED** (MSDOC).
- Any disagreement between sources means Hidden.

**U4. Reading facts on Linux.** Use UDisks2 over D-Bus. Require all of:

- `Drive.ConnectionBus == "usb"`, `Drive.MediaRemovable`, `Drive.MediaAvailable`, and not `Drive.Optical`;
- `/sys/block/<name>/removable` contains `1`. UDisks says its value may differ from what the hardware reports. **VERIFIED** (UDISKS);
- `Block.HintSystem == false` and `Block.HintIgnore == false`. UDisks treats a device as a system device unless it is on a known local bus such as USB or has removable media. **VERIFIED** (UDISKS source);
- `Block.ReadOnly == false`;
- `Block.Configuration` is empty for the disk and all partitions, so nothing in `/etc/fstab` or `/etc/crypttab` uses it;
- no child device in `/sys/block/<name>/*/holders`, and no part of it is listed in `/proc/swaps`;
- no part of it is mounted at `/`, `/boot`, `/boot/efi`, `/usr`, `/var`, `/home` or `/nix`. This also covers a Linux system running from a USB stick.

If UDisks2 is missing, do not fall back to `dd`, `sudo` or `pkexec`. Offer "Save a copy" and manual steps.

### 7.3 Confirming

**U5.** Show one drive in large text: maker and model, size in the form printed on the stick ("32 GB", "2 TB"), drive letter and label, used space, and up to 8 file or folder names from it. If it cannot be read: "This computer cannot read what is on this stick. It may still contain files."

**U8.** Look into the stick once more right before it is unmounted for the erase. If a file came, went or changed since the person was asked, stop with `US-NEWFILES`. A stick that was empty when the question appeared must not lose files that were copied to it since.

**U9.** The kernel has the last word about mounts. If it still lists a mount of the disk or of one of its partitions after the unmount, stop with `US-BUSY`.

**U6.** What the user must do:

| Contents | Required action |
| :-- | :-- |
| Empty | Press "Erase and create" |
| Has files, or cannot be read | Tick "I have saved everything I need from this stick", type `ERASE`, then press "Erase and create" |
| An external drive, also an empty one | The same as "Has files". It often holds backups, so an empty look is not enough |
| Made by this app | "Update without erasing" is the default. Erasing needs the same action as "Has files" |

- The final button is not the default button, and Enter does not press it. Disable it for 2 seconds after the page appears.
- `ERASE` may be translated. Compare without regard to case.
- "Empty" means that every volume is readable and holds no files except system items: `System Volume Information`, `$RECYCLE.BIN`, `.Trashes`, `.fseventsd`, `.Spotlight-V100`. Everything else counts as "cannot be read", including unallocated space and a volume with no recognised file system. A damaged stick, or one made by an encryption tool that leaves no visible mark, can look blank.
- Confirmation is good for one job, one drive and 2 minutes.
- Before this page, finish and verify the build and the recovery image. Do not erase a stick and only then begin a long download.

**U7.** Text on the page: "Everything on this stick will be permanently deleted. This cannot be undone. Your computer's own drives will not be changed."

### 7.4 Erasing on Windows

**W1. Helper.** The app runs without administrator rights. A separate signed program, `usb-helper.exe`, needs administrator rights (`runas`, the standard Windows prompt). It has no network code and no web view. It accepts one command, `EraseAndFormat`, and a cancel message. It then exits. It does not accept file paths, scripts or raw sector numbers.

**W2. Trust between app and helper.**

- Install both in a folder that standard users cannot write to. Do not offer a portable version with USB creation in version 1: other software could replace the helper.
- The app checks the helper's signature before starting it.
- They talk through a named pipe with a random name and a single instance. Its access list allows only this user and administrators. Each side checks the process id of the other. The helper also checks the app's path and signature.
- The request holds the `DriveIdentity`, target label, partition size, new disk and partition GUIDs, a one-time number and the confirmation time. Refuse it if older than 2 minutes or used before.

**W3. Sequence inside the helper.** Any failure stops the job.

1. Find the disk by its device interface path, not by number. Numbers such as `PhysicalDrive2` can move to another device.
2. Open it for reading and writing, and keep this handle open until layout is written. Opening a physical disk needs administrator rights. **VERIFIED** (MSDOC).
3. Read all facts again **through this handle** and run every test in U2 except 13. Compare the whole `DriveIdentity`. Get the disk number from the handle for the `MSFT_Disk` cross-check, and confirm its size and serial agree.
4. Find every volume on this disk. For each, call `FSCTL_LOCK_VOLUME`, trying for up to 5 seconds. A lock succeeds only if the volume is not in use. **VERIFIED** (MSDOC). If any lock fails, release all and stop with `US-BUSY`. **Never dismount without a lock.**
5. Dismount the locked volumes. Keep the handles open.
6. Compare the identity one last time. Report `ErasingStarted` and wait for the app to record it. **This is the point of no return.** Cancel is refused from here until formatting ends.
7. Write zeros to the first and last 1 MiB of the disk, then to the first 1 MiB of the planned partition. Windows allows this only after volumes are locked or dismounted. **VERIFIED** (MSDOC `WriteFile`).
8. Create a GPT with `IOCTL_DISK_CREATE_DISK`. Then set exactly one partition with `IOCTL_DISK_SET_DRIVE_LAYOUT_EX`: start `PART_START`, size from section 5.2, type Microsoft basic data `EBD0A0A2-B9E5-4433-87C0-68B6B72699C7`, and the new random partition GUID. Microsoft says to wait for the reserved partition to arrive between the two calls. **VERIFIED** (MSDOC). Wait up to 5 seconds. Whether one is created on removable media is **UNCERTAIN**.
9. Read the layout back through the same handle and compare it. Release the disk handle.
10. Find the partition by its new GUID (`MSFT_Partition.Guid`). It is random and seconds old, so no other partition can match. Its disk must have the same device interface path. Then format its volume with `MSFT_Volume.Format`: `FAT32`, quick, our label.
11. Check that the file system is FAT32, the volume is on this disk only and the size is as planned. Return its volume GUID path. Exit.

Do not use `diskpart`, `format.com` or PowerShell. Their text depends on the Windows language, and they choose disks by number.

Why basic data and not an EFI system partition: Windows gives drive letters only to basic data partitions. **VERIFIED** (MSDOC). Dortania's Linux steps also use basic data (`0700`), and its `diskpart` steps use GPT with a normal primary partition. **VERIFIED**. GPT on removable media is supported by Windows. **VERIFIED** (MSDOC GPT FAQ).

The app then writes files without administrator rights.

### 7.5 Erasing on Linux

UDisks2 allows the person at the computer to change an ordinary removable device without a password. Changes to a system device need an administrator. **VERIFIED** (UDISKS default policy). We use this as an extra safety barrier.

**N1.** Add `auth.no_user_interaction = true` to every call. If permission would need a password, the call fails and we stop with `US-PERMISSION`. The user can never "approve" an unsafe erase. Some distributions change this policy. Those users get "Save a copy" and manual steps.

**N2.** Sequence:

1. Read all properties again. The drive object path, `Id`, `TimeDetected`, `Size` and the rest of `DriveIdentity` must match. Run every test in U2.
2. Watch for removal of the drive. Any removal cancels the job.
3. Unmount each mounted volume with `Filesystem.Unmount`, without `force`. If busy, stop with `US-BUSY`.
4. Repeat step 1. Record `ErasingStarted`. Point of no return.
5. Call `Block.Format("gpt")` on the whole disk. Do not set `tear-down`: it can edit system configuration files. UDisks warns that formatting a disk with mounted or active contents may not fail and can overwrite data. **VERIFIED**. That is why steps 1 to 4 are strict.
6. Check the drive again. Call `PartitionTable.CreatePartitionAndFormat` with offset `PART_START`, the planned size, the basic data type, the option `partition-uuid` if supported, file system `vfat` and our label. Do **not** pass `mkfs-args`: UDisks then asks for the administrator permission. **VERIFIED** (source).
7. The new partition's `Drive` must be the same object. `IdType` must be `vfat` and `IdVersion` must be `FAT32`. `mkfs.fat` chooses the FAT size itself, and at this size we expect FAT32. If not, stop.
8. Mount with `Filesystem.Mount` and options `nosuid,nodev,noexec`.

Remaining risk: D-Bus calls name a device path and cannot hold the device open. If a stick is swapped in the instant between the check and the call, the path could belong to the new one. The new device would also have to be non-system. The removal watch makes this very unlikely. Keep the gap between check and call as short as possible.

### 7.6 Writing and checking

Final layout:

```
<USB root>
  EFI/BOOT/BOOTx64.efi
  EFI/OC/...
  com.apple.recovery.boot/BaseSystem.dmg
  com.apple.recovery.boot/BaseSystem.chunklist
  Licences/
  <app>-usb.json        build id, app version, partition GUID, tree hash. No serials.
```

**V1.** Order: marker with state `incomplete`; recovery files; `Licences`; `EFI/OC`; `EFI/BOOT/BOOTx64.efi` last. Then everything is read back (V4), and only after that the marker state becomes `complete`. A stick that is pulled out before never counts as finished. The marker is always written under a second name and then renamed, so there is always one that is whole. A stick that stops half way is then not bootable by the PC.

**V2.** Before each file, check that the target volume is still the one we made: volume GUID path or UDisks object, and partition GUID. Never write to a remembered drive letter.

**V3.** Create every file as new. Flush each one. At the end, flush the file system.

**V4. Read back.** Compare size and SHA-256 of every file on the stick with the manifest. The read must come from the stick, not from memory:

- Linux: unmount, mount again read-only, then read;
- Windows: open files with `FILE_FLAG_NO_BUFFERING` and aligned buffers.

There must be no missing or extra files. Ignore system folders that Windows creates. For recovery, also check the chunklist and its signature again from the stick.

**V5.** If a file differs, write it once more and check again. If it still differs, stop with `US-VERIFY` and advise another stick. Do not repeat endlessly.

**V6.** Eject safely. If that fails, everything is still written: say "Finished. Use your system's eject option before removing it."

**V7.** Only after V4 passes, say "Your USB stick is ready".

**V8.** Checking files does not prove that the PC will start. The final screen says: "The files are correct. Your PC still needs the right BIOS settings."

### 7.7 Updating a stick we made

This keeps other files on the stick and needs no administrator rights.

1. The drive must pass U2. The marker must be valid, and its partition GUID must match the real one. A copied marker on another stick does not count.
2. Tell the user that only the startup files and the guide are replaced. Ask for one press.
3. Need free space for the new EFI plus 64 MiB. Otherwise stop. Do not delete anything to make room.
4. Set the marker to `updating`. Write `EFI.new` and the new guide as `START HERE.new`. Check them as in V4. The guide names the drive to erase, so a finished stick must never keep the guide of another build.
5. Rename `EFI` to `EFI.old`, then `EFI.new` to `EFI`. If the second rename fails, rename `EFI.old` back.
6. Check `EFI`, remove `EFI.old`, put the new guide in the place of the old one, and only then set the marker to `complete`.
7. If interrupted: when `EFI` is missing and `EFI.old` exists, offer to restore it. Do nothing silently.

If the old `EFI` folder differs from its recorded tree hash, the user has changed it. Save it as `EFI.backup-<date>` and say so.

### 7.8 Cancelling and removal

| When | Result |
| :-- | :-- |
| Before `ErasingStarted` | Nothing was changed. Say so. |
| Erasing and formatting | Cancel is disabled. Explain that this step cannot be stopped. |
| Writing or checking | Stops after the current block. The stick is empty or incomplete. Say it cannot start a PC and can be used again. |
| Stick pulled out | `US-REMOVED`. Do not continue if it returns. Begin again at drive selection. |

Ask the operating system not to sleep from the point of no return until the end. Release this in every exit path.

## 8. Failure cases and messages

Every message ends with the data statement for its `data_state`. For `NothingChanged` it is "Nothing on your computer or USB stick was changed."

| Code | Cause | Message for a beginner | Offer |
| :-- | :-- | :-- | :-- |
| `DL-OFFLINE` | No connection | You are not connected to the internet. Your choices are saved. | Try again |
| `DL-PORTAL` | A web page came instead of a file | Your network may need you to sign in. Open your browser, sign in, then try again. | Try again |
| `DL-BUSY` | `403` or `429` | The download site is busy. Please try again after {time}. | Try again |
| `DL-GONE` | `404` at all addresses | {name} is no longer available at its usual place. Update this app, then try again. | Check for updates |
| `DL-HASH` | Wrong hash twice | {name} did not match the safe copy we expected, so we did not use it. | Try again, Report |
| `DL-TLS` | Certificate problem | We could not make a secure connection. Check your computer's date and time. Security software or a work network can also cause this. | Try again |
| `DL-SPACE` | Disk full | Your computer needs {size} more free space. | Try again |
| `DL-UNPACK` | Unsafe or damaged archive | {name} is damaged, so we did not use it. | Try again |
| `DL-APPUPDATE` | Schema not supported | A newer version of this app is needed for the latest files. You can carry on with the current set. | Update, Continue |
| `BD-MISSING` | Required patch or kext missing | One part your PC needs is missing. Without it, macOS would not start, so we stopped. | Try again |
| `BD-CHECK` | A final check failed | We found a problem in the finished files, so we did not save them. This is our fault, not yours. | Save report |
| `BD-LOCKED` | Files held by another program | Another program is using these files. Antivirus software may be scanning them. | Try again |
| `RC-APPLE` | Session or answer failed | Apple's download service did not answer as expected. Please try again later. | Try again |
| `RC-SIGNATURE` | Signature or chunk check failed | The macOS download is not the genuine file from Apple, or it was damaged. We deleted it. | Download again |
| `RC-TOOBIG` | Over the FAT32 limit | This macOS download is too large for the USB format we use. Please report this. | Report |
| `US-NONE` | No suitable drive | We cannot see a suitable USB stick. Use a normal USB stick of 4 GB or more. External hard drives and SSDs are hidden to protect your files. | Help |
| `US-REPLUG` | Did not see it arrive | Please take this stick out and put it back in. This helps us be sure we use the right one. | |
| `US-SMALL` | Too small | This stick is too small. You need {size} or more. | Choose another |
| `US-LARGE` | Over 256 GiB | This drive is very large, and it may be a backup drive. Please use a smaller stick. | Choose another |
| `US-READONLY` | Write-protected | This stick is locked against changes. Check for a small switch on its side. | Choose another |
| `US-ENCRYPTED` | Encrypted volume | This stick is locked with a password and may hold private files. Please use another stick. | Choose another |
| `US-IMPORTANT` | Backup or system found | This drive seems to hold a backup or a computer system. We will not erase it. | Choose another |
| `US-UNSUPPORTED` | Unusual sector size | This stick uses a format we do not support. Please use another. | Choose another |
| `US-BUSY` | Lock or unmount failed | Another program is using this stick. Close any open files and folders on it, then try again. | Try again |
| `US-CHANGED` | Identity differs | The USB stick changed after you chose it, so we stopped. Please choose it again. | Choose again |
| `US-UACNO` | Administrator prompt refused | Windows needs your permission to prepare the stick. | Try again |
| `US-PERMISSION` | Policy refused | This computer does not allow apps to erase USB sticks. You can save the files instead. | Save a copy |
| `US-FORMAT` | Failed after erasing began | The stick was erased, but we could not prepare it. Take it out, put it back, and try again. If it fails again, use another stick. | Start again |
| `US-REMOVED` | Pulled out | The stick was removed before we finished. It is not ready to use. | Start again |
| `US-VERIFY` | Read-back differs | Some files on the stick are not correct. It may be faulty. Please use another. | Choose another |
| `US-INTERRUPTED` | App or PC stopped | Making the USB stick was interrupted last time. The stick is not ready to use. | Start again |

## 9. Decisions

### 9.1 The user decides

| Decision | Safe default |
| :-- | :-- |
| Download macOS from Apple | Not started until asked. Licence notice shown. |
| Which USB stick | None selected |
| Erase the stick | No |
| Update or erase a stick we made | Update |
| Make a USB or only save the files | Ask |

### 9.2 The app decides

| Decision | Behaviour |
| :-- | :-- |
| Component versions and sources | The catalogue |
| Download again or use the cache | Hash check |
| Partition type, format, size and label | GPT, one FAT32 partition, up to 16 GiB, label `MACSETUP` |
| Which drives to hide | Section 7.2 |
| Whether to verify | Always. There is no switch. |
| Where builds are stored | Local app data, with "Open folder" and "Save a copy" |
| Old files to clean | Rule C5. Never user builds. |

## 10. Test cases

### 10.1 Downloads and unpacking

| # | Input | Expected |
| --: | :-- | :-- |
| 1 | Expected size 1,000. Server sends 999 bytes and closes | Retry with a range request, never accepted |
| 2 | 400 of 1,000 bytes saved, ETag `"a"`. Server answers `206` with `Content-Range: bytes 400-999/1000` | Appends, then hashes all 1,000 bytes |
| 3 | As 2, but the server answers `200` | Starts from zero. Final file is 1,000 bytes, not 1,400 |
| 4 | Correct length, one byte changed, twice, no other address | `DL-HASH`. File deleted. Build does not start |
| 5 | Body starts `<!DOCTYPE html>` | `DL-PORTAL` |
| 6 | `429` with `Retry-After: 3600` | `DL-BUSY` with a time. No more requests |
| 7 | Redirect from HTTPS to `http://` | Refused |
| 8 | Cached blob with one changed byte | Deleted and downloaded again |
| 9 | Network off, all blobs cached | Build succeeds with no network calls |
| 10 | Refreshed catalogue with sequence 41, accepted copy is 42 | Refused, 42 stays |
| 11 | Catalogue with one changed byte | Signature fails, embedded copy used |
| 12 | Zip entry `../../evil.kext/x` | `DL-UNPACK`, nothing written outside staging |
| 13 | Zip with `A.txt` and `a.txt` | `DL-UNPACK` |
| 14 | Dortania file with `"_version": 4` at the top level | Metadata skipped, no crash |

### 10.2 Chunklist

Image: 15 bytes with values `00` to `0E`, in chunks of 10 and 5 bytes.

- Header (36 bytes, hex): `434e4b4c2400000001010100020000000000000024000000000000006c00000000000000`
- Chunk 1 SHA-256: `1f825aa2f0020ef7cf91dfa30da4668d791c5d4824fc8e41354b89ec05795ab3`
- Chunk 2 SHA-256: `cbd6e04d9a303d64640a8415f5dfd6a8d90fa7e6c6be2c06ed20901f4cea4601`
- SHA-256 of header plus both records (108 bytes), which is the value to sign: `ddf25a81dd4db597849051f6d9bc3a4ed17dad53e9167b4886364aa343bf210b`

Sign with a test RSA key and store the signature in reversed byte order.

| # | Input | Expected |
| --: | :-- | :-- |
| 15 | The file above, test key trusted | Accepted. Total file length is 364 bytes |
| 16 | The same file, Apple's key only | `RC-SIGNATURE`, and the image is never requested |
| 17 | Signature method set to 2 with a 32-byte hash | `RC-SIGNATURE` |
| 18 | Image byte 14 changed | `RC-SIGNATURE` at chunk 2, file deleted |
| 19 | Image with one extra byte | Refused |
| 20 | Chunk count `0xFFFFFFFFFFFFFFFF` | Refused without a large memory request or integer overflow |
| 21 | Apple's answer without `CT` | `RC-APPLE` |
| 22 | `AU` host `apple.com.example.net` | Refused |

### 10.3 Build

| # | Input | Expected |
| --: | :-- | :-- |
| 23 | Stop the process during `Assemble` | No new entry in `builds/`. The earlier build is unchanged. Staging is removed at next start |
| 24 | AMD plan, patch file missing | `BD-MISSING`, no build folder |
| 25 | Config names `Foo.kext`, folder missing | `BD-CHECK` |
| 26 | Extra driver file not in the config | `BD-CHECK` |
| 27 | Target build name already exists | A new name is used, nothing replaced |
| 28 | UI reloads at `seq` 57, job is at 80 | Snapshot, then no duplicate or missing state |
| 29 | Search the manifest and logs for the test serial | Not found |

### 10.4 Drive selection

All drives were plugged in during the session unless stated.

| # | Drive | Expected |
| --: | :-- | :-- |
| 30 | USB, removable, 32,000,000,000 bytes, empty | Eligible, not selected |
| 31 | The same, connected before the screen opened | NeedsReplug |
| 32 | Internal NVMe, 512 GB | Hidden |
| 33 | USB SSD, 1 TB, not removable | Hidden. With the setting on: eligible, with the tick and the typed word |
| 34 | USB SSD, 128 GB, not removable | Hidden. With the setting on: as 33 |
| 35 | Internal SATA disk that reports removable media | Hidden, connection is not USB |
| 36 | Built-in card reader on the SD bus | Hidden |
| 37 | USB, removable, 512,000,000,000 bytes | Blocked `US-LARGE`. With the setting on: as 33 |
| 38 | USB, removable, 2,000,000,000 bytes | Blocked `US-SMALL` |
| 39 | Stick that Linux is running from | Hidden |
| 40 | Stick with a BitLocker volume | Blocked `US-ENCRYPTED` |
| 41 | Stick with `WindowsImageBackup` | Blocked `US-IMPORTANT` |
| 42 | One source says USB, the other says SATA | Hidden |
| 43 | Any property read returns an error | Not eligible |
| 44 | Linux: device named in `/etc/fstab` | Not eligible |

### 10.5 Erase and write

| # | Input | Expected |
| --: | :-- | :-- |
| 45 | User confirms stick A, pulls it out and inserts identical model B | `US-CHANGED` or `US-REMOVED`. B's sectors are unchanged |
| 46 | Drive number moves to an external disk before the helper opens it | Helper finds the interface path only. The external disk is unchanged |
| 47 | A file on the stick is open in another program | `US-BUSY`. Nothing changed |
| 48 | Helper gets an unknown command, an old request or a repeated one | Refused, helper exits |
| 49 | Web view sends an invented token | Refused |
| 50 | Linux: policy needs a password | `US-PERMISSION`, no password window |
| 51 | Disk of 16,008,609,792 bytes | Partition of 16,006,512,640 bytes |
| 52 | Disk of 61,524,148,224 bytes | Partition of 17,179,869,184 bytes |
| 53 | Disk of 3,999,268,864 bytes | Partition of 3,997,171,712 bytes |
| 54 | One byte is changed after writing | Verification finds it, writes once more, then passes or shows `US-VERIFY` |
| 55 | Stick pulled out during writing | `US-REMOVED`. If returned, no automatic writing |
| 56 | Update: stop after `EFI` becomes `EFI.old` | Next start offers to restore |
| 57 | Marker copied to another stick | Not accepted as our stick |

**Release gate.** Automated tests use virtual drives. In addition, before every release that changes this code, run cases 30 to 57 on real hardware: at least three stick brands, one USB SSD, one USB hard disk, one card reader, Windows 10, Windows 11 and two Linux distributions. Attach a "canary" external disk with known contents. Its full hash must be the same afterwards.

## 11. Provenance

### 11.1 From OpCore Simplify (BSD 3-Clause, commit `14a09b815a2125b6ac080542338a1117759098b8`)

| Topic | File and line |
| :-- | :-- |
| Source addresses for builds, patches and binary data | `Scripts/gathering_files.py:21-25` |
| Download record and replacement of a cached product | `Scripts/gathering_files.py:29-54`, `:163-171` |
| Source order: direct address, Dortania, GitHub release | `Scripts/gathering_files.py:76-99` |
| Fixed OpenCore build from a fork | `Scripts/gathering_files.py:101-106` |
| Finding kexts in archives, OpenCore files, resources | `Scripts/gathering_files.py:110-161`, `:264-291` |
| Product name exceptions | `Scripts/gathering_files.py:193-219` |
| Patch download and empty result on failure | `Scripts/gathering_files.py:301-314` |
| Reading GitHub release pages and naming assets | `Scripts/github.py:44-173` |
| Three attempts, optional hash, progress | `Scripts/resource_fetcher.py:20`, `:60-104`, `:106-201` |
| Folder manifest with SHA-256 | `Scripts/integrity_checker.py:20-86` |
| Zip extraction | `Scripts/utils.py:119-126` |
| Build order and removal of unused files | `OpCore-Simplify.py:181-296` |
| BIOS and USB-map notes after the build | `OpCore-Simplify.py:298-341` |
| Kext list | `Scripts/datasets/kext_data.py` |
| Safe archive path checks, an idea also used here | `updater.py:41-67`, `:89-115` |

The product name exceptions become explicit `ExtractRule`s and are not needed as code.

The reference does not download recovery or create a USB. Its README sends users to UnPlugged. Sections 4 and 7 therefore do not come from it.

### 11.2 Where we think the reference is wrong or risky

1. It ships OpenCore from a personal fork under an unreleased version number.
2. It accepts files without a hash. Of 23 direct downloads, 21 have none. OcBinaryData comes from the moving `master` branch without a hash (`gathering_files.py:22`, `:288`).
3. It mixes untested daily builds.
4. It continues after a failed kernel-patch download, which can give an AMD PC an EFI that cannot start.
5. It empties the results folder before building.
6. It can change the kext selection after downloads have finished.
7. A read error in the middle of a download is not caught by its retry loop (`resource_fetcher.py:169-178`).
8. It ignores failures when removing unused files.
9. It reads GitHub web pages, which can change without notice.

### 11.3 Other sources

- OpenCorePkg (BSD 3-Clause): `Docs/Configuration.tex`, `Changelog.md`, `Utilities/ocvalidate/README.md`, `Utilities/macrecovery/`: https://github.com/acidanthera/OpenCorePkg. The recovery protocol, chunklist checks, public key and recovery table need credit in our notices.
- Dortania OpenCore Install Guide: https://dortania.github.io/OpenCore-Install-Guide/installer-guide/ with the `windows-install`, `linux-install`, `mac-install-recovery` and `ktext` pages.
- Dortania builds: https://github.com/dortania/build-repo, branch `builds`.
- Apple Platform Security: https://support.apple.com/guide/security/sec2512a0c09/web. macOS Sequoia licence: https://www.apple.com/legal/sla/docs/macOSSequoia.pdf
- GitHub: https://docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api, https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api, https://docs.github.com/en/rest/releases/assets
- Microsoft Learn: `MSFT_Disk`, `MSFT_Partition`, `MSFT_Volume.Format`, `STORAGE_DEVICE_DESCRIPTOR`, `STORAGE_BUS_TYPE`, `FSCTL_LOCK_VOLUME`, `IOCTL_DISK_CREATE_DISK`, `IOCTL_DISK_SET_DRIVE_LAYOUT_EX`, `WriteFile`, `CreateFileW`, `GetDriveTypeW`, `format`, and "Windows and GPT FAQ".
- UDisks2: https://storaged.org/doc/udisks2-api/latest/ and https://github.com/storaged-project/udisks (`src/udiskslinuxblock.c`, policy file).
- Rufus (GPL 3), ideas only: https://github.com/pbatard/rufus (`src/smart.c`, `src/dev.c`).
- Licence files of the projects named in section 5.3.

## 12. Version 1 and later

### 12.1 Version 1

- Signed, embedded catalogue with refresh. Maintainers' catalogue tool.
- Downloads, cache, offline builds, resumable progress, staged builds and all checks.
- Recovery download with signature checks, behind a build flag.
- USB creation on Windows with the helper, including read-back and "Update without erasing".
- "Save a copy" on every platform, with printed manual steps.
- Linux USB creation when the Linux app ships. Windows comes first.

### 12.2 Later

- Reading the macOS version from the recovery image.
- Adding files to an existing FAT32 stick without erasing it.
- "Turn my USB stick back into a normal one", with the same safety rules.
- Sticks that report as fixed disks, after hardware testing.
- macOS as a host.
- Full offline installers. These need a second partition of more than 15 GB.
- Our own mirror, only for components with `may_mirror = true`.

### 12.3 Not planned

Legacy BIOS boot sectors, internal drives, copying the EFI to an internal disk, forced unmounting, and any "ignore safety checks" setting. Moving OpenCore to the internal drive after installation needs its own spec and its own safety review.

## 13. Open questions

**For the project owner**

1. Do we ship the recovery download, given Apple's licence terms? Get legal advice before release.
2. NootedRed and NootRX: do their terms allow an app like ours to fetch them for users? Ask ChefKiss. Until then, keep both out.
3. Who holds the catalogue signing keys, and who reviews updates?
4. The app needs a code-signing certificate. Without it, Windows warns users, and the helper checks in W2 are weaker.

**To test before coding is finished**

5. Does Apple's recovery `POST` work over HTTPS? Does the image server support `Range`?
6. Does every row in section 4.2 return the expected macOS version today?
7. Can a standard Windows user read all `MSFT_Disk` safety properties and query a disk opened with zero access?
8. Does `MSFT_Volume.Format` work on GPT removable media on all supported Windows versions? Is a reserved partition created?
9. How many common sticks report `RemovableMedia = FALSE`? This decides how soon the later rule is needed.
10. Which Linux distributions change the UDisks2 policy? Do sandboxed packages reach UDisks2?
11. Is OpenCore 1.0.8 enough for the newest supported PCs? The 1.0.9 development changelog fixes `ProvideCurrentCpuInfo` on some laptops with E-cores. The config spec must decide whether that needs a pinned Dortania build.
12. Which AMD patch source is correct: `AMD-OSX/AMD_Vanilla`, which Dortania links, or the `laobamac` copy that the reference uses? Owned by the kernel-patch spec.

## Trial with the real UDisks2 (2026-12-23)

The calls of `engine/usb/src/linux/mod.rs` were tried on a loop device made from a file, with UDisks2 on Linux with GNOME. `Format`, `CreatePartitionAndFormat` with our partition id, `Mount` with our options (writing, then only reading), replacing `START HERE.html` and `Unmount` all worked without a password. The desktop mounted the new volume before we did, in its own way; `Stick::mount` handles that by unmounting it first. Not tried: `PowerOff`, and a real stick.
