# The download catalogue

The app takes every version, address and hash from one file, the catalogue. It never asks GitHub "what is new?".

**State today:** the catalogue has 101 downloads, with every kext of `kexts/data/kexts.json`. The app has the list, never the files: they are downloaded while the EFI is built. The list is not signed, no person has reviewed it, and only a few of them have started a real PC.

| File in `catalogue/` | What it is | Written by |
|---|---|---|
| `sources.json` | which downloads, fixed versions, what to take out, licences, and the questions to Apple | people |
| `catalogue.json` | the same with sizes, hashes and facts about the kexts. `Catalogue::bundled()` reads it | the tool only |
| `template.json` | an empty catalogue, `Catalogue::built_in()` | people |
| `recovery-draft.json` | the first draft of the questions to Apple. Nothing reads it any more | nobody |

Never type a size or a hash by hand. Never change `catalogue.json` by hand.

## The file

`src/catalogue.rs` has the types, with a comment on each field. Reading is strict: an unknown field, a missing hash or a broken rule refuses the whole file.

```text
format            1
status            "template" or "published"
sequence          goes up with every publication
publishedUtc      2026-12-22T10:00:00Z
minAppVersion     lowest version of this app that can use the file
opencoreVersion   must be the version of the component "opencore"
configSchema      layout of config.plist that the config crate must support
components        the downloads
recovery          one row for each macOS release: { macos, boardId, mlb, osType,
                  seen: { product, size, chunklistSha256 } }
revokedSha256     files that must never be used again
```

One component:

```text
id, displayName, version
origin      officialRelease { repo, tag }
            dortaniaBuild   { product, commit }       notes must say why
            pinnedCommit    { repo, commit, path }
urls        tried in order, all give the same bytes
size        exact number of bytes, from the tool
sha256      of the download, from the tool
payload     zipArchive { extract: [ { nestedZip?, source, output, isDir, treeSha256 } ],
                         kexts:   [ { path, identifier, bundleVersion, executable, libraries, lowestKernel, pciMatches } ] }
            singleFile { output }
            patchPlist { output }
licence     { spdx, textUrl, mayMirror, notice }      no known licence: spdx = null
notes
```

- `output` is the name that a build plan uses. For a kext it is the first part of `PlannedKext::bundle_path`, for example `Lilu.kext`.
- `treeSha256` is rule C6: for each file, sorted by path, write path, zero byte, size, zero byte, SHA-256 in lower case, new line. The tree hash is the SHA-256 of that text. Paths start below `output`. For a single file, the path is only its name.
- `kexts` holds what the planner needs before any download (00, B07).
- A zip file inside the download is possible once (`nestedZip`), not deeper.

### Rules that the app checks

- Addresses are `https` on `github.com` or `raw.githubusercontent.com`. The list is in `src/address.rs`, in the program, so a new host needs a new version of the app. That is on purpose: even a stolen signing key can't send users to another server.
- The address must fit the origin: `releases/download/<tag>/<file>` of the named repository, a Dortania release with the commit in its tag, or a path with the full 40-digit commit. Branches, `latest`, source archives and names with `nightly` are refused.
- Sizes are 1 byte to 512 MiB. All-zero hashes and the hash of an empty file are refused.
- Ids, outputs, kexts and macOS releases are unique, without regard to upper and lower case.
- The serial part of a recovery row starts with eleven zeros, so the number of a real Mac can't get in. `seen` is what Apple answered to the tool, and a published row must have it.

## The maintainers' tool

`tools/catalogue`, package `hackbook-catalogue-tool`. It is not part of the app.

```
cd app
cargo run -p hackbook-catalogue-tool -- engine/fetch/catalogue/sources.json target/hackbook-data \
    engine/fetch/catalogue/catalogue.json 2026-12-22T12:00:00Z
```

The second path is a data folder of the app. The files go into its cache, `cache/blobs`, so an app that opens this folder with `Cache::open` finds them and needs no internet. `answers` in there keeps what GitHub said, because it allows only 60 questions an hour. To ask again, delete a file in `answers`. With `--offline` at the end, nothing is asked at all.

What it does for each entry of `sources.json`:

1. It asks GitHub for the size and hash of the file. Files from before June 2025, and files that are not in a release, have no published hash. The tool prints `NONE PUBLISHED` for them, and then the hash only says "the same file as on the day we measured it".
2. It downloads the file once, or takes it from the cache. Another size or hash than GitHub's, or than in the last catalogue, stops everything.
3. It unpacks with the code and the limits of the app, and calculates the tree hashes.
4. It reads every kext with the reader of the app: the identifier is the expected one, the program has x86_64 code, and other kexts in the catalogue meet its `OSBundleLibraries`. If two downloads have the same library, a kext uses the one from its own download. Without one there, both must be new enough. `pciMatches` is empty if the kext takes devices by class only: then nothing is known. `lowestKernel` is the first kernel that the kext accepts, from `LSMinimumSystemVersion` and the `com.apple.kpi` libraries, the stricter one. If `kexts/data/kexts.json` has the kext for an older one, the tool stops: on that macOS the kext would stay off without a word.
5. It asks Apple each question of the field `recovery`, checks Apple's signature on the list of the image, and writes down product, size and the hash of the list. It never downloads an image. If Apple has another image than last time, it says `Look at this`. The answers are kept in `answers/apple-*.json`.
6. It raises `sequence` if something has changed, and reads the result with `Catalogue::parse`. Only then it writes the file.

It never looks for new versions. A person chooses them by rule S2 (official release, then a pinned Dortania build with a reason, then a file at a fixed commit) and writes the fixed tag or the whole commit into `sources.json`.

`from` in `sources.json` is one of these:

```text
release    { repo, tag, asset }         a file of a release
commit     { repo, commit, path }       a file of the repository, also a zip
dortania   { product, commit, asset }   a build of dortania/build-repo, the notes must say why
```

The tool doesn't read Dortania's lists. `read_dortania` can, and it helps to find the commit.

An entry with `"state": "notMeasured"` is not downloaded and not in the catalogue. To add one: look into the archive, name its files in `take`, remove the state, and run the tool.

A new kext in `kexts.json` needs an entry here. If there is no good source, its name and the reason go into the list `NO_SOURCE` in `tools/catalogue/tests/real.rs`.

Tests: `cargo test -p hackbook-catalogue-tool`. Those with the real files say `SKIPPED` if the downloads are not in `target/hackbook-data` (or in the folder that `HACKBOOK_DATA` names).

### Still done by a person

- Review old and new versions. `mayMirror` stays `false` unless a person has reviewed the licence.
- Make the sound table again after a new version of `applealc`: `engine/data/convert.py --apple-alc`, with the source at the commit of the new tag. A test compares the table with the real kext.
- Change `config/data/amd_patches.json` together with the commit of `amd-vanilla`. It is for one exact file.
- Before publication, build the set of test PCs and run every check, `ocvalidate` included.
- Sign the exact bytes of the file with Ed25519, offline. The app holds a current and a spare public key. Don't use the key for app updates. Publish `<name>` and the raw 64 bytes of the signature.
- Once a week: check that every address still answers, and that Apple still has the same images (rule R9, see below).

To withdraw a file, put its hash in `revokedSha256` and publish a new catalogue without it. The app keeps every revoked hash that it has ever seen in an accepted catalogue, in its own file `catalogue/revoked.json`, also after a restart. New users only know the list of the newest catalogue, so never remove a hash from it. A file whose hash was revoked once can't be offered again.

## macOS from Apple

The nine questions in `sources.json` are those of `Utilities/macrecovery/recovery_urls.txt` in OpenCorePkg 1.0.8 (BSD 3-Clause, `LICENSE-OpenCorePkg.txt`). A test compares them with the file in the pinned download. Apple's public key in `src/recovery/key.rs` is from `macrecovery.py` there, and a test compares it too.

What Apple answered on 22 December 2026. The signature of every list was valid.

| Asked for | Product | Size of the image in bytes |
|---|---|---|
| High Sierra | 091-63921 | 486,219,126 |
| Mojave | 041-94410 | 480,292,242 |
| Catalina | 2Z694-25616 | 498,626,206 |
| Big Sur | 694-35959 | 668,153,735 |
| Monterey | 694-54378 | 653,691,436 |
| Ventura | 042-01871 | 706,568,592 |
| Sonoma | 696-08090 | 789,568,598 |
| Sequoia | 696-28424 | 884,317,790 |
| Tahoe | 140-93589 | 960,530,321 |

What we know about Apple's servers since then:

- `osrecovery.apple.com` takes both requests over `https`. The list and the image come from `oscdn.apple.com` over plain `http`, as in macrecovery. Only the signature makes that safe.
- `oscdn.apple.com` can continue a download with `Range`.
- `AH` and `CH` look like a SHA-256. `CH` is neither the hash of the list nor of its signed part, and for Sequoia `AH` is not the hash of the image. The app doesn't use them.

**Which macOS is inside?** The answer doesn't say. It has product numbers and addresses only. `boards.json` of OpenCore names the newest macOS for a board, and a test compares its first number with the seven rows without a product code. That is a hint, not a proof: it says 15.8 for the Sequoia board, and the image of Sequoia holds **15.4.1 (24E263)**. We read that in its `SystemVersion.plist`. It is the only image that anybody here has downloaded and looked into. For the other eight, only the question is known.

So the app says "requested". It also compares the hash of the list with `seen`. If Apple has another image than the one in the catalogue, `is_known` is false, and the app has to show `fetch.appleOtherImage`.

Every week: `cargo test -p hackbook-fetch --test apple -- --ignored what_apple`. It fails if Apple has another image than the catalogue. Then delete the answer in `answers`, find out which version the new image has, and run the tool.

## Choices that need a reason

| Download | Why this one |
|---|---|
| `realtekrtl8111` 2.4.2 | Not the newest. Its author tells people with AMD processors to stay on it, and says that AppleVTD is the only difference to 2.5.0. Hackbook leaves AppleVTD off, so every PC gets 2.4.2. Needs macOS 10.14 |
| `realtekrtl8111-high-sierra` 2.2.2 | The author's last release before 2.3.0, which needs macOS 10.14. Its changelog asks for 10.12 or newer. It names only 10EC-8168 and 1186-8168, not the other two devices of 2.4.2 |
| `intelbluetoothfirmware`, commit a414375 | A build of Dortania. In the newest release, 2.4.0, IntelBTPatcher stays off on macOS 15 and 26 |
| `voodooi2c-gen11`, commit 2134ba8 | A build of Dortania. The newest release, 2.9.1, does not know the I2C controllers of Intel's 11th to 14th generation. Only PCs with one of them get it, by comparing the `pciMatches` of both. Its files are called `VoodooI2C-Gen11.kext` and `VoodooI2CHID-Gen11.kext`, because `voodooi2c` has the same names. When there is a newer release, `voodooi2c` takes it and this entry goes away |
| `realtekbluetoothfirmware` 1.0.2 | It does not take the chip 0BDA-A728 yet. With the next release, take FIX-39 out of `data/corrections.json` and run `data/convert.py` |
| `voodoormi` | Its archive brings VoodooSMBus 3.0, which RMISMBus needs. It is called `VoodooSMBus-RMI.kext` here, because `voodoosmbus` 2.2 has the same name |
| `applemcereporterdisabler` | The first source is an attachment without a fixed address. OpenCore Legacy Patcher by Dortania has the same file, byte by byte |
| `appleigb` | Its author publishes this version only as a DEBUG build |
| `hfspluslegacy` | The same commit as `hfsplus`. A newer file under this name exists since August 2025 |
| `apfs-aligned` | Apple's driver from macOS 15.5, out of Acidanthera's own repository. Only for the alternative V-08 |
| `opencore-debug` | The same release of OpenCore, built to write every step into a log. Files for the installer drive use it, because the other build writes only mistakes. Files for the PC's own drive use `opencore` |
| `simplehda` | Holds parts made by Apple, and its author has not checked sound on a real PC. Only for people who switch it on. The project owner decides if it stays |

## Still missing

| What | Who or what is needed |
|---|---|
| `realtekrtl8100`, for old network chips with 100 Mbit/s | Its author closed the project without a release. The copy that the reference uses can't be compared with an original. We need a file from the author, or our own build of the source |
| Permission or licence for USBToolBox, AMD_Vanilla, SimpleHDA, AppleIGC, AppleIGB, AppleMCEReporterDisabler and the network drivers by Mieze; review of NootedRed and NootRX | Project owner (00, B14; 07, section 5.3) |
| Signing keys, and the package for Ed25519 | Project owner |
| The address where new catalogues are published | Project owner |
