# EmberMesh Apps

Lua apps for EmberMesh handhelds. The first handheld is the LilyGo T-Deck.

**Status:** the signed catalog is published in the
[releases](https://github.com/embermesh-rs/apps/releases/latest). `appstore.embermesh.dev` is planned, not
live. Until then, copy a folder from [`apps/`](apps) into `APPS` on the T-Deck's memory card.

## Use an app

Copy the whole folder, for example `apps/SNAKE` to `APPS/SNAKE` on the card. The T-Deck asks you to
allow the app before it opens it. The guide
[Lua apps on the T-Deck](https://github.com/embermesh-rs/embermesh/blob/dev/docs/guides/lua-apps.md)
explains the card, the permissions and how to close an app. The T-Deck firmware is marked Untested,
and apps are new in it. Expect bugs.

| Folder | App | Asks for |
|---|---|---|
| `apps/SNAKE` | Snake, a game | The whole screen |
| `apps/NOTES` | Notes, a list of short texts | Nothing |
| `apps/REPLY` | Quick replies to messages | To read messages and to offer messages |

## What you can trust

A maintainer reads an app before it is merged. That is a review, not proof that the app is harmless.
It is not a security audit.

- An app cannot send a message by itself. It can ask, and you press Send.
- An app with the whole screen can imitate a screen of the T-Deck. Never type a passphrase or PIN
  into an app.
- An app that may read messages and offer messages can hide something it read in a message it offers.
- The approval on the T-Deck covers `APP.CFG` and the `.LUA` files. It does not cover pictures and
  other data files.
- The signed catalog says that the files are the ones this repository published. It does not say that they
  are safe.

The full list is in
[What an app can never do](https://github.com/embermesh-rs/embermesh/blob/dev/docs/guides/lua-apps.md#what-an-app-can-never-do).

## Add an app

You need Git, Rust through [rustup](https://rustup.rs) and a C compiler. You do not need a T-Deck.
The repository's checks run on Linux.

Fork this repository, clone your fork and make a branch. Build the tool once:

```sh
cd tool
cargo build --release
cd ..
```

Run all other commands from the root of the repository.

### 1. Write the app

Make the folder `apps/<ID>/` with `APP.CFG` and `MAIN.LUA`. The id is 1 to 8 of `A-Z`, `0-9`, `_`
and `-`, and starts with a letter or digit. It must be new: not used and not retired.

The steps below use `HELLO`. Its two files are in
[Write your first app](https://github.com/embermesh-rs/embermesh/blob/dev/docs/guides/lua-apps.md#write-your-first-app).
All functions and limits are in
[the description for developers](https://github.com/embermesh-rs/embermesh/blob/dev/docs/develop/lua-apps.md).

The folder is exactly what goes on the card. The store is stricter than the card:

- file names are uppercase, there are no subfolders, and there are at most 64 files;
- the app's name must differ from all others, ignoring case;
- `version` in `APP.CFG` is `major.minor` or `major.minor.patch`.

The sizes and the other rules are in [docs/format.md](docs/format.md#app-folder).

### 2. Add the licence

Put the full text of your app's licence in `apps/HELLO/LICENSE`. The file is required.

### 3. Add the store file

`apps/HELLO.toml`, beside the folder, not in it:

```toml
author = "Jane Doe"
owners = ["janedoe"]
summary = "Counts clicks of the trackball."
description = """
Press the trackball to count. The number is kept on the memory card."""
category = "tools"
license = "MIT"
handhelds = ["lilygo-tdeck"]
screenshots = ["wait 1500", "shot 1", "click", "click", "shot 2"]
```

- `owners` are GitHub logins. Put your own there: they may change the app later.
- `category` is `games`, `messages`, `tools` or `other`.
- `license` is one SPDX id of a licence that OSI approves, such as `MIT`, `Apache-2.0` or
  `GPL-3.0-only`. It names the licence in your `LICENSE` file.
- `screenshots` are steps for the simulator. There are 1 to 3 pictures, named `1`, `2`, `3`.

The limits of each field are in [docs/format.md](docs/format.md#store-file-appsidtoml). The steps are
listed in
[Run an app on a PC](https://github.com/embermesh-rs/embermesh/blob/dev/docs/develop/lua-apps.md#run-an-app-on-a-pc).

### 4. Run it

```sh
tool/target/release/ember-app run HELLO out/HELLO
```

This plays the `screenshots` steps and writes `1.png`, `2.png` and `end.png` to `out/HELLO`. `2.png`
should show "Clicks: 2". You can also give your own steps after the folder:

```sh
tool/target/release/ember-app run HELLO out/HELLO click click click "shot three"
```

### 5. Render the store pictures

First get the newest catalog and the commit it was made from. This step and the next compare with them:

```sh
git fetch https://github.com/embermesh-rs/apps main
rm -rf out/previous && mkdir -p out/previous
latest=$(curl -fsSL -o /dev/null -w '%{url_effective}' \
  https://github.com/embermesh-rs/apps/releases/latest)
for file in catalog.json catalog.json.sig; do
  curl -fsSL -o "out/previous/$file" \
    "https://github.com/embermesh-rs/apps/releases/download/${latest##*/}/$file"
done
```

If a download fails, run all of it again. Then render:

```sh
tool/target/release/ember-app shots shots --previous out/previous
```

This writes pictures to `shots/`, yours as `HELLO-1.png` and `HELLO-2.png`. Look at them. Do not commit
them. An app gets new pictures if it is new or if its files, `handhelds` or `screenshots` changed. A
change to its texts alone gives none.

### 6. Check

```sh
tool/target/release/ember-app check --previous out/previous
```

Exit code 0 means that all rules pass. Each error is one line that starts with `error[E_...]`.

`E_SIGNATURE` can mean that the catalog's key was just replaced and no catalog is signed with the new key
yet. Until there is one, give the old key to `shots` and `check` with `--previous-pubkey`. It is in the
history of `keys/catalog.pub`.

### 7. Open a pull request

Commit `apps/HELLO/` and `apps/HELLO.toml`, and nothing else. Open a pull request against `main`. Two
checks run:

| Check | What it does |
|---|---|
| `check` | Tests the tool, checks all apps and renders pictures. The pictures are attached to the run |
| `owners` | Whether you are an owner of the apps you change. For a new app, your login must be in its `owners` |

Merging does not publish. A maintainer approves each catalog separately.

## What a reviewer looks at

- **The code.** The reviewer reads all of it. Keep it plain and readable.
- **Permissions.** Ask only for what the app uses.
- **Messages.** An app that asks for both `messages.read` and `messages.send` gets a closer look.
- **Names and artwork.** No names, logos, pictures or other material that belong to others, unless
  their licence allows it.
- **The store page.** The text and pictures say what the app does.

## Update an app

1. Change the files.
2. Raise `version` in `APP.CFG` if anything in `apps/<ID>/` changed, a data file or `LICENSE`
   included. A change to `apps/<ID>.toml` alone needs no new version.
3. Run, render and check as above, with the newest catalog, and open a pull request.

Only the app's owners or a maintainer may change it. A new permission is pointed out to the
maintainer. On the T-Deck, a change to `APP.CFG` or a `.LUA` file makes the app ask to be allowed
again.

To withdraw an app, ask a maintainer to retire it. Its id is never given to anyone else.

## Licence

The repository, with its tool, is under the [MIT licence](LICENSE). Each app has its own licence, in
`apps/<ID>/LICENSE`.

## More

- [docs/format.md](docs/format.md): file formats, rules and commands.
- [docs/maintaining.md](docs/maintaining.md): setup, publishing, blocking and incidents.
