# Maintaining the store

For the owner of `embermesh-rs/apps`: the setup, publishing, and what to do when something goes
wrong. The formats and commands are in [format.md](format.md).

## How publishing works

A push to `main` that touches `apps/`, `store.toml`, `tool/` or `keys/` starts the **Publish**
workflow. It packs the next catalog, writes a summary and waits for your approval. Then it signs the
catalog and publishes it as the release `catalog-<n>`. If nothing in the catalog changed, it ends
without asking. You can also start it by hand: Actions, Publish, Run workflow.

## One-time setup

Do the steps in this order. The first catalog comes last.

### 1. Make the signing key

Use a trusted Linux machine with a checkout of this repository:

```sh
(cd tool && cargo build --release --locked -p ember-sign)
tool/target/release/ember-keygen ~/em-apps-key
```

This writes the private key to `~/em-apps-key/em-apps-catalog-key.hex` as 64 hex digits (mode 600, in a
directory of mode 700). The directory must be outside any Git work tree, and an existing key is never
overwritten. The program prints the public key and the commands of steps 2 to 4 with it filled in. Do
the steps in order: the secret needs the environment of step 4.

This must be a new key, used only for the catalog. Never use the OTA key or the manifest key, and
never use it as a node's identity. See
[OTA signing](https://github.com/embermesh-rs/embermesh/blob/dev/docs/ota.md#signing-releases) for
those keys.

Make an offline backup of the file now. A lost key cannot be replaced easily (see
[below](#lost-or-stolen-key)). Never print it, commit it or paste it anywhere.
Once the secret is set (step 4) and you have read the backup back, delete the file on this machine.

### 2. Commit the public key

In the root of this repository, put the public key in `keys/catalog.pub`: 64 lowercase hex digits and one line
feed.

```sh
mkdir -p keys
printf '%s\n' <public key> > keys/catalog.pub
```

Commit it and push it to `main`. Publish runs, says that there is no catalog yet, and does nothing.

### 3. Set the repository variable

Settings, Secrets and variables, Actions, **Variables**: a repository variable `EM_APPS_PUBKEY` with
the same 64 digits. It must not be an environment variable.

```sh
gh variable set EM_APPS_PUBKEY --repo embermesh-rs/apps --body <public key>
```

### 4. Make the environment `catalog`

Settings, Environments, New environment, named `catalog`:

| Setting | Value |
|---|---|
| Required reviewers | You |
| Prevent self-review | Off, or you cannot approve your own runs |
| Deployment branches and tags | Selected branches, only `main` |
| Allow administrators to bypass configured protection rules | Off |

Save the rules. Then add the secret to **this environment**, not to the repository:

```sh
gh secret set EM_APPS_SIGNING_KEY --repo embermesh-rs/apps --env catalog \
  < ~/em-apps-key/em-apps-catalog-key.hex
```

The workflow checks that the environment has a reviewer, allows only `main` and has no administrator
bypass.

### 5. Protect `main`

Add a ruleset or branch rule for `main`:

- require a pull request before merging;
- require the status check `check`. Do not require `owners`, so that you can overrule it;
- block force pushes and deletion.
- allow squash merging only (Settings, General, Pull Requests). Then every commit on `main` is one you
  looked at, and no commit inside a pull request can hold another `keys/catalog.pub`.

If GitHub does not offer `check`, open a pull request first so that it runs once.

`.github/CODEOWNERS` names you for all files. If you also turn on "Require review from Code Owners",
remember that GitHub does not let you approve your own pull request.

### 6. Turn on immutable releases

Settings, General, Releases: turn on release immutability. Do it before the first publish. The
workflow only warns when a published release is not immutable.

### 7. Publish the first catalog

Actions, Publish, Run workflow, branch `main`, tick **first**. Read the summary (next section) and
approve. The result is the release `catalog-1`.

`first` works only once. It is refused when any `catalog-*` release, draft or tag exists.

## Before you approve

Open the run. The summary of the job **Pack the catalog** lists what differs from the last catalog.
Approve with "Review deployments", or reject.

Read, in this order:

1. **The bold lines.** A replaced key, changed maintainers, new permissions, changed owners, blocks, retirements, characters outside ASCII
   (letters that look like others), and **Not compared** (changed owners and screenshot steps could
   not be seen).
2. **Apps, versions and text.** Every one should be a change you merged. The part "From the
   repository" is written by authors, not by the tool.
3. **The pictures.** Download the artifact `screenshots`, if there is one.
4. **The code.** The summary names the commit of the last catalog and of this one. Compare them:

   ```sh
   git diff <last commit> <this commit>
   ```

   The summary does not list changes to `tool/` or `.github/`. Read them with extra care, `tool/Cargo.lock`
   included. A hostile dependency of `ember-sign` could steal the key, and one of `ember-app` could
   alter a package before it is signed.

For the first catalog, read all apps.

Do not merge anything while a run waits for you. The sign job stops unless `main` is still at the
run's commit. After a merge that does not start Publish by itself, such as a change to docs, start a
new run by hand.

After you approve, keep the number and the SHA-256 of `catalog.json` from the summary somewhere outside
GitHub. GitHub deletes old runs, and you need the hash if you ever replace the key.

GitHub waits 30 days for an approval.

## Block a version

A block takes away the approval of one version. **It is permanent.** To make up for a wrong block,
publish the app with a higher version.

No released firmware reads the catalog yet. Until one does, a block changes nothing on a device. Warn
users in another way, and remove or fix the files in `apps/`, which people copy by hand.

1. Reject any Publish run that waits for approval. A new run cannot start while it waits.
2. In a pull request, add to `store.toml`:

   ```toml
   [[blocked]]
   id = "SNAKE"
   version = "1.0"
   reason = "Shows a false PIN page."
   ```

   The reason is one line of 1 to 200 characters. Users can see it.
3. Merge, read the summary and approve. Look for "**blocked now, for good**".

The version must be in a published catalog, or be published by this one. For an app that is
already retired, also give `code_hash`: take `codeHash` of that version from the `catalog.json` of an
older release. The summary then says that no catalog confirmed the hash. Compare it with the older
release before you approve: a wrong hash is as permanent as the block, and the version could never be
blocked again. Every block stays in
`store.toml` for good; only its reason may change. To fix the app, publish a higher version, in the
same pull request or later.

If another app on `main` breaks a rule, the run fails. Fix or revert that app first.

## Retire an app

Retiring removes an app from the store. The id is never given out again. It does not remove the app
from a memory card, and it does not block it: add a block too if the app is harmful
(in the same pull request it needs no `code_hash`).

In one pull request:

1. Delete `apps/<ID>/` and `apps/<ID>.toml`.
2. Add to `store.toml`:

   ```toml
   [[retired]]
   id = "OLDAPP"
   reason = "Withdrawn by its author."
   ```

An app that was never published can simply be deleted. The packages of a retired app stay in the old
releases.

## When a run fails

Read the error of the failed job. A pull request can change its own checks, so Publish checks
everything again.

| Message or state | What to do |
|---|---|
| "there is no catalog yet" | A notice. Run the workflow with **first** when you are ready |
| A rule error, `error[E_...]` | Fix it in a pull request. The merge starts a new run |
| "main is at ..., and this run is for ..." | Start a new run on `main`, without **first** |
| "the secret EM_APPS_SIGNING_KEY is missing" | Add it to the environment, then re-run the failed jobs |
| "GitHub did not list ..." or "did not compare ..." | Run it again |
| "a release of catalog-n exists already" and it is a draft | Delete the draft by hand, then re-run the failed jobs |
| "the newest published catalog is n, so n is not the next one" when you run a job again | GitHub published it, but the answer was lost. Compare the SHA-256 of its `catalog.json` with the summary, and see that it is immutable and that its tag is at the run's commit. Then nothing is left to do. If something differs, approve nothing until you know who published it |
| `N_SIZE`, "**`catalog.json` has ... bytes**" | Above 1 MiB nothing can be published, blocks included. Raise the limit in the tool (readers have it too), or retire old apps, long before that |
| "the draft ... does not hold exactly the files" | Delete the draft, then re-run the failed jobs |
| "a catalog release, draft or tag exists" on the first run | Delete a draft that a failed first run left. If a release is **published**, run without **first** |
| "catalog-n is not immutable" (warning) | Turn on immutable releases. The catalog is published |
| "catalog-n is published, but its tag ..." | Do not delete it. Find out who or what made the tag |
| "this runner cannot run a command without a network" | Nothing was signed. The runner image changed: fix `.github/scripts/offline.sh` |

Only a draft may be deleted. If re-running does not work, start a new run.

## Never delete a catalog release

A catalog names the release that holds each file, so old releases hold packages and pictures that the
newest catalog still uses. Deleting the newest one is worse: the next run would reuse its number, and
GitHub does not let the tag name of an immutable release be used again.

Readers take the catalog from the release marked **latest**. Do not mark another release as latest,
and do not publish other releases here as latest.

## Legal takedown

Act on a demand in this order. Get legal advice if you are unsure.

1. Reject any waiting run.
2. Retire the app (and block it if it is harmful), and publish. The next catalog no longer offers it.
   The catalog keeps the id and the reason, so write the reason with care.
3. The files are still in the older releases and in the Git history. If that is enough, stop here.

If a file must go, GitHub does not let you remove one from an immutable release. You would have to
delete the whole release, against the rule above. Before that:

- Make sure it is not the newest release. The retirement in step 2 makes a newer one.
- Look in `catalog.json` for other apps with files in that release (`"release": <n>`). Their downloads
  would break. Publish each with a higher version first. A screenshot that did not change stays in its
  old release, so change the picture too.

Older versions of those apps stay listed, and their downloads fail. Git history needs its own cleanup.

## Lost or stolen key

**Stolen:**

1. Reject waiting runs, delete the secret `EM_APPS_SIGNING_KEY` and disable the Publish workflow.
2. Look for releases that you did not approve. Find out how the key got out, and secure your account.
3. Replace the key.

**Lost:** published catalogs stay valid, but you cannot publish anything, blocks included, until the
key is replaced.

**Replacing the key.** Before the first catalog, repeat setup steps 1 to 4. After it:

1. Reject waiting runs. Note the old public key from `keys/catalog.pub`.
2. Make the new key (setup step 1) in another directory. Replace the variable `EM_APPS_PUBKEY` and
   the secret `EM_APPS_SIGNING_KEY`.
3. Commit the new `keys/catalog.pub` in a pull request and merge it. The run that the merge starts
   fails with `E_SIGNATURE`, because the last catalog has the old signature.
4. Actions, Publish, Run workflow, without **first**, and with the old public key as
   **previous_pubkey**. Turn the workflow on again first if you disabled it.
5. The summary says "**the signing key was replaced**" and gives the SHA-256 of the last
   `catalog.json`. Compare it with the one you kept from the last run that you approved. Approve only
   if they are the same. Later runs need nothing special.

The run takes over the versions of the newest release. If you did not approve that release, do not
publish: the tool has to be changed first, so that it continues from the last good catalog with a higher
number.

Every reader of the catalog must pin the new public key before it accepts the new catalog. For a
handheld that means a firmware update.
