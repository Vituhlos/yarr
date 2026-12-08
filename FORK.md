# About this fork

A fork of [dinglebear-ai/yarr](https://github.com/dinglebear-ai/yarr) that carries a few local changes.
It is not an independent alternative: the goal is to stay as close to upstream as possible.
Licensed AGPL-3.0-only like upstream (see `LICENSE`, `LICENSING.md`); authorship is unchanged.

## Changes against upstream (modified since 2026-11-29)

Base: upstream commit `15a599b` (2.2.2 line). Each change is its own commit.

| Change | Why |
|---|---|
| `/Plugins` allowed for Jellyfin | read and edit plugin configuration |
| `YARR_MCP_SESSIONS` (opt-in) | lets clients without 2026-07-28 support confirm destructive calls |
| Confirmation for destructive `GET`/`POST`/`PUT` calls | every `DELETE` already asks; see `src/safety.rs` |
| Experimental Sonarr API v5 (`YARR_<NAME>_API_VERSION`, default v3) | tested against real Sonarr 4 and 5, see `tests/compat/sonarr/` |
| Upstream dependency security fix cherry-picked | clears the advisories open on the base commit |
| Seerr 3.5.2 operations for the `overseerr` service | the base tables described the old Overseerr API |
| Temporary audit exception RUSTSEC-2026-0620 (stable builds only) | see `deny.toml` and issue 14; review by 2027-01-31 |
| `.github/workflows/fork.yml`, `.github/fork-smoke.sh`, this file | fork CI and image |

## Branches

- `custom` (default): upstream base plus the changes above.
- `main`: untouched mirror of upstream (`gh repo sync <owner>/yarr`).

## Releasing an image

Tag a green commit on `custom` as `fork-<upstream version>-<n>` and push the tag. CI tests, audits,
builds and publishes `ghcr.io/vituhlos/yarr:<tag>` once. Tags are never reused; there is no `latest`.
Roll back by pointing the deployment at the previous tag. The image labels carry the source commit.

## Updating from upstream

The lightweight `Upstream Watch` workflow runs weekly and opens an issue when upstream publishes a release. It never starts CI or a Docker build. Then:

1. `git fetch upstream --tags`, branch from `custom`, `git merge <release tag>`.
2. Resolve conflicts, keeping the rules in `src/safety.rs`: every `DELETE` asks for confirmation.
3. Write the new tag into `.github/upstream-base`, open a pull request against `custom`
   (use `gh pr create --repo <owner>/yarr`, the default targets upstream).
4. After CI passes, try the image next to production before switching. Nothing deploys by itself.

Changes meant for upstream live in `upstream/*` branches based on upstream `main`, one topic each; test one
with `gh workflow run fork.yml --repo <owner>/yarr -f ref=<branch>`. Nothing is sent upstream without a decision.

### Fork workflow policy

- `Fork CI`: code changes in ready pull requests to `custom`, pushes to `custom`, release tags, or manual dispatch. Docs-only changes do not start CI. Superseded branch/PR runs are cancelled. Draft PRs skip expensive jobs until ready for review.
- `Sonarr compatibility`: Sonarr specs, shared Rust code and build dependencies, or explicit manual dispatch. Clearly unrelated service modules are excluded. Both Sonarr versions remain covered.
- `Upstream Watch`: weekly release check or manual dispatch, no compilation.
- Docker builds run only for `fork-*` tag pushes or explicit `build_image` manual dispatch. For a manual build, select the desired workflow branch and leave the test-only `ref` input empty. Manual builds smoke-test locally on the runner and do not publish; release tag pushes publish only after tests and audit succeed.

Upstream workflows are disabled in the repository settings. After a merge, disable any new ones. If branch protection requires a skipped workflow on a docs-only PR, review the required checks rather than bypassing protection.
GitHub pauses scheduled workflows after 60 days without repository activity.

## Commit identity

Use the GitHub noreply address. Merge locally, or enable *Keep my email addresses private* first:
otherwise merges done on GitHub record the account's primary address.
