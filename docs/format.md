# Formats and publishing

What the files of this repository and of its releases look like, for whoever changes the tool, the
website or the store in the firmware. The programs `ember-app` and `ember-sign` (in `tool/`) are the only
implementation.

## Overview

- `apps/<ID>/` is exactly the folder that goes on a handheld's memory card. `apps/<ID>.toml` beside it
  is the store file. `store.toml` holds the maintainers, blocked versions and retired ids.
- Each publish makes one immutable GitHub release, `catalog-<n>`. It holds the new packages, the new
  screenshots and the complete signed catalog. Older files stay in the release that first held them,
  and the catalog names that release.
- Readers trust the signature of the catalog, never the server.

```text
apps/<ID>/              APP.CFG, MAIN.LUA, *.LUA, LICENSE, assets: exactly the card folder
apps/<ID>.toml          store file
store.toml              maintainers, blocked versions, retired ids
keys/catalog.pub        the public key: 64 lowercase hex digits and a line feed
tool/                   a Cargo workspace: ember-app, ember-sign and the library they share
```

## App folder

The rules of the handheld decide: `em_appkit::package::Package::build` with all permissions served. On
top of them:

- Regular files only: no symbolic links, no subfolders, uppercase names, at most 64 files.
- Every file except `APP.CFG` and `*.LUA` is an asset. The base of its name passes `AppId::new`, and an
  extension is 1 to 3 characters `A-Z`, `0-9`, `_`, `-`. Assets have at most 1,048,576 bytes together.
- `LICENSE` is required: UTF-8, not empty. It goes into the package as an asset.
- `version` is `major.minor` or `major.minor.patch`: each a number from 0 to 9999 without leading
  zeros, and at most 12 characters in all, as the handheld allows. Versions are compared as numbers; a
  missing patch is 0.
- Two apps may not have the same name, ignoring case.
- An id or the base of a file name is not one that Windows reserves: `CON`, `PRN`, `AUX`, `NUL`, `COM1` to
  `COM9`, `LPT1` to `LPT9`.

## Store file `apps/<ID>.toml`

Unknown keys are errors.

```toml
author = "Jane Doe"
owners = ["janedoe"]
summary = "The classic snake game."
description = """
Steer with the trackball. The best score is kept."""
category = "games"
license = "MIT"
handhelds = ["lilygo-tdeck"]
screenshots = ["wait 500", "shot 1", "right 2", "wait 1000", "shot 2"]
```

| Field | Limit |
|---|---|
| `author` | 1 to 40 characters |
| `owners` | 1 to 5 GitHub logins, compared without case; never copied into the catalog |
| `summary` | 1 to 80 characters, one line |
| `description` | 1 to 1000 characters; line feeds allowed |
| `category` | `games`, `messages`, `tools` or `other` |
| `license` | One SPDX id that is OSI approved |
| `handhelds` | Only `lilygo-tdeck` for now |
| `screenshots` | 1 to 100 steps of the simulator (`em_ui::sim_app::device::Step::parse`), each at most 100 bytes; `wait` at most 60000; 1 to 3 shots, named `1`, `2`, `3` in order |

Text is plain, never markup. Refused: control characters (except a line feed in `description`) and
U+200B to 200F, U+2028 to 202E, U+2060 to 206F and U+FEFF, and more than two spaces in a row. A CRLF
line end counts as a line feed. The app's name comes from `APP.CFG`.

## `store.toml`

```toml
maintainers = ["owner-login"]

[[blocked]]
id = "SNAKE"
version = "1.0"
reason = "Shows a false PIN page."   # 1 to 200 characters, one line
# code_hash = "<64 hex>"             # only to block a version of an app that is already retired

[[retired]]
id = "OLDAPP"
reason = "Withdrawn by its author."
```

A blocked version loses its approval on the handheld, and the user can allow it again. A block is
permanent: to make up for a wrong one, publish the app with a higher version. A retired id is
never given to another author, because an app's saved data belongs to its id.

## Package `<ID>-<version>.tar`

- Uncompressed ustar. Members are `APPS/<ID>/<NAME>`, ascending by bytes, with `APP.CFG` last. No
  directory entries.
- Header: mode `0000644\0`, uid and gid `0000000\0`, size 11 octal digits and NUL, mtime
  `00000000000\0`, checksum 6 octal digits, NUL and space, type `0`, magic `ustar\0`, version `00`,
  device numbers `0000000\0`; user, group, link name and prefix all NUL.
- Data is zero-padded to 512 bytes. Two zero blocks end the file, with nothing after them.
- At most 1.5 MiB. The bytes are frozen by a golden test: if they changed, every published package
  would seem to have changed.

An installer:

1. deletes the old `APP.CFG` first, then the folder's other files;
2. writes the members to the card as they arrive, and accepts only `APPS/<ID>/` and valid names;
3. holds `APP.CFG` in memory until the size and SHA-256 of the whole package match, and writes it last.
   So a broken install shows as broken and does not run.

## `catalog.json`

Compact UTF-8 JSON and one line feed, at most 1 MiB. Integers only, no null, no duplicate keys, every
key present. Shown indented here:

```json
{
  "format": 1,
  "number": 13,
  "created": "2026-12-25T10:00:00Z",
  "commit": "<40 hex>",
  "apps": [{
    "id": "SNAKE",
    "name": "Snake",
    "author": "Jane Doe",
    "summary": "The classic snake game.",
    "description": "Steer with the trackball. The best score is kept.",
    "category": "games",
    "license": "MIT",
    "handhelds": ["lilygo-tdeck"],
    "screenshots": [
      {"release": 13, "name": "SNAKE-1.png", "size": 2210, "sha256": "<64 hex>"}
    ],
    "versions": [
      {"version": "1.1", "api": 1, "permissions": ["fullscreen"], "memoryKib": 256,
       "codeHash": "<64 hex>", "published": "2026-12-25",
       "package": {"release": 13, "name": "SNAKE-1.1.tar", "size": 8704, "sha256": "<64 hex>"}},
      {"version": "1.0", "api": 1, "permissions": ["fullscreen"], "memoryKib": 256,
       "codeHash": "<64 hex>", "published": "2026-12-01",
       "package": {"release": 12, "name": "SNAKE-1.0.tar", "size": 8192, "sha256": "<64 hex>"}}
    ]
  }],
  "blocked": [{"id": "SNAKE", "version": "1.0", "codeHash": "<64 hex>", "reason": "Shows a false PIN page."}],
  "retired": [{"id": "OLDAPP", "reason": "Withdrawn by its author."}]
}
```

- `number` is 1 to 999999. `apps` and `retired` are sorted by id, `blocked` by id and then version.
  `versions` is newest first and complete.
- `codeHash` is `Package::hash()`, the hash the handheld's approval holds for.
- `permissions` has the names of `APP.CFG` in the order of the permission bits; `[]` for none.
- A screenshot is a 320 x 240 PNG of at most 256 KiB.
- A file is at `releases/download/catalog-<release>/<name>`.

A reader verifies the signature before it parses, ignores keys it does not know, refuses another
`format` and a `number` lower than the highest it has seen, takes another catalog with the same `number`
only when its `created` is later, refuses a tag that is not `catalog-` and that `number`, never installs a version whose `codeHash`
is in `blocked`, and shows the catalog's date. It takes the tag from the API's `releases/latest`, which
is not trusted, and then fetches both catalog files by that tag, so they belong together.

## `catalog.json.sig`

Ed25519 over the bytes `EMBERMESH-APPS-1`, a zero byte, and the exact bytes of `catalog.json`. The file
holds 128 lowercase hex digits and one line feed. The key is only for the catalog: it is not the
firmware's OTA key, not the manifest key, and never a node's identity.

## Succession

One function checks these rules when a catalog is packed, signed and verified:

- `number` is the previous one plus 1. The first catalog has 1. `created` is later than the previous one.
- Every earlier app is still in `apps` or is now in `retired`. Earlier retired ids stay. No id is in both.
- Earlier entries of `versions` are unchanged. At most one is added to an app, and it is higher.
- Every earlier entry of `blocked` stays, with the same id, version and `codeHash`; its reason may change. A
  new entry's `codeHash` is that of the version in `versions` of this or the previous catalog. For an app
  that the previous catalog lists as retired it comes from `code_hash`, and the summary says that no
  catalog confirmed it.
- Every new package is opened and read strictly. Its id, name, version, api, permissions, memory and code
  hash are those of its entry in the catalog.
- Every file of this release is there with the right size and hash, and nothing else is. A file of an
  older release is the same reference as in the previous catalog.

If nothing but `number`, `created` and `commit` would change, nothing is published.

## The programs

`ember-app` is for authors and for the checks. `ember-sign` only signs: it contains no simulator and no
Lua, so the signing key meets as little code as possible. Both share one library with the rules.

Run from the root of the repository. Exit 0: fine, warnings included. 1: a rule or a signature failed;
all findings are on standard error as `error[E_...] path: text`. 2: usage, I/O or an internal error.
`--previous` takes a directory with a catalog and its signature, checked against `keys/catalog.pub`
(`ember-sign` and `verify`: against `--pubkey`), or the word `none`. When the signing key was replaced,
`--previous-pubkey HEX` names the key of the previous catalog, for every command that takes `--previous`. `ember-app`
also checks that it is the key in `keys/catalog.pub` at the commit of that catalog.

| `ember-app` | What it does |
|---|---|
| `check [ID]... --previous D\|none [--summary FILE]` | All rules above. A changed package needs a version above the newest published one. New permissions are reported as a notice |
| `owners --base DIR --actor LOGIN` | Compares with a checkout of the base commit. Exit 1 unless the actor is in the base's `owners` of every changed app, or is a maintainer in the base. A new app needs the actor in its own `owners`. Changes outside `apps/` need a maintainer |
| `run ID OUT [STEP]...` | Plays one app; without steps, its screenshot steps |
| `shots OUT --previous D\|none` | Renders the screenshots as `<ID>-<k>.png`, only of apps whose package, `screenshots` or `handhelds` differ from the previous catalog or whose screenshots it lacks. So a published app that fails cannot hold up a block of another. Names each app before it starts it. Fails when an app ends with an error or a shot is missing. An app that ignores its stop aborts the program |
| `pack OUT --shots D --previous D\|none --commit SHA --created TIME [--summary FILE]` | Runs `check` and writes the files of the release. An app without new pictures keeps its previous references. Standard output is exactly `number=N` and `changed=true\|false`. It is `true` when the key was replaced, even if nothing else is new. Gives a notice when the catalog is above 768 KiB. Never runs Lua |
| `verify DIST --pubkey HEX [--previous D]` | Checks the signature, the schema, and the files of this release |

`ember-sign DIST --previous D|none --pubkey HEX --commit SHA --key-stdin` checks the files and the
succession, and that the catalog names that commit. Then it signs and verifies. It refuses a seed that
does not belong to `--pubkey`.

`ember-keygen DIR`, in the same package, makes the signing key once: a new file in a private folder
outside any Git work tree. It prints the public key and the setup commands, never the private key.

The summary is what the owner reads before a catalog is signed. It lists every difference from the
previous catalog: apps, versions, permissions, blocks, retirements, changed text and changed owners, and
the hashes of the new files. Facts from the tool come first. Text from the repository is escaped and set
apart, and characters outside ASCII are pointed out. It ends with the SHA-256 of `catalog.json`. `pack`
fails when it would be larger than 900 KiB. What an app prints is never written out raw, because a line
that starts with `::` is a command to GitHub's runner.
