# Before publishing CamDump3000

## Review the proposed source

1. Inspect `git status --short --untracked-files=all`, `git diff`, `git diff --cached` and `git ls-files`. Confirm the intended scope, including dotfiles. Keep recordings, catalogs, settings, personal screenshots, logs, secrets, toolchains, build products and signing credentials private. Ignore rules do not remove files already in Git.
2. Review branches, tags, commit messages and past versions with `git log --all --format=fuller --name-status`. Check author and committer names and email addresses privately. A [new commit address](https://docs.github.com/en/account-and-profile/how-tos/email-preferences/setting-your-commit-email-address) only affects future commits. Decide which history to share before pushing.
3. Scan the working tree and the full history locally with a secret scanner. For example, with Gitleaks installed, run `gitleaks git --redact --log-opts="--all" .` and `gitleaks dir --redact .` on a clean checkout. Inspect findings without posting values. If credentials were committed, rotate them and address the affected history before publication.
4. Check that the [license](../LICENSE) agrees with the `0BSD` identifier in Cargo.toml. Review dependency notices. Check `Cargo.lock` against [RustSec](https://rustsec.org/advisories/) using `cargo audit` when installed. Review both supported target dependency trees for applicable warnings.
5. Run [native verification](../.agents/skills/verify-camdump3000/SKILL.md) on the proposed revision. Review workflow permissions, checkout pins and untrusted PR handling. Check PR evidence for identifying details. Publish only the intended refs when requested.

## Publish source only

Keep builds and debug files local. Verify the [build instructions](../AGENTS.md#build-from-source) from a clean checkout. The verification jobs build for testing and must not upload executables or app bundles.

Test [camera selection and confirmation](../.agents/skills/verify-camdump3000/features/cameras.md) and [import integrity](../.agents/skills/verify-import-integrity/SKILL.md) with disposable media before recommending Move. Block a release on unexpected deletion or ambiguous authorization. Track host, revision, observed outcomes and untested paths in private release notes.
