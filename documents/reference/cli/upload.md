[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu upload`: send files and folders to Amazon S3, leaving the local copy in place.

# kaseifu upload

Status: **implemented** (`src/main.rs::handle_upload`, `src/upload/plan.rs`,
`src/upload/s3.rs`).

```bash
kaseifu upload [OPTIONS] --to <URL> <PATH>...
```

Copies files and folders to Amazon S3. Nothing is classified, no key is read
from kaseifu's own configuration, and the local files stay where they are. Dry
run by default.

This is the only command that sends file bytes off the machine. The dry run is
the confirmation: it reads no credential, builds no client and sends nothing.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<PATH>...` | yes, one or more | Each path is a regular file or a folder. |
| `--to <URL>` | yes | `s3://<bucket>[/<prefix>]`. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--to <URL>` | `s3://<bucket>[/<prefix>]` | (required) | Bucket and optional key prefix. Taken as written: no `~` expansion, no percent-decoding. |
| `--execute` | flag | off | Send the files. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--overwrite` | flag | off | Replace an object that already exists. |
| `--region <REGION>` | string | (none) | `--region` > `AWS_REGION` > `AWS_DEFAULT_REGION` > the region the AWS SDK resolves from the selected profile in `~/.aws/config`; with none of them, an execute run stops before the first transfer. |
| `--endpoint-url <URL>` | URL | (none) | Send to another endpoint, for a stand-in or an S3-compatible service. The bucket then goes in the path, not in the host name. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu upload ~/Pictures/2024 --to s3://bkt/backup            # dry run
kaseifu upload ~/Pictures/2024 --to s3://bkt/backup --execute  # send it
kaseifu upload ~/Desktop/a.pdf ~/Desktop/b.pdf --to s3://bkt   # several paths, bucket root
kaseifu upload ~/Pictures/2024 --to s3://bkt/backup --execute --overwrite
AWS_PROFILE=work kaseifu upload ./export --to s3://bkt/export --execute
```

## The key rule

One rule, and only one: `<prefix>/<relative path under the path you gave>`.

- A file keeps its own name: `upload a.png --to s3://bkt/pre` is `pre/a.png`.
- A folder keeps its own name and everything below it:
  `upload ~/Pictures/2024 --to s3://bkt/backup` is `backup/2024/a.png` and
  `backup/2024/sub/b.png`.
- `<prefix>` left out puts the key at the bucket root.
- Separators are `/`. A key with a `..` segment is refused while planning.
- No date, hash or content classification is added. That belongs to a future
  storage rule, not to this command.
- The walk is sorted by file name, so the same tree always produces the same
  plan and the same output.
- Two paths of one run that land on the same key (the same folder twice, or a
  file whose name the folder already sends) stop the run **before any
  transfer**: the whole run is refused, not just the second path.

## What is sent, and what is not

| Path | Reported as | Why |
|---|---|---|
| A regular file | `planned` / `uploaded` | The unit of work. |
| A folder | its files, recursively | The folder's own name stays in the key. |
| A symbolic link | `skipped` | A link is never followed: its target is not what the owner named. |
| A socket, device or other non-file | `skipped` | Not a regular file. |
| A folder with nothing to send | `empty` | S3 has no directories; no placeholder object is invented. |
| A file over 5 GiB | `failed` | One `PUT` per file; multipart upload is not implemented. The other files still go. |

`skipped` and `empty` are not failures. `failed` is, and the run exits 1.

## Overwriting

An existing object is never replaced by default. Each file is sent with
`If-None-Match: *`, so a key that is already there answers 412, that one item is
`failed` with the reason, and the other files still go.

`--overwrite` sends the same file unconditionally and replaces the object. That
cannot be undone, which is why it is opt-in: an upload is a copy, but a
replacement destroys what was in the bucket.

An S3-compatible service that refuses the conditional header answers 400 or 501.
That answer is shown as it came, with the `--overwrite` hint.

## Credentials and the region

Credentials come from the AWS default chain, which `aws-config` owns:
environment variables, `~/.aws/credentials` through `AWS_PROFILE`, SSO, an
instance or container role, `credential_process`. kaseifu never accepts a secret
as a flag, never prints one and never writes one to a file, and it does not
re-implement the search itself. When the chain finds nothing, the SDK's reason is
shown with one line naming what to set (`AWS_ACCESS_KEY_ID` and
`AWS_SECRET_ACCESS_KEY`, `AWS_PROFILE`, or `aws configure`), and no transfer
starts.

The region is `--region`, else `AWS_REGION`, else `AWS_DEFAULT_REGION`. With none
of them the AWS SDK resolves the region of the selected profile (through
`AWS_PROFILE`, SSO or a role) when a transfer starts, so the dry run prints no
region in that case and an execute run prints the one it used. None of this
reads a credential.

## Output

Text, one line per file, then the result:

```text
destination: s3://bkt/backup
region: us-east-1
mode: dry run (nothing is sent; pass --execute to upload)
upload: /Users/me/Pictures/2024/a.png -> s3://bkt/backup/2024/a.png (30211 bytes, image/png)
skipped: /Users/me/Pictures/2024/link.png (symbolic link)
empty: /Users/me/Pictures/2024/nothing (nothing to send; S3 has no directories)
result: 1 files planned (nothing is sent), 30211 bytes; 0 failed, 1 skipped, 1 empty, dry run
note: the local files are unchanged, and undo never deletes an uploaded object
```

After `--execute` the file lines are the same and a sent file adds its ETag
(`etag: <value>`); a failed file is `failed: <path> -> <url> (<bytes> bytes):
<reason>`; and the result line counts what was uploaded.

JSON (`--format json`) is one `upload` document. The item keys are add-only:

| Key | Content |
|---|---|
| `path` | The local path. |
| `bucket` | The bucket. |
| `key` | The object key, `null` for a skipped path and for an empty folder. |
| `bytes` | The file's size, `null` when it has none. |
| `content_type` | The type the transfer states, inferred from the extension (`application/octet-stream` when the table does not name it). |
| `etag` | The ETag the endpoint answered, `null` before or without a transfer. |
| `status` | `planned`, `uploaded`, `failed`, `skipped` or `empty`. |
| `error` | The reason an item failed or was skipped. |

The document also carries `destination`, `prefix`, `region`, `endpoint_url`,
`executed`, `overwrite`, `files`, `bytes`, `failed`, `skipped`, `empty` and a
run-level `error` (no region, no credentials).

## Exit codes

| Code | When |
|---|---|
| 0 | Every path was planned (dry run) or sent, with at most skipped paths and empty folders. |
| 1 | Any item failed, including a duplicate key or a missing path caught while planning, and any run that could not start (no region, no credentials, no bucket). |
| 2 | Usage error: unknown flag, missing `--to`, no paths, or `--execute` together with `--dry-run`. |

## Nothing is journaled, and `undo` never reaches the bucket

`upload` writes no row to the journal: nothing local changed, so there is
nothing to reverse. `kaseifu undo` after an upload reports `nothing left to
undo`.

**`undo` never deletes a remote object.** Deleting from a bucket cannot be undone
and is not what the journal describes, so it is not part of this command either.
Removing what was uploaded is a manual step in the bucket or with the tool the
owner uses for it.

## Constraints

| Refused before any transfer | Reason |
|---|---|
| A `--to` value that is not a URL | The destination must be `s3://<bucket>[/<prefix>]`. |
| A scheme other than `s3` (`gs://`, `https://`, a local path) | Not implemented yet; a second provider is a separate change. |
| A destination with no bucket name | Nothing to send to. |
| A key with a `..` segment | A key is not a filesystem path. |
| A path that does not exist | The plan names it and stops; nothing is sent. |
| Two paths on one key | The duplicate is refused while planning, not halfway through. |
| No region, with `--execute` | The reason names `--region` and the environment variables. |
| No credentials, with `--execute` | The SDK's reason plus one line of guidance. |
| A bucket that does not exist | The service's `NoSuchBucket` answer is shown as it came. kaseifu does not create buckets and does not suggest creating one. |

Not implemented, on purpose: any provider other than S3, storage rules (dates,
hashes, content), multipart upload, resuming an interrupted transfer, deleting
or moving the local copy after a send, `undo` for remote objects, `watch`
integration, bucket creation, object tags, storage classes, a `--content-type`
override, and storing the AWS key in the macOS Keychain.
