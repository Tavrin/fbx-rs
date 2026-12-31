# Publishing checklist

## Prepare the candidate

1. Run `tools/check_public_text.sh` and read `cargo package -p fbx-rs --list`.
   Review the generated manifest, lockfile and Cargo metadata. Include
   `src/`, the README, the changelog, licences and `THIRD-PARTY.md`.
   The optional parity build also needs `reference/pins.json` and
   `reference/coverage-engine-converted.json`. Keep the self-contained
   `inline_materials` and `authored_metadata` tests in the archive.
   Include the `meshopt_lod` example and the synthetic
   `tests/fixtures/allocation-rich.fbx` used by cache unit tests.
   Run `tools/check_package.sh` to extract the crate and run its tests
   with all features. This check uses Python 3.11 or later and tar.
2. Re-run the release fuzz on the final source (rule: corpus seeds; each
   target runs until coverage has been flat for 10 minutes, at least 10 and
   at most 120 CPU-minutes; zero crashes) and record the receipt.

Review the README, `llms.txt`, rustdoc, licences and verification records.
Check that the public examples use the right version and Cargo features.
Promote only the unreleased entries included in the candidate. Keep
the scope of each verification claim in the release notes.

## Release by the maintainer

Match the version in `Cargo.toml`, the lockfile and `CHANGELOG.md`.
Use the existing dated heading format `## [X.Y.Z] - YYYY-MM-DD`. Check the
[CI workflow](.github/workflows/ci.yml) results for the final commit.
CI runs for pushes to `main` and `release/0.1.5`, pull requests and manual
dispatches. Only a push to `main` deploys the Inspector to GitHub Pages.

The [release workflow](.github/workflows/release.yml) is manual. The
maintainer selects the approved tag `vX.Y.Z` as the workflow ref. Pushing
the tag alone does not publish. The workflow checks the tag against
the manifest and extracts the release notes. It performs a dry run,
then publishes the crate using the scoped `CARGO_REGISTRY_TOKEN` repository
secret and creates the GitHub release. Confirm the published archive,
documentation and release notes before announcing the version.
